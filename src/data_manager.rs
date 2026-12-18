//! UI for replacing or deleting imported datasets. File ownership comes from the
//! shared authored catalog; this module does not implement extraction itself.
use eframe::egui;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{OnceLock, mpsc},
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
    #[serde(default)]
    pub games: Vec<String>,
}
fn catalog() -> &'static [Part] {
    static CATALOG: OnceLock<Vec<Part>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../distribution/data-sections.json"))
            .expect("Authored dataset catalog")
    })
}
pub fn parts() -> Vec<&'static Part> {
    catalog()
        .iter()
        .filter(|p| {
            p.games.is_empty()
                || p.games
                    .iter()
                    .any(|g| g == crate::game_profile::active().id())
        })
        .collect()
}
// Map datasets are loaded together; replacing one invalidates the current in-memory map.
pub fn affects_map(key: &str) -> bool {
    key == "all"
        || key == "map"
        || !matches!(
            key,
            "mesh3d" | "terrain-colours" | "aurora-models" | "base-models" | "object-models"
        ) && catalog().iter().any(|p| p.key == key && p.group == "Map")
}
fn owned(key: &str) -> Vec<String> {
    parts()
        .iter()
        .filter(|p| key == "all" || p.key == key || p.group.to_lowercase() == key)
        .flat_map(|p| p.files.clone())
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
/// One immutable filesystem summary. Shared directories are counted once, then
/// reused for section totals and every subsequent UI frame.
struct Snapshot {
    root: PathBuf,
    sizes: BTreeMap<String, (u64, u64)>,
    present: BTreeSet<String>,
    terrain: Option<String>,
}
impl Snapshot {
    fn read(root: &Path) -> Self {
        let catalog = parts();
        let paths: BTreeSet<_> = catalog
            .iter()
            .flat_map(|p| p.files.iter().chain(&p.requires))
            .cloned()
            .collect();
        let present = paths
            .iter()
            .filter(|p| root.join(p).exists())
            .cloned()
            .collect();
        let sizes = catalog
            .iter()
            .flat_map(|p| &p.files)
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|p| {
                let value = size(&root.join(&p));
                (p, value)
            })
            .collect();
        #[derive(Deserialize)]
        struct Manifest {
            terrain: Option<Terrain>,
        }
        #[derive(Deserialize)]
        struct Terrain {
            source: Option<String>,
            pixel_metres: Option<f64>,
        }
        // Ignore the potentially large hash index rather than building a JSON tree.
        let terrain = std::fs::File::open(root.join("manifest.json"))
            .ok()
            .and_then(|file| {
                use std::io::Read;
                serde_json::from_reader::<_, Manifest>(std::io::BufReader::new(
                    file.take(64 * 1024 * 1024),
                ))
                .ok()
            })
            .and_then(|manifest| manifest.terrain)
            .and_then(|terrain| {
                let source = match terrain.source.as_deref() {
                    Some("CompiledOctreesCache/LOD0") => "Full-resolution terrain",
                    Some("WorldMeshes/Mini2") => "Scanner mesh (Mini2)",
                    _ => "Terrain",
                };
                terrain
                    .pixel_metres
                    .map(|metres| format!("{source} · {metres} m grid"))
            });
        Self {
            root: root.to_path_buf(),
            sizes,
            present,
            terrain,
        }
    }
    fn status(&self, key: &str) -> (u64, u64) {
        owned(key)
            .iter()
            .filter_map(|p| self.sizes.get(p))
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }
}
fn amount(bytes: u64) -> String {
    crate::format::size_bytes(bytes)
}
pub enum Action {
    Restart,
    Import(String),
    Delete(String),
    Profile(crate::map_imports::Request),
}
#[derive(Default)]
pub struct Manager {
    confirm: Option<(String, String)>,
    snapshot: Option<Snapshot>,
    status_receiver: Option<mpsc::Receiver<Snapshot>>,
    status_dirty: bool,
    status_failed: bool,
    worker: Option<mpsc::Receiver<(String, Result<(), String>)>>,
    worker_key: String,
    pub message: Option<String>,
    pub imports_busy: bool,
}
impl Manager {
    pub fn invalidate(&mut self) {
        self.status_dirty = true;
        self.status_failed = false;
    }
    fn refresh_status(&mut self, ctx: &egui::Context, root: &Path) {
        if let Some(result) = crate::worker::poll(&mut self.status_receiver) {
            match result {
                Ok(snapshot) if snapshot.root == root => self.snapshot = Some(snapshot),
                Ok(_) => {}
                Err(error) => {
                    self.message = Some(error.into());
                    self.status_failed = true;
                }
            }
        }
        let needs_read = !self.status_failed
            && (self.status_dirty || self.snapshot.as_ref().is_none_or(|s| s.root != root));
        if needs_read && self.status_receiver.is_none() {
            self.status_dirty = false;
            let root = root.to_path_buf();
            self.status_receiver = Some(crate::worker::spawn(ctx.clone(), move || {
                Snapshot::read(&root)
            }));
        }
        if self.status_receiver.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    fn cached_status(&self, root: &Path, key: &str) -> (u64, u64) {
        self.snapshot
            .as_ref()
            .filter(|s| s.root == root)
            .map(|s| s.status(key))
            .unwrap_or_default()
    }
    pub fn is_busy(&self) -> bool {
        self.worker.is_some()
    }
    pub fn poll(&mut self) -> Option<(String, Result<(), String>)> {
        let result = crate::worker::poll(&mut self.worker)?
            .unwrap_or_else(|error| (self.worker_key.clone(), Err(error.into())));
        self.invalidate();
        self.message = Some(match &result.1 {
            Ok(()) => {
                "Imported data deleted. Your saved plans, markers and checklists were kept.".into()
            }
            Err(e) => e.clone(),
        });
        Some(result)
    }
    pub fn delete(&mut self, root: PathBuf, key: String) {
        let (tx, rx) = mpsc::channel();
        self.worker_key = key.clone();
        self.worker = Some(rx);
        self.message = Some("Deleting imported data…".into());
        thread::spawn(move || {
            let result = crate::process::command(crate::setup::local_python())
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
        let snapshot = self.snapshot.as_ref().filter(|s| s.root == root);
        let (count, bytes) = self.cached_status(root, key);
        let mut action = None;
        // Grid row: label / status / Import / Delete columns line up
        // across every row in the section instead of wandering with
        // each label's length.
        ui.label(label);
        ui.vertical(|ui| {
            ui.weak(if snapshot.is_none() {
                "Loading section sizes…".into()
            } else if count == 0 {
                "Not imported".into()
            } else {
                format!(
                    "{}{} · {}",
                    if owned(key).iter().any(|n| !n.ends_with("icons.json")
                        && !n.ends_with("event-audio.json")
                        && snapshot.is_some_and(|s| !s.present.contains(n)))
                    {
                        "Partial · "
                    } else {
                        ""
                    },
                    crate::format::plural(count, "file", "files"),
                    amount(bytes)
                )
            });
            if key == "terrain"
                && count > 0
                && let Some(terrain) = snapshot.and_then(|s| s.terrain.as_ref())
            {
                ui.weak(terrain);
            }
        });
        let missing: Vec<_> = requires
            .iter()
            .filter(|n| snapshot.is_none_or(|s| !s.present.contains(*n)))
            .collect();
        let import_width = crate::ui_polish::button_width(ui, "Replace…");
        let button = ui.add_enabled(
            self.worker.is_none() && snapshot.is_some() && missing.is_empty(),
            egui::Button::new(if count == 0 {
                "Import…"
            } else {
                "Replace…"
            })
            .min_size(egui::vec2(import_width, crate::ui_polish::row_height(ui))),
        );
        if !missing.is_empty() {
            button.on_disabled_hover_text("Import the parent entries or world data first.");
        } else if snapshot.is_none() {
            button.on_disabled_hover_text("Calculating imported sizes…");
        } else if self.worker.is_some() {
            button.on_disabled_hover_text("Wait for the current deletion to finish.");
        } else if button.clicked() {
            action = Some(Action::Import(key.into()));
        }
        let delete = ui.add_enabled(
            self.worker.is_none() && !self.imports_busy && count > 0,
            crate::ui_polish::danger_button("Delete…").min_size(egui::vec2(
                crate::ui_polish::button_width(ui, "Delete…"),
                crate::ui_polish::row_height(ui),
            )),
        );
        if count == 0 {
            delete.on_disabled_hover_text("Nothing imported to delete.");
        } else if self.worker.is_some() || self.imports_busy {
            delete.on_disabled_hover_text("Wait for the current import or deletion to finish.");
        } else if delete.clicked() {
            self.confirm = Some((key.into(), label.into()));
        }
        ui.end_row();
        action
    }
    pub fn ui(&mut self, ctx: &egui::Context, root: &Path, restart: bool) -> Option<Action> {
        self.refresh_status(ctx, root);
        let mut action = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            crate::ui_polish::reading_column(ui, |ui| {
                crate::ui_polish::page_header(ui, "Import data");
                ui.horizontal(|ui| {
                    ui.weak(root.display().to_string());
                    let refresh = ui.add_enabled(
                        self.status_receiver.is_none(),
                        egui::Button::new("Refresh sizes"),
                    );
                    if self.status_receiver.is_some() {
                        refresh
                            .clone()
                            .on_disabled_hover_text("Already refreshing…");
                    }
                    if refresh.clicked() {
                        self.invalidate();
                        ctx.request_repaint();
                    }
                    if self.status_receiver.is_some() {
                        ui.spinner();
                    }
                });
                if let Some(message) = &self.message {
                    ui.label(message);
                }
                if restart {
                    ui.label("Restart Atlas to load changed map data.");
                    let restart_button = ui.add_enabled(
                        !self.is_busy() && !self.imports_busy,
                        egui::Button::new("Restart Atlas"),
                    );
                    if self.is_busy() || self.imports_busy {
                        restart_button
                            .clone()
                            .on_disabled_hover_text("Wait for imports and deletions to finish.");
                    }
                    if restart_button.clicked() {
                        action = Some(Action::Restart);
                    }
                }
                let mut sections_open = None;
                crate::ui_polish::expand_collapse_all(ui, &mut sections_open);
                crate::ui_polish::central_scroll(ui, "import-data-scroll", |ui| {
                    egui::Grid::new("import-data-all")
                        .num_columns(4)
                        // First frame must not bootstrap columns at
                        // the interact-size minimum (labels would
                        // wrap per word and never recover).
                        .min_col_width(110.0)
                        .spacing([16.0, 6.0])
                        .show(ui, |ui| {
                            if let Some(a) = self.row(ui, root, "all", "All import data", &[]) {
                                action = Some(a)
                            }
                        });
                    // Display names match the tabs; internal group names
                    // and keys (e.g. "Planning"/"planning") stay as stored.
                    for (group, display) in [
                        ("Map", "Map"),
                        ("Encyclopedia", "Encyclopedia"),
                        ("Crafting", "Crafting"),
                        ("Events", "Events"),
                        ("Base Planning", "Base Planning"),
                        ("Planning", "Tools"),
                    ] {
                        crate::ui_polish::resizable_section_state(
                            ui,
                            &format!("game-data-{group}"),
                            display,
                            crate::ui_polish::SECTION_HEIGHT_LG,
                            crate::ui_polish::SECTION_MIN_HEIGHT,
                            // Primary group open by default, the rest closed.
                            group == "Map",
                            sections_open,
                            |ui| {
                                if group == "Map"
                                    && let Some(request) =
                                        crate::map_imports::panel(ui, root, self.is_busy())
                                {
                                    action = Some(Action::Profile(request));
                                }
                                let key = group.to_lowercase();
                                egui::Grid::new(format!("import-data-{key}"))
                                    .num_columns(4)
                                    .min_col_width(110.0)
                                    .spacing([16.0, 6.0])
                                    .show(ui, |ui| {
                                        if let Some(a) =
                                            self.row(ui, root, &key, "Entire section", &[])
                                        {
                                            action = Some(a)
                                        }
                                        for part in parts().into_iter().filter(|p| p.group == group)
                                        {
                                            if let Some(a) = self.row(
                                                ui,
                                                root,
                                                &part.key,
                                                &part.label,
                                                &part.requires,
                                            ) {
                                                action = Some(a)
                                            }
                                        }
                                    });
                            },
                        );
                    }
                });
            });
        });
        if let Some((key, label)) = self.confirm.clone() {
            egui::Window::new("Delete imported data?").collapsible(false).resizable(false).show(ctx,|ui|{
   ui.label(format!("Delete {label} ({})?",amount(self.cached_status(root,&key).1)));ui.label("Saved plans, markers and checklists are kept.");
   if affects_map(&key){ui.label("The map will be unavailable until its missing sections are imported again.");}
   ui.horizontal(|ui|{if ui.button("Cancel").clicked(){self.confirm=None;}
let delete=ui.add_enabled(!self.imports_busy, crate::ui_polish::danger_button("Delete data"));if self.imports_busy{delete.on_disabled_hover_text("Wait for the current import to finish.");}else if delete.clicked(){self.confirm=None;action=Some(Action::Delete(key));}});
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
    fn disconnected_delete_worker_restores_controls_and_reports_the_target() {
        let mut manager = Manager::default();
        let (tx, rx) = mpsc::channel();
        manager.worker = Some(rx);
        manager.worker_key = "recipes".into();
        drop(tx);
        let (key, result) = manager.poll().unwrap();
        assert_eq!(key, "recipes");
        assert!(result.is_err());
        assert!(!manager.is_busy());
        assert!(manager.message.is_some());
    }
    #[test]
    fn status_cache_is_reused_until_invalidated_then_refreshes_in_background() {
        let root = std::env::temp_dir().join(format!("atlas-manager-cache-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("recipes.json"), b"[]").unwrap();
        let ctx = egui::Context::default();
        let mut manager = Manager {
            snapshot: Some(Snapshot::read(&root)),
            ..Default::default()
        };
        assert_eq!(manager.cached_status(&root, "recipes"), (1, 2));
        std::fs::remove_file(root.join("recipes.json")).unwrap();
        for _ in 0..5 {
            let _ = ctx.run(Default::default(), |ctx| {
                manager.ui(ctx, &root, false);
            });
        }
        assert_eq!(manager.cached_status(&root, "recipes"), (1, 2));
        assert!(
            manager.status_receiver.is_none(),
            "Redraw must not rescan files"
        );
        manager.invalidate();
        manager.refresh_status(&ctx, &root);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while manager.status_receiver.is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            manager.refresh_status(&ctx, &root);
        }
        assert!(manager.status_receiver.is_none());
        assert_eq!(manager.cached_status(&root, "recipes"), (0, 0));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    #[ignore = "requires an explicitly selected local data folder for timing"]
    fn local_game_data_redraw_timing() {
        let root =
            PathBuf::from(std::env::var_os("ATLAS_MANAGER_DATA").expect("Set ATLAS_MANAGER_DATA"));
        let start = std::time::Instant::now();
        let snapshot = Snapshot::read(&root);
        eprintln!("One-time background inventory: {:?}", start.elapsed());
        let mut manager = Manager {
            snapshot: Some(snapshot),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let render = |manager: &mut Manager| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1450., 930.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    manager.ui(ctx, &root, false);
                },
            )
        };
        render(&mut manager);
        let start = std::time::Instant::now();
        for _ in 0..60 {
            render(&mut manager);
        }
        eprintln!(
            "Cached Import data redraw: {:?} average",
            start.elapsed() / 60
        );
        assert!(manager.status_receiver.is_none());
    }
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
        // Only the primary (Map) group is open by default; the other
        // group headers and Expand all are visible without a map.
        assert!(
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Crafting"))
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Expand all"))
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
