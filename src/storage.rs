//! Imported datasets can live on a separate disk; settings and tool runtimes stay
//! in the application directory. Freeze the path for this process so changing the
//! saved preference cannot redirect a running import or an already opened cache.
use eframe::egui;
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(serde::Serialize, serde::Deserialize)]
struct Config {
    data_directory: PathBuf,
}

fn configured(home: &Path) -> PathBuf {
    std::fs::read(home.join("storage.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok())
        .map(|c| crate::setup::relocated_path(c.data_directory))
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("data"))
}
pub fn data_dir() -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| configured(&crate::setup::app_dir()))
        .clone()
}

/// Check writability without touching imported files. Persist only after validation.
fn save_location(home: &Path, directory: &Path) -> Result<(), String> {
    if !directory.is_absolute() {
        return Err("Choose an absolute folder path.".into());
    }
    std::fs::create_dir_all(directory).map_err(|e| format!("Cannot create data folder: {e}"))?;
    let directory = directory.canonicalize().map_err(|e| e.to_string())?;
    // Avoid selecting a game installation or an unrelated nonempty folder.
    let mut entries = std::fs::read_dir(&directory).map_err(|e| e.to_string())?;
    if entries.next().is_some() && !directory.join("manifest.json").is_file() {
        return Err(
            "Choose an empty folder or an Atlas data folder containing manifest.json.".into(),
        );
    }
    let probe = directory.join(format!(".atlas-write-check-{}", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|e| format!("Data folder is not writable: {e}"))?;
    drop(file);
    std::fs::remove_file(probe).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(&Config {
        data_directory: directory,
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(home.join("storage.json"), bytes)
        .map_err(|e| format!("Cannot save storage setting: {e}"))
}

pub struct Settings {
    path: String,
    error: Option<String>,
    picker: Option<std::sync::mpsc::Receiver<Option<String>>>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            path: data_dir().display().to_string(),
            error: None,
            picker: None,
        }
    }
}
impl Settings {
    /// Returns true after a validated change, requesting a fresh process/cache.
    pub fn ui(&mut self, ui: &mut egui::Ui, busy: bool) -> bool {
        if let Some(rx) = &self.picker {
            match rx.try_recv() {
                Ok(path) => {
                    if let Some(path) = path {
                        self.path = path;
                    }
                    self.picker = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.picker = None,
                _ => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }
        ui.strong("Game data storage");
        ui.label(
            egui::RichText::new(format!("Current folder: {}", data_dir().display()))
                .small()
                .weak(),
        );
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(440.));
            if ui
                .add_enabled(self.picker.is_none(), egui::Button::new("Choose folder…"))
                .clicked()
            {
                let (tx, rx) = std::sync::mpsc::channel();
                self.picker = Some(rx);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::setup::pick_data_folder());
                    ctx.request_repaint();
                });
            }
            if ui.button("Default").clicked() {
                self.path = crate::setup::app_dir().join("data").display().to_string();
            }
        });
        ui.label(egui::RichText::new("Choose an empty folder or an existing Atlas data folder. Existing data stays where it is. Tools and preferences stay in the application folder.").small().weak());
        if busy {
            ui.label(
                egui::RichText::new(
                    "Wait for imports and exports to finish before changing storage.",
                )
                .small()
                .weak(),
            );
        }
        let changed = Path::new(&self.path) != data_dir();
        if ui
            .add_enabled(
                !busy && changed && self.picker.is_none(),
                egui::Button::new("Use folder and restart"),
            )
            .clicked()
        {
            match save_location(&crate::setup::app_dir(), Path::new(&self.path)) {
                Ok(()) => {
                    self.error = None;
                    return true;
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn storage_selection_persists_without_moving_data() {
        let temp = std::env::temp_dir().join(format!("atlas-storage-{}", std::process::id()));
        let home = temp.join("home");
        let target = temp.join("external");
        std::fs::create_dir_all(home.join("data")).unwrap();
        std::fs::write(home.join("data/original"), "unchanged").unwrap();
        assert_eq!(configured(&home), home.join("data"));
        save_location(&home, &target).unwrap();
        assert_eq!(configured(&home), target.canonicalize().unwrap());
        assert!(home.join("data/original").is_file());
        assert!(save_location(&home, Path::new("relative")).is_err());
        std::fs::write(target.join("unrelated"), "keep").unwrap();
        assert!(save_location(&home, &target).is_err());
        std::fs::write(target.join("manifest.json"), "{}").unwrap();
        save_location(&home, &target).unwrap();
        std::fs::remove_dir_all(temp).unwrap();
    }
}
