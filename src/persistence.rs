//! Atomic writes for user preferences and progress. Failures are shown before exit.
use std::{io::Write, path::Path, sync::Mutex};
static ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub fn save(path: &Path, value: &impl serde::Serialize) {
    if let Err(error) = write_json(path, value) {
        ERRORS
            .lock()
            .unwrap()
            .push(format!("{}: {error}", path.display()));
    }
}
/// Serialize before touching the destination; replace it only after a complete flush.
pub fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_bytes(path, &bytes)
}
/// Reserve a new file without overwriting existing plans. Remove only files we created.
pub fn create_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}
pub fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = parent.join(format!(".atlas-state-{}-{stamp}.tmp", std::process::id()));
    // If reservation fails, do not remove a file another writer may own.
    create_new(&temp, bytes).map_err(|e| e.to_string())?;
    let result = replace(&temp, path);
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(|e| e.to_string())
}
#[cfg(not(windows))]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}
#[cfg(windows)]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    // SAFETY: both paths are NUL-terminated wide strings alive for the call; flags are documented MoveFileExW constants.
    unsafe extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both paths are NUL-terminated wide strings alive for the call; flags are documented MoveFileExW constants.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0x1 | 0x8) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
pub fn report_errors() {
    let errors = std::mem::take(&mut *ERRORS.lock().unwrap());
    if errors.is_empty() {
        return;
    }
    let message = format!(
        "Atlas could not save some changes. Existing saved files were preserved.\n\n{}",
        errors.join("\n")
    );
    eprintln!("{message}");
    crate::dialogs::show_error(&message);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_files_never_replace_existing_content_and_failed_replacements_clean_up() {
        let dir = std::env::temp_dir().join(format!("atlas-reserve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plan.json");
        create_new(&path, b"original").unwrap();
        assert_eq!(
            create_new(&path, b"replacement").unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        let blocked = dir.join("directory");
        std::fs::create_dir(&blocked).unwrap();
        assert!(write_bytes(&blocked, b"replacement").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn replacement_preserves_previous_file_on_serialization_failure() {
        struct Broken;
        impl serde::Serialize for Broken {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("failed"))
            }
        }
        let dir = std::env::temp_dir().join(format!("atlas-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        write_json(&path, &vec![1]).unwrap();
        write_json(&path, &vec![2]).unwrap();
        assert!(write_json(&path, &Broken).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[\n  2\n]");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
