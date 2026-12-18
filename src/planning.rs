//! Pure planning calculations and compact tools using locally imported rules.
//! Missing rules stay unknown; estimates never become live-save claims.
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, Mutex, OnceLock},
};

/// The imported schema permits additional fields; UI consumers use these typed inputs.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct BlueprintRoute {
    pub kind: String,
    pub tech: String,
    pub count: Option<u64>,
    pub seconds: Option<f64>,
    pub name: Option<String>,
    pub id: String,
    pub requires: Vec<String>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct ScannerRules {
    pub range: Option<[f64; 3]>,
    pub interval: Option<[f64; 3]>,
    pub upgrade_slots: Option<u64>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Data {
    pub schema_version: u32,
    pub tech_ids: BTreeMap<String, u64>,
    pub names: BTreeMap<String, String>,
    pub default_blueprints: Vec<String>,
    pub blueprints: BTreeMap<String, Vec<BlueprintRoute>>,
    pub scanner: ScannerRules,
    pub fuels: BTreeMap<String, BTreeMap<String, f64>>,
    pub reactor_rates: BTreeMap<String, Option<f64>>,
    pub day: Value,
    pub temperature: Value,
}
static CACHE: OnceLock<Mutex<BTreeMap<std::path::PathBuf, crate::reference_cache::Cache<Data>>>> =
    OnceLock::new();
pub fn invalidate(root: &Path) {
    if let Some(cache) = CACHE.get()
        && let Some(cache) = cache.lock().unwrap().get_mut(root)
    {
        cache.invalidate();
    }
}
pub(crate) fn load_state(root: &Path, ctx: &egui::Context) -> crate::reference_cache::State<Data> {
    fn validate(_: usize, value: &Value) -> Result<(), String> {
        if value.is_null() {
            Ok(())
        } else {
            serde_json::from_value::<Data>(value.clone())
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }
    fn build(values: &[Arc<Value>], _: &[u64]) -> Result<Data, String> {
        if values[0].is_null() {
            Ok(Data::default())
        } else {
            serde_json::from_value((*values[0]).clone()).map_err(|e| e.to_string())
        }
    }
    CACHE
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap()
        .entry(root.to_path_buf())
        .or_default()
        .get(root, &["planning.json"], ctx, build, validate)
}
pub fn load(root: &Path, ctx: &egui::Context) -> Arc<Data> {
    load_state(root, ctx).data
}
#[cfg(test)]
pub(crate) fn load_for_test(root: &Path) -> Arc<Data> {
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let state = load_state(root, &ctx);
        if state.ready && !state.loading {
            return state.data;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
impl Data {
    pub fn name<'a>(&'a self, tech: &'a str) -> &'a str {
        self.names.get(tech).map(String::as_str).unwrap_or(tech)
    }
    pub fn known(&self, save: Option<&Value>, tech: &str) -> bool {
        self.default_blueprints.iter().any(|t| t == tech)
            || self.tech_ids.get(tech).is_some_and(|id| {
                save.is_some_and(|s| {
                    s["known_tech"]
                        .as_array()
                        .is_some_and(|v| v.iter().any(|v| v.as_u64() == Some(*id)))
                })
            })
    }
    pub fn scanned(&self, save: Option<&Value>, tech: &str, target: &str) -> u64 {
        let ids = [self.tech_ids.get(tech), self.tech_ids.get(target)];
        save.and_then(|s| s["partial_scans"].as_array())
            .map(|v| {
                v.iter()
                    .filter(|v| {
                        ids.iter()
                            .flatten()
                            .any(|id| v["tech"].as_u64() == Some(**id))
                    })
                    .filter_map(|v| v["unlocked"].as_u64())
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0)
    }
    pub fn scan_rules(&self, range: u32, speed: u32) -> Option<(f32, f32)> {
        let r = self.scanner.range?;
        let s = self.scanner.interval?;
        Some((
            (r[1] + range as f64 * r[2]).min(r[0]) as f32,
            (s[1] - speed as f64 * s[2]).max(s[0]) as f32,
        ))
    }
    pub fn base_temperature(&self, biome: &str) -> Option<f32> {
        let table = self.temperature["biomes"].as_object()?;
        let biome = biome.to_lowercase();
        table
            .iter()
            .filter(|(name, _)| biome.starts_with(&name.to_lowercase()))
            .max_by_key(|(name, _)| name.len())?
            .1
            .as_f64()
            .map(|v| v as f32)
    }
    pub fn adjusted_temperature(&self, base: f32, depth: f32, time: f32) -> f32 {
        let eval =
            |name: &str, t: f32| crate::base_planner_energy::curve(&self.temperature[name], t);
        base + eval("depth", depth).unwrap_or(0.)
            + eval("day", time).unwrap_or(0.) * eval("day_depth", depth).unwrap_or(0.)
    }
    #[cfg(test)]
    pub fn temperature(&self, biome: &str, depth: f32, time: f32) -> Option<f32> {
        Some(self.adjusted_temperature(self.base_temperature(biome)?, depth, time))
    }
}

/// Stock is opt-in, read-only and built from unique pickupable identities, not
/// vehicle aggregate inventories (which repeat their lockers' contents).
pub fn inventory(
    save: &Value,
    catalog: &crate::crafting_model::Catalog,
    player: bool,
    storage: bool,
) -> (
    BTreeMap<String, u64>,
    BTreeMap<String, BTreeMap<String, u64>>,
) {
    let mut totals = BTreeMap::new();
    let mut locations: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    if let Some(items) = save["inventory_items"].as_array() {
        for item in items {
            let scope = item["scope"].as_str().unwrap_or("");
            if !(scope == "player" && player || scope == "storage" && storage) {
                continue;
            }
            let Some(uid) = item["id"].as_str() else {
                continue;
            };
            if !seen.insert(uid) {
                continue;
            }
            let tech = item["tech"].as_str().unwrap_or("");
            let name = item["name"].as_str().unwrap_or("");
            let mut matches: Vec<_> = catalog
                .items
                .values()
                .filter(|v| {
                    !tech.is_empty() && v.tech_type == tech
                        || tech.is_empty() && v.name.eq_ignore_ascii_case(name)
                })
                .collect();
            if matches.len() > 1 {
                matches.retain(|v| !v.legacy);
            }
            if matches.len() != 1 {
                continue;
            }
            let id = matches[0].id.clone();
            let count = item["quantity"].as_u64().unwrap_or(1);
            *totals.entry(id.clone()).or_default() += count;
            *locations
                .entry(id)
                .or_default()
                .entry(item["owner"].as_str().unwrap_or("Unknown container").into())
                .or_default() += count;
        }
    }
    (totals, locations)
}

/// Fuel is consumed to meet demand, not continuously at the reactor's maximum rate.
fn fuel_required(load: f64, hours: f64, energy: f64) -> Option<f64> {
    if !load.is_finite()
        || !hours.is_finite()
        || !energy.is_finite()
        || load < 0.
        || hours < 0.
        || energy <= 0.
    {
        return None;
    }
    Some((load * hours * 3600. / energy).ceil())
}

#[derive(Default)]
pub struct Tools {
    search: String,
    selected: String,
    fuel_kind: String,
    fuel: String,
    load: f64,
    hours: f64,
    reactors: u32,
}
pub enum Action {
    Import,
    Map(String),
}
/// Each tool has its own navigation entry; state is retained when switching pages.
#[derive(Clone, Copy)]
pub enum ToolPage {
    Blueprints,
    Fuel,
}
const TOOL_ACCENT: Color32 = Color32::from_rgb(65, 211, 223);
const TOOL_GREEN: Color32 = Color32::from_rgb(91, 220, 155);
const TOOL_GOLD: Color32 = Color32::from_rgb(248, 197, 95);
fn tool_card(ui: &mut egui::Ui, title: &str, value: String, color: Color32) {
    egui::Frame::new()
        .fill(Color32::from_rgb(6, 35, 48))
        .corner_radius(6.)
        .inner_margin(12.)
        .show(ui, |ui| {
            ui.set_min_width(135.);
            ui.weak(title);
            ui.label(RichText::new(value).size(23.).color(color));
        });
}
/// A compact left-to-right route diagram, with geometric arrows that work with every font.
fn tool_route(ui: &mut egui::Ui, nodes: &[(String, String)], color: Color32) {
    if nodes.is_empty() {
        return;
    }
    let width = ui.available_width();
    let height = 78.;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let count = nodes.len();
    let gap = 22.;
    let cell = ((width - gap * (count - 1) as f32) / count as f32).max(10.);
    let p = ui.painter();
    for (i, (title, detail)) in nodes.iter().enumerate() {
        let r = Rect::from_min_size(
            rect.min + egui::vec2(i as f32 * (cell + gap), 5.),
            egui::vec2(cell, 66.),
        );
        p.rect_filled(r, 5., Color32::from_rgb(6, 35, 48));
        p.rect_stroke(
            r,
            5.,
            Stroke::new(1_f32, color.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
        p.text(
            r.center_top() + egui::vec2(0., 18.),
            egui::Align2::CENTER_CENTER,
            title,
            egui::FontId::proportional(16.),
            color,
        );
        let galley = p.layout(
            detail.clone(),
            egui::FontId::proportional(13.),
            Color32::from_rgb(143, 171, 186),
            (cell - 12.).max(1.),
        );
        let pos = r.center_bottom() - egui::vec2(galley.size().x / 2., galley.size().y + 6.);
        p.with_clip_rect(r.shrink(4.))
            .galley(pos, galley, Color32::from_rgb(143, 171, 186));
        if i + 1 < count {
            let start = r.right_center() + egui::vec2(3., 0.);
            p.arrow(start, egui::vec2(gap - 6., 0.), Stroke::new(1.5_f32, color));
        }
    }
}
impl Tools {
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        root: &Path,
        save: Option<&Value>,
        base_load: f32,
        page: ToolPage,
    ) -> Option<Action> {
        let reference = load_state(root, ctx);
        let data = reference.data;
        let mut action = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(8.);
            ui.heading(match page {
                ToolPage::Blueprints => "Blueprints",
                ToolPage::Fuel => "Reactor fuel",
            });
            if let Some(error) = &reference.error {
                ui.collapsing("Planning data could not be refreshed", |ui| {
                    ui.label(error);
                });
            }
            if !reference.ready {
                ui.spinner();
                ui.label("Loading planning data…");
                return;
            }
            ui.add_space(10.);
            if data.schema_version == 0 {
                ui.weak("Import planning rules from your installed game.");
                if ui.button("Import planning rules").clicked() {
                    action = Some(Action::Import)
                }
                return;
            }
            match page {
                ToolPage::Blueprints => self.blueprints(ui, &data, save, &mut action),
                ToolPage::Fuel => self.fuel(ui, &data, base_load),
            }
        });
        action
    }
    fn blueprints(
        &mut self,
        ui: &mut egui::Ui,
        data: &Data,
        save: Option<&Value>,
        action: &mut Option<Action>,
    ) {
        let mut all: Vec<_> = data
            .blueprints
            .keys()
            .chain(data.default_blueprints.iter())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        all.sort_by_key(|t| data.name(t).to_lowercase());
        let unlocked = all.iter().filter(|t| data.known(save, t)).count();
        ui.horizontal_wrapped(|ui| {
            tool_card(ui, "Blueprints", all.len().to_string(), TOOL_ACCENT);
            tool_card(ui, "Available", unlocked.to_string(), TOOL_GREEN);
            if save.is_none() {
                ui.weak("Load a save for your unlock progress");
            }
        });
        ui.add_space(12.);
        let left = (ui.available_width() * 0.32).clamp(180., 350.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("Search blueprints…")
                            .desired_width(left),
                    );
                    ui.add_space(6.);
                    let query = self.search.to_lowercase();
                    egui::ScrollArea::vertical()
                        .id_salt("blueprint-catalog")
                        .show(ui, |ui| {
                            for tech in all
                                .iter()
                                .filter(|t| data.name(t).to_lowercase().contains(&query))
                            {
                                let known = data.known(save, tech);
                                let label = RichText::new(data.name(tech)).color(if known {
                                    TOOL_GREEN
                                } else {
                                    ui.visuals().text_color()
                                });
                                if ui
                                    .add_sized(
                                        [left - 10., 34.],
                                        egui::Button::selectable(self.selected == **tech, label)
                                            .right_text(if known { "Available" } else { "" }),
                                    )
                                    .clicked()
                                {
                                    self.selected = (**tech).to_string();
                                }
                            }
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                if self.selected.is_empty() {
                    ui.weak("Select a blueprint");
                    return;
                }
                let known = data.known(save, &self.selected);
                let routes = data.blueprints.get(&self.selected);
                ui.heading(data.name(&self.selected));
                ui.colored_label(
                    if known { TOOL_GREEN } else { TOOL_GOLD },
                    if known {
                        "Available to craft"
                    } else {
                        "Unlock plan"
                    },
                );
                ui.add_space(10.);
                if let Some(routes) = routes {
                    for route in routes.iter().filter(|r| r.kind == "scan") {
                        let source = route.tech.as_str();
                        let required = route.count.unwrap_or(1).max(1);
                        let done = if known {
                            required
                        } else {
                            data.scanned(save, source, &self.selected).min(required)
                        };
                        tool_route(
                            ui,
                            &[
                                ("Find fragments".into(), data.name(source).into()),
                                ("Scan".into(), format!("{done} / {required}")),
                                (
                                    "Blueprint".into(),
                                    if known {
                                        "Ready".into()
                                    } else {
                                        "Unlock".into()
                                    },
                                ),
                            ],
                            TOOL_ACCENT,
                        );
                        ui.add(
                            egui::ProgressBar::new(done as f32 / required as f32)
                                .text(format!("{done} of {required} scans")),
                        );
                        ui.add_space(10.);
                    }
                }
                egui::ScrollArea::vertical()
                    .id_salt("blueprint-routes")
                    .show(ui, |ui| {
                        blueprint_ui(ui, data, save, &self.selected, &mut BTreeSet::new(), action);
                    });
            });
        });
    }
    fn fuel(&mut self, ui: &mut egui::Ui, data: &Data, base_load: f32) {
        if self.fuel_kind.is_empty() {
            self.fuel_kind = "bioreactor".into();
            self.hours = 1.;
            self.reactors = 1;
            self.load = 1.;
        }
        ui.horizontal(|ui| {
            for (kind, label) in [("bioreactor", "Bioreactor"), ("nuclear", "Nuclear reactor")] {
                if ui
                    .selectable_value(&mut self.fuel_kind, kind.into(), label)
                    .changed()
                {
                    self.fuel.clear()
                }
            }
        });
        ui.add_space(10.);
        let fuels = data.fuels.get(&self.fuel_kind);
        let left = (ui.available_width() * 0.32).clamp(180., 350.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.weak("Fuel · power per item");
                    egui::ScrollArea::vertical()
                        .id_salt("fuel-catalog")
                        .show(ui, |ui| {
                            if let Some(fuels) = fuels {
                                let mut items: Vec<_> = fuels.iter().collect();
                                items.sort_by(|a, b| b.1.total_cmp(a.1));
                                for (tech, energy) in items {
                                    if ui
                                        .add_sized(
                                            [left - 10., 38.],
                                            egui::Button::selectable(
                                                self.fuel == *tech,
                                                data.name(tech),
                                            )
                                            .right_text(format!("{energy:.0} power")),
                                        )
                                        .clicked()
                                    {
                                        self.fuel = tech.clone();
                                    }
                                }
                            }
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Power use / s");
                    ui.add(
                        egui::DragValue::new(&mut self.load)
                            .range(0.0..=100000.)
                            .speed(0.05),
                    );
                    if ui.button("Use base plan").clicked() {
                        self.load = base_load as f64;
                    }
                    ui.label("Hours");
                    ui.add(
                        egui::DragValue::new(&mut self.hours)
                            .range(0.01..=10000.)
                            .speed(0.1),
                    );
                    ui.label("Reactors");
                    ui.add(egui::DragValue::new(&mut self.reactors).range(1..=10000));
                });
                ui.add_space(12.);
                let Some(energy) = fuels.and_then(|f| f.get(&self.fuel)).filter(|v| **v > 0.)
                else {
                    ui.weak("Select a fuel");
                    return;
                };
                ui.heading(data.name(&self.fuel));
                let required = self.load * self.hours * 3600.;
                let items = fuel_required(self.load, self.hours, *energy).unwrap_or(0.);
                let supply = items * energy;
                ui.horizontal_wrapped(|ui| {
                    tool_card(ui, "Fuel needed", format!("{items:.0} items"), TOOL_ACCENT);
                    tool_card(
                        ui,
                        "Energy required",
                        format!("{required:.0} power"),
                        TOOL_GOLD,
                    );
                    tool_card(
                        ui,
                        "Energy remaining",
                        format!("{:.0} power", (supply - required).max(0.)),
                        TOOL_GREEN,
                    );
                });
                ui.add_space(14.);
                tool_route(
                    ui,
                    &[
                        ("Fuel".into(), format!("{items:.0} items")),
                        ("Reactors".into(), self.reactors.to_string()),
                        ("Base".into(), format!("{:.2} power/s", self.load)),
                    ],
                    TOOL_ACCENT,
                );
                ui.add_space(10.);
                egui::Grid::new("fuel-statistics")
                    .num_columns(2)
                    .striped(true)
                    .spacing([30., 10.])
                    .show(ui, |ui| {
                        for (name, value) in [
                            ("Energy per item", format!("{energy:.0} power")),
                            ("Duration", format!("{:.1} hours", self.hours)),
                            (
                                "One item lasts",
                                if self.load > 0. {
                                    format!("{:.1} minutes", energy / self.load / 60.)
                                } else {
                                    "No demand".into()
                                },
                            ),
                        ] {
                            ui.weak(name);
                            ui.label(value);
                            ui.end_row();
                        }
                    });
                if let Some(Some(rate)) = data.reactor_rates.get(&self.fuel_kind) {
                    let max = rate * self.reactors as f64;
                    ui.add_space(12.);
                    ui.colored_label(
                        if self.load > max {
                            Color32::LIGHT_RED
                        } else {
                            TOOL_GREEN
                        },
                        format!("Generation capacity: {max:.2} power/s"),
                    );
                    ui.add(
                        egui::ProgressBar::new(if max > 0. {
                            (self.load / max).clamp(0., 1.) as f32
                        } else {
                            1.
                        })
                        .text(format!(
                            "{:.0}% load",
                            if max > 0. { self.load / max * 100. } else { 0. }
                        )),
                    );
                    if self.load > max {
                        ui.colored_label(Color32::LIGHT_RED, "Add reactors or reduce power use");
                    }
                }
                ui.add_space(10.);
                ui.weak("Continuous demand. Fuel use pauses when connected power storage is full.");
            });
        });
    }
}
fn blueprint_ui(
    ui: &mut egui::Ui,
    data: &Data,
    save: Option<&Value>,
    tech: &str,
    seen: &mut BTreeSet<String>,
    action: &mut Option<Action>,
) {
    if !seen.insert(tech.into()) {
        ui.weak("Prerequisite cycle");
        return;
    }
    let known = data.known(save, tech);
    egui::CollapsingHeader::new(RichText::new(data.name(tech)).color(if known {
        Color32::LIGHT_GREEN
    } else if save.is_some() {
        Color32::LIGHT_RED
    } else {
        Color32::WHITE
    }))
    .id_salt(("unlock", tech))
    .default_open(true)
    .show(ui, |ui| {
        if known {
            ui.label("Unlocked");
        } else if let Some(routes) = data.blueprints.get(tech) {
            if routes.len() > 1 {
                ui.weak("Alternative unlock routes:");
            }
            for route in routes {
                match route.kind.as_str() {
                    "scan" => {
                        let source = route.tech.as_str();
                        let required = route.count.unwrap_or(1);
                        let done = data.scanned(save, source, tech).min(required);
                        ui.label(format!(
                            "Scan {} · {done}/{required} · {:.1}s per scan",
                            data.name(source),
                            route.seconds.unwrap_or(0.)
                        ));
                        if ui
                            .button(format!("Find {} on map", data.name(source)))
                            .clicked()
                        {
                            *action = Some(Action::Map(source.into()));
                        }
                    }
                    "analysis" => {
                        let source = route.tech.as_str();
                        ui.label(format!("Acquire / analyse {}", data.name(source)));
                        if ui.button(format!("Find {}", data.name(source))).clicked() {
                            *action = Some(Action::Map(source.into()));
                        }
                    }
                    "location" => {
                        ui.label(format!(
                            "Find data box: {}",
                            route.name.as_deref().unwrap_or("Data box")
                        ));
                        if ui.button("Show data box on map").clicked() {
                            *action = Some(Action::Map(format!("site:{}", route.id.as_str())));
                        }
                    }
                    "event" => {
                        ui.label(format!(
                            "Event / radio: {}",
                            route.name.as_deref().unwrap_or("Unknown")
                        ));
                        if let Some(s) = save {
                            ui.weak(crate::saves::event_status(s, route.id.as_str()));
                        }
                    }
                    "compound" => {
                        ui.label("Unlock all prerequisites:");
                        for name in &route.requires {
                            blueprint_ui(ui, data, save, name, seen, action);
                        }
                    }
                    _ => {}
                }
            }
        } else {
            ui.weak("No unlock route was present in the imported tables.");
        }
    });
    seen.remove(tech);
}

#[derive(Clone)]
struct Scanner {
    position: [f32; 3],
    range: u32,
    speed: u32,
}
pub struct MapTools {
    pub placing: bool,
    enabled: bool,
    temperature: bool,
    hour: f32,
    opacity: f32,
    scanners: Vec<Scanner>,
    target: String,
    target_search: String,
    texture: Option<egui::TextureHandle>,
    texture_key: String,
    dirty: bool,
    covered: Vec<([f32; 3], bool)>,
    counts: (usize, f64),
    scene_key: (usize, usize, usize),
}
impl Default for MapTools {
    fn default() -> Self {
        Self {
            placing: false,
            enabled: false,
            temperature: false,
            hour: 12.,
            opacity: 0.55,
            scanners: vec![],
            target: String::new(),
            target_search: String::new(),
            texture: None,
            texture_key: String::new(),
            dirty: true,
            covered: vec![],
            counts: (0, 0.),
            scene_key: (0, 0, 0),
        }
    }
}
/// Scanner target choices: unique techs, alphabetical by display name,
/// filtered by a case-insensitive search over name and tech id.
fn scanner_targets<'a>(
    techs: impl Iterator<Item = &'a str>,
    name: impl Fn(&str) -> String,
    search: &str,
) -> Vec<(String, String)> {
    let query = search.trim().to_lowercase();
    let mut seen = BTreeSet::new();
    let mut targets: Vec<(String, String)> = techs
        .filter(|tech| !tech.is_empty() && seen.insert(*tech))
        .map(|tech| (tech.to_owned(), name(tech)))
        .filter(|(tech, label)| {
            query.is_empty()
                || label.to_lowercase().contains(&query)
                || tech.to_lowercase().contains(&query)
        })
        .collect();
    targets.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    targets
}

impl MapTools {
    pub fn add(&mut self, position: [f32; 3]) {
        self.scanners.push(Scanner {
            position,
            range: 0,
            speed: 0,
        });
        self.placing = false;
        self.enabled = true;
        self.dirty = true;
    }
    pub fn controls(&mut self, ui: &mut egui::Ui, meta: &atlas_core::Metadata) {
        let data = load(&crate::storage::data_dir(), ui.ctx());
        egui::CollapsingHeader::new("Scanner Room coverage").show(ui,|ui|{
   if data.scan_rules(0,0).is_none(){ui.weak("Import Planning rules in Import data.");return}
   ui.checkbox(&mut self.enabled,"Show scanner coverage");if ui.button("Place scanner on map").clicked(){self.placing=true;}
   if self.placing{ui.label("Click a position on the 2D map.");if ui.button("Cancel placement").clicked(){self.placing=false}}
   if ui.button("Remove all scanners").clicked(){self.scanners.clear();self.dirty=true;}
   // Alphabetical by display name and searchable: the raw tech list is
   // hundreds of entries in game-data order.
   let targets = scanner_targets(
       meta.types.iter().map(|e| e.tech.as_str()),
       |tech| data.name(tech).to_owned(),
       &self.target_search,
   );
   egui::ComboBox::from_id_salt("scanner-target")
       .width(ui.available_width())
       .selected_text(if self.target.is_empty() {
           "Select resource / object"
       } else {
           data.name(&self.target)
       })
       .show_ui(ui, |ui| {
           let search = ui.add(
               egui::TextEdit::singleline(&mut self.target_search)
                   .hint_text("Search…")
                   .desired_width(240.),
           );
           if search.changed() {
               // Keep the popup open while typing.
               ui.ctx().request_repaint();
           }
           // Enter picks the first match.
           if search.lost_focus()
               && ui.input(|i| i.key_pressed(egui::Key::Enter))
               && let Some((tech, _)) = targets.first()
           {
               self.target = tech.clone();
               self.dirty = true;
               ui.close();
           }
           egui::ScrollArea::vertical()
               .max_height(320.)
               .show(ui, |ui| {
                   for (tech, name) in &targets {
                       if ui
                           .selectable_value(&mut self.target, tech.clone(), name)
                           .changed()
                       {
                           self.dirty = true;
                       }
                   }
                   if targets.is_empty() {
                       ui.weak("No matches.");
                   }
               });
       });
   let capacity=data.scanner.upgrade_slots.unwrap_or(0).min(100) as u32;
   if capacity==0{ui.weak("Reimport Planning rules to read upgrade capacity.");}
   let mut remove=None;
   for (i,scanner) in self.scanners.iter_mut().enumerate(){ui.push_id(i,|ui|{
    scanner.range=scanner.range.min(capacity);
    ui.horizontal(|ui|{ui.label(format!("Scanner {}",i+1));if ui.small_button("Remove").clicked(){remove=Some(i);}});
    ui.horizontal(|ui|{for axis in 0..3{ui.label(["X","Y","Z"][axis]);self.dirty|=ui.add(egui::DragValue::new(&mut scanner.position[axis]).speed(1.)).changed();}});
    self.dirty|=crate::ui_polish::slider(ui, egui::Slider::new(&mut scanner.range,0..=capacity).text("Range upgrades"), 14).changed();
    self.dirty|=crate::ui_polish::slider(ui, egui::Slider::new(&mut scanner.speed,0..=capacity-scanner.range).text("Speed upgrades"), 14).changed();scanner.speed=scanner.speed.min(capacity-scanner.range);
    if let Some((range,seconds))=data.scan_rules(scanner.range,scanner.speed){ui.weak(format!("{range:.0} m range · {seconds:.0}s scan interval"));}
   });}
   if let Some(i)=remove{self.scanners.remove(i);self.dirty=true;}
   ui.label(format!("Expected in coverage: {}", (self.counts.0 as f64 + self.counts.1 + 1e-7).floor() as u64));
   ui.weak("Estimate only.").on_hover_text("Across all depths; actual scanning depends on loaded objects and scanner compatibility.");
  });
        egui::CollapsingHeader::new("Temperature").show(ui,|ui|{
   ui.checkbox(&mut self.temperature,"Temperature overlay")
       .on_hover_text("Estimated water temperature at this layer's terrain height. Local heat sources and Perlin variation are excluded.");
   crate::ui_polish::slider(ui, egui::Slider::new(&mut self.hour,0.0..=24.).text("Time of day"), 11);
   crate::ui_polish::slider(ui, egui::Slider::new(&mut self.opacity,0.1..=0.9).text("Opacity"), 7);
   if let Some(a)=data.temperature["noise_amplitude"].as_f64(){ui.weak(format!("±{:.1}°C local variation",a/2.));}
   if data.temperature["depth"].as_array().is_none_or(|v|v.is_empty()){ui.weak("Environment curves unavailable: showing biome baseline temperature.");}
   ui.horizontal(|ui|{ui.colored_label(Color32::from_rgb(35,95,230),"Cold");ui.label("0°C → 100°C");ui.colored_label(Color32::from_rgb(255,65,20),"Hot");});
  });
    }
    #[allow(clippy::too_many_arguments)] // render entry point mirroring caller state
    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        screen: impl Fn(f32, f32) -> Pos2,
        scale: f32,
        meta: &atlas_core::Metadata,
        map: &crate::maps::MapView,
        layer: usize,
        objects: &[atlas_core::Placement],
        slots: &[atlas_core::Slot],
    ) {
        let data = load(&crate::storage::data_dir(), ctx);
        if self.temperature {
            let key = format!(
                "{layer}:{}:{}:{}:{}:{}",
                map.heights.as_ptr() as usize,
                map.heights.len(),
                self.hour.to_bits(),
                self.opacity.to_bits(),
                Arc::as_ptr(&data) as usize
            );
            if key != self.texture_key {
                let n = 192;
                let mut pixels = Vec::with_capacity(n * n);
                let baselines: Vec<_> = map
                    .names
                    .iter()
                    .map(|name| data.base_temperature(name))
                    .collect();
                for row in 0..n {
                    for col in 0..n {
                        let x = col * meta.width / n;
                        let y = (n - 1 - row) * meta.height / n;
                        let index = y * meta.width + x;
                        let value = map
                            .regions
                            .get(index)
                            .and_then(|r| baselines.get(*r as usize))
                            .copied()
                            .flatten();
                        let height = map.heights.get(index).copied().unwrap_or(f32::NAN);
                        if !height.is_finite() || value.is_none() {
                            pixels.push(Color32::TRANSPARENT);
                            continue;
                        }
                        let t = data.adjusted_temperature(
                            value.unwrap(),
                            (-height).max(0.),
                            self.hour / 24.,
                        );
                        let a = (t / 100.).clamp(0., 1.);
                        pixels.push(Color32::from_rgba_unmultiplied(
                            (35. + 220. * a) as u8,
                            (95. + 100. * (1. - (2. * a - 1.).abs())) as u8,
                            (230. - 210. * a) as u8,
                            (255. * self.opacity) as u8,
                        ));
                    }
                }
                self.texture = Some(ctx.load_texture(
                    "Planning temperature",
                    egui::ColorImage::new([n, n], pixels),
                    egui::TextureOptions::LINEAR,
                ));
                self.texture_key = key;
            }
            if let Some(texture) = &self.texture {
                painter.image(
                    texture.id(),
                    Rect::from_min_max(
                        screen(meta.origin[0], meta.origin[2] + meta.world_size),
                        screen(meta.origin[0] + meta.world_size, meta.origin[2]),
                    ),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    Color32::WHITE,
                );
            }
        }
        if !self.enabled {
            return;
        }
        let scene = (
            objects.as_ptr() as usize,
            slots.as_ptr() as usize,
            Arc::as_ptr(&data) as usize,
        );
        if self.dirty || self.scene_key != scene {
            let covered = |p: [f32; 3]| {
                self.scanners.iter().any(|s| {
                    data.scan_rules(s.range, s.speed)
                        .is_some_and(|(r, _)| distance_squared(p, s.position) <= r * r)
                })
            };
            let matching: BTreeSet<_> = meta
                .types
                .iter()
                .enumerate()
                .filter(|(_, e)| e.tech == self.target)
                .map(|(i, _)| i)
                .collect();
            let candidates: BTreeMap<_, _> = meta
                .candidates
                .iter()
                .map(|(id, entries)| (id.parse::<u32>().unwrap_or(u32::MAX), entries.as_slice()))
                .collect();
            self.covered.clear();
            self.counts = (0, 0.);
            for object in objects {
                if matching.contains(&object.entity) && covered(object.position) {
                    self.counts.0 += 1;
                    if self.covered.len() < 5000 {
                        self.covered.push((object.position, false));
                    }
                }
            }
            for slot in slots {
                if !covered(slot.position) {
                    continue;
                }
                let expected = candidates
                    .get(&slot.biome)
                    .map(|entries| {
                        atlas_core::expected_candidates(entries, slot)
                            .into_iter()
                            .filter(|(c, _)| matching.contains(&c.entity))
                            .map(|(_, n)| n)
                            .sum::<f64>()
                    })
                    .unwrap_or(0.);
                if expected > 0. {
                    self.counts.1 += expected;
                    if self.covered.len() < 5000 {
                        self.covered.push((slot.position, true));
                    }
                }
            }
            self.scene_key = scene;
            self.dirty = false;
        }
        for scanner in &self.scanners {
            if let Some((r, _)) = data.scan_rules(scanner.range, scanner.speed) {
                let center = screen(scanner.position[0], scanner.position[2]);
                painter.circle_filled(
                    center,
                    r * scale,
                    Color32::from_rgba_unmultiplied(50, 200, 230, 18),
                );
                painter.circle_stroke(
                    center,
                    r * scale,
                    Stroke::new(1.5_f32, Color32::from_rgb(70, 210, 230)),
                );
                painter.circle_filled(center, 4., Color32::WHITE);
            }
        }
        for (p, slot) in &self.covered {
            painter.circle_filled(
                screen(p[0], p[2]),
                if *slot { 1.5 } else { 2.5 },
                if *slot {
                    Color32::LIGHT_YELLOW
                } else {
                    Color32::LIGHT_GREEN
                },
            );
        }
    }
}
pub fn distance_squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum()
}

#[derive(Clone, Debug)]
pub struct Forecast {
    pub stored: Vec<f32>,
    pub unmet: f32,
    pub generated: f32,
    pub used: f32,
    pub first_empty: Option<f32>,
}
/// Integrate energy in game seconds, clamping storage at each step. Solar uses
/// an explicit smooth daylight assumption, not an invented exact weather model.
#[allow(clippy::too_many_arguments)] // simulation inputs are independent scalars
pub fn forecast(
    base: f32,
    solar: f32,
    demand: f32,
    capacity: f32,
    initial: f32,
    start: f32,
    days: u32,
    day_seconds: f32,
    rise: f32,
    set: f32,
) -> Forecast {
    let steps = 240 * days as usize;
    let dt = day_seconds / 240.;
    let mut stored = (capacity * initial).clamp(0., capacity.max(0.));
    let mut out = Forecast {
        stored: vec![stored],
        unmet: 0.,
        generated: 0.,
        used: 0.,
        first_empty: None,
    };
    for step in 0..steps {
        let phase = (start + (step as f32 + 0.5) / 240.).rem_euclid(1.);
        let daylight = if phase > rise && phase < set && set > rise {
            (std::f32::consts::PI * (phase - rise) / (set - rise))
                .sin()
                .max(0.)
        } else {
            0.
        };
        let production = (base + solar * daylight).max(0.);
        let next = stored + (production - demand) * dt;
        out.generated += production * dt;
        out.used += demand * dt;
        if next < 0. {
            out.unmet -= next;
            if out.first_empty.is_none() {
                out.first_empty = Some(step as f32 * dt);
            }
        }
        stored = next.clamp(0., capacity.max(0.));
        out.stored.push(stored);
    }
    out
}
pub struct PowerSimulation {
    initial: f32,
    start: f32,
    days: u32,
}
impl Default for PowerSimulation {
    fn default() -> Self {
        Self {
            initial: 1.,
            start: 12.,
            days: 2,
        }
    }
}
impl PowerSimulation {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        data: &Data,
        networks: &[(
            String,
            crate::base_planner_energy::Summary,
            crate::base_planner_energy::Summary,
        )],
    ) {
        egui::CollapsingHeader::new("Day/night power simulation").show(ui,|ui|{
   let Some(seconds)=data.day["seconds"].as_f64().filter(|v|*v>0.) else{ui.weak("Import Planning rules in Import data.");return};
   let (Some(rise),Some(set))=(data.day["sunrise"].as_f64(),data.day["sunset"].as_f64()) else{ui.weak("Day/night timing unavailable.");return};
   crate::ui_polish::slider(ui, egui::Slider::new(&mut self.initial,0.0..=1.).text("Starting charge"), 15);crate::ui_polish::slider(ui, egui::Slider::new(&mut self.start,0.0..=24.).text("Start time"), 10);crate::ui_polish::slider(ui, egui::Slider::new(&mut self.days,1..=10).text("Game days"), 9);
   ui.weak("Estimate only.").on_hover_text("Smooth sunrise-to-sunset solar profile, constant loads, fuelled reactors; each disconnected base separately. Weather, lighting and charging order may change results.");
   for (name,dark,light) in networks{
    ui.strong(name);
    let result=forecast(dark.production,(light.production-dark.production).max(0.),dark.consumption,light.capacity,self.initial,self.start/24.,self.days,seconds as f32,rise as f32,set as f32);
    let max=light.capacity.max(1.);let (rect,_)=ui.allocate_exact_size(egui::vec2(ui.available_width(),90.),egui::Sense::hover());let painter=ui.painter_at(rect);
    painter.rect_filled(rect,3.,Color32::from_rgb(4,24,34));
    let points:Vec<_>=result.stored.iter().enumerate().map(|(i,v)|Pos2::new(rect.left()+rect.width()*i as f32/(result.stored.len()-1).max(1) as f32,rect.bottom()-rect.height()*(v/max))).collect();
    painter.add(egui::Shape::line(points,Stroke::new(1.5_f32,Color32::from_rgb(60,215,230))));
    ui.label(format!("Stored: {:.0} → {:.0} / {:.0} power",result.stored[0],result.stored.last().unwrap_or(&0.),light.capacity));
    if let Some(t)=result.first_empty{ui.colored_label(Color32::LIGHT_RED,format!("Insufficient power after {:.1} minutes of unpaused play · {:.0} unmet power",t/60.,result.unmet));}else{ui.colored_label(Color32::LIGHT_GREEN,"No power shortage in this forecast");}
    if !dark.unknown.is_empty()||!light.unknown.is_empty(){ui.colored_label(Color32::LIGHT_YELLOW,"Incomplete: some components have missing power rules.");}
   }
  });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn scanner_targets_alphabetical_and_searchable() {
        let names = [
            ("zinc", "Zinc"),
            ("titanium", "Titanium"),
            ("acid", "Acid mushroom"),
            ("titanium", "Titanium"),
            ("", ""),
        ];
        let name = |tech: &str| {
            names
                .iter()
                .find(|(t, _)| *t == tech)
                .map_or_else(|| tech.to_owned(), |(_, n)| (*n).to_owned())
        };
        let all = scanner_targets(names.iter().map(|(t, _)| *t), name, "");
        assert_eq!(
            all.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(),
            ["Acid mushroom", "Titanium", "Zinc"]
        );
        let found = scanner_targets(names.iter().map(|(t, _)| *t), name, "TITAN");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "titanium");
        assert!(scanner_targets(names.iter().map(|(t, _)| *t), name, "zzz").is_empty());
    }
    #[test]
    fn typed_imports_preserve_missing_rules_and_unknown_routes() {
        let data: Data = serde_json::from_value(serde_json::json!({
            "blueprints": {"Part": [{"kind": "future-route", "future_field": true}]},
            "scanner": {"range": null}
        }))
        .unwrap();
        assert_eq!(data.blueprints["Part"][0].kind, "future-route");
        assert!(data.blueprints["Part"][0].count.is_none());
        assert!(data.scan_rules(0, 0).is_none());
        assert!(
            serde_json::from_value::<Data>(serde_json::json!({"scanner":{"range":[1,2]}})).is_err()
        );
    }
    #[test]
    fn unlocks_scan_progress_and_temperature_follow_imported_rules() {
        let data:Data=serde_json::from_value(json!({"tech_ids":{"Part":7,"Fragment":9},"default_blueprints":["Free"],"scanner":{"range":[90,30,20],"interval":[2,12,3]},"temperature":{"biomes":{"cave":11,"cavehot":42},"depth":[{"time":0,"value":0,"inSlope":0,"outSlope":0},{"time":100,"value":10,"inSlope":0,"outSlope":0}]}})).unwrap();
        let save = json!({"known_tech":[7],"partial_scans":[{"tech":9,"unlocked":2}]});
        assert!(data.known(None, "Free"));
        assert!(!data.known(None, "Part"));
        assert!(data.known(Some(&save), "Part"));
        assert_eq!(data.scanned(Some(&save), "Fragment", "Part"), 2);
        assert_eq!(data.scan_rules(10, 10), Some((90., 2.)));
        assert_eq!(data.base_temperature("CaveHotTunnel"), Some(42.));
        assert_eq!(data.temperature("unknown", 0., 0.), None);
        assert_eq!(data.temperature("cave", 50., 0.), Some(16.));
        assert_eq!(distance_squared([0., -60., 0.], [0., 0., 0.]), 3600.);
    }
    #[test]
    fn inventory_deduplicates_and_respects_scopes() {
        let catalog=crate::crafting_model::Catalog::parse(r#"[{"id":"a","tech_type":"Ore","name":"Ore","category":"raw"},{"id":"old","tech_type":"Ore","name":"Old ore","category":"raw","legacy":true}]"#).unwrap();
        let save = json!({"inventory_items":[{"id":"1","tech":"Ore","scope":"player","owner":"Player"},{"id":"1","tech":"Ore","scope":"storage","owner":"Box"},{"id":"2","tech":"Ore","scope":"storage","owner":"Box"}]});
        let (stock, places) = inventory(&save, &catalog, true, true);
        assert_eq!(stock["a"], 2);
        assert_eq!(places["a"]["Box"], 1);
        assert_eq!(inventory(&save, &catalog, true, false).0["a"], 1);
    }
    #[test]
    fn simulation_clamps_storage_and_reports_night_shortages() {
        let charged = forecast(4., 0., 1., 20., 0., 0., 1, 100., 0.25, 0.75);
        assert_eq!(*charged.stored.last().unwrap(), 20.);
        assert_eq!(charged.unmet, 0.);
        let dark = forecast(0., 4., 1., 20., 0., 0., 1, 100., 0.25, 0.75);
        assert_eq!(dark.first_empty, Some(0.));
        assert!(dark.unmet > 0.);
        assert!(dark.stored.iter().all(|v| *v >= 0. && *v <= 20.));
        let independent = forecast(0., 0., 1., 20., 1., 0., 1, 100., 0.25, 0.75);
        assert!(independent.unmet > 79.);
    }
    #[test]
    fn planner_panels_render_without_game_data() {
        let ctx = egui::Context::default();
        let mut tools = Tools::default();
        let root = std::env::temp_dir().join("atlas-missing-planning-ui-fixture");
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(
                tools
                    .ui(ctx, &root, None, 0., ToolPage::Blueprints)
                    .is_none()
            );
        });
    }
    #[test]
    fn tool_pages_render_with_imported_rules() {
        let root = std::env::temp_dir().join(format!("atlas-planning-ui-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let rules = serde_json::json!({"schema_version":1,"tech_ids":{"Part":7},"blueprints":{"Part":[{"kind":"scan","tech":"Fragment","count":2,"seconds":3}]},"fuels":{"bioreactor":{"Fuel":100}},"reactor_rates":{"bioreactor":2},"day":{"seconds":100,"sunrise":0.25,"sunset":0.75}});
        std::fs::write(root.join("planning.json"), rules.to_string()).unwrap();
        let ctx = egui::Context::default();
        load_for_test(&root);
        let mut tools = Tools {
            selected: "Part".into(),
            ..Default::default()
        };
        let save = serde_json::json!({"known_tech":[]});
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            tools.ui(ctx, &root, Some(&save), 1., ToolPage::Blueprints);
        });
        tools.fuel_kind = "bioreactor".into();
        tools.fuel = "Fuel".into();
        tools.hours = 1.;
        tools.load = 1.;
        tools.reactors = 1;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            tools.ui(ctx, &root, None, 1., ToolPage::Fuel);
        });
        let data = load_for_test(&root);
        let mut power = PowerSimulation::default();
        let summary = crate::base_planner_energy::Summary {
            production: 2.,
            capacity: 100.,
            consumption: 1.,
            ..Default::default()
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                power.ui(
                    ui,
                    &data,
                    &[("Test base".into(), summary.clone(), summary.clone())],
                );
            });
        });
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn fuel_rounds_up_and_rejects_unknown_capacity() {
        assert_eq!(fuel_required(2., 1., 1000.), Some(8.));
        assert_eq!(fuel_required(0., 24., 1000.), Some(0.));
        assert_eq!(fuel_required(2., 1., 0.), None);
    }
}
