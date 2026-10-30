//! Atomic writes for user preferences and progress. Failures are shown before exit.
use std::{path::Path, io::Write, sync::Mutex};
static ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub fn save(path: &Path, value: &impl serde::Serialize) {
    if let Err(error) = write(path, value) {
        ERRORS.lock().unwrap().push(format!("{}: {error}", path.display()));
    }
}
fn write(path: &Path, value: &impl serde::Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let parent = path.parent().ok_or("Missing settings folder")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let temp = parent.join(format!(".atlas-state-{}-{stamp}.tmp", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        replace(&temp, path)
    })();
    if result.is_err() { let _ = std::fs::remove_file(&temp); }
    result.map_err(|e| e.to_string())
}
#[cfg(not(windows))]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> { std::fs::rename(from, to) }
#[cfg(windows)]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" { fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32; }
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0x1 | 0x8) } == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}
pub fn report_errors() {
    let errors = std::mem::take(&mut *ERRORS.lock().unwrap());
    if errors.is_empty() { return; }
    let message = format!("Atlas could not save some changes. Existing saved files were preserved.\n\n{}", errors.join("\n"));
    eprintln!("{message}");
    #[cfg(target_os = "macos")]
    let _ = crate::process::command("osascript").args(["-e", "on run argv\ndisplay alert \"Atlas could not save changes\" message (item 1 of argv) as critical\nend run", &message]).status();
    #[cfg(target_os = "windows")]
    let _ = crate::process::command("powershell.exe").env("ATLAS_SAVE_ERROR", &message).args(["-NoProfile", "-Command", "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.MessageBox]::Show($env:ATLAS_SAVE_ERROR, 'Atlas could not save changes')"]).status();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = crate::process::command("zenity").args(["--error", "--title=Atlas could not save changes", "--text", &message]).status();
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replacement_preserves_previous_file_on_serialization_failure() {
        struct Broken;
        impl serde::Serialize for Broken {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> { Err(serde::ser::Error::custom("failed")) }
        }
        let dir = std::env::temp_dir().join(format!("atlas-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        write(&path, &vec![1]).unwrap();
        write(&path, &vec![2]).unwrap();
        assert!(write(&path, &Broken).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[\n  2\n]");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
