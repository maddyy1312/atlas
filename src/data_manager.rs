//! UI for replacing or deleting imported datasets. File ownership comes from the
//! shared authored catalog; this module does not implement extraction itself.
use eframe::egui;
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    thread,
};
#[derive(Clone, Deserialize)]
pub struct Part {
    pub key: String,
    pub group: String,
    pub label: String,
    pub files: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
}
pub fn parts() -> Vec<Part> {
    serde_json::from_str(include_str!("../distribution/data-sections.json"))
        .expect("Authored dataset catalog")
}
// Map datasets are loaded together; replacing one invalidates the current in-memory map.
pub fn affects_map(key: &str) -> bool {
    key == "all"
        || key == "map"
        || !matches!(key, "mesh3d" | "terrain-colours")
            && parts().iter().any(|p| p.key == key && p.group == "Map")
}
fn owned(key: &str) -> Vec<String> {
    parts()
        .into_iter()
        .filter(|p| key == "all" || p.key == key || p.group.to_lowercase() == key)
        .flat_map(|p| p.files)
        .collect()
}
fn size(path: &Path) -> (u64, u64) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if meta.file_type().is_symlink() {
        return (0, 0);
    }
    if meta.is_file() {
        return (1, meta.len());
    }
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| size(&e.path()))
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}
fn status(root: &Path, key: &str) -> (u64, u64) {
    owned(key)
        .iter()
        .map(|p| size(&root.join(p)))
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}
fn amount(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    }
}
pub enum Action {
    Restart,
    Import(String),
    Delete(String),
}
#[derive(Default)]
pub struct Manager {
    confirm: Option<(String, String)>,
    worker: Option<mpsc::Receiver<(String, Result<(), String>)>>,
    pub message: Option<String>,
}
impl Manager {
    pub fn is_busy(&self) -> bool {
        self.worker.is_some()
    }
    pub fn poll(&mut self) -> Option<(String, Result<(), String>)> {
        let result = self.worker.as_ref()?.try_recv().ok()?;
        self.worker = None;
        self.message = Some(match &result.1 {
            Ok(()) => {
                "Imported data deleted. Your saved plans, pins and checklists were kept.".into()
            }
            Err(e) => e.clone(),
        });
        Some(result)
    }
    pub fn delete(&mut self, root: PathBuf, key: String) {
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        self.message = Some("Deleting imported data…".into());
        thread::spawn(move || {
            let result = Command::new(crate::setup::local_python())
                .arg(crate::setup::resources().join("importer/manage_data.py"))
                .arg("--data")
                .arg(root)
                .arg("--delete")
                .arg(&key)
                .output()
                .map_err(|e| e.to_string())
                .and_then(|o| {
                    if o.status.success() {
                        Ok(())
                    } else {
                        Err(String::from_utf8_lossy(&o.stderr).trim().to_owned())
                    }
                });
            let _ = tx.send((key, result));
        });
    }
    fn row(
        &mut self,
        ui: &mut egui::Ui,
        root: &Path,
        key: &str,
        label: &str,
        requires: &[String],
    ) -> Option<Action> {
        let (count, bytes) = status(root, key);
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(label);
            ui.weak(if count == 0 {
                "Not imported".into()
            } else {
                format!(
                    "{}{count} files · {}",
                    if owned(key).iter().any(|n| !n.ends_with("icons.json")
                        && !n.ends_with("event-audio.json")
                        && !root.join(n).exists())
                    {
                        "Partial · "
                    } else {
                        ""
                    },
                    amount(bytes)
                )
            });
            let missing: Vec<_> = requires.iter().filter(|n| !root.join(n).exists()).collect();
            let button = ui.add_enabled(
                self.worker.is_none() && missing.is_empty(),
                egui::Button::new(if count == 0 {
                    "Import…"
                } else {
                    "Replace…"
                }),
            );
            if button.clicked() {
                action = Some(Action::Import(key.into()));
            }
            if !missing.is_empty() {
                button.on_hover_text("Import the parent entries or world data first.");
            }
            if ui
                .add_enabled(
                    self.worker.is_none() && count > 0,
                    egui::Button::new("Delete…"),
                )
                .clicked()
            {
                self.confirm = Some((key.into(), label.into()));
            }
        });
        if key == "terrain" && count > 0 {
            // Show what is actually cached; grid resolution and source geometry are independent.
            if let Some(terrain) = std::fs::read(root.join("manifest.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                .and_then(|value| value.get("terrain").cloned())
            {
                let source = match terrain["source"].as_str() {
                    Some("CompiledOctreesCache/LOD0") => "Full-resolution terrain",
                    Some("WorldMeshes/Mini2") => "Scanner mesh (Mini2)",
                    _ => "Terrain",
                };
                if let Some(metres) = terrain["pixel_metres"].as_f64() {
                    ui.weak(format!("{source} · {metres} m grid"));
                }
            }
        }
        action
    }
    pub fn ui(&mut self, ctx: &egui::Context, root: &Path, restart: bool) -> Option<Action> {
        let mut action = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Game data");
            ui.weak(root.display().to_string());
            if let Some(message) = &self.message {
                ui.label(message);
            }
            if restart {
                ui.label("Restart Atlas to load changed map data.");
                if ui
                    .add_enabled(!self.is_busy(), egui::Button::new("Restart Atlas"))
                    .clicked()
                {
                    action = Some(Action::Restart);
                }
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(a) = self.row(ui, root, "all", "All game data", &[]) {
                    action = Some(a)
                }
                for group in ["Map", "Encyclopedia", "Crafting", "Events"] {
                    ui.separator();
                    egui::CollapsingHeader::new(group)
                        .default_open(true)
                        .show(ui, |ui| {
                            let key = group.to_lowercase();
                            if let Some(a) = self.row(ui, root, &key, "Entire section", &[]) {
                                action = Some(a)
                            }
                            for part in parts().into_iter().filter(|p| p.group == group) {
                                if let Some(a) =
                                    self.row(ui, root, &part.key, &part.label, &part.requires)
                                {
                                    action = Some(a)
                                }
                            }
                        });
                }
            });
        });
        if let Some((key, label)) = self.confirm.clone() {
            egui::Window::new("Delete imported data?").collapsible(false).resizable(false).show(ctx,|ui|{
   ui.label(format!("Delete {label} ({})?",amount(status(root,&key).1)));ui.label("Saved plans, pins and checklists are kept.");
   if affects_map(&key){ui.label("The map will be unavailable until its missing datasets are imported again.");}
   ui.horizontal(|ui|{if ui.button("Cancel").clicked(){self.confirm=None;}
if ui.button("Delete data").clicked(){self.confirm=None;action=Some(Action::Delete(key));}});
  });
        }
        if self.worker.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manager_is_available_without_map_and_shows_delete_confirmation() {
        let root = std::env::temp_dir().join(format!("atlas-manager-ui-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("recipes.json"), b"[]").unwrap();
        let mut manager = Manager::default();
        let ctx = egui::Context::default();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 1800.0),
                )),
                ..Default::default()
            },
            |ctx| {
                assert!(manager.ui(ctx, &root, false).is_none());
            },
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Recipes"))
        );
        manager.confirm = Some(("recipes".into(), "Recipes".into()));
        let _ = ctx.run(Default::default(), |ctx| {
            manager.ui(ctx, &root, false);
        });
        let output = ctx.run(Default::default(), |ctx| {
            manager.ui(ctx, &root, false);
        });
        assert!(
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Delete data"))
        );
        assert!(root.join("recipes.json").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn map_sections_require_restart_and_media_sections_do_not() {
        assert!(affects_map("terrain"));
        assert!(!affects_map("mesh3d"));
        assert!(!affects_map("terrain-colours"));
        assert!(affects_map("map"));
        assert!(!affects_map("audio"));
        assert!(!affects_map("icons"));
    }
}
