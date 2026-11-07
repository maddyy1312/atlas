//! Process-frozen game identity. A profile switch starts a fresh process so no
//! loaded map, identifier table or worker can cross game boundaries.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Game {
    #[default]
    Subnautica,
    BelowZero,
}
impl Game {
    pub fn label(self) -> &'static str {
        match self {
            Self::Subnautica => "Subnautica",
            Self::BelowZero => "Below Zero",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Subnautica => "subnautica",
            Self::BelowZero => "below-zero",
        }
    }
    pub fn state_at(self, home: &Path) -> PathBuf {
        match self {
            Self::Subnautica => home.to_owned(),
            Self::BelowZero => home.join("games/below-zero"),
        }
    }
    pub fn storage_file(self) -> &'static str {
        match self {
            Self::Subnautica => "storage.json",
            Self::BelowZero => "storage-below-zero.json",
        }
    }
}
fn read(home: &Path) -> Game {
    std::fs::read(home.join("active-game.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
pub fn active() -> Game {
    static GAME: OnceLock<Game> = OnceLock::new();
    *GAME.get_or_init(|| read(&crate::setup::app_dir()))
}
pub fn state_dir() -> PathBuf {
    active().state_at(&crate::setup::app_dir())
}
pub fn select(game: Game) -> Result<(), String> {
    crate::persistence::write_json(&crate::setup::app_dir().join("active-game.json"), &game)
}
/// Unlabelled caches belong to the legacy original-game format only.
pub fn validate_manifest(value: &serde_json::Value, game: Game) -> Result<(), String> {
    let id = value["game_id"].as_str().unwrap_or("subnautica");
    if id == game.id() {
        Ok(())
    } else {
        Err(format!(
            "This data belongs to {id}. Choose the matching game at the top of Atlas."
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profiles_preserve_legacy_paths_and_isolate_new_state() {
        let home = Path::new("/example/Atlas");
        assert_eq!(Game::Subnautica.state_at(home), home);
        assert_eq!(
            Game::BelowZero.state_at(home),
            home.join("games/below-zero")
        );
        assert_ne!(
            Game::Subnautica.storage_file(),
            Game::BelowZero.storage_file()
        );
        assert_eq!(read(&home.join("absent")), Game::Subnautica);
    }
    #[test]
    fn cache_identity_rejects_other_game_and_unlabelled_below_zero() {
        let old = serde_json::json!({});
        assert!(validate_manifest(&old, Game::Subnautica).is_ok());
        assert!(validate_manifest(&old, Game::BelowZero).is_err());
        let bz = serde_json::json!({"game_id":"below-zero"});
        assert!(validate_manifest(&bz, Game::BelowZero).is_ok());
        assert!(validate_manifest(&bz, Game::Subnautica).is_err());
    }
}
