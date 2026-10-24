//! Locate private resources and coordinate cancellable extraction worker processes.
use eframe::egui;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};

// Keep the private storage path stable when the visible application name changes.
pub fn app_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("ATLAS_DISTRIBUTION_HOME") {
        return path.into();
    }
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Library/Application Support");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join(".local/share")
        });
    base.join("Subnautica Atlas Distribution")
}
pub fn resources() -> PathBuf {
    if let Some(path) = std::env::var_os("ATLAS_DISTRIBUTION_RESOURCES") {
        return path.into();
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        for path in [
            parent.join("../Resources/atlas-distribution"),
            parent.join("resources/atlas-distribution"),
        ] {
            if path.join("importer/import_game.py").is_file() {
                return path;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn python_default(root: &Path) -> String {
    for path in [
        root.join("runtime/python/bin/python3"),
        root.join("runtime/python/python.exe"),
        root.join("runtime/python/python/bin/python3"),
    ] {
        if path.is_file() {
            return path.to_string_lossy().into();
        }
    }
    if cfg!(target_os = "windows") {
        "python".into()
    } else {
        "python3".into()
    }
}
pub fn normalize_game(input: &Path) -> Result<PathBuf, String> {
    let mut candidates = vec![
        input.to_path_buf(),
        input.join("Subnautica_Data"),
        input.join("Contents/Resources/Data"),
        input.join("Subnautica.app/Contents/Resources/Data"),
    ];
    if let Ok(entries) = std::fs::read_dir(input) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with("_Data") {
                candidates.push(entry.path());
            }
        }
    }
    candidates.into_iter().find(|p| p.join("Managed/Assembly-CSharp.dll").is_file() && p.join("StreamingAssets/SNUnmanagedData/prefabs.db").is_file()).ok_or_else(|| "This folder does not contain the supported Subnautica game files. Select the game installation, Subnautica_Data, or the Subnautica app. The import currently needs the original game's managed Unity build.".into())
}
enum Message {
    Log(String),
    Folder(Option<String>),
    Finished(Result<(), String>),
}
#[derive(Clone, Default)]
enum ImportMode {
    #[default]
    Full,
    Encyclopedia,
    Crafting,
    Events,
    Section(String),
}
impl ImportMode {
    fn title(&self) -> &'static str {
        match self {
            Self::Section(_) => "Import game data",
            Self::Full => "Set up Atlas",
            Self::Encyclopedia => "Import encyclopedia",
            Self::Crafting => "Import crafting recipes",
            Self::Events => "Import radio messages and events",
        }
    }
    fn description(&self) -> &'static str {
        match self {
            Self::Section(_) => {
                "Select your installed Subnautica game. Only the selected dataset is replaced."
            }
            Self::Full => {
                "Select your installed copy of Subnautica to build the map and object database locally."
            }
            Self::Encyclopedia => {
                "Select your installed copy of Subnautica to import PDA encyclopedia entries and their images."
            }
            Self::Crafting => {
                "Select your installed copy of Subnautica to import crafting recipes."
            }
            Self::Events => {
                "Select your installed copy of Subnautica to import radio messages, story events and their triggers."
            }
        }
    }
    fn argument(&self) -> Option<&'static str> {
        match self {
            Self::Section(_) => Some("--section"),
            Self::Full => None,
            Self::Encyclopedia => Some("--encyclopedia-only"),
            Self::Crafting => Some("--crafting-only"),
            Self::Events => Some("--events-only"),
        }
    }
}
struct ImportOptions {
    game: PathBuf,
    python: String,
    assetstudio: String,
    dotnet: String,
    terrain_resolution: u32,
    terrain_full: bool,
    download: bool,
    root: PathBuf,
    home: PathBuf,
    mode: ImportMode,
}
pub struct Setup {
    game: String,
    mode: ImportMode,
    python: String,
    assetstudio: String,
    dotnet: String,
    terrain_resolution: u32,
    terrain_full: bool,
    download: bool,
    running: bool,
    cancelling: bool,
    picking: bool,
    logs: VecDeque<String>,
    error: Option<String>,
    receiver: mpsc::Receiver<Message>,
    sender: mpsc::Sender<Message>,
    pub ready: bool,
}
impl Setup {
    pub fn new(error: Option<String>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            game: std::fs::read(app_dir().join("data/manifest.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                .and_then(|value| {
                    value
                        .get("source_game")
                        .and_then(|p| p.as_str())
                        .map(str::to_owned)
                })
                .unwrap_or_default(),
            mode: ImportMode::Full,
            python: python_default(&resources()),
            assetstudio: String::new(),
            dotnet: String::new(),
            terrain_resolution: 2048,
            terrain_full: false,
            download: true,
            running: false,
            cancelling: false,
            picking: false,
            logs: VecDeque::new(),
            error,
            receiver,
            sender,
            ready: false,
        }
    }
    pub fn encyclopedia_import() -> Self {
        let mut setup = Self::new(None);
        setup.mode = ImportMode::Encyclopedia;
        setup
    }
    pub fn crafting_import() -> Self {
        let mut setup = Self::new(None);
        setup.mode = ImportMode::Crafting;
        setup
    }
    pub fn events_import() -> Self {
        let mut setup = Self::new(None);
        setup.mode = ImportMode::Events;
        setup
    }
    pub fn section_import(key: String) -> Self {
        let mut setup = Self::new(None);
        if key != "all" {
            setup.mode = ImportMode::Section(key);
        }
        setup
    }
    pub fn changes_map(&self) -> bool {
        match &self.mode {
            ImportMode::Full => true,
            ImportMode::Section(key) => crate::data_manager::affects_map(key),
            _ => false,
        }
    }
    pub fn is_running(&self) -> bool {
        self.running
    }
    pub fn cancel(&self) {
        if self.running {
            let _ = std::fs::write(app_dir().join("import.cancel"), b"cancel");
        }
    }
    fn push(&mut self, line: String) {
        if self.logs.len() >= 300 {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }
    pub fn ui(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Log(line) => self.push(line),
                Message::Folder(path) => {
                    self.picking = false;
                    if let Some(path) = path {
                        self.game = path;
                    }
                }
                Message::Finished(result) => {
                    self.running = false;
                    self.cancelling = false;
                    match result {
                        Ok(()) => self.ready = true,
                        Err(error) => self.error = Some(error),
                    }
                }
            }
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading(self.mode.title());
                ui.label(self.mode.description());
                ui.label("Atlas builds its maps from your installed game. No game data is included in the download.");
                ui.separator();
                ui.label("Subnautica installation");
                ui.add_enabled_ui(!self.running, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.game).desired_width(650.0).hint_text(egui::RichText::new("Game installation folder or Subnautica.app").color(egui::Color32::from_rgb(144, 164, 176))));
                        if ui.add_enabled(!self.picking, egui::Button::new("Browse…")).clicked() {
                            self.picking=true;let tx=self.sender.clone();let ctx=ctx.clone();
                            thread::spawn(move || {let _=tx.send(Message::Folder(pick_folder()));ctx.request_repaint();});
                        }
                    });
                    if matches!(self.mode, ImportMode::Full) || matches!(&self.mode, ImportMode::Section(key) if ["terrain", "mesh3d", "map", "all"].contains(&key.as_str())) {
                        egui::ComboBox::from_label("Terrain source")
                            .selected_text(if self.terrain_full { "Full-resolution terrain" } else { "Scanner mesh (Mini2)" })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.terrain_full, false, "Scanner mesh (Mini2)");
                                ui.selectable_value(&mut self.terrain_full, true, "Full-resolution terrain");
                            });
                        if !matches!(&self.mode, ImportMode::Section(key) if key == "mesh3d") {
                        egui::ComboBox::from_label("Terrain import detail")
                            .selected_text(match self.terrain_resolution { 4096 => "Ultra · 1 m", 2048 => "High · 2 m", _ => "Standard · 4 m" })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.terrain_resolution, 1024, "Standard · 1024 × 1024 · 4 m");
                                ui.selectable_value(&mut self.terrain_resolution, 2048, "High · 2048 × 2048 · 2 m");
                                ui.selectable_value(&mut self.terrain_resolution, 4096, "Ultra · 4096 × 4096 · 1 m");
                            });
                        ui.weak("Grid detail controls the map sampling. Full-resolution terrain reconstructs the game’s terrain and takes longer to import.");
                        } else {
                            ui.weak("Build an optimized 3D viewing mesh. Full-resolution terrain takes longer to extract.");
                        }
                    }
                    ui.checkbox(&mut self.download,"Download missing extraction tools and prepare a private Python environment");
                    ui.collapsing("Tool locations", |ui| {
                        ui.label("Leave AssetStudio and .NET blank to use the private tools cache or an installed runtime.");
                        egui::Grid::new("setup_tools").show(ui,|ui| {
                            ui.label("Python");ui.text_edit_singleline(&mut self.python);ui.end_row();
                            ui.label("AssetStudio CLI DLL");ui.text_edit_singleline(&mut self.assetstudio);ui.end_row();
                            ui.label(".NET executable");ui.text_edit_singleline(&mut self.dotnet);ui.end_row();
                        });
                        ui.label(egui::RichText::new("ILSpy's desktop app and MCP server are not required. The importer uses an assembly-reading helper locally.").small().weak());
                    });
                    if ui.button("Import game data").clicked() {
                        match normalize_game(Path::new(&self.game)) {
                            Err(error)=>self.error=Some(error),
                            Ok(game)=>{
                                self.running=true;self.error=None;self.logs.clear();self.cancelling=false;
                                let options=ImportOptions {game,terrain_resolution:self.terrain_resolution,terrain_full:self.terrain_full,python:self.python.clone(),assetstudio:self.assetstudio.clone(),dotnet:self.dotnet.clone(),download:self.download,root:resources(),home:app_dir(),mode:self.mode.clone()};
                                let tx=self.sender.clone();let ctx=ctx.clone();
                                thread::spawn(move || {let result=run_import(options,&tx);let _=tx.send(Message::Finished(result));ctx.request_repaint();});
                            }
                        }
                    }
                });
                if self.running {
                    if let Some(message) = self.logs.back() { ui.label(message); }
                    ui.horizontal(|ui| {ui.spinner();ui.label(if self.cancelling {"Cancelling after the current tool step…"} else {"Preparing local data. First import can take several minutes."});});
                    if ui.add_enabled(!self.cancelling,egui::Button::new("Cancel import")).clicked() {
                        match std::fs::write(app_dir().join("import.cancel"),b"cancel") {Ok(())=>self.cancelling=true,Err(e)=>self.error=Some(format!("Could not request cancellation: {e}"))}
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                }
                if let Some(error)=&self.error { ui.colored_label(egui::Color32::LIGHT_RED,error); }
                ui.separator();
                ui.label(egui::RichText::new(format!("Private data folder: {}",app_dir().display())).small().weak());
                ui.label(egui::RichText::new("Your game files are read only. Generated data stays on this computer. Downloads obtain extraction software and Python packages, never pre-extracted game maps or assets.").small().weak());
                ui.collapsing("Import log", |ui| {egui::ScrollArea::vertical().max_height(300.0).stick_to_bottom(true).show(ui,|ui| {for line in &self.logs {ui.monospace(line);}});});
            });
        });
    }
}
// Forward worker progress and cancellation without blocking the UI thread.
fn run_command(
    command: &mut Command,
    tx: &mpsc::Sender<Message>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!("Could not start extraction tool: {e}. Check the Python/tool locations.")
        })?;
    let stderr = child.stderr.take().ok_or("Missing stderr pipe")?;
    let errors = thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .collect::<Vec<_>>()
    });
    let stdout = child.stdout.take().ok_or("Missing stdout pipe")?;
    let mut events = vec![];
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Ok(event) = serde_json::from_str::<serde_json::Value>(&line) {
            let message = event
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or(&line);
            let _ = tx.send(Message::Log(message.into()));
            events.push(event);
        } else {
            let _ = tx.send(Message::Log(line));
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    for line in errors.iter().rev().take(20).rev() {
        let _ = tx.send(Message::Log(line.clone()));
    }
    if !status.success() {
        return Err(format!(
            "Import tool stopped ({status}). {}",
            errors
                .last()
                .map(String::as_str)
                .unwrap_or("See the import log for details.")
        ));
    }
    Ok(events)
}
fn run_import(options: ImportOptions, tx: &mpsc::Sender<Message>) -> Result<(), String> {
    std::fs::create_dir_all(&options.home).map_err(|e| e.to_string())?;
    let cancel = options.home.join("import.cancel");
    if cancel.exists() {
        std::fs::remove_file(&cancel).map_err(|e| e.to_string())?;
    }
    let bootstrap = options.root.join("distribution/bootstrap_tools.py");
    let importer = options.root.join("importer/import_game.py");
    if !bootstrap.is_file() || !importer.is_file() {
        return Err("Atlas's importer resources are missing. Use the complete application package, not the executable by itself.".into());
    }
    let mut command = Command::new(&options.python);
    command
        .arg("-u")
        .arg(bootstrap)
        .arg("--tools-dir")
        .arg(options.home.join("tools"))
        .arg("--json")
        .arg("--rasterizers")
        .arg(options.root.join("bin"))
        .arg("--schema-probe")
        .arg(options.root.join("schema-probe/SchemaProbe.dll"))
        .arg("--terrain-probe")
        .arg(options.root.join("terrain-probe/TerrainProbe.dll"))
        .arg("--cancel-file")
        .arg(&cancel);
    if options.download {
        command.arg("--download-tools");
    }
    if !options.assetstudio.trim().is_empty() {
        command.arg("--assetstudio").arg(&options.assetstudio);
    }
    if !options.dotnet.trim().is_empty() {
        command.arg("--dotnet").arg(&options.dotnet);
    }
    let events = run_command(&mut command, tx)?;
    if cancel.exists() {
        return Err("Import cancelled. The existing cache, if any, was retained.".into());
    }
    let ready = events
        .iter()
        .rev()
        .find(|e| e.get("event").and_then(|v| v.as_str()) == Some("ready"))
        .ok_or("Tool setup did not return a ready configuration.")?;
    let config = ready
        .get("config_path")
        .and_then(|v| v.as_str())
        .ok_or("Tool setup did not return config_path")?;
    let python = ready
        .get("python")
        .and_then(|v| v.as_str())
        .unwrap_or(&options.python);
    let mut command = Command::new(python);
    command
        .arg("-u")
        .arg(importer)
        .arg("--terrain-source")
        .arg(if options.terrain_full {
            "full"
        } else {
            "mini2"
        })
        .arg("--terrain-resolution")
        .arg(options.terrain_resolution.to_string())
        .arg("--game")
        .arg(options.game)
        .arg("--output")
        .arg(options.home.join("data"))
        .arg("--tool-config")
        .arg(config)
        .arg("--cancel-file")
        .arg(&cancel);
    if let Some(argument) = options.mode.argument() {
        command.arg(argument);
        if let ImportMode::Section(key) = &options.mode {
            command.arg(key);
        }
    }
    run_command(&mut command, tx)?;
    if !options.home.join("data/manifest.json").is_file() {
        return Err("The importer finished without publishing a complete data manifest.".into());
    }
    Ok(())
}
fn pick_folder() -> Option<String> {
    pick_directory(false)
}
pub fn pick_save_folder() -> Option<String> {
    pick_directory(true)
}
fn pick_directory(save: bool) -> Option<String> {
    #[cfg(target_os = "macos")]
    let result = Command::new("osascript")
        .args([
            "-e",
            if save {
                "POSIX path of (choose folder with prompt \"Select a Subnautica save slot folder\")"
            } else {
                "POSIX path of (choose folder with prompt \"Select your Subnautica installation\")"
            },
        ])
        .output();
    #[cfg(target_os="windows")]
    let result=Command::new("powershell.exe").args(["-NoProfile","-STA","-Command", if save { "Add-Type -AssemblyName System.Windows.Forms; $dialog = New-Object System.Windows.Forms.FolderBrowserDialog; $dialog.Description = 'Select a Subnautica save slot folder'; if ($dialog.ShowDialog() -eq 'OK') { Write-Output $dialog.SelectedPath }" } else { "Add-Type -AssemblyName System.Windows.Forms; $dialog = New-Object System.Windows.Forms.FolderBrowserDialog; $dialog.Description = 'Select your Subnautica installation'; if ($dialog.ShowDialog() -eq 'OK') { Write-Output $dialog.SelectedPath }" }]).output();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let result = Command::new("zenity")
        .args([
            "--file-selection",
            "--directory",
            if save {
                "--title=Select a Subnautica save slot folder"
            } else {
                "--title=Select your Subnautica installation"
            },
        ])
        .output()
        .or_else(|_| {
            Command::new("kdialog")
                .args(["--getexistingdirectory", "."])
                .output()
        });
    result
        .ok()
        .filter(|r| r.status.success())
        .and_then(|r| String::from_utf8(r.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terrain_detail_is_available_for_full_and_terrain_imports_only() {
        for (mode, visible, source_visible) in [
            (ImportMode::Full, true, true),
            (ImportMode::Section("terrain".into()), true, true),
            (ImportMode::Section("mesh3d".into()), false, true),
            (ImportMode::Crafting, false, false),
        ] {
            let mut setup = Setup::new(None);
            setup.mode = mode;
            let ctx = egui::Context::default();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1450.0, 930.0),
                    )),
                    ..Default::default()
                },
                |ctx| setup.ui(ctx),
            );
            let found = output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Terrain import detail"));
            assert_eq!(found, visible);
            let source_found = output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Terrain source"));
            assert_eq!(source_found, source_visible);
            assert!(!setup.terrain_full);
            assert_eq!(setup.terrain_resolution, 2048);
        }
    }
    #[test]
    fn setup_receives_progress_and_errors_without_loading_a_map() {
        let ctx = egui::Context::default();
        let mut setup = Setup::new(None);
        setup.running = true;
        setup
            .sender
            .send(Message::Log("Reading local game files".into()))
            .unwrap();
        setup
            .sender
            .send(Message::Finished(Err("Missing game files".into())))
            .unwrap();
        let _ = ctx.run(egui::RawInput::default(), |ctx| setup.ui(ctx));
        assert!(!setup.ready);
        assert!(!setup.running);
        assert_eq!(setup.error.as_deref(), Some("Missing game files"));
        assert_eq!(setup.logs.back().unwrap(), "Reading local game files");
        for _ in 0..400 {
            setup.push("progress".into());
        }
        assert_eq!(setup.logs.len(), 300);
    }
    #[test]
    fn resolves_installation_root_and_direct_data_folder() {
        let root = std::env::temp_dir().join(format!("atlas-layout-test-{}", std::process::id()));
        let data = root.join("Subnautica_Data");
        std::fs::create_dir_all(data.join("Managed")).unwrap();
        std::fs::create_dir_all(data.join("StreamingAssets/SNUnmanagedData")).unwrap();
        std::fs::write(data.join("Managed/Assembly-CSharp.dll"), []).unwrap();
        std::fs::write(data.join("StreamingAssets/SNUnmanagedData/prefabs.db"), []).unwrap();
        assert_eq!(normalize_game(&root).unwrap(), data);
        assert_eq!(normalize_game(&data).unwrap(), data);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn wrong_directory_has_actionable_error() {
        assert!(normalize_game(&std::env::temp_dir().join("atlas-no-game-here")).is_err());
    }
    #[test]
    fn separate_application_directory_never_uses_original_atlas_name() {
        assert!(
            app_dir()
                .to_string_lossy()
                .contains("Subnautica Atlas Distribution")
                || std::env::var_os("ATLAS_DISTRIBUTION_HOME").is_some()
        );
    }
}

pub fn local_python() -> String {
    python_default(&resources())
}
