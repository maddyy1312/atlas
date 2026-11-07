//! Active game identity. Screens are replaced in the same viewport on a profile switch.
use std::path::{Path, PathBuf};
use std::sync::{
    OnceLock,
    atomic::{AtomicU8, Ordering},
};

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
fn selection() -> &'static AtomicU8 {
    static GAME: OnceLock<AtomicU8> = OnceLock::new();
    GAME.get_or_init(|| AtomicU8::new(read(&crate::setup::app_dir()) as u8))
}
pub fn active() -> Game {
    if selection().load(Ordering::Acquire) == Game::BelowZero as u8 {
        Game::BelowZero
    } else {
        Game::Subnautica
    }
}
pub fn activate(game: Game) {
    selection().store(game as u8, Ordering::Release);
    atlas_core::assets::select_profile(game == Game::BelowZero);
}
pub fn state_dir() -> PathBuf {
    active().state_at(&crate::setup::app_dir())
}
pub fn select(game: Game) -> Result<(), String> {
    crate::persistence::write_json(&crate::setup::app_dir().join("active-game.json"), &game)
}
/// Return widget bounds too, so input tests exercise the actual centred control.
pub fn switch_ui(
    ctx: &eframe::egui::Context,
    current: Game,
    busy: bool,
) -> (Game, [eframe::egui::Rect; 2]) {
    use eframe::egui;
    let mut selected_game = current;
    let mut rects = [egui::Rect::NOTHING; 2];
    egui::TopBottomPanel::top("game_switch").show(ctx, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let width = ui.spacing().item_spacing.x
                        + ["Subnautica", "Below Zero"]
                            .iter()
                            .map(|s| {
                                ui.painter()
                                    .layout_no_wrap(
                                        (*s).into(),
                                        egui::TextStyle::Button.resolve(ui.style()),
                                        egui::Color32::WHITE,
                                    )
                                    .size()
                                    .x
                                    + ui.spacing().button_padding.x * 2.0
                            })
                            .sum::<f32>();
                    ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                    rects[0] = ui
                        .selectable_value(&mut selected_game, Game::Subnautica, "Subnautica")
                        .rect;
                    rects[1] = ui
                        .selectable_value(&mut selected_game, Game::BelowZero, "Below Zero")
                        .rect;
                });
            })
            .response
            .on_disabled_hover_text(
                "Wait for imports and exports to finish before switching games.",
            );
        });
    });
    (selected_game, rects)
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
    fn main_switch_is_centred_and_accepts_input_only_when_idle() {
        use eframe::egui;
        let ctx = egui::Context::default();
        fn frame(
            ctx: &egui::Context,
            current: Game,
            busy: bool,
            width: f32,
            events: Vec<egui::Event>,
        ) -> (Game, [egui::Rect; 2]) {
            let mut result = (current, [egui::Rect::NOTHING; 2]);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 900.0),
                    )),
                    events,
                    time: Some(ctx.input(|i| i.time) + 1.0 / 60.0),
                    ..Default::default()
                },
                |ctx| {
                    result = switch_ui(ctx, current, busy);
                },
            );
            result
        }
        for size in [14.0, 18.0, 26.0] {
            crate::app::configure_reading_text(&ctx, size);
            for width in [500.0, 1450.0] {
                let (_, rects) = frame(&ctx, Game::Subnautica, false, width, vec![]);
                let centre = rects[0].union(rects[1]).center().x;
                assert!((centre - width / 2.0).abs() < 2.0, "{centre} at {width}");
                for busy in [true, false] {
                    // egui registers interaction rectangles for the next input pass.
                    let (_, rects) = frame(&ctx, Game::Subnautica, busy, width, vec![]);
                    let point = rects[1].center();
                    frame(
                        &ctx,
                        Game::Subnautica,
                        busy,
                        width,
                        vec![
                            egui::Event::PointerMoved(point),
                            egui::Event::PointerButton {
                                pos: point,
                                button: egui::PointerButton::Primary,
                                pressed: true,
                                modifiers: Default::default(),
                            },
                        ],
                    );
                    let (selected, _) = frame(
                        &ctx,
                        Game::Subnautica,
                        busy,
                        width,
                        vec![egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Default::default(),
                        }],
                    );
                    assert_eq!(
                        selected,
                        if busy {
                            Game::Subnautica
                        } else {
                            Game::BelowZero
                        }
                    );
                }
            }
        }
    }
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
