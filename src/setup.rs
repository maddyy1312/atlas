use eframe::egui;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};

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
struct ImportOptions {
    game: PathBuf,
    python: String,
    assetstudio: String,
    dotnet: String,
    download: bool,
    root: PathBuf,
    home: PathBuf,
}
pub struct Setup {
    pub data_dir: PathBuf,
    game: String,
    python: String,
    assetstudio: String,
    dotnet: String,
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
            data_dir: app_dir().join("data"),
            game: String::new(),
            python: python_default(&resources()),
            assetstudio: String::new(),
            dotnet: String::new(),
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
                ui.heading("Set up Atlas 1.0");
                ui.label("Select your installed copy of Subnautica to build the map and object database locally.");
                ui.label("Atlas builds its maps from your installed game. No game data is included in the download.");
                ui.separator();
                ui.label("Subnautica installation");
                ui.add_enabled_ui(!self.running, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.game).desired_width(650.0).hint_text("Game installation folder or Subnautica.app"));
                        if ui.add_enabled(!self.picking, egui::Button::new("Browse…")).clicked() {
                            self.picking=true;let tx=self.sender.clone();let ctx=ctx.clone();
                            thread::spawn(move || {let _=tx.send(Message::Folder(pick_folder()));ctx.request_repaint();});
                        }
                    });
                    ui.checkbox(&mut self.download,"Download missing extraction tools and prepare a private Python environment");
                    ui.collapsing("Tool locations", |ui| {
                        ui.label("Leave AssetStudio and .NET blank to use the private tools cache or an installed runtime.");
                        egui::Grid::new("setup_tools").show(ui,|ui| {
                            ui.label("Python");ui.text_edit_singleline(&mut self.python);ui.end_row();
                            ui.label("AssetStudio CLI DLL");ui.text_edit_singleline(&mut self.assetstudio);ui.end_row();
                            ui.label(".NET executable");ui.text_edit_singleline(&mut self.dotnet);ui.end_row();
                        });
                        ui.small("ILSpy's desktop app and MCP server are not required. The importer uses an assembly-reading helper locally.");
                    });
                    if ui.button("Import game data").clicked() {
                        match normalize_game(Path::new(&self.game)) {
                            Err(error)=>self.error=Some(error),
                            Ok(game)=>{
                                self.running=true;self.error=None;self.logs.clear();self.cancelling=false;
                                let options=ImportOptions {game,python:self.python.clone(),assetstudio:self.assetstudio.clone(),dotnet:self.dotnet.clone(),download:self.download,root:resources(),home:app_dir()};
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
                ui.small(format!("Private data folder: {}",app_dir().display()));
                ui.small("Your game files are read only. Generated data stays on this computer. Downloads obtain extraction software and Python packages, never pre-extracted game maps or assets.");
                ui.collapsing("Import log", |ui| {egui::ScrollArea::vertical().max_height(300.0).stick_to_bottom(true).show(ui,|ui| {for line in &self.logs {ui.monospace(line);}});});
            });
        });
    }
}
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
        .arg("--game")
        .arg(options.game)
        .arg("--output")
        .arg(options.home.join("data"))
        .arg("--tool-config")
        .arg(config)
        .arg("--cancel-file")
        .arg(&cancel);
    run_command(&mut command, tx)?;
    if !options.home.join("data/manifest.json").is_file() {
        return Err("The importer finished without publishing a complete data manifest.".into());
    }
    Ok(())
}
fn pick_folder() -> Option<String> {
    #[cfg(target_os = "macos")]
    let result = Command::new("osascript")
        .args([
            "-e",
            "POSIX path of (choose folder with prompt \"Select your Subnautica installation\")",
        ])
        .output();
    #[cfg(target_os="windows")]
    let result=Command::new("powershell.exe").args(["-NoProfile","-STA","-Command","Add-Type -AssemblyName System.Windows.Forms; $dialog = New-Object System.Windows.Forms.FolderBrowserDialog; $dialog.Description = 'Select your Subnautica installation'; if ($dialog.ShowDialog() -eq 'OK') { Write-Output $dialog.SelectedPath }"]).output();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let result = Command::new("zenity")
        .args([
            "--file-selection",
            "--directory",
            "--title=Select your Subnautica installation",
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
