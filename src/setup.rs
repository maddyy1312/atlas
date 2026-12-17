//! Locate private resources and coordinate cancellable extraction worker processes.
use eframe::egui;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

// Application identity is independent of the supported game.
pub fn app_dir() -> PathBuf {
    if let Some(path) =
        std::env::var_os("ATLAS_HOME").or_else(|| std::env::var_os("ATLAS_DISTRIBUTION_HOME"))
    {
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
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        #[cfg(not(test))]
        return migrate_home(&base);
        #[cfg(test)]
        base.join("Atlas")
    })
    .clone()
}

/// Rename only an unambiguous previous home. Never merge or overwrite an Atlas
/// folder; if migration fails, retain access to the old data instead of losing it.
fn migrate_home(base: &Path) -> PathBuf {
    let current = base.join("Atlas");
    let legacy = base.join("Subnautica Atlas Distribution");
    if !current.exists()
        && legacy.is_dir()
        && !legacy.is_symlink()
        && std::fs::rename(&legacy, &current).is_err()
    {
        return legacy;
    }
    current
}

/// Stored paths may still name the old home after the atomic directory rename.
/// Custom external data folders and existing paths are left untouched.
pub fn relocated_path(path: PathBuf) -> PathBuf {
    if path.exists() {
        return path;
    }
    let home = app_dir();
    if let Some(base) = home.parent()
        && let Ok(relative) = path.strip_prefix(base.join("Subnautica Atlas Distribution"))
    {
        let relocated = home.join(relative);
        if relocated.exists() {
            return relocated;
        }
    }
    path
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
        input.join("SubnauticaZero_Data"),
        input.join("Contents/Resources/Data"),
        input.join("Subnautica.app/Contents/Resources/Data"),
        input.join("SubnauticaZero.app/Contents/Resources/Data"),
    ];
    if let Ok(entries) = std::fs::read_dir(input) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with("_Data") {
                candidates.push(entry.path());
            }
        }
    }
    let root = candidates
        .into_iter()
        .find(|p| {
            p.join("Managed/Assembly-CSharp.dll").is_file()
                && p.join("StreamingAssets/SNUnmanagedData/prefabs.db")
                    .is_file()
        })
        .ok_or_else(|| {
            "Select an installed Subnautica or Below Zero game folder or application.".to_owned()
        })?;
    let worlds = root.join("StreamingAssets/SNUnmanagedData");
    let found = [
        (crate::game_profile::Game::Subnautica, "Build18"),
        (crate::game_profile::Game::BelowZero, "Expansion"),
    ]
    .into_iter()
    .filter(|(_, world)| worlds.join(world).join("biomeMap.bin").is_file())
    .map(|(game, _)| game)
    .collect::<Vec<_>>();
    if found.len() != 1 || found[0] != crate::game_profile::active() {
        return Err(format!(
            "Select your {} installation, or switch games with the switcher at the bottom-right of Atlas.",
            crate::game_profile::active().label()
        ));
    }
    Ok(root)
}
enum Message {
    Started,
    Log(String),
    Progress(f32),
    ProgressUnknown,
    Scripts(serde_json::Value),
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
    Profile(crate::map_imports::Request),
}
impl ImportMode {
    fn title(&self) -> &'static str {
        match self {
            Self::Profile(_) => "Map Imports",
            Self::Section(_) => "Import game data",
            Self::Full => "Set up Atlas",
            Self::Encyclopedia => "Import encyclopedia",
            Self::Crafting => "Import crafting recipes",
            Self::Events => "Import radio messages and events",
        }
    }
    fn description(&self) -> &'static str {
        match self {
            Self::Profile(_) => {
                "Import or remove one independently saved map. Other saved maps and core data are preserved."
            }
            Self::Section(_) => {
                "Select the installation for the game selected in the bottom-right switcher. Only the selected dataset is replaced."
            }
            Self::Full => {
                "Select your installed game to build the map and object database locally."
            }
            Self::Encyclopedia => {
                "Select your installed game to import PDA encyclopedia entries and their images."
            }
            Self::Crafting => "Select your installed game to import crafting recipes.",
            Self::Events => {
                "Select your installed game to import radio messages, story events and their triggers."
            }
        }
    }
    fn argument(&self) -> Option<&'static str> {
        match self {
            Self::Profile(_) => None,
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
    setup_maps: std::collections::BTreeSet<String>,
    setup_textures: std::collections::BTreeSet<String>,
    setup_sections: std::collections::BTreeSet<String>,
    download: bool,
    root: PathBuf,
    home: PathBuf,
    data: PathBuf,
    mode: ImportMode,
    cancel_file: PathBuf,
}
struct QueuedImport {
    options: ImportOptions,
    sender: mpsc::Sender<Message>,
    context: egui::Context,
    cancelled: Arc<AtomicBool>,
}
// Every extraction writes shared staging/cache files: run one job at a time.
fn import_queue() -> &'static mpsc::Sender<QueuedImport> {
    static QUEUE: OnceLock<mpsc::Sender<QueuedImport>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<QueuedImport>();
        thread::spawn(move || {
            while let Ok(job) = receiver.recv() {
                let result = if job.cancelled.load(Ordering::Acquire) {
                    Err("Queued import cancelled.".into())
                } else {
                    let _ = job.sender.send(Message::Started);
                    job.context.request_repaint();
                    run_import(job.options, &job.sender, &job.cancelled)
                };
                let _ = job.sender.send(Message::Finished(result));
                job.context.request_repaint();
            }
        });
        sender
    })
}
pub struct Setup {
    game: String,
    mode: ImportMode,
    python: String,
    assetstudio: String,
    dotnet: String,
    terrain_resolution: u32,
    terrain_full: bool,
    setup_maps: std::collections::BTreeSet<String>,
    setup_textures: std::collections::BTreeSet<String>,
    setup_sections: std::collections::BTreeSet<String>,
    download: bool,
    running: bool,
    queued: bool,
    cancelled: Arc<AtomicBool>,
    cancel_file: PathBuf,
    cancelling: bool,
    picking: bool,
    logs: VecDeque<String>,
    error: Option<String>,
    receiver: mpsc::Receiver<Message>,
    sender: mpsc::Sender<Message>,
    pub ready: bool,
    pub back_requested: bool,
    started: Option<std::time::Instant>,
    progress: f32,
    scripts: Option<serde_json::Value>,
    show_options: bool,
}
impl Setup {
    pub fn new(error: Option<String>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            game: std::fs::read(crate::game_profile::state_dir().join("import-path.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<String>(&bytes).ok())
                .or_else(|| {
                    std::fs::read(crate::storage::data_dir().join("manifest.json"))
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                        .and_then(|value| {
                            value
                                .get("source_game")
                                .and_then(|p| p.as_str())
                                .map(str::to_owned)
                        })
                })
                .unwrap_or_else(|| {
                    if cfg!(target_os = "macos") && crate::game_profile::active() == crate::game_profile::Game::BelowZero {
                        std::env::var_os("HOME").map(PathBuf::from)
                            .map(|home| home.join("Library/Application Support/Steam/steamapps/common/SubnauticaZero/SubnauticaZero.app"))
                            .filter(|p| p.is_dir()).map(|p| p.display().to_string()).unwrap_or_default()
                    } else { String::new() }
                }),
            mode: ImportMode::Full,
            python: python_default(&resources()),
            assetstudio: String::new(),
            dotnet: String::new(),
            terrain_resolution: 2048,
            terrain_full: crate::game_profile::active() == crate::game_profile::Game::BelowZero,
            setup_maps: [if crate::game_profile::active() == crate::game_profile::Game::BelowZero { "full-4m".into() } else { "mini2-2m".into() }].into_iter().collect(),
            setup_textures: if crate::game_profile::active() == crate::game_profile::Game::BelowZero { Default::default() } else { ["mini2-2m".into()].into_iter().collect() },
            setup_sections: [
                "encyclopedia".into(),
                "crafting".into(),
                "base-planner".into(),
                "planning".into(),
                "field-guide".into(),
                "event-entries".into(),
            ]
            .into_iter()
            .collect(),
            download: true,
            running: false,
            queued: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            cancel_file: PathBuf::new(),
            cancelling: false,
            picking: false,
            logs: VecDeque::new(),
            error,
            receiver,
            sender,
            ready: false,
            back_requested: false,
            started: None,
            progress: 0.,
            scripts: None,
            show_options: false,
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
    pub fn profile_import(request: crate::map_imports::Request) -> Self {
        let mut setup = Self::new(None);
        setup.mode = ImportMode::Profile(request);
        setup
    }
    pub fn changed_profile(&self) -> Option<String> {
        if let ImportMode::Profile(request) = &self.mode {
            Some(request.id.clone())
        } else {
            None
        }
    }
    pub(crate) fn mcp_configure(&mut self, game_path: Option<&str>) -> Result<(), String> {
        if let Some(path) = game_path {
            let game = normalize_game(Path::new(path))?;
            self.game = game.to_string_lossy().into_owned();
        }
        Ok(())
    }
    pub(crate) fn mcp_status(&self) -> serde_json::Value {
        let (label, progress, info, remaining) = self.footer();
        serde_json::json!({"label":label,"progress":progress,"info":info,"remaining":remaining,"running":self.running,"queued":self.queued,"ready":self.ready,"cancelled":self.cancelled.load(Ordering::Acquire),"cancelling":self.cancelling,"error":self.error,"logs":self.logs.iter().rev().take(20).collect::<Vec<_>>()})
    }
    pub fn start_saved(&mut self, ctx: &egui::Context) -> bool {
        self.start(ctx);
        self.running
    }
    fn start(&mut self, ctx: &egui::Context) {
        if self.running {
            return;
        }
        if matches!(self.mode, ImportMode::Full) && self.setup_maps.is_empty() {
            self.error = Some("Select at least one map import.".into());
            return;
        }
        let deletion =
            matches!(&self.mode, ImportMode::Profile(request) if request.action == "delete");
        let game = if deletion {
            Ok(PathBuf::new())
        } else {
            normalize_game(Path::new(&self.game))
        };
        match game {
            Err(error) => self.error = Some(error),
            Ok(game) => {
                if !deletion {
                    crate::persistence::save(
                        &crate::game_profile::state_dir().join("import-path.json"),
                        &self.game,
                    );
                }
                self.running = true;
                self.queued = true;
                self.cancelled = Arc::new(AtomicBool::new(false));
                static NEXT: AtomicU64 = AtomicU64::new(0);
                self.cancel_file = app_dir().join(format!(
                    "import-{}-{}.cancel",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                self.error = None;
                self.logs.clear();
                self.scripts = None;
                self.show_options = false;
                self.cancelling = false;
                let options = ImportOptions {
                    game,
                    terrain_resolution: self.terrain_resolution,
                    terrain_full: self.terrain_full,
                    setup_maps: self.setup_maps.clone(),
                    setup_textures: self.setup_textures.clone(),
                    setup_sections: self.setup_sections.clone(),
                    python: self.python.clone(),
                    assetstudio: self.assetstudio.clone(),
                    dotnet: self.dotnet.clone(),
                    download: self.download,
                    root: resources(),
                    home: app_dir(),
                    data: crate::storage::data_dir(),
                    mode: self.mode.clone(),
                    cancel_file: self.cancel_file.clone(),
                };
                if import_queue()
                    .send(QueuedImport {
                        options,
                        sender: self.sender.clone(),
                        context: ctx.clone(),
                        cancelled: self.cancelled.clone(),
                    })
                    .is_err()
                {
                    self.running = false;
                    self.queued = false;
                    self.error = Some("Import queue is unavailable.".into());
                }
            }
        }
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
            self.cancelled.store(true, Ordering::Release);
            let _ = std::fs::create_dir_all(app_dir());
            let _ = std::fs::write(&self.cancel_file, b"cancel");
        }
    }
    fn push(&mut self, line: String) {
        // A wrapper may forward a telemetry line as a log message. Keep that
        // compatibility path out of the visible log too.
        if let Ok(event) = serde_json::from_str::<serde_json::Value>(line.trim())
            && event.get("event").and_then(serde_json::Value::as_str) == Some("script-progress")
        {
            self.scripts = Some(event);
            return;
        }
        if self.logs.len() >= 300 {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }
    pub fn poll(&mut self) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Scripts(value) => self.scripts = Some(value),
                Message::Started => {
                    self.scripts = None;
                    self.queued = false;
                    self.started = Some(std::time::Instant::now());
                    self.progress = 0.;
                }
                Message::ProgressUnknown => {
                    self.progress = f32::NAN;
                    self.started = Some(std::time::Instant::now());
                }
                Message::Progress(value) => {
                    // Sub-imports can restart their own progress counter. Re-estimate
                    // the current phase instead of carrying a stale rate across phases.
                    if self.progress.is_finite() && value + 0.01 < self.progress {
                        self.started = Some(std::time::Instant::now());
                    }
                    self.progress = value.clamp(0., 1.);
                }
                Message::Log(line) => self.push(line),
                Message::Folder(path) => {
                    self.picking = false;
                    if let Some(path) = path {
                        self.game = path;
                    }
                }
                Message::Finished(result) => {
                    self.running = false;
                    self.queued = false;
                    let _ = std::fs::remove_file(&self.cancel_file);
                    self.cancelling = false;
                    match result {
                        Ok(()) => self.ready = true,
                        Err(error) => self.error = Some(error),
                    }
                }
            }
        }
    }
    fn estimate(&self) -> (f64, f64) {
        let options = crate::map_imports::options();
        let mut result = (0., 0.);
        let mut add = |estimate: (f64, f64)| {
            result.0 += estimate.0;
            result.1 += estimate.1;
        };
        match &self.mode {
            ImportMode::Profile(request) => {
                if request.action == "delete" {
                    return (0., 1.);
                }
                for o in &options {
                    if request.id == "all" || request.id == o.id {
                        let (bytes, time) = crate::estimates::map(
                            o.cell_metres,
                            o.source == "full",
                            request.part != "mesh",
                        );
                        add(if request.part == "textures" {
                            (bytes * 0.45, time * 0.6)
                        } else {
                            (bytes, time)
                        });
                    }
                }
            }
            ImportMode::Full => {
                add((160. * 1_048_576., 120.));
                for o in &options {
                    if self.setup_maps.contains(&o.id) {
                        add(crate::estimates::map(
                            o.cell_metres,
                            o.source == "full",
                            self.setup_textures.contains(&o.id),
                        ));
                    }
                }
                for key in &self.setup_sections {
                    add(section_estimate(key));
                }
            }
            ImportMode::Section(key) => add(section_estimate(key)),
            ImportMode::Encyclopedia => add(section_estimate("encyclopedia")),
            ImportMode::Crafting => add(section_estimate("crafting")),
            ImportMode::Events => add(section_estimate("event-entries")),
        }
        result
    }
    pub fn has_activity(&self) -> bool {
        self.running || !self.logs.is_empty() || self.error.is_some() || self.ready
    }
    pub fn label(&self) -> String {
        let title = match &self.mode {
            ImportMode::Profile(request) => {
                let name = crate::map_imports::options()
                    .into_iter()
                    .find(|o| o.id == request.id)
                    .map(|o| o.label)
                    .unwrap_or_else(|| "All map imports".into());
                format!("{name} · {} · {}", request.part, request.action)
            }
            ImportMode::Section(key) => crate::data_manager::parts()
                .into_iter()
                .find(|p| p.key == *key)
                .map(|p| p.label.clone())
                .unwrap_or_else(|| key.clone()),
            _ => self.mode.title().into(),
        };
        let status = if self.running {
            if self.cancelled.load(Ordering::Acquire) {
                "Cancelling"
            } else if self.queued {
                "Queued"
            } else {
                "Importing"
            }
        } else if self.error.is_some() {
            "Stopped"
        } else {
            "Complete"
        };
        let eta = if self.running && !self.queued && self.progress.is_finite() {
            self.started
                .map(|t| format!(" · {}", crate::estimates::remaining(t, self.progress)))
                .unwrap_or_default()
        } else {
            String::new()
        };
        format!("{status} · {title}{eta}")
    }
    /// Overall fraction from script telemetry, if any has arrived.
    pub(crate) fn overall_fraction(&self) -> Option<f32> {
        self.scripts
            .as_ref()
            .map(|v| (v["script_progress"].as_f64().unwrap_or(0.) as f32).clamp(0., 1.))
    }
    /// (label, state, fraction) per planned step from script telemetry.
    fn steps(&self) -> Vec<(String, String, f32)> {
        self.scripts
            .as_ref()
            .and_then(|v| v["steps"].as_array())
            .map(|steps| {
                steps
                    .iter()
                    .map(|step| {
                        (
                            step_label(step["name"].as_str().unwrap_or("")),
                            step["state"].as_str().unwrap_or("pending").to_owned(),
                            (step["fraction"].as_f64().unwrap_or(0.) as f32).clamp(0., 1.),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    pub(crate) fn eta_text(&self) -> String {
        match &self.scripts {
            Some(value) if self.overall_fraction().is_some_and(|f| f >= 1.) => "Complete".into(),
            Some(value) => value["remaining_seconds"]
                .as_f64()
                .filter(|s| s.is_finite())
                .map(|s| format!("~{} remaining", crate::estimates::time(s)))
                .unwrap_or_else(|| "Estimating time remaining…".into()),
            None => "Preparing…".into(),
        }
    }
    /// The one prominent bar: overall progress across every step.
    pub fn overall_progress_ui(&self, ui: &mut egui::Ui) {
        if !self.running && self.scripts.is_none() {
            return;
        }
        let steps = self.steps();
        let done = steps.iter().filter(|(_, state, _)| state == "done").count();
        ui.horizontal(|ui| {
            ui.strong("Overall import");
            if !steps.is_empty() {
                ui.weak(format!(
                    "step {} of {}",
                    (done + 1).min(steps.len()),
                    steps.len()
                ));
            }
            // ETA only once telemetry exists; before that the bar row's
            // "Preparing…" already says it, and an untruncated right-to-left
            // label overflows narrow panels.
            if self.scripts.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(self.eta_text()).weak())
                            .truncate()
                            .halign(egui::Align::Max),
                    );
                });
            }
        });
        // Status text outside the bar: egui's animated bar paints its
        // spinner arc over in-bar text at low progress.
        let fraction = self.overall_fraction();
        let status = fraction.map_or_else(
            || "Preparing…".to_owned(),
            |fraction| format!("{}%", (fraction * 100.) as usize),
        );
        crate::ui_polish::bar_row(ui, None, fraction, &status, 18.);
    }
    /// Per-step bars grouped by state: active steps get a labelled bar each,
    /// finished steps collapse to a checklist, pending steps are dimmed.
    fn steps_ui(&self, ui: &mut egui::Ui) {
        let steps = self.steps();
        if steps.is_empty() {
            return;
        }
        let done: Vec<_> = steps.iter().filter(|(_, s, _)| s == "done").collect();
        let active: Vec<_> = steps.iter().filter(|(_, s, _)| s == "active").collect();
        let pending: Vec<_> = steps.iter().filter(|(_, s, _)| s == "pending").collect();
        if !done.is_empty() {
            ui.collapsing(
                format!(
                    "✓ {} step{} complete",
                    done.len(),
                    if done.len() == 1 { "" } else { "s" }
                ),
                |ui| {
                    for (label, _, _) in &done {
                        ui.weak(format!("✓ {label}"));
                    }
                },
            );
        }
        for (label, _, fraction) in &active {
            crate::ui_polish::bar_row(
                ui,
                Some(label),
                Some(*fraction),
                &format!("{}%", (fraction * 100.) as usize),
                14.,
            );
        }
        if !pending.is_empty() {
            let names: Vec<_> = pending.iter().map(|(label, _, _)| label.as_str()).collect();
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Next: {}", names.join(" · "))).weak(),
                )
                .truncate(),
            );
        }
    }
    /// Spinner with its own reserved square so it can never paint over text.
    fn spinner_row(&self, ui: &mut egui::Ui, text: &str) {
        ui.horizontal(|ui| {
            ui.add_sized([18., 18.], egui::Spinner::new());
            ui.label(text);
        });
    }
    /// Log fills whatever vertical space remains; sticks to the newest line.
    fn log_ui(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong("Import log");
            if ui.small_button("Copy").clicked() {
                ui.ctx()
                    .copy_text(self.logs.iter().cloned().collect::<Vec<_>>().join("\n"));
            }
        });
        let height = ui.available_height().max(80.);
        egui::ScrollArea::both()
            .id_salt("import_log")
            .max_height(height)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                for line in &self.logs {
                    ui.add(
                        egui::Label::new(egui::RichText::new(line).monospace()).selectable(true),
                    );
                }
            });
    }
    /// Full-panel view while an import runs (or after it ends with a log):
    /// overall bar, step bars, current operation, then the log taking the rest.
    fn progress_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading(self.mode.title());
        if self.running {
            self.spinner_row(
                ui,
                if self.cancelling {
                    "Cancelling after the current tool step…"
                } else if self.queued {
                    "Queued — waiting for the current import."
                } else {
                    "Preparing local data. First import can take several minutes."
                },
            );
        } else if self.ready {
            ui.label("Import complete.");
        }
        ui.separator();
        self.overall_progress_ui(ui);
        ui.add_space(4.);
        self.steps_ui(ui);
        if self.running {
            ui.add_space(4.);
            // Fine-grained progress inside the current operation, distinct
            // from the per-step bars above.
            let fraction = self
                .progress
                .is_finite()
                .then(|| self.progress.clamp(0., 1.));
            let status = fraction.map_or_else(
                || "Working…".to_owned(),
                |fraction| format!("{}%", (fraction * 100.) as usize),
            );
            crate::ui_polish::bar_row(ui, Some("Current operation"), fraction, &status, 14.);
            if let Some(message) = self.logs.back() {
                ui.add(egui::Label::new(message.as_str()).truncate());
            }
            if ui
                .add_enabled(!self.cancelling, egui::Button::new("Cancel import"))
                .clicked()
            {
                self.cancel();
                self.cancelling = true;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if !self.running && ui.button("Change options / import again").clicked() {
            self.show_options = true;
        }
        ui.separator();
        self.log_ui(ui);
    }
    pub fn footer(&self) -> (String, f32, String, String) {
        let label = self.label();
        let (status, info) = label.split_once(" · ").unwrap_or((&label, ""));
        let info = info
            .split(" · ~")
            .next()
            .unwrap_or(info)
            .split(" · Estimating")
            .next()
            .unwrap_or(info)
            .to_owned();
        let info = if self.running {
            self.logs
                .back()
                .map(|message| format!("{info} · {message}"))
                .unwrap_or(info)
        } else {
            info
        };
        let remaining = if self.running && !self.queued {
            if self.progress.is_finite() {
                self.started
                    .map(|t| format!("Step: {}", crate::estimates::remaining(t, self.progress)))
                    .unwrap_or_default()
            } else {
                "Estimating…".into()
            }
        } else {
            String::new()
        };
        (
            status.into(),
            if self.running {
                self.progress
            } else if self.error.is_some() {
                0.
            } else {
                1.
            },
            info,
            remaining,
        )
    }
    pub fn ui(&mut self, ctx: &egui::Context) {
        self.poll();
        if !self.running
            && !self.ready
            && self.error.is_none()
            && self.logs.is_empty()
            && matches!(&self.mode, ImportMode::Profile(request) if request.action == "delete")
        {
            self.start(ctx);
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            if ui.button("Back").clicked() { self.back_requested = true; }
            ui.separator();
            if self.running || (!self.logs.is_empty() && !self.show_options) {
                self.progress_view(ui, ctx);
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading(self.mode.title());
                ui.label(self.mode.description());
                ui.label("Atlas builds its maps from your installed game. No game data is included in the download.");
                ui.separator();
                ui.label(format!("{} installation", crate::game_profile::active().label()));
                ui.add_enabled_ui(!self.running, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.game).desired_width((ui.available_width() - 110.).clamp(120., 650.)).hint_text(egui::RichText::new("Game installation folder or game application").color(egui::Color32::from_rgb(144, 164, 176))));
                        if ui.add_enabled(!self.picking, egui::Button::new("Browse…")).clicked() {
                            self.picking=true;let tx=self.sender.clone();let ctx=ctx.clone();
                            thread::spawn(move || {let _=tx.send(Message::Folder(crate::dialogs::pick(crate::dialogs::Kind::GameFolder).ok().flatten()));ctx.request_repaint();});
                        }
                    });
                    if matches!(self.mode, ImportMode::Full) {
                        ui.separator(); ui.strong("Maps");
                        ui.weak("Select one or more meshes. Textures are optional and require the matching mesh.");
                        for (source, heading) in [("mini2", "Mini2"), ("full", "Full Mesh")] {
                            if crate::game_profile::active() == crate::game_profile::Game::BelowZero && source == "mini2" { continue; }
                            ui.label(heading);
                            for option in crate::map_imports::options().into_iter().filter(|o| o.source == source) {
                                ui.horizontal(|ui| {
                                    ui.add_sized([180f32.min(ui.available_width() * 0.4), 22.], egui::Label::new(&option.label).truncate());
                                    let mut mesh = self.setup_maps.contains(&option.id);
                                    if ui.checkbox(&mut mesh, "Mesh").changed() {
                                        if mesh { self.setup_maps.insert(option.id.clone()); }
                                        else { self.setup_maps.remove(&option.id); self.setup_textures.remove(&option.id); }
                                    }
                                    let mut textures = self.setup_textures.contains(&option.id);
                                    if ui.checkbox(&mut textures, "Textures").changed() {
                                        if textures { self.setup_textures.insert(option.id.clone()); self.setup_maps.insert(option.id.clone()); }
                                        else { self.setup_textures.remove(&option.id); }
                                    }
                                });
                                let (bytes, time) = crate::estimates::map(option.cell_metres, option.source == "full", self.setup_textures.contains(&option.id));
                                ui.weak(crate::estimates::range(bytes, time));
                            }
                        }
                        ui.separator(); ui.strong("Other data");
                        for (key, label) in [("encyclopedia", "Encyclopedia entries, images, models and textures"),
                            ("crafting", "Crafting recipes and icons"), ("base-planner", "Base Planning catalog, rules and models"), ("planning", "Blueprint, scanner, temperature and fuel rules"), ("field-guide", "Farming, food and resource renewal"), ("aurora-models", "Aurora models and textures"), ("base-models", "Alien and Degasi base models"), ("object-models", "Wreck, lifepod and static prop models"), ("event-entries", "Events and radio message entries"), ("audio", "Event/radio audio and music (requires the complete installed game)")] {
                            if crate::game_profile::active() == crate::game_profile::Game::BelowZero && matches!(key, "aurora-models" | "base-models" | "object-models") { continue; }
                            let mut selected = self.setup_sections.contains(key);
                            if ui.checkbox(&mut selected, label).changed() {
                                if selected { self.setup_sections.insert(key.into());if key=="field-guide"{self.setup_sections.insert("encyclopedia".into());self.setup_sections.insert("planning".into());}
                                    if key == "audio" { self.setup_sections.insert("event-entries".into()); } } else { self.setup_sections.remove(key);if matches!(key,"encyclopedia"|"planning"){self.setup_sections.remove("field-guide");}
                                    if key == "event-entries" { self.setup_sections.remove("audio"); } }
                            }
                        }
                        ui.separator();
                    } else if matches!(&self.mode, ImportMode::Section(key) if ["terrain", "mesh3d", "map", "all"].contains(&key.as_str())) {
                        egui::ComboBox::from_label("Terrain source")
                            .selected_text(if self.terrain_full { "Full-resolution terrain" } else { "Scanner mesh (Mini2)" })
                            .show_ui(ui, |ui| {
                                if crate::game_profile::active() == crate::game_profile::Game::Subnautica { ui.selectable_value(&mut self.terrain_full, false, "Scanner mesh (Mini2)"); }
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
                    ui.checkbox(&mut self.download,"Download missing extraction tools and prepare a private Python environment (first time: a few hundred MB)");
                    ui.collapsing("Tool locations", |ui| {
                        ui.label("Leave AssetStudio and .NET blank to use the private tools cache or an installed runtime.");
                        egui::Grid::new("setup_tools").show(ui,|ui| {
                            ui.label("Python");ui.text_edit_singleline(&mut self.python);ui.end_row();
                            ui.label("AssetStudio CLI DLL");ui.text_edit_singleline(&mut self.assetstudio);ui.end_row();
                            ui.label(".NET executable");ui.text_edit_singleline(&mut self.dotnet);ui.end_row();
                        });
                        ui.label(egui::RichText::new("ILSpy's desktop app and MCP server are not required. The importer uses an assembly-reading helper locally.").small().weak());
                    });
                    let action = match &self.mode {
                        ImportMode::Profile(request) if request.action == "delete" => "Delete selected map data",
                        ImportMode::Profile(_) => "Start selected map import",
                        _ => "Import game data",
                    };
                    if let ImportMode::Profile(request) = &self.mode {
                        let label = crate::map_imports::options().into_iter().find(|o| o.id == request.id).map(|o| o.label).unwrap_or_else(|| "All map imports".into());
                        ui.label(format!("{} · {} · {}", label, request.part, request.action));
                    }
                    let (bytes, seconds) = self.estimate();
                    ui.weak(crate::estimates::range(bytes, seconds));
                    ui.weak("Rough estimates; first-time tool downloads and disk speed can increase time.");
                    if ui.button(action).clicked() { self.start(ctx); }

                });
                if let Some(error)=&self.error { ui.colored_label(egui::Color32::LIGHT_RED,error); }
                ui.separator();
                ui.label(egui::RichText::new(format!("Imported data folder: {}",crate::storage::data_dir().display())).small().weak());
                ui.label(egui::RichText::new("Your game files are read only. Generated data stays on this computer. Downloads obtain extraction software and Python packages, never pre-extracted game maps or assets.").small().weak());
                if !self.logs.is_empty() { self.log_ui(ui); }
            });
        });
    }
}
// Forward worker progress and cancellation without blocking the UI thread.
/// Route script telemetry separately: it must never become user-facing log text.
fn send_script_progress(event: &serde_json::Value, tx: &mpsc::Sender<Message>) -> bool {
    if event.get("event").and_then(serde_json::Value::as_str) != Some("script-progress") {
        return false;
    }
    let _ = tx.send(Message::Scripts(event.clone()));
    true
}

fn read_lines_lossy<R: Read + Send + 'static>(reader: R) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        loop {
            let mut bytes = Vec::new();
            match reader.read_until(b'\n', &mut bytes) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    while matches!(bytes.last(), Some(b'\n' | b'\r')) {
                        bytes.pop();
                    }
                    // Invalid UTF-8 must not stop pipe draining: a child
                    // blocked on a full pipe would hang the import queue.
                    if tx
                        .send(String::from_utf8_lossy(&bytes).into_owned())
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
    rx
}

fn run_command(
    command: &mut Command,
    tx: &mpsc::Sender<Message>,
    cancelled: &Arc<AtomicBool>,
) -> Result<Vec<serde_json::Value>, String> {
    // Python's Windows locale can be cp1252. Every worker and its children
    // must agree with Rust's UTF-8 JSON/log readers.
    command
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!("Could not start extraction tool: {e}. Check the Python/tool locations.")
        })?;
    let stderr = child.stderr.take().ok_or("Missing stderr pipe")?;
    let errors_rx = read_lines_lossy(stderr);
    let stdout = child.stdout.take().ok_or("Missing stdout pipe")?;
    let lines_rx = read_lines_lossy(stdout);
    let mut events = vec![];
    let mut errors: VecDeque<String> = VecDeque::new();
    let mut stdout_open = true;
    let mut stderr_open = true;
    let mut cancel_since: Option<std::time::Instant> = None;
    let status = loop {
        let mut progressed = false;
        while let Ok(line) = lines_rx.try_recv() {
            progressed = true;
            if let Ok(event) = serde_json::from_str::<serde_json::Value>(&line) {
                if send_script_progress(&event, tx) {
                    continue;
                }
                let message = event
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&line);
                let _ = tx.send(Message::Log(message.into()));
                if let Some(progress) = event
                    .get("progress")
                    .and_then(|v| v.as_f64())
                    .filter(|v| v.is_finite())
                {
                    let _ = tx.send(Message::Progress(progress as f32));
                } else if event
                    .get("progress")
                    .is_some_and(serde_json::Value::is_null)
                {
                    let _ = tx.send(Message::ProgressUnknown);
                }
                // Bound retention: keep the ready event and recent events.
                if events.len() >= 200
                    && event.get("event").and_then(|v| v.as_str()) != Some("ready")
                {
                    events.remove(0);
                }
                events.push(event);
            } else {
                let _ = tx.send(Message::Log(line));
            }
        }
        while let Ok(line) = errors_rx.try_recv() {
            progressed = true;
            if errors.len() >= 200 {
                errors.pop_front();
            }
            errors.push_back(line);
        }
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                // Drain whatever the pipes still hold, without blocking on a
                // grandchild that inherited them.
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while std::time::Instant::now() < deadline && (stdout_open || stderr_open) {
                    match lines_rx.recv_timeout(std::time::Duration::from_millis(50)) {
                        Ok(line) => {
                            if let Ok(event) = serde_json::from_str::<serde_json::Value>(&line)
                                && !send_script_progress(&event, tx)
                            {
                                events.push(event);
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => stdout_open = false,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    match errors_rx.try_recv() {
                        Ok(line) => {
                            if errors.len() >= 200 {
                                errors.pop_front();
                            }
                            errors.push_back(line);
                        }
                        Err(mpsc::TryRecvError::Disconnected) => stderr_open = false,
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                }
                break status;
            }
            None => {
                if cancelled.load(Ordering::Acquire) {
                    let since = *cancel_since.get_or_insert_with(std::time::Instant::now);
                    // The cancel file gives tools a grace period to stop
                    // cleanly; after that, kill so the queue cannot hang.
                    if since.elapsed() > std::time::Duration::from_secs(15) {
                        let _ = child.kill();
                    }
                }
                if !progressed {
                    thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    };
    for line in errors.iter().rev().take(20).rev() {
        let _ = tx.send(Message::Log(line.clone()));
    }
    if cancelled.load(Ordering::Acquire) {
        return Err("Import cancelled. The existing cache, if any, was retained.".into());
    }
    if !status.success() {
        return Err(format!(
            "Import tool stopped ({status}). {}",
            errors
                .back()
                .map(String::as_str)
                .unwrap_or("See the import log for details.")
        ));
    }
    Ok(events)
}
fn run_import(
    options: ImportOptions,
    tx: &mpsc::Sender<Message>,
    cancelled: &Arc<AtomicBool>,
) -> Result<(), String> {
    std::fs::create_dir_all(&options.home).map_err(|e| e.to_string())?;
    let cancel = options.cancel_file.clone();
    if cancel.exists() {
        return Err("Import cancelled.".into());
    }
    let bootstrap = options.root.join("distribution/bootstrap_tools.py");
    let importer = options.root.join("importer/import_game.py");
    if !bootstrap.is_file() || !importer.is_file() {
        return Err("Atlas's importer resources are missing. Use the complete application package, not the executable by itself.".into());
    }
    if let ImportMode::Profile(request) = &options.mode
        && request.action == "delete"
    {
        let mut command = crate::process::command(&options.python);
        command
            .arg("-u")
            .arg(&importer)
            .arg("--output")
            .arg(options.data.clone())
            .arg("--cancel-file")
            .arg(&cancel);
        profile_arguments(&mut command, request);
        run_command(&mut command, tx, cancelled)?;
        return Ok(());
    }
    let mut command = crate::process::command(&options.python);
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
    let events = run_command(&mut command, tx, cancelled)?;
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
    let mut command = crate::process::command(python);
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
        .arg(options.data.clone())
        .arg("--tool-config")
        .arg(config)
        .arg("--cancel-file")
        .arg(&cancel);
    if matches!(options.mode, ImportMode::Full) {
        command.arg("--setup-maps").arg(
            options
                .setup_maps
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(","),
        );
        command.arg("--setup-textures").arg(
            options
                .setup_textures
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(","),
        );
        command.arg("--setup-sections").arg(
            options
                .setup_sections
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    command
        .arg("--game-id")
        .arg(crate::game_profile::active().id());
    if let Some(argument) = options.mode.argument() {
        command.arg(argument);
        if let ImportMode::Section(key) = &options.mode {
            command.arg(key);
        }
    }
    if let ImportMode::Profile(request) = &options.mode {
        profile_arguments(&mut command, request);
    }
    run_command(&mut command, tx, cancelled)?;
    if !options.data.join("manifest.json").is_file() {
        return Err("The importer finished without publishing a complete data manifest.".into());
    }
    Ok(())
}
fn profile_arguments(command: &mut Command, request: &crate::map_imports::Request) {
    command
        .arg("--map-profile")
        .arg(&request.id)
        .arg("--profile-part")
        .arg(&request.part)
        .arg("--profile-action")
        .arg(&request.action);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terrain_detail_is_available_for_full_and_terrain_imports_only() {
        for (mode, visible, source_visible) in [
            (ImportMode::Full, false, false),
            (ImportMode::Section("terrain".into()), true, true),
            (ImportMode::Section("mesh3d".into()), false, true),
            (ImportMode::Crafting, false, false),
            (
                ImportMode::Profile(crate::map_imports::Request {
                    background: false,
                    id: "mini2-1m".into(),
                    part: "mesh".into(),
                    action: "import".into(),
                }),
                false,
                false,
            ),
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
    fn initial_checklist_mesh_texture_dependency_is_interactive() {
        let mut setup = Setup::new(None);
        let ctx = egui::Context::default();
        let render = |setup: &mut Setup, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1500., 2400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| setup.ui(ctx),
            )
        };
        render(&mut setup, vec![]);
        let output = render(&mut setup, vec![]);
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                }
                _ => None,
            })
            .collect();
        assert!(!labels.iter().any(|(s, _)| s == "Terrain source"
            || s == "Terrain import detail"
            || s == "Show Map Imports"));
        assert_eq!(labels.iter().filter(|(s, _)| s == "Mesh").count(), 9);
        assert_eq!(labels.iter().filter(|(s, _)| s == "Textures").count(), 9);
        let click = |setup: &mut Setup, label: &str| {
            let output = render(setup, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap();
            render(
                setup,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            render(
                setup,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        };
        assert!(!setup.setup_maps.contains("mini2-4m"));
        click(&mut setup, "Textures");
        assert!(setup.setup_maps.contains("mini2-4m"));
        assert!(setup.setup_textures.contains("mini2-4m"));
        click(&mut setup, "Mesh");
        assert!(!setup.setup_maps.contains("mini2-4m"));
        assert!(!setup.setup_textures.contains("mini2-4m"));
        assert!(setup.setup_maps.contains("mini2-2m"));
        assert!(setup.setup_textures.contains("mini2-2m"));
    }
    #[test]
    fn profile_requests_have_exact_cli_and_preserve_core_reload_boundary() {
        let request = crate::map_imports::Request {
            background: false,
            id: "full-quarter".into(),
            part: "textures".into(),
            action: "reimport".into(),
        };
        let setup = Setup::profile_import(request.clone());
        assert!(!setup.changes_map());
        assert_eq!(setup.changed_profile().as_deref(), Some("full-quarter"));
        let mut command = crate::process::command("python");
        profile_arguments(&mut command, &request);
        let args: Vec<_> = command
            .get_args()
            .map(|v| v.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "--map-profile",
                "full-quarter",
                "--profile-part",
                "textures",
                "--profile-action",
                "reimport"
            ]
        );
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
        std::fs::create_dir_all(data.join("StreamingAssets/SNUnmanagedData/Build18")).unwrap();
        std::fs::write(
            data.join("StreamingAssets/SNUnmanagedData/Build18/biomeMap.bin"),
            [],
        )
        .unwrap();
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
            app_dir().to_string_lossy().ends_with("Atlas")
                || std::env::var_os("ATLAS_DISTRIBUTION_HOME").is_some()
        );
    }
}

pub fn local_python() -> String {
    python_default(&resources())
}

/// Friendly label for an extraction script in the step list.
fn step_label(name: &str) -> String {
    let label = match name {
        "finalise" => "Finalising and publishing data",
        "extract_world.py" => "World objects",
        "extract_cave_batches.py" => "Caves",
        "prepare_overlay_sites.py" | "extract_overlay_sites.py" => "Overlay sites",
        "prepare_ion_cubes.py" | "augment_ion_cubes.py" => "Ion cubes",
        "augment_object_catalog.py" | "build_catalog.py" => "Object catalog",
        "prepare_object_capabilities.py" | "extract_object_capabilities.py" => {
            "Object capabilities"
        }
        "extract_tech_info.py" => "Tech information",
        "build_entity_identifiers.py" => "Entity identifiers",
        "extract_full_terrain.py" => "Full-resolution terrain",
        "build_small_caves.py" => "Small caves",
        "extract_world_features.py" => "World features",
        "extract_startmask.py" => "Lifepod area",
        "extract_aurora_shape.py" | "extract_aurora_hazards.py" => "Aurora",
        "extract_routes_placement.py" => "Routes and placement",
        "extract_planning.py" => "Planning rules",
        "extract_base_planner.py" => "Base Planning catalog",
        "extract_aurora_models.py" => "Aurora models",
        "extract_structure_models.py" => "Structure models",
        "extract_terrain_colours.py" => "Terrain colours",
        "extract_encyclopedia.py" => "Encyclopedia entries",
        "extract_recipes.py" => "Crafting recipes",
        "extract_crafting_icons.py" => "Crafting icons",
        "extract_events.py" => "Events and radio entries",
        "extract_event_audio.py" => "Event and radio audio",
        "extract_encyclopedia_prefabs.py" => "Encyclopedia models",
        "extract_encyclopedia_details.py" => "Encyclopedia details",
        "extract_field_guide.py" => "Field guide",
        other => return other.trim_end_matches(".py").replace('_', " "),
    };
    label.to_owned()
}

/// Conservative planning baselines for optional import families (not measured sizes).
fn section_estimate(key: &str) -> (f64, f64) {
    let (mb, seconds) = match key {
        "audio" | "event-audio" => (500., 600.),
        "encyclopedia" => (1500., 900.),
        "aurora-models" => (90., 180.),
        "base-models" => (1900., 900.),
        "object-models" => (2500., 1200.),
        key if key.contains("model") => (900., 600.),
        key if key.contains("texture") => (600., 480.),
        key if key.contains("icon") || key.contains("image") => (100., 120.),
        "crafting" => (40., 90.),
        "event-entries" | "events" => (5., 60.),
        "terrain" | "mesh3d" | "map" | "all" => (500., 600.),
        _ => (25., 60.),
    };
    (mb * 1_048_576., seconds)
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn import_view_groups_steps_and_log_fills_panel() {
        let mut setup = Setup::new(None);
        setup.running = true;
        setup.progress = f32::NAN;
        setup.scripts = Some(serde_json::json!({
            "script_progress": 0.42,
            "remaining_seconds": 300,
            "steps": [
                {"name": "extract_world.py", "state": "done", "fraction": 1.0},
                {"name": "extract_encyclopedia.py", "state": "active", "fraction": 0.5},
                {"name": "extract_recipes.py", "state": "active", "fraction": 0.25},
                {"name": "extract_events.py", "state": "pending", "fraction": 0.0}
            ]
        }));
        for i in 0..80 {
            setup.logs.push_back(format!("log line {i}"));
        }
        let ctx = egui::Context::default();
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 900.),
                    )),
                    ..Default::default()
                },
                |ctx| setup.ui(ctx),
            ));
        }
        let output = output.unwrap();
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => {
                    Some((text.galley.text().to_owned(), text.pos, text.galley.size()))
                }
                _ => None,
            })
            .collect();
        let find = |name: &str| {
            texts
                .iter()
                .find(|(text, _, _)| text == name)
                .unwrap_or_else(|| panic!("missing {name}: {texts:?}"))
        };
        // Hierarchy: overall, then active steps, then current operation, then log.
        let overall = find("Overall import").1;
        let encyclopedia = find("Encyclopedia entries").1;
        let recipes = find("Crafting recipes").1;
        let operation = find("Current operation").1;
        let log = find("Import log").1;
        assert!(overall.y < encyclopedia.y && encyclopedia.y < recipes.y);
        assert!(recipes.y < operation.y && operation.y < log.y);
        assert!(texts.iter().any(|(t, _, _)| t.contains("1 step complete")));
        assert!(texts.iter().any(|(t, _, _)| t.starts_with("Next:")));
        // Spinner text starts after the reserved spinner square, no overlap.
        let preparing = find("Preparing local data. First import can take several minutes.");
        assert!(preparing.1.x >= 30., "spinner text at {}", preparing.1.x);
        // Log occupies the lower majority of the panel, newest line visible.
        assert!(log.y < 450., "log header at {}", log.y);
        let newest = texts
            .iter()
            .rev()
            .find(|(t, _, _)| t == "log line 79")
            .unwrap();
        assert!(newest.1.y > 700., "newest log line at {}", newest.1.y);
    }

    #[test]
    fn preparing_bars_do_not_overlap_at_narrow_width() {
        // Photo regression: the animated overall bar painted its spinner
        // over "Preparing…" and the current-operation percentage sat on
        // the bar. Status text now lives outside the bars.
        let mut setup = Setup::new(None);
        setup.running = true;
        setup.progress = f32::NAN;
        setup.scripts = None;
        setup
            .logs
            .push_back("Checking local extraction tools".into());
        let ctx = egui::Context::default();
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 700.),
                    )),
                    ..Default::default()
                },
                |ctx| setup.ui(ctx),
            ));
        }
        let output = output.unwrap();
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect();
        for name in [
            "Overall import",
            "Preparing…",
            "Current operation",
            "Working…",
        ] {
            assert!(
                texts.iter().any(|(text, _)| text == name),
                "missing {name}: {texts:?}"
            );
        }
        // No two text rects overlap, and none leaves the panel.
        for (i, (name, rect)) in texts.iter().enumerate() {
            assert!(
                rect.right() <= 421.,
                "{name} extends to {} rect {rect:?} all {texts:?}",
                rect.right()
            );
            for (other, other_rect) in &texts[i + 1..] {
                let overlap = rect.intersect(*other_rect);
                assert!(
                    overlap.width() <= 1. || overlap.height() <= 1.,
                    "{name} {rect:?} overlaps {other} {other_rect:?}"
                );
            }
        }
        // Preparing/Working sit right of their bars, not on them: their
        // left edge is past the panel midpoint at this width.
        for name in ["Preparing…", "Working…"] {
            let rect = texts.iter().find(|(text, _)| text == name).unwrap().1;
            assert!(rect.left() > 210., "{name} at {}", rect.left());
        }
    }

    #[test]
    fn forwarded_script_log_updates_overall_bar_without_visible_json() {
        let mut setup = Setup::new(None);
        setup.push(r#"{"event":"script-progress","script_index":2,"script_total":3,"script_progress":0.38}"#.into());
        assert!(setup.logs.is_empty());
        assert_eq!(setup.scripts.as_ref().unwrap()["script_total"], 3);
    }

    #[test]
    #[cfg(unix)]
    fn importer_script_event_updates_overall_bar_without_logging_json() {
        let (tx, rx) = mpsc::channel();
        let mut command = crate::process::command("python3");
        command.args(["-c", r#"import json
print(json.dumps({"event":"script-progress","script_index":2,"script_completed":1,"script_total":3,"script_progress":0.38446601941747577,"script_name":"extract_encyclopedia_prefabs.py","remaining_seconds":38.745381635664884}))
print(json.dumps({"event":"progress","message":"Reading entries","progress":0.15}))
"#]);
        run_command(&mut command, &tx, &Arc::new(AtomicBool::new(false))).unwrap();
        let messages: Vec<_> = rx.try_iter().collect();
        assert!(messages.iter().any(
            |m| matches!(m, Message::Scripts(v) if v["script_index"] == 2 && v["script_total"] == 3)
        ));
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::Progress(v) if (*v-0.15).abs()<0.001))
        );
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, Message::Log(line) if line.contains("script-progress")))
        );
    }
}

#[cfg(test)]
mod home_migration_tests {
    use super::*;
    #[test]
    fn legacy_home_moves_without_merging_existing_data() {
        let base =
            std::env::temp_dir().join(format!("atlas-home-migration-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let legacy = base.join("Subnautica Atlas Distribution");
        std::fs::create_dir_all(legacy.join("data")).unwrap();
        std::fs::write(legacy.join("data/retained"), b"original").unwrap();
        let home = migrate_home(&base);
        assert_eq!(home, base.join("Atlas"));
        assert_eq!(
            std::fs::read(home.join("data/retained")).unwrap(),
            b"original"
        );
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join("untouched"), b"legacy").unwrap();
        assert_eq!(migrate_home(&base), home);
        assert!(legacy.join("untouched").exists());
        std::fs::remove_dir_all(base).unwrap();
    }
}
