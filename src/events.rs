//! Events and radio records extracted from the user's local game installation.
use eframe::egui::{self, RichText};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Document {
    schema_version: u32,
    #[serde(default)]
    presentation_version: u32,
    #[serde(default)]
    media_version: u32,
    events: Vec<Event>,
}
#[derive(Deserialize)]
struct Event {
    id: String,
    title: String,
    category: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    trigger: String,
    #[serde(default)]
    audio: Vec<crate::audio::Track>,
    #[serde(default)]
    unavailable_audio: Vec<String>,
    #[serde(default)]
    conditions: Vec<String>,
    #[serde(default)]
    effects: Vec<String>,
    #[serde(default)]
    delay_seconds: Option<f64>,
    #[serde(default)]
    source: String,
    #[serde(default)]
    code: String,
}

pub struct Events {
    data_dir: PathBuf,
    pub save: Option<std::sync::Arc<serde_json::Value>>,
    pub display: crate::identifiers::DisplayOptions,
    document: Option<Document>,
    error: Option<String>,
    search: String,
    selected: Option<usize>,
    closed: HashSet<String>,
    player: crate::audio::Player,
    playing_entry: Option<usize>,
    loaded: bool,
}
impl Events {
    #[cfg(test)]
    pub fn new(data_dir: PathBuf) -> Self {
        Self::with_loading(data_dir, true)
    }
    pub fn new_lazy(data_dir: PathBuf) -> Self {
        Self::with_loading(data_dir, false)
    }
    fn with_loading(data_dir: PathBuf, load: bool) -> Self {
        let mut result = Self {
            data_dir,
            save: None,
            display: Default::default(),
            document: None,
            error: None,
            search: String::new(),
            selected: None,
            closed: HashSet::new(),
            player: Default::default(),
            playing_entry: None,
            loaded: false,
        };
        if load {
            result.reload();
        }
        result
    }
    pub fn ensure_loaded(&mut self) {
        if !self.loaded {
            self.reload();
        }
    }
    pub fn invalidate(&mut self) {
        self.loaded = false;
    }
    pub fn select_entry(&mut self, id: &str) -> bool {
        self.ensure_loaded();
        let selected = self
            .document
            .as_ref()
            .and_then(|d| d.events.iter().position(|e| e.id == id));
        if let Some(index) = selected {
            self.selected = Some(index);
            true
        } else {
            false
        }
    }
    pub(crate) fn mcp_audio(&mut self, id: Option<&str>, index: usize) -> Result<(), String> {
        self.ensure_loaded();
        self.stop_audio();
        if let Some(id) = id {
            let row = self
                .document
                .as_ref()
                .and_then(|d| d.events.iter().position(|e| e.id == id))
                .ok_or("Unknown event")?;
            let track = self.document.as_ref().unwrap().events[row]
                .audio
                .get(index)
                .ok_or("No audio track at that index")?
                .clone();
            self.player.play(&self.data_dir, &track)?;
            self.selected = Some(row);
            self.playing_entry = Some(row);
        }
        Ok(())
    }
    pub fn stop_audio(&mut self) {
        self.player.stop();
        self.playing_entry = None;
    }
    pub fn reload(&mut self) {
        self.loaded = true;
        self.stop_audio();
        self.selected = None;
        match load_document(&self.data_dir) {
            Ok(document) => {
                self.document = Some(document);
                self.error = None;
            }
            Err(error) => {
                self.document = None;
                self.error = Some(error);
            }
        }
    }
    /// Returns true when the user requests extraction from their installation.
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        self.ensure_loaded();
        let Some(document) = &self.document else {
            let mut import = false;
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading(if crate::game_profile::active() == crate::game_profile::Game::BelowZero { "Events and contacts" } else { "Events and radio" });
                if let Some(error) = &self.error { ui.label(error); }
                ui.label("Import event records from your selected game to view radio messages, story events and their triggers.");
                import = ui.button("Import events…").clicked();
            });
            return import;
        };
        let mut import = false;
        let query = self.search.trim().to_lowercase();
        let groups = matching_groups(&document.events, &query);
        egui::SidePanel::left("events_sidebar")
            .default_width(340.0)
            .width_range(240.0..=520.0)
            .show(ctx, |ui| {
                ui.heading(
                    if crate::game_profile::active() == crate::game_profile::Game::BelowZero {
                        "Events and contacts"
                    } else {
                        "Events and radio"
                    },
                );
                import = ui
                    .button(if document.media_version == 0 {
                        "Import audio…"
                    } else {
                        "Refresh events…"
                    })
                    .clicked();
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(
                            egui::RichText::new("Search events, messages or triggers…")
                                .color(egui::Color32::from_rgb(144, 164, 176)),
                        )
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    if ui.small_button("Expand all").clicked() {
                        self.closed.clear();
                    }
                    if ui.small_button("Collapse all").clicked() {
                        self.closed.extend(groups.keys().cloned());
                    }
                });
                ui.separator();
                crate::ui_polish::bounded_list_scroll(ui, "events_list_scroll", None, |ui| {
                    // Bottom padding is added after the categories below.
                    if groups.is_empty() {
                        ui.label("No matching events.");
                    }
                    for (category, indices) in &groups {
                        let open = !self.closed.contains(category);
                        let (_, header_clicked) = crate::ui_polish::resizable_section_state(
                            ui,
                            &format!("event-category-{category}"),
                            &format!("{} ({})", category, indices.len()),
                            (48. + indices.len() as f32 * 28.).min(420.),
                            60.,
                            true,
                            Some(open),
                            |ui| {
                                for &index in indices {
                                    let event = &document.events[index];
                                    ui.horizontal(|ui| {
                                        let badge = self
                                            .save
                                            .as_ref()
                                            .map(|save| event_badge(save, &event.id));
                                        let color = badge
                                            .as_ref()
                                            .map(|(_, color)| *color)
                                            .unwrap_or(ui.visuals().text_color());
                                        let badge_text_width = badge.as_ref().map(|(text, _)| {
                                            ui.painter()
                                                .layout_no_wrap(
                                                    text.clone(),
                                                    egui::TextStyle::Small.resolve(ui.style()),
                                                    color,
                                                )
                                                .size()
                                                .x
                                        });
                                        let width = event_row_width(
                                            ui.available_width(),
                                            badge_text_width,
                                            ui.spacing().item_spacing.x,
                                        );
                                        let response = event_row(
                                            ui,
                                            width,
                                            self.selected == Some(index),
                                            &event.title,
                                            color,
                                        );
                                        if response.on_hover_text(&event.title).clicked() {
                                            self.selected = Some(index);
                                        }
                                        if let Some((badge, color)) = badge {
                                            crate::ui_polish::badge(ui, &badge, color);
                                        }
                                    });
                                }
                            },
                        );
                        if header_clicked {
                            if open {
                                self.closed.insert(category.clone());
                            } else {
                                self.closed.remove(category);
                            }
                        }
                    }
                });
            });
        if self.playing_entry != self.selected {
            self.player.stop();
            self.playing_entry = self.selected;
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("events_detail_scroll", self.selected))
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_max_width(ui.available_width().min(1040.));
                        ui.spacing_mut().item_spacing = egui::vec2(8., 9.);
                        let Some(index) = self.selected else {
                            ui.heading(
                                if crate::game_profile::active()
                                    == crate::game_profile::Game::BelowZero
                                {
                                    "Events and contacts"
                                } else {
                                    "Events and radio"
                                },
                            );
                            ui.label(
                                "Select an event to view its message, conditions and consequences.",
                            );
                            return;
                        };
                        let event = &document.events[index];
                        ui.heading(&event.title);
                        if let Some(save) = &self.save {
                            let (text, color) = event_badge(save, &event.id);
                            crate::ui_polish::badge(ui, &text, color);
                        }
                        ui.label(RichText::new(&event.category).weak());
                        ui.separator();
                        if let Some(save) = &self.save
                            && let Some(remaining) =
                                crate::saves::scheduled_remaining(save, &event.id)
                        {
                            crate::ui_polish::badge(
                                ui,
                                &format!("{} remaining · saved clock", duration(remaining)),
                                crate::ui_polish::GOLD,
                            );
                        }
                        if !event.message.is_empty() {
                            section(ui, "Message", &event.message);
                        }
                        if !event.audio.is_empty() {
                            crate::ui_polish::card(ui, |ui| {
                                self.player.ui(ui, &self.data_dir, &event.audio)
                            });
                        }
                        for cue in &event.unavailable_audio {
                            ui.weak(format!("No audible sample in game cue: {cue}"));
                        }
                        if !event.conditions.is_empty() {
                            crate::ui_polish::card(ui, |ui| {
                                ui.strong("Conditions and prerequisites");
                                for (i, condition) in event.conditions.iter().enumerate() {
                                    if i > 0 {
                                        ui.separator();
                                    }
                                    ui.add(
                                        egui::Label::new(friendly_condition(
                                            condition,
                                            &document.events,
                                        ))
                                        .wrap()
                                        .halign(egui::Align::Min),
                                    );
                                    if let Some(save) = &self.save {
                                        for (label, state) in
                                            crate::saves::condition_checks(save, condition)
                                                .into_iter()
                                                .filter(|(_, state)| state.is_some())
                                        {
                                            ui.horizontal_wrapped(|ui| {
                                                crate::ui_polish::badge(
                                                    ui,
                                                    if state == Some(true) {
                                                        "Met"
                                                    } else {
                                                        "Unmet"
                                                    },
                                                    if state == Some(true) {
                                                        crate::ui_polish::GREEN
                                                    } else {
                                                        crate::ui_polish::RED
                                                    },
                                                );
                                                ui.label(
                                                    RichText::new(label)
                                                        .small()
                                                        .color(crate::ui_polish::MUTED),
                                                );
                                            });
                                        }
                                    }
                                }
                            });
                        }
                        if document.presentation_version >= 2 {
                            if !event.trigger.starts_with("Alternative routes")
                                && event.trigger != "Serialized story condition:"
                            {
                                section(ui, "Trigger", &event.trigger);
                            }
                            if let Some(delay) = event.delay_seconds {
                                ui.label(format!("Delay: {}", duration(delay)));
                                ui.add_space(8.0);
                            }
                            if !event.effects.is_empty() {
                                crate::ui_polish::card(ui, |ui| {
                                    ui.strong("Effects");
                                    for (i, effect) in event.effects.iter().enumerate() {
                                        if i > 0 {
                                            ui.separator();
                                        }
                                        ui.add(
                                            egui::Label::new(friendly_effect(
                                                effect,
                                                &document.events,
                                            ))
                                            .wrap()
                                            .halign(egui::Align::Min),
                                        );
                                    }
                                });
                            }
                        }
                        crate::ui_polish::resizable_section_state(
                            ui,
                            "event-game-data",
                            "Game data",
                            260.,
                            70.,
                            false,
                            None,
                            |ui| {
                                ui.label(format!("Record ID: {}", event.id));
                                ui.collapsing("Raw conditions and effects", |ui| {
                                    for text in event.conditions.iter().chain(&event.effects) {
                                        ui.label(text);
                                    }
                                });
                                if self.display.file_paths && !event.source.is_empty() {
                                    ui.label(&event.source);
                                }
                                if !event.code.is_empty() {
                                    ui.collapsing("Extracted trigger code", |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&event.code).monospace(),
                                            )
                                            .wrap(),
                                        );
                                    });
                                }
                            },
                        );
                    });
                });
        });
        if import {
            self.stop_audio();
        }
        import
    }
}
/// Width left for the title button beside an optional status badge.
/// The badge frame padding and the row item spacing must both be reserved:
/// under-reserving overflows the row, and an overflowing row inside the
/// sidebar scroll area expands the resizable panel frame, which egui
/// stores and re-applies wider on the next frame until the detail panel
/// is squeezed off-screen.
fn event_row_width(available: f32, badge_text_width: Option<f32>, item_spacing: f32) -> f32 {
    let reserved = badge_text_width
        .map(|text| text + crate::ui_polish::BADGE_HORIZONTAL_PADDING + item_spacing)
        .unwrap_or(0.0);
    (available - reserved).max(32.0)
}
/// Keep a full-width click target while the trailing spacer anchors text left.
fn event_row(
    ui: &mut egui::Ui,
    width: f32,
    selected: bool,
    title: &str,
    color: egui::Color32,
) -> egui::Response {
    ui.add_sized(
        [width, ui.spacing().interact_size.y],
        egui::Button::selectable(
            selected,
            (RichText::new(title).color(color), egui::Atom::grow()),
        )
        .truncate(),
    )
}
// Summarize saved evidence; queued radio messages must remain distinct from completed events.
fn event_badge(save: &serde_json::Value, id: &str) -> (String, egui::Color32) {
    let status = crate::saves::event_status(save, id);
    let (label, color) = match status {
        "Played" => ("Played", egui::Color32::LIGHT_GREEN),
        "Recorded in PDA" => ("PDA", egui::Color32::LIGHT_GREEN),
        "Goal completed" => ("Complete", egui::Color32::LIGHT_GREEN),
        "Queued on radio" => ("Queued", egui::Color32::YELLOW),
        "Scheduled" => ("Scheduled", egui::Color32::YELLOW),
        "Not tracked" => ("Unknown", egui::Color32::GRAY),
        _ => ("Not recorded", egui::Color32::LIGHT_RED),
    };
    let text = crate::saves::scheduled_remaining(save, id)
        .map(|seconds| {
            let seconds = seconds.ceil() as u64;
            if seconds >= 3600 {
                format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60)
            } else if seconds >= 60 {
                format!("{}m {:02}s", seconds / 60, seconds % 60)
            } else {
                format!("{seconds}s")
            }
        })
        .unwrap_or_else(|| label.to_owned());
    (text, color)
}
// Presentation only: retain the source condition and saved-goal checks intact.
fn goal_title(id: &str, events: &[Event]) -> String {
    if let Some(key) = id.strip_prefix("OnPlay") {
        return format!("Listen to {}", goal_title(key, events));
    }
    events
        .iter()
        .find(|e| e.id == id)
        .map(|e| e.title.clone())
        .unwrap_or_else(|| crate::companion_data::pretty(id))
}
fn friendly_condition(text: &str, events: &[Event]) -> String {
    let (body, delay) = text
        .split_once(" Then schedule after ")
        .unwrap_or((text, ""));
    let body = if let Some(keys) = body.strip_prefix("All prerequisite story goals completed: ") {
        format!(
            "Requires: {}",
            keys.trim_end_matches('.')
                .split(", ")
                .map(|id| goal_title(id, events))
                .collect::<Vec<_>>()
                .join(" + ")
        )
    } else if let Some(key) = body.strip_prefix("Story goal completed: ") {
        format!(
            "Complete: {}",
            goal_title(key.trim_end_matches('.'), events)
        )
    } else if let Some(tech) = body
        .strip_prefix("Add ")
        .and_then(|s| s.strip_suffix(" to inventory/equipment, or construct that TechType."))
    {
        format!("Obtain or build {tech}.")
    } else {
        body.to_string()
    };
    let delay = delay
        .strip_suffix(" game-time seconds.")
        .and_then(|s| s.parse::<f64>().ok());
    if let Some(seconds) = delay {
        format!("{body} · after {}", duration(seconds))
    } else if delay.is_none() && text.contains(" Then schedule after ") {
        text.to_string()
    } else {
        body
    }
}
fn friendly_effect(text: &str, events: &[Event]) -> String {
    if text.starts_with("Radio goal: ") && text.contains(" Playback goal: ") {
        return "Makes this message available on the radio.".into();
    }
    if let Some(id) = text
        .strip_prefix("Complete story goal ")
        .and_then(|s| s.strip_suffix('.'))
    {
        return format!("Completes: {}", goal_title(id, events));
    }
    if let Some(name) = text.strip_prefix("Add scanner blueprint progress/unlockable: ") {
        return format!("Adds blueprint progress: {name}");
    }
    text.to_owned()
}
fn section(ui: &mut egui::Ui, title: &str, body: &str) {
    crate::ui_polish::section(ui, title, body);
}

fn duration(seconds: f64) -> String {
    if seconds >= 3600.0 {
        format!("{:.1} hours ({seconds} seconds)", seconds / 3600.0)
    } else if seconds >= 60.0 {
        format!("{:.1} minutes ({seconds} seconds)", seconds / 60.0)
    } else {
        format!("{seconds} seconds")
    }
}
// Filter first, then group matches so a search never leaves empty category headings.
fn matching_groups(events: &[Event], query: &str) -> BTreeMap<String, Vec<usize>> {
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (index, event) in events.iter().enumerate() {
        let matches = query.is_empty()
            || [
                &event.id,
                &event.title,
                &event.category,
                &event.message,
                &event.trigger,
            ]
            .iter()
            .any(|text| text.to_lowercase().contains(query))
            || event
                .conditions
                .iter()
                .chain(event.effects.iter())
                .any(|text| text.to_lowercase().contains(query));
        if matches {
            groups
                .entry(event.category.clone())
                .or_default()
                .push(index);
        }
    }
    groups
}
fn load_document(data_dir: &Path) -> Result<Document, String> {
    let path = data_dir.join("events.json");
    let metadata =
        std::fs::metadata(&path).map_err(|_| "Events have not been imported yet.".to_string())?;
    if metadata.len() > 32 * 1024 * 1024 {
        return Err("Event data is too large. Import it again.".into());
    }
    let root = data_dir
        .canonicalize()
        .map_err(|e| format!("Cannot open event data: {e}"))?;
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("Cannot open event data: {e}"))?;
    if !canonical.starts_with(root) {
        return Err("Event data must be inside the imported data folder.".into());
    }
    let document: Document = serde_json::from_slice(
        &std::fs::read(canonical).map_err(|e| format!("Cannot read events: {e}"))?,
    )
    .map_err(|e| format!("Cannot read event records: {e}. Import events again."))?;
    if document.schema_version != 1 {
        return Err("This event data version is unsupported. Import events again.".into());
    }
    if document.events.is_empty() || document.events.len() > 20_000 {
        return Err("Event data contains no records or too many records.".into());
    }
    let mut ids = HashSet::new();
    for event in &document.events {
        if event.id.trim().is_empty()
            || event.title.trim().is_empty()
            || event.category.trim().is_empty()
            || !ids.insert(&event.id)
            || event
                .delay_seconds
                .is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err(
                "Event data contains invalid or duplicate records. Import events again.".into(),
            );
        }
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Document {
        serde_json::from_str(r#"{"schema_version":1,"events":[{"id":"signal","title":"Arrival","category":"Radio","message":"A transmission","trigger":"Reach goal-a","conditions":["Have a receiver"],"effects":["Unlock destination"]},{"id":"timer","title":"Countdown","category":"Story","trigger":"Complete signal","delay_seconds":120}]}"#).unwrap()
    }
    #[test]
    fn event_list_titles_share_a_left_edge_in_full_width_rows() {
        let ctx = egui::Context::default();
        let mut bounds = Vec::new();
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for title in ["Short", "A much longer event title"] {
                    bounds.push(event_row(ui, 300.0, false, title, egui::Color32::WHITE).rect);
                }
            });
        });
        let positions: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if ["Short", "A much longer event title"].contains(&text.galley.text()) =>
                {
                    Some(text.pos.x)
                }
                _ => None,
            })
            .collect();
        assert_eq!(positions.len(), 2);
        assert!((positions[0] - positions[1]).abs() < 0.1);
        assert!(positions[0] < bounds[0].left() + 15.0);
        assert!(bounds.iter().all(|rect| rect.width() >= 299.0));
    }

    #[test]
    fn long_event_names_with_badges_do_not_expand_sidebar_over_detail() {
        // Regression: badge rows overflowed the sidebar by the badge padding
        // plus item spacing, the panel frame expanded to the content width,
        // and egui stored that wider rect for the next frame, pushing the
        // detail panel off-screen (black) within a few frames.
        assert_eq!(
            event_row_width(306.0, Some(53.2), 8.0),
            306.0 - 53.2 - 14.0 - 8.0
        );
        assert_eq!(event_row_width(306.0, None, 8.0), 306.0);
        assert_eq!(event_row_width(40.0, Some(100.0), 8.0), 32.0);
        let mut app = Events::new(PathBuf::from("/no-events"));
        let mut events = String::new();
        for i in 0..30 {
            events.push_str(&format!(
                r#"{{"id":"e{i}","title":"A very long event name number {i} that keeps going and going with lots of words","category":"Radio messages and story events","message":"hello"}},"#
            ));
        }
        events.pop();
        app.document = Some(
            serde_json::from_str(&format!(r#"{{"schema_version":1,"events":[{events}]}}"#))
                .unwrap(),
        );
        app.error = None;
        app.selected = Some(0);
        // A loaded save adds a status badge beside every name.
        app.save = Some(std::sync::Arc::new(serde_json::json!({})));
        let ctx = egui::Context::default();
        for _ in 0..5 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100.0, 750.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    app.ui(ctx);
                },
            );
            let detail_x = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == "hello" => Some(text.pos.x),
                    _ => None,
                })
                .expect("detail message is rendered");
            // Sidebar is 340 wide by default; detail must stay beside it,
            // not drift right frame after frame.
            assert!(detail_x < 420.0, "detail panel pushed to x={detail_x}");
        }
    }
    #[test]
    fn message_paragraphs_are_left_aligned() {
        let ctx = egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                section(ui, "Message", "First line\nA shorter line");
            });
        });
        let text = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text().starts_with("First line") => {
                    Some(text)
                }
                _ => None,
            })
            .expect("message is rendered");
        assert_eq!(text.galley.job.halign, egui::Align::Min);
    }
    #[test]
    fn conditions_render_once_with_save_evidence() {
        let mut app = Events::new(std::env::temp_dir().join("atlas-no-event-fixtures"));
        let mut document = sample();
        document.presentation_version = 2;
        document.events[0].conditions=vec!["All prerequisite story goals completed: GoalA, GoalB. Then schedule after 10 game-time seconds.".into()];
        app.document = Some(document);
        app.selected = Some(0);
        app.save = Some(std::sync::Arc::new(
            serde_json::json!({"completed_goals":["GoalA"],"pending_radio":["signal"]}),
        ));
        let ctx = egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        let labels = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            labels
                .iter()
                .filter(|label| **label == "Conditions and prerequisites")
                .count(),
            1
        );
        assert!(!labels.contains(&"Conditions"));
        assert!(labels.contains(&"Met"));
        assert!(labels.contains(&"Unmet"));
        assert_eq!(
            event_badge(app.save.as_ref().unwrap(), "signal").0,
            "Queued"
        );
    }
    #[test]
    #[cfg_attr(
        not(feature = "game-data-tests"),
        ignore = "requires ATLAS_TEST_DATA game data"
    )]
    fn imported_radio_and_world_events_render_at_large_text_size() {
        let Some(root) = std::env::var_os("ATLAS_TEST_DATA").map(PathBuf::from) else {
            return;
        };
        if !root.join("events.json").is_file() {
            return;
        }
        let mut app = Events::new(root);
        assert!(app.error.is_none(), "{:?}", app.error);
        let document = app.document.as_ref().unwrap();
        assert!(
            document
                .events
                .iter()
                .any(|e| e.category == "Radio" && !e.message.is_empty())
        );
        app.selected = document
            .events
            .iter()
            .position(|e| e.id == "world:aurora-explosion");
        assert!(app.selected.is_some());
        let ctx = egui::Context::default();
        crate::configure_reading_text(&ctx, 22.0);
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 850.0),
                )),
                ..Default::default()
            },
            |ctx| {
                app.ui(ctx);
            },
        );
        assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(text) if text.galley.job.text == "Aurora explosion")));
    }
    #[test]
    fn legacy_explanations_and_coverage_are_not_displayed() {
        let mut app = Events::new(PathBuf::from("/no-events"));
        app.document=Some(serde_json::from_str(r#"{"schema_version":1,"coverage":"LEGACY_COVERAGE","limitations":["LEGACY_LIMIT"],"events":[{"id":"a","title":"A","category":"Radio","reason":"LEGACY_EXPLANATION","trigger":"LEGACY_TRIGGER"}]}"#).unwrap());
        app.selected = Some(0);
        let ctx = egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        for shape in output.shapes {
            if let egui::Shape::Text(text) = shape.shape {
                assert!(!text.galley.text().contains("LEGACY_"));
                assert!(!text.galley.text().contains("Coverage limits"));
            }
        }
    }
    #[test]
    fn search_includes_conditions_effects_and_transcript() {
        let doc = sample();
        for query in ["receiver", "destination", "transmission", "goal-a"] {
            assert_eq!(
                matching_groups(&doc.events, query).get("Radio"),
                Some(&vec![0])
            );
        }
        assert!(matching_groups(&doc.events, "unavailable").is_empty());
        assert_eq!(
            matching_groups(&doc.events, "story").get("Story"),
            Some(&vec![1])
        );
    }
    #[test]
    fn missing_data_and_selected_details_render() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| {
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(26.0));
            style
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(26.0));
        });
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 750.0),
            )),
            ..Default::default()
        };
        let mut view = Events::new(std::env::temp_dir().join("atlas-nonexistent-events-test"));
        let _ = ctx.run(input(), |ctx| {
            assert!(!view.ui(ctx));
        });
        view.document = Some(sample());
        view.error = None;
        view.selected = Some(0);
        let output = ctx.run(input(), |ctx| {
            assert!(!view.ui(ctx));
        });
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::epaint::Shape::Text(text) if text.galley.text().contains("A transmission"))
        }), "Selected message must be visible in the event details");
        view.search = "not present".into();
        let _ = ctx.run(input(), |ctx| {
            assert!(!view.ui(ctx));
        });
    }
    #[test]
    fn reload_rejects_duplicate_ids_and_recovers_from_bad_import() {
        let directory = std::env::temp_dir().join(format!(
            "atlas-event-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("events.json");
        let valid = r#"{"schema_version":1,"coverage":"Local records","events":[{"id":"a","title":"A","category":"Radio"}]}"#;
        std::fs::write(&file, valid).unwrap();
        let mut view = Events::new(directory.clone());
        assert_eq!(view.document.as_ref().unwrap().events.len(), 1);
        view.selected = Some(0);
        std::fs::write(&file, r#"{"schema_version":1,"events":[{"id":"a","title":"A","category":"Radio"},{"id":"a","title":"B","category":"Story"}]}"#).unwrap();
        view.reload();
        assert!(view.document.is_none());
        assert!(view.selected.is_none());
        assert!(view.error.as_ref().unwrap().contains("duplicate"));
        std::fs::write(&file, valid).unwrap();
        view.reload();
        assert!(view.document.is_some());
        assert!(view.error.is_none());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
