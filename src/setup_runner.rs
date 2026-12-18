//! Import subprocess runner and queue, split from the setup form UI.
//! One job at a time: every extraction writes shared staging/cache files.
use eframe::egui;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

pub(super) enum Message {
    Started,
    Log(String),
    Progress(f32),
    ProgressUnknown,
    Scripts(serde_json::Value),
    Folder(Option<String>),
    Finished(Result<(), String>),
}
#[derive(Clone, Default)]
pub(super) enum ImportMode {
    #[default]
    Full,
    Encyclopedia,
    Crafting,
    Events,
    Section(String),
    Profile(crate::map_imports::Request),
}
impl ImportMode {
    pub(super) fn title(&self) -> &'static str {
        match self {
            Self::Profile(_) => "Map Imports",
            Self::Section(_) => "Import data",
            Self::Full => "Set up Atlas",
            Self::Encyclopedia => "Import encyclopedia",
            Self::Crafting => "Import crafting recipes",
            Self::Events => "Import radio messages and events",
        }
    }
    pub(super) fn description(&self) -> &'static str {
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
    pub(super) fn argument(&self) -> Option<&'static str> {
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
pub(super) struct ImportOptions {
    pub(super) game: PathBuf,
    pub(super) python: String,
    pub(super) assetstudio: String,
    pub(super) dotnet: String,
    pub(super) terrain_resolution: u32,
    pub(super) terrain_full: bool,
    pub(super) setup_maps: std::collections::BTreeSet<String>,
    pub(super) setup_textures: std::collections::BTreeSet<String>,
    pub(super) setup_sections: std::collections::BTreeSet<String>,
    pub(super) download: bool,
    pub(super) root: PathBuf,
    pub(super) home: PathBuf,
    pub(super) data: PathBuf,
    pub(super) mode: ImportMode,
    pub(super) cancel_file: PathBuf,
}
pub(super) struct QueuedImport {
    pub(super) options: ImportOptions,
    pub(super) sender: mpsc::Sender<Message>,
    pub(super) context: egui::Context,
    pub(super) cancelled: Arc<AtomicBool>,
}
// Every extraction writes shared staging/cache files: run one job at a time.
pub(super) fn import_queue() -> &'static mpsc::Sender<QueuedImport> {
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
// Forward worker progress and cancellation without blocking the UI thread.
/// Route script telemetry separately: it must never become user-facing log text.
pub(super) fn send_script_progress(event: &serde_json::Value, tx: &mpsc::Sender<Message>) -> bool {
    if event.get("event").and_then(serde_json::Value::as_str) != Some("script-progress") {
        return false;
    }
    let _ = tx.send(Message::Scripts(event.clone()));
    true
}

pub(super) fn read_lines_lossy<R: Read + Send + 'static>(reader: R) -> mpsc::Receiver<String> {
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

/// Elapsed clock for import-log prefixes: [00:03:24] since the import
/// (bootstrap included) started, so a copied log shows when each line ran.
pub(super) fn format_elapsed(elapsed: std::time::Duration) -> String {
    let total = elapsed.as_secs();
    format!(
        "[{:02}:{:02}:{:02}]",
        total / 3600,
        total % 3600 / 60,
        total % 60
    )
}

fn forward_line(
    line: String,
    tx: &mpsc::Sender<Message>,
    events: &mut Vec<serde_json::Value>,
    started: std::time::Instant,
) {
    if let Ok(event) = serde_json::from_str::<serde_json::Value>(&line) {
        if send_script_progress(&event, tx) {
            return;
        }
        let message = event
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or(&line);
        let _ = tx.send(Message::Log(format!(
            "{} {message}",
            format_elapsed(started.elapsed())
        )));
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
        if events.len() >= 200 && event.get("event").and_then(|v| v.as_str()) != Some("ready") {
            events.remove(0);
        }
        events.push(event);
    } else {
        let _ = tx.send(Message::Log(format!(
            "{} {line}",
            format_elapsed(started.elapsed())
        )));
    }
}

pub(super) fn run_command(
    command: &mut Command,
    tx: &mpsc::Sender<Message>,
    cancelled: &Arc<AtomicBool>,
    started: std::time::Instant,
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
            forward_line(line, tx, &mut events, started);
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
                        Ok(line) => forward_line(line, tx, &mut events, started),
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
        let _ = tx.send(Message::Log(format!(
            "{} {line}",
            format_elapsed(started.elapsed())
        )));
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
pub(super) fn run_import(
    options: ImportOptions,
    tx: &mpsc::Sender<Message>,
    cancelled: &Arc<AtomicBool>,
) -> Result<(), String> {
    let started = std::time::Instant::now();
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
        run_command(&mut command, tx, cancelled, started)?;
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
    let events = run_command(&mut command, tx, cancelled, started)?;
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
    run_command(&mut command, tx, cancelled, started)?;
    if !options.data.join("manifest.json").is_file() {
        return Err("The importer finished without publishing a complete data manifest.".into());
    }
    Ok(())
}
pub(super) fn profile_arguments(command: &mut Command, request: &crate::map_imports::Request) {
    command
        .arg("--map-profile")
        .arg(&request.id)
        .arg("--profile-part")
        .arg(&request.part)
        .arg("--profile-action")
        .arg(&request.action);
}
