//! Atlas desktop application entry point and map screen.
//!
//! Screen-specific rendering lives in sibling modules. This module owns cross-tab
//! navigation and passes shared state (such as a save snapshot) to those screens.
// Use the GUI subsystem in packaged Windows builds; diagnostics remain in
// Atlas logs rather than a separate console window.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod resource_estimates;
mod process;
mod planning;
mod companion;
mod companion_data;
mod companion_model;
mod plan_dialog;
mod audio;
mod ui_polish;
mod aurora;
mod base_planner;
mod base_planner_collision;
mod base_planner_energy;
mod base_planner_rules;
mod crafting;
mod crafting_model;
mod data_manager;
mod encyclopedia;
mod estimates;
mod events;
mod filters;
mod identifiers;
mod map3d;
mod map_imports;
mod map_profile_view;
mod maps;
mod overlays;
mod saves;
mod setup;
mod status_bar;
mod storage;
mod structures;
mod terrain_colours;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2};
use std::collections::{BTreeMap, BTreeSet};
use atlas_core::*;
const GOLD: Color32 = Color32::from_rgb(255, 193, 87);
#[derive(Clone, Copy)]
enum Pick {
    Object(usize),
    Slot(usize),
    Site(usize),
    SaveObject(usize),
    SaveSlot(usize),
}
#[derive(serde::Serialize, serde::Deserialize)]
struct CustomPin {
    name: String,
    position: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    height: Option<f32>,
}
// Map state owns precomputed visibility/name indexes; avoid rescanning save records during each frame.
struct Atlas {
    planning: planning::MapTools,
    placing_site:bool,
    picked_site:Option<[f32;3]>,
    loaded_search: String,
    marker_scale: f32,
    names: identifiers::Names,
    save: Option<std::sync::Arc<serde_json::Value>>,
    save_player: bool,
    save_lifepod: bool,
    save_vehicles: bool,
    save_bases: bool,
    save_storage: bool,
    save_capsules: bool,
    selected_loaded_types: BTreeSet<String>,
    loaded_groups: BTreeMap<String, BTreeMap<String, (String, usize)>>,
    loaded_indices: BTreeMap<String, Vec<usize>>,
    save_regular_indices: Vec<usize>,
    save_entity_indices: Vec<Option<usize>>,
    save_marker_colors: Vec<Color32>,
    save_object_layers: Vec<usize>,
    save_slot_layers: Vec<usize>,
    loaded_name_mode: u8,
    locators_across_layers: bool,
    save_radiation: bool,
    save_slots: bool,
    pins: Vec<CustomPin>,
    placing_pin: bool,
    goto_marker: Option<[f32; 2]>,
    crater_outline: bool,
    crater_lines: Vec<[[f32; 2]; 2]>,
    cave_height: f32,
    cave_intervals: maps::CaveIntervals,
    batches: BTreeMap<[i32; 3], String>,
    meta: Metadata,
    map_biomes: Vec<u8>,
    map_data_root: std::path::PathBuf,
    objects: Vec<Placement>,
    slots: Vec<Slot>,
    maps: Vec<maps::MapView>,
    layer: usize,
    depth_view: bool,
    biome_map: bool,
    terrain_colours: bool,
    terrain_lod: bool,
    render_floating_island: bool,
    floating_island_bounds: Option<[f32; 4]>,
    alternate_surface: Option<maps::MapView>,
    surface_has_island: bool,
    only_current_layer: bool,
    biome_borders: bool,
    hover_tooltip: bool,
    hover_biome: Option<usize>,
    hover_highlight: Option<egui::TextureHandle>,
    group_list: bool,
    group_markers: bool,
    inspect_entity: Option<usize>,
    tech_info: serde_json::Value,
    highlight: Option<egui::TextureHandle>,
    object_layers: Vec<usize>,
    slot_layers: Vec<usize>,
    draw_objects: Vec<usize>,
    draw_slots: Vec<usize>,
    marker_grid: f32,
    inventory_layer: usize,
    start_texture: egui::TextureHandle,
    start_area: bool,
    object_renders_enabled: bool,
    alien_arches_enabled: bool,
    render_wrecks: bool,
    render_lifepods: bool,
    render_props: bool,
    object_textures: bool,
    alien_bases: bool,
    degasi_bases: bool,
    alien_base_textures: bool,
    degasi_base_textures: bool,
    base_models: structures::Models,
    aurora_visible: bool,
    aurora_exploded: bool,
    aurora_texture: bool,
    aurora_models: aurora::Projections,
    aurora_shape: Footprint,
    overlays: overlays::Overlays,
    lifepods: bool,
    selected_biome: Option<usize>,
    biome_inventory: Inventory,
    inventory_range: [f32; 2],
    groups: Vec<(Kind, String, Vec<usize>, usize, usize)>,
    object_counts: Vec<usize>,
    global_slot_counts: BTreeMap<(u32, u32), usize>,
    selected: BTreeSet<usize>,
    search: String,
    filters: filters::TypeFilters,
    left_open: bool,
    right_open: bool,
    small_caves: bool,
    biome_step: usize,
    cave_step: usize,
    placed: bool,
    spawn: bool,
    all_slots: bool,
    landmarks: bool,
    grid: bool,
    min_y: f32,
    max_y: f32,
    center: [f32; 2],
    zoom: f32,
    goto: [f32; 2],
    pick: Option<Pick>,
    visible_objects: Vec<usize>,
    visible_slots: Vec<usize>,
    dirty: bool,
    visited: BTreeSet<String>,
    status: String,
}
// A category match includes every type in it; IDs remain searchable in either naming mode.
fn loaded_matches(query: &str, category: &str, key: &str, name: &str) -> bool {
    query.is_empty()
        || [category, key, name]
            .iter()
            .any(|value| value.to_lowercase().contains(query))
}
fn saved_position(object: &serde_json::Value) -> [f32; 3] {
    std::array::from_fn(|i| object["position"][i].as_f64().unwrap_or_default() as f32)
}
/// Inventory rows belong to the selected owner, never a global fallback.
fn inventory_rows(ui: &mut egui::Ui, items: &[serde_json::Value]) {
    let mut counts = BTreeMap::<&str, usize>::new();
    for item in items {
        *counts
            .entry(item.as_str().unwrap_or("Unknown item"))
            .or_default() += 1;
    }
    if counts.is_empty() {
        ui.weak("Empty");
    }
    for (name, count) in counts {
        ui.label(format!("{name} ×{count}"));
    }
}
fn color(i: usize) -> Color32 {
    let palette = [
        [47, 118, 133],
        [45, 90, 74],
        [119, 93, 94],
        [85, 108, 144],
        [95, 83, 125],
        [75, 112, 173],
        [45, 99, 111],
        [109, 151, 161],
        [125, 65, 45],
        [67, 77, 88],
        [133, 110, 62],
        [13, 33, 48],
        [65, 105, 100],
        [151, 133, 96],
        [111, 49, 70],
        [96, 112, 106],
        [111, 111, 70],
        [83, 49, 73],
        [79, 95, 103],
    ];
    let c = palette[i % palette.len()];
    Color32::from_rgb(c[0], c[1], c[2])
}
fn kind_color(k: Kind) -> Color32 {
    match k {
        Kind::Geyser => Color32::from_rgb(90, 200, 255),
        Kind::ThermalVent => Color32::from_rgb(255, 140, 70),
        Kind::PDA => Color32::from_rgb(120, 200, 255),
        Kind::DataBox => Color32::from_rgb(255, 215, 110),
        Kind::TimeCapsule => Color32::from_rgb(120, 240, 225),
        Kind::Eggs => Color32::from_rgb(255, 210, 170),
        Kind::Tablets => Color32::from_rgb(195, 160, 255),
        Kind::Precursor => Color32::from_rgb(90, 255, 190),
        Kind::Terrain => Color32::from_rgb(150, 170, 180),
        Kind::Equipment => Color32::from_rgb(130, 175, 255),
        Kind::Food => Color32::from_rgb(235, 200, 130),
        Kind::Fauna => Color32::from_rgb(255, 140, 95),
        Kind::Flora => Color32::from_rgb(100, 235, 135),
        Kind::Material => Color32::from_rgb(80, 220, 255),
        Kind::Outcrop => Color32::from_rgb(255, 205, 80),
        Kind::Fragment => Color32::from_rgb(195, 140, 255),
        Kind::Base => Color32::from_rgb(245, 245, 245),
        Kind::Lifepod => Color32::from_rgb(255, 100, 170),
        Kind::LargeWreck => Color32::from_rgb(255, 180, 90),
        Kind::Wreck => Color32::from_rgb(240, 140, 85),
        Kind::Landmark => Color32::from_rgb(255, 100, 170),
        Kind::Other => Color32::from_rgb(190, 205, 215),
    }
}
fn landmark(e: &Entity) -> bool {
    let p = e.prefab.to_lowercase();
    [
        "wreck",
        "escapepod",
        "precursor",
        "aurora",
        "abandoned",
        "degas",
        "alien",
    ]
    .iter()
    .any(|s| p.contains(s))
}
fn state_path() -> Option<std::path::PathBuf> {
    Some(setup::app_dir().join("visited.json"))
}

#[derive(serde::Deserialize)]
struct Footprint {
    polygons: Vec<Vec<[f32; 2]>>,
    #[serde(default)]
    intact_polygons: Vec<Vec<[f32; 2]>>,
    #[serde(skip)]
    fill: std::sync::OnceLock<[Vec<[[f32; 2]; 3]>; 2]>,
}
impl Footprint {
    fn triangles(&self, exploded: bool) -> &[[[f32; 2]; 3]] {
        &self.fill.get_or_init(|| {
            [
                aurora::triangulate(if self.intact_polygons.is_empty() {
                    &self.polygons
                } else {
                    &self.intact_polygons
                }),
                aurora::triangulate(&self.polygons),
            ]
        })[usize::from(exploded)]
    }
}
struct ObjectRow {
    name: String,
    ids: Vec<usize>,
    placed: usize,
    slots: usize,
}
fn right_check(
    ui: &mut egui::Ui,
    label: &str,
    checked: &mut bool,
    color: Color32,
    inspected: bool,
) -> (bool, bool) {
    ui.horizontal(|ui| {
        let height = ui.spacing().interact_size.y;
        let width = (ui.available_width() - height - ui.spacing().item_spacing.x).max(0.0);
        let (label_rect, label_response) =
            ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
        ui.painter().with_clip_rect(label_rect).text(
            label_rect.left_center(),
            egui::Align2::LEFT_CENTER,
            label,
            egui::TextStyle::Body.resolve(ui.style()),
            if inspected { GOLD } else { color },
        );
        label_response.clone().on_hover_text(label);
        let checkbox = ui.checkbox(checked, "");
        #[cfg(test)]
        if ui.clip_rect().y_range().contains(checkbox.rect.center().y) {
            assert!(
                ui.clip_rect().x_range().contains(checkbox.rect.center().x),
                "Checkbox outside panel"
            );
        }
        (checkbox.changed(), label_response.clicked())
    })
    .inner
}
impl Atlas {
    fn from_context(ctx: &egui::Context) -> Self {
        let mut style = (*ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::from_rgb(9, 28, 43);
        style.visuals.override_text_color = None;
        style.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(220, 232, 239);
        style.visuals.weak_text_color = Some(Color32::from_rgb(144, 164, 176));
        style.visuals.weak_text_alpha = 0.8;
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        ctx.set_style(style);
        let meta: Metadata =
            serde_json::from_str(assets::text("metadata.json")).expect("Validated game metadata");
        let objects = placements(assets::bytes("objects.bin")).unwrap();
        let slots = slots(assets::bytes("slots.bin")).unwrap();
        let batch_list: Vec<CaveBatch> =
            serde_json::from_str(assets::text("cave-batches.json")).unwrap();
        let batches: BTreeMap<_, _> = batch_list.into_iter().map(|b| (b.batch, b.biome)).collect();
        let cave_intervals = maps::CaveIntervals::load();
        let mut maps = maps::load(ctx, &meta, &batches, &cave_intervals);
        let crater_lines = maps::crater_outline(&meta);
        maps.push(cave_intervals.view(ctx, &meta, &batches, -100.0));
        let pins = state_path()
            .and_then(|p| std::fs::read(p.with_file_name("markers.json")).ok())
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        let classify = |position, tag: Option<&str>| {
            let layer = classify_layer(&meta, &batches, position, tag);
            if layer == 1 && cave_intervals.small_group(&meta, position, tag).is_some() {
                7
            } else {
                layer
            }
        };
        let object_layers: Vec<_> = objects.iter().map(|p| classify(p.position, None)).collect();
        let slot_layers: Vec<_> = slots
            .iter()
            .map(|s| {
                classify(
                    s.position,
                    meta.slot_biomes
                        .get(&s.biome.to_string())
                        .map(String::as_str),
                )
            })
            .collect();
        let mask = assets::bytes("lifepod-start-mask.bin");
        let pixels = mask
            .iter()
            .map(|b| {
                if *b > 0 {
                    Color32::from_rgba_unmultiplied(255, 100, 170, 145)
                } else {
                    Color32::TRANSPARENT
                }
            })
            .collect();
        let start_texture = ctx.load_texture(
            "Lifepod valid starts",
            egui::ColorImage::new([512, 512], pixels),
            egui::TextureOptions::NEAREST,
        );
        let layer_objects: Vec<_> = objects
            .iter()
            .enumerate()
            .filter(|(i, _)| object_layers[*i] == 1)
            .map(|(_, p)| *p)
            .collect();
        let layer_slots: Vec<_> = slots
            .iter()
            .enumerate()
            .filter(|(i, _)| slot_layers[*i] == 1)
            .map(|(_, p)| *p)
            .collect();
        let biome_inventory = inventory_for_regions(
            &meta,
            &maps[1].regions,
            maps[1].names.len(),
            &layer_objects,
            &layer_slots,
            -2200.0,
            200.0,
        );
        let mut group: BTreeMap<(Kind, String), Vec<usize>> = BTreeMap::new();
        for (i, e) in meta.types.iter().enumerate() {
            group
                .entry((kind(e), display_name(e).to_owned()))
                .or_default()
                .push(i);
        }
        let mut counts = vec![0; meta.types.len()];
        for p in &objects {
            counts[p.entity] += 1;
        }
        let mut slot_counts: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for slot in &slots {
            if slot.density > 0.0 {
                *slot_counts.entry((slot.biome, slot.mask)).or_default() += 1;
            }
        }
        let groups = group
            .into_iter()
            .map(|((kind, name), ids)| {
                let n = ids.iter().map(|i| counts[*i]).sum();
                let possible = slot_counts
                    .iter()
                    .filter(|((biome, mask), _)| {
                        meta.candidates.get(&biome.to_string()).is_some_and(|cs| {
                            cs.iter()
                                .any(|c| ids.contains(&c.entity) && mask & (1 << c.slot) != 0)
                        })
                    })
                    .map(|(_, count)| count)
                    .sum();
                (kind, name, ids, n, possible)
            })
            .collect();
        let mut visited = state_path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        let mut overlays = overlays::Overlays::new(ctx, &meta, &batches);
        overlays.link_placements(&meta, &objects, &mut visited);
        Self {
            planning: Default::default(),
            placing_site:false,picked_site:None,
            names: identifiers::Names::load(),
            save: None,
            loaded_search: String::new(),
            marker_scale: 1.0,
            save_player: true,
            save_lifepod: true,
            save_vehicles: true,
            save_bases: true,
            save_storage: true,
            save_capsules: true,
            selected_loaded_types: BTreeSet::new(),
            loaded_groups: BTreeMap::new(),
            loaded_indices: BTreeMap::new(),
            save_regular_indices: Vec::new(),
            save_entity_indices: Vec::new(),
            save_marker_colors: Vec::new(),
            save_object_layers: Vec::new(),
            save_slot_layers: Vec::new(),
            loaded_name_mode: 0,
            locators_across_layers: true,
            save_radiation: true,
            save_slots: false,
            pins,
            placing_pin: false,
            goto_marker: None,
            crater_outline: false,
            crater_lines,
            cave_height: -100.0,
            cave_intervals,
            batches,
            map_biomes: assets::bytes("biomes.bin").to_vec(),
            map_data_root: assets::loaded_directory()
                .map(std::path::Path::to_path_buf)
                .unwrap_or_else(|| storage::data_dir()),
            meta,
            objects,
            slots,
            maps,
            layer: 1,
            depth_view: true,
            biome_map: true,
            terrain_colours: false,
            terrain_lod: true,
            render_floating_island: true,
            floating_island_bounds: None,
            alternate_surface: None,
            surface_has_island: true,
            only_current_layer: true,
            biome_borders: false,
            hover_tooltip: false,
            hover_biome: None,
            hover_highlight: None,
            group_list: true,
            group_markers: true,
            inspect_entity: None,
            tech_info: serde_json::from_str(assets::text("tech-info.json"))
                .expect("Game TechType information"),
            highlight: None,
            object_layers,
            slot_layers,
            draw_objects: Vec::new(),
            draw_slots: Vec::new(),
            marker_grid: 0.0,
            inventory_layer: 1,
            start_texture,
            start_area: false,
            object_renders_enabled: false,
            alien_arches_enabled: false,
            overlays,
            render_wrecks: false,
            render_lifepods: false,
            render_props: false,
            object_textures: false,
            alien_bases: false,
            degasi_bases: false,
            alien_base_textures: false,
            degasi_base_textures: false,
            base_models: Default::default(),
            aurora_visible: true,
            aurora_exploded: true,
            aurora_texture: false,
            aurora_models: Default::default(),
            aurora_shape: serde_json::from_str(assets::text("aurora-shape.json"))
                .expect("Game Aurora geometry"),
            lifepods: false,
            selected_biome: None,
            biome_inventory,
            inventory_range: [-2200.0, 200.0],
            groups,
            object_counts: counts,
            global_slot_counts: slot_counts,
            selected: BTreeSet::new(),
            search: String::new(),
            filters: filters::TypeFilters::load(),
            left_open: true,
            right_open: true,
            small_caves: false,
            biome_step: 1,
            cave_step: 0,
            placed: true,
            spawn: true,
            all_slots: false,
            landmarks: false,
            grid: false,
            min_y: -10000.0,
            max_y: 10000.0,
            center: [0.0, 0.0],
            zoom: 1.0,
            goto: [0.0, 0.0],
            pick: None,
            visible_objects: Vec::new(),
            visible_slots: Vec::new(),
            dirty: true,
            visited,
            status: String::new(),
        }
    }
    /// Rebuild the loaded-object index only when a new immutable snapshot arrives.
    // Rebuild save-derived indexes only when the snapshot or naming mode changes.
    fn set_save(&mut self, save: Option<std::sync::Arc<serde_json::Value>>) {
        let same_snapshot = match (&self.save, &save) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same_snapshot
            && self.loaded_name_mode
                == (self.names.show_techtype as u8 | (self.names.show_techtype_id as u8) << 1)
        {
            return;
        }
        let previous_folder = self.save.as_ref().and_then(|s| s["folder"].as_str());
        let next_folder = save.as_ref().and_then(|s| s["folder"].as_str());
        if save.is_none() || previous_folder != next_folder {
            self.selected_loaded_types.clear();
        }
        self.loaded_name_mode =
            self.names.show_techtype as u8 | (self.names.show_techtype_id as u8) << 1;
        self.loaded_groups.clear();
        self.loaded_indices.clear();
        self.save_regular_indices.clear();
        self.save_entity_indices.clear();
        self.save_marker_colors.clear();
        self.save_object_layers.clear();
        self.save_slot_layers.clear();
        // Class-ID lookup avoids a full prefab catalog scan for every saved object.
        let entities: BTreeMap<_, _> = self
            .meta
            .types
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.as_str(), i))
            .collect();
        if let Some(snapshot) = &save {
            for (i, object) in snapshot["map_objects"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                let layer = self.saved_layer(saved_position(object), None);
                self.save_object_layers.push(layer);
                let entity_index = entities
                    .get(object["class_id"].as_str().unwrap_or_default())
                    .copied();
                self.save_entity_indices.push(entity_index);
                let capsule = object["category"].as_str() == Some("Time capsule")
                    || object["object_kind"].as_str() == Some("Time capsule")
                    || entity_index.is_some_and(|i| kind(&self.meta.types[i]) == Kind::TimeCapsule);
                let fallback = match object["category"].as_str() {
                    Some("Lifepod") => Kind::Lifepod,
                    Some("Base / constructed" | "Storage") => Kind::Base,
                    Some("Vehicle") => Kind::Equipment,
                    Some("Time capsule") => Kind::TimeCapsule,
                    _ => Kind::Other,
                };
                self.save_marker_colors.push(kind_color(if capsule {
                    Kind::TimeCapsule
                } else {
                    entity_index
                        .map(|i| kind(&self.meta.types[i]))
                        .unwrap_or(fallback)
                }));
                if object["category"].as_str() != Some("Loaded Slots") && !capsule {
                    self.save_regular_indices.push(i);
                    continue;
                }
                let id = object["class_id"].as_str().unwrap_or_default();
                let entity = entity_index.map(|i| &self.meta.types[i]);
                let key = if capsule {
                    "tech:TimeCapsule".to_owned()
                } else {
                    entity
                        .filter(|e| !e.tech.is_empty() && e.tech != "None")
                        .map(|e| format!("tech:{}", e.tech))
                        .unwrap_or_else(|| format!("prefab:{id}"))
                };
                let category = if capsule {
                    Some(Kind::TimeCapsule.label())
                } else {
                    entity.map(|e| kind(e).label())
                }
                .unwrap_or("Other")
                .to_owned();
                let label = entity.map(|e| self.names.label(e)).unwrap_or_else(|| {
                    object["name"]
                        .as_str()
                        .unwrap_or("Unknown prefab")
                        .to_owned()
                });
                self.loaded_groups
                    .entry(category)
                    .or_default()
                    .entry(key.clone())
                    .or_insert((label, 0))
                    .1 += 1;
                self.loaded_indices.entry(key).or_default().push(i);
            }
        }
        if let Some(snapshot) = &save {
            for slot in snapshot["slots"].as_array().into_iter().flatten() {
                let tag = slot["biome"]
                    .as_u64()
                    .and_then(|biome| self.meta.slot_biomes.get(&biome.to_string()));
                let layer = self.saved_layer(saved_position(slot), tag.map(String::as_str));
                self.save_slot_layers.push(layer);
            }
        }
        if !same_snapshot {
            self.pick = None;
        }
        self.save = save;
    }
    fn saved_layer(&self, position: [f32; 3], tag: Option<&str>) -> usize {
        let layer = classify_layer(&self.meta, &self.batches, position, tag);
        if layer == 1
            && self
                .cave_intervals
                .small_group(&self.meta, position, tag)
                .is_some()
        {
            7
        } else {
            layer
        }
    }
    fn saved_kind_enabled(&self, kind: &str) -> bool {
        match kind {
            "Player" => self.save_player,
            "Lifepod" => self.save_lifepod,
            "Vehicle" => self.save_vehicles,
            "Base / constructed" => self.save_bases,
            "Storage" => self.save_storage,
            "Time capsule" => self.save_capsules,
            _ => true,
        }
    }
    // Apply depth/layer rules consistently to saved objects and authored placements.
    fn saved_position_visible(&self, position: [f32; 3], layer: usize, kind: &str) -> bool {
        position[1] >= self.min_y
            && position[1] <= self.max_y
            && ((self.locators_across_layers && matches!(kind, "Player" | "Vehicle"))
                || self.in_layer(position, layer, None))
    }
    fn reset_map_selection(&mut self) {
        self.dirty = true;
        self.inventory_layer = usize::MAX;
        self.selected_biome = None;
        self.highlight = None;
        self.hover_biome = None;
        self.hover_highlight = None;
        self.pick = None;
    }
    /// Locate the southwest landmass from imported terrain, rather than clipping
    /// the Mountain Island or the seafloor beneath the Floating Island.
    fn update_floating_island_depth(&mut self, ctx: &egui::Context) {
        if self.surface_has_island == self.render_floating_island {
            return;
        }
        self.update_floating_island_bounds();
        if self.alternate_surface.is_none() {
            if let Some(bounds) = self.floating_island_bounds {
                self.alternate_surface = Some(maps::without_floating_island(
                    ctx,
                    &self.meta,
                    &self.maps[1],
                    &self.cave_intervals,
                    bounds,
                ));
            }
        }
        if let Some(alternate) = &mut self.alternate_surface {
            std::mem::swap(&mut self.maps[1], alternate);
            self.surface_has_island = self.render_floating_island;
        }
    }

    fn update_floating_island_bounds(&mut self) {
        if self.floating_island_bounds.is_some() {
            return;
        }
        let step = self.meta.world_size / self.meta.width as f32;
        let mut bounds = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for (i, height) in self.maps[0].heights.iter().enumerate() {
            if !height.is_finite() || *height < 0.0 {
                continue;
            }
            let x = self.meta.origin[0] + (i % self.meta.width) as f32 * step;
            let z = self.meta.origin[2]
                + (i / self.meta.width) as f32 * self.meta.world_size / self.meta.height as f32;
            if x < 0.0 && z < 0.0 {
                bounds[0] = bounds[0].min(x - 32.0);
                bounds[1] = bounds[1].min(z - 32.0);
                bounds[2] = bounds[2].max(x + step + 32.0);
                bounds[3] = bounds[3].max(z + step + 32.0);
            }
        }
        self.floating_island_bounds = Some(bounds);
    }

    fn in_layer(&self, position: [f32; 3], layer: usize, slot_tag: Option<&str>) -> bool {
        if !self.only_current_layer {
            return true;
        }
        if self.layer == 6 {
            self.cave_intervals
                .contains(&self.meta, position, self.cave_height)
        } else if self.layer == 7 {
            self.cave_intervals.contains_small(
                &self.meta,
                &self.batches,
                position,
                self.cave_step,
                slot_tag,
            )
        } else {
            self.layer == layer || self.layer == 1 && layer == 0
        }
    }
    // Recompute filtered visibility after selection, layer, or capability changes.
    fn refresh(&mut self) {
        if self.inventory_range != [self.min_y, self.max_y] || self.inventory_layer != self.layer {
            let objects: Vec<_> = self
                .objects
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    self.in_layer(self.objects[*i].position, self.object_layers[*i], None)
                })
                .map(|(_, p)| *p)
                .collect();
            let slots: Vec<_> = self
                .slots
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    self.in_layer(
                        self.slots[*i].position,
                        self.slot_layers[*i],
                        self.meta
                            .slot_biomes
                            .get(&self.slots[*i].biome.to_string())
                            .map(String::as_str),
                    )
                })
                .map(|(_, p)| *p)
                .collect();
            let map = &self.maps[self.layer];
            self.biome_inventory = inventory_for_regions_matching(
                &self.meta,
                &map.regions,
                map.names.len(),
                &objects,
                &slots,
                [self.min_y, self.max_y],
                |i| self.filters.matches(&self.meta.types[i]),
            );
            self.inventory_range = [self.min_y, self.max_y];
            self.inventory_layer = self.layer;
        }
        let depth = |p: [f32; 3]| p[1] >= self.min_y && p[1] <= self.max_y;
        self.overlays.select_prefabs(
            self.selected
                .iter()
                .filter(|&&i| self.placed && self.filters.matches(&self.meta.types[i]))
                .map(|&i| self.meta.types[i].prefab.clone())
                .collect(),
        );
        self.visible_objects = self
            .objects
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                self.in_layer(self.objects[*i].position, self.object_layers[*i], None)
                    && depth(p.position)
                    && ((self.placed
                        && self.selected.contains(&p.entity)
                        && self.filters.matches(&self.meta.types[p.entity]))
                        || (self.landmarks && landmark(&self.meta.types[p.entity]))
                        || (self.lifepods
                            && self.meta.types[p.entity].prefab.contains("/EscapePod_")))
            })
            .map(|(i, _)| i)
            .collect();
        let candidates: BTreeMap<u32, Vec<&Candidate>> = self
            .meta
            .candidates
            .iter()
            .filter_map(|(k, v)| {
                Some((
                    k.parse().ok()?,
                    v.iter()
                        .filter(|c| {
                            self.selected.contains(&c.entity)
                                && self.filters.matches(&self.meta.types[c.entity])
                        })
                        .collect(),
                ))
            })
            .collect();
        self.visible_slots = if self.spawn {
            self.slots
                .iter()
                .enumerate()
                .filter(|(i, s)| {
                    self.in_layer(
                        self.slots[*i].position,
                        self.slot_layers[*i],
                        self.meta
                            .slot_biomes
                            .get(&self.slots[*i].biome.to_string())
                            .map(String::as_str),
                    ) && depth(s.position)
                        && (self.all_slots
                            || candidates
                                .get(&s.biome)
                                .is_some_and(|v| v.iter().any(|c| eligible(c, s))))
                })
                .map(|(i, _)| i)
                .collect()
        } else {
            Vec::new()
        };
        self.marker_grid = 0.0;
        self.dirty = false;
    }
    // Quantized world-space cells keep dense marker clouds stable across small zoom changes.
    fn rebuild_markers(&mut self, scale: f32) {
        let cell_size = 2.0_f32.powf((5.0 / scale).log2().ceil()).max(0.25);
        if cell_size == self.marker_grid {
            return;
        }
        if !self.group_markers {
            self.draw_objects = self.visible_objects.clone();
            self.draw_slots = self.visible_slots.clone();
            self.marker_grid = cell_size;
            return;
        }
        self.draw_objects = stable_markers(
            &self.visible_objects,
            |i| self.objects[i].position,
            cell_size,
        );
        self.draw_slots =
            stable_markers(&self.visible_slots, |i| self.slots[i].position, cell_size);
        self.marker_grid = cell_size;
    }
    fn select_biome(&mut self, ctx: &egui::Context, region: Option<usize>) {
        self.selected_biome = region;
        self.highlight = self.highlight_texture(ctx, region, 55);
    }
    fn highlight_texture(
        &self,
        ctx: &egui::Context,
        region: Option<usize>,
        alpha: u8,
    ) -> Option<egui::TextureHandle> {
        region.map(|selected| {
            let map = &self.maps[self.layer];
            let pixels = (0..self.meta.height)
                .rev()
                .flat_map(|y| {
                    (0..self.meta.width).map(move |x| {
                        if map.regions[y * self.meta.width + x] as usize == selected {
                            Color32::from_rgba_unmultiplied(255, 240, 150, alpha)
                        } else {
                            Color32::TRANSPARENT
                        }
                    })
                })
                .collect();
            ctx.load_texture(
                format!("Biome highlight {alpha}"),
                egui::ColorImage::new([self.meta.width, self.meta.height], pixels),
                egui::TextureOptions::LINEAR,
            )
        })
    }
    fn filtered_row(&self, name: &str, ids: &[usize], placed: usize, slots: usize) -> ObjectRow {
        let matching: Vec<_> = ids
            .iter()
            .copied()
            .filter(|i| self.filters.matches(&self.meta.types[*i]))
            .collect();
        let (placed, slots) = if matching.len() == ids.len() {
            (placed, slots)
        } else {
            let placed = matching.iter().map(|i| self.object_counts[*i]).sum();
            let slots = self
                .global_slot_counts
                .iter()
                .filter(|((biome, mask), _)| {
                    self.meta
                        .candidates
                        .get(&biome.to_string())
                        .is_some_and(|cs| {
                            cs.iter()
                                .any(|c| matching.contains(&c.entity) && mask & (1 << c.slot) != 0)
                        })
                })
                .map(|(_, count)| count)
                .sum();
            (placed, slots)
        };
        ObjectRow {
            name: name.into(),
            ids: matching,
            placed,
            slots,
        }
    }
    fn list_row(&mut self, ui: &mut egui::Ui, row: &ObjectRow) {
        let mut enabled = row.ids.iter().all(|i| self.selected.contains(i));
        let (changed, clicked) = right_check(
            ui,
            &format!(
                "{} ({}/{})",
                self.names
                    .row(&row.name, row.ids.iter().map(|i| &self.meta.types[*i])),
                row.placed,
                row.slots
            ),
            &mut enabled,
            Color32::LIGHT_GRAY,
            self.inspect_entity.is_some_and(|i| row.ids.contains(&i)),
        );
        if clicked || changed {
            self.inspect_entity = row.ids.first().copied();
        }
        if changed {
            for i in &row.ids {
                if enabled {
                    self.selected.insert(*i);
                } else {
                    self.selected.remove(i);
                }
            }
            self.dirty = true;
        }
    }
    fn category_rows(
        &mut self,
        ui: &mut egui::Ui,
        category: Kind,
        rows: &[ObjectRow],
        ids: &BTreeSet<usize>,
        scope: &str,
        open: bool,
    ) {
        if !self.group_list {
            for row in rows {
                self.list_row(ui, row);
            }
            return;
        }
        let mut selected = ids.iter().all(|i| self.selected.contains(i));
        let state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            ui.make_persistent_id((scope, category)),
            open,
        );

        let mut clicked = false;
        let mut header = state.show_header(ui, |ui| {
            let result = right_check(
                ui,
                category.label(),
                &mut selected,
                kind_color(category),
                false,
            );
            clicked = result.1;
            if result.0 {
                for i in ids {
                    if selected {
                        self.selected.insert(*i);
                    } else {
                        self.selected.remove(i);
                    }
                }
                self.dirty = true;
            }
        });
        if clicked {
            header.toggle();
        }
        header.body(|ui| {
            for row in rows {
                self.list_row(ui, row);
            }
        });
    }
    fn filter_panel(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Type filters")
            .id_salt("type_filters")
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Match any selected type. None selected shows all.").small().weak());
                if ui.button("Clear filters").clicked() {
                    self.filters.selected.clear();
                    self.dirty = true;
                    self.inventory_layer = usize::MAX;
                }
                egui::ScrollArea::vertical()
                    .id_salt("filter_options")
                    .max_height(230.0)
                    .show(ui, |ui| {
                        for (key, label) in filters::TypeFilters::options() {
                            let mut checked = self.filters.selected.contains(key);
                            let help = match key {
                                "Item" => "An enabled root Pickupable component exists; scripts may currently prevent pickup.",
                                "Pickupable" => "The enabled root Pickupable component starts with isPickupable set to true.",
                                "Scannable" => "Has a matching entry in the game's scanner table. Unknown TechTypes are omitted.",
                                "Interactive" => "Has an enabled component implementing the game's hand interaction interface.",
                                "Scenery" | "Technical" => "Browsing classification from the game's prefab paths and extracted components.",
                                _ => "Match this type in the object browser and biome inventory.",
                            };
                            if ui.checkbox(&mut checked, label).on_hover_text(help).changed() {
                                if checked {
                                    self.filters.selected.insert(key.into());
                                } else {
                                    self.filters.selected.remove(key);
                                }
                                self.dirty = true;
                                self.inventory_layer = usize::MAX;
                            }
                        }
                    });
            });
    }
    fn biome_panel(&mut self, ui: &mut egui::Ui) {
        let Some(b) = self.selected_biome else {
            ui.weak("Click a biome");
            return;
        };
        ui.colored_label(color(b), &self.maps[self.layer].names[b]);
        let mut categories: Vec<_> = self.biome_inventory[b]
            .iter()
            .map(|(kind, entries)| {
                (
                    *kind,
                    entries
                        .iter()
                        .filter(|(_, row)| {
                            row.entities
                                .iter()
                                .any(|i| self.filters.matches(&self.meta.types[*i]))
                        })
                        .map(|(name, row)| ObjectRow {
                            name: name.clone(),
                            ids: row
                                .entities
                                .iter()
                                .copied()
                                .filter(|i| self.filters.matches(&self.meta.types[*i]))
                                .collect(),
                            placed: row.placements,
                            slots: row.slots,
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        categories.sort_by_key(|(kind, _)| Kind::ALL.iter().position(|k| k == kind));
        egui::ScrollArea::vertical()
            .id_salt("biome_inventory")
            .max_height(340.0)
            .show(ui, |ui| {
                for (kind, rows) in categories {
                    if rows.is_empty() {
                        continue;
                    }
                    let ids = rows.iter().flat_map(|r| r.ids.iter().copied()).collect();
                    self.category_rows(ui, kind, &rows, &ids, "biome", kind != Kind::Other);
                }
            });
    }
    fn site_name(&self, site: &overlays::Site) -> String {
        if (self.names.show_techtype || self.names.show_techtype_id)
            && let Some(entity) = self.meta.types.iter().find(|e| e.prefab == site.prefab)
        {
            self.names.label(entity)
        } else {
            site.name.clone()
        }
    }
    fn tech_panel(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Technical details")
            .default_open(false)
            .show(ui, |ui| {
                if self.inspect_entity.is_none()
                    && let Some(Pick::Site(i)) = self.pick
                {
                    let site = &self.overlays.sites[i];
                    ui.strong(self.site_name(site));
                    for (key, value) in &site.properties {
                        ui.label(format!("{key}: {value}"));
                    }
                    if self.names.show_paths {ui.collapsing("Prefab", |ui| {
                        ui.label(egui::RichText::new(&site.prefab).small().weak());
                    });}
                    return;
                }
                let inspected = match self.pick {
                    Some(Pick::SaveObject(i)) => self.save_entity_indices.get(i).copied().flatten(),
                    Some(Pick::SaveSlot(_)) => None,
                    _ => self.inspect_entity,
                };
                let Some(i) = inspected else {
                    ui.weak("Choose an object");
                    return;
                };
                let variants: Vec<_> = self
                    .groups
                    .iter()
                    .find(|(_, _, ids, _, _)| ids.contains(&i))
                    .map(|(_, _, ids, _, _)| ids.clone())
                    .unwrap_or_else(|| vec![i]);
                let mut chosen = i;
                if variants.len() > 1 {
                    egui::ComboBox::from_id_salt("prefab_variant")
                        .selected_text("Prefab variant")
                        .show_ui(ui, |ui| {
                            for (number,id) in variants.iter().enumerate() {
                                ui.selectable_value(
                                    &mut chosen,
                                    *id,
                                    if self.names.show_prefab {self.meta.types[*id].prefab.rsplit('/').next().unwrap_or(&self.meta.types[*id].prefab).to_owned()} else {format!("Variant {}",number+1)},
                                );
                            }
                        });
                    self.inspect_entity = Some(chosen);
                }
                let e = &self.meta.types[chosen];
                ui.strong(self.names.label(e));
                ui.label(format!("Pickupable: {}", self.filters.pickupable(e))).on_hover_text("Serialized enabled root Pickupable default. Scripts, containment and inventory room can change whether pickup succeeds. Not extracted means prefab coverage is missing.");
                let tech = self.names.tech_name(e).unwrap_or(&e.tech);
                if !tech.is_empty() && (self.names.show_techtype || self.names.show_techtype_id) { ui.label(format!("TechType: {}", self.names.label(e))); }
                let mut properties = BTreeMap::new();
                for key in [
                    self.tech_info["by_tech"].get(tech),
                    self.tech_info["by_entity"].get(&e.id),
                ]
                .into_iter()
                .flatten()
                {
                    if let Some(values) = key.as_object() {
                        for (key, value) in values {
                            let display=identifiers::DisplayOptions {tech_name:self.names.show_techtype,tech_id:self.names.show_techtype_id,prefab_info:self.names.show_prefab,file_paths:self.names.show_paths};
                            if !display.allows_field(key,value.as_str().unwrap_or("")) {continue;}
                            if value.as_str().is_none_or(|value|!value.trim().is_empty()) { properties.insert(key, value); }
                        }
                    }
                }
                if properties.is_empty() {
                    ui.weak("No additional extracted properties");
                }
                egui::Grid::new("tech_properties")
                    .num_columns(2)
                    .max_col_width(ui.available_width() * 0.47)
                    .striped(true)
                    .show(ui, |ui| {
                        for (key, value) in properties {
                            let label = if key.contains("WaterParkCreatureData · ") {
                                key.split(" · ").last().unwrap_or(key).to_string()
                            } else {
                                key.replace("FleeOnDamage · ", "Escape · ").replace(
                                    "DropTool · Bleeder damage",
                                    "Damage to attached bleeders",
                                )
                            };
                            ui.label(label).on_hover_text(key);
                            if let Some(text) = value.as_str() {
                                ui.label(text);
                            } else {
                                ui.label(value.to_string());
                            }
                            ui.end_row();
                        }
                    });
                if let Some(site) = self.overlays.sites.iter().find(|site| site.prefab == e.prefab) {
                    for (key, value) in &site.properties { ui.label(format!("{key}: {value}")); }
                }
                if self.names.show_prefab || self.names.show_paths {ui.collapsing("Prefab",|ui| {
                    if self.names.show_paths {ui.label(egui::RichText::new(&e.prefab).small().weak());}
                    if self.names.show_prefab {ui.label(egui::RichText::new(&e.id).small().weak());}
                });}
            });
    }

    // Dispatch by the picked source so inventories and properties stay with their actual owner.
    fn details(&mut self, ui: &mut egui::Ui) {
        if let Some(Pick::Site(i)) = self.pick {
            let site = &self.overlays.sites[i];
            ui.heading(self.site_name(site));
            let [x, y, z] = site.position_xyz;
            crate::ui_polish::coordinates(ui,[x,y,z]);
            let key = site.visit_key();
            let mut seen = self.visited.contains(&key);
            if ui.checkbox(&mut seen, "Visited / collected").changed() {
                if seen {
                    self.visited.insert(key);
                } else {
                    self.visited.remove(&key);
                }
            }
            if ui.button("Copy coordinates").clicked() {
                ui.ctx().copy_text(format!("{x:.1} {y:.1} {z:.1}"));
            }
            if self.names.show_paths {
                ui.collapsing("Game source", |ui| {
                    ui.label(egui::RichText::new(&site.source).small().weak());
                    ui.label(egui::RichText::new(&site.prefab).small().weak());
                });
            }
            return;
        }

        if let Some(Pick::SaveObject(i)) = self.pick
            && let Some(save) = &self.save
            && let Some(object) = save["map_objects"].as_array().and_then(|v| v.get(i))
        {
            let entity = self
                .save_entity_indices
                .get(i)
                .copied()
                .flatten()
                .map(|index| &self.meta.types[index]);
            let raw_name = object["name"].as_str().unwrap_or_default();
            let title = entity
                .map(|entity| self.names.label(entity))
                .unwrap_or_else(|| {
                    if raw_name.is_empty()
                        || raw_name == object["class_id"].as_str().unwrap_or_default()
                    {
                        "Unidentified saved object".to_owned()
                    } else {
                        raw_name.to_owned()
                    }
                });
            ui.heading(&title);
            if object["category"].as_str() != Some("Loaded Slots")
                && !object["category"]
                    .as_str()
                    .unwrap_or_default()
                    .eq_ignore_ascii_case(&title)
            {
                ui.label(object["category"].as_str().unwrap_or("Saved object"));
            }
            let p = &object["position"];
            crate::ui_polish::coordinates(ui,[p[0].as_f64().unwrap_or_default() as f32,p[1].as_f64().unwrap_or_default() as f32,p[2].as_f64().unwrap_or_default() as f32]);
            if object["category"].as_str() == Some("Player") {
                if let Some(condition) = save["condition"].as_object() {
                    ui.strong("Condition");
                    for (name, value) in condition {
                        if let Some(value) = value.as_f64() {
                            ui.label(format!("{name}: {value:.1}"));
                        }
                    }
                }
                for (key, title) in [
                    ("Player", "Player inventory"),
                    ("Equipment", "Equipment"),
                    ("Pending", "Pending items"),
                ] {
                    if let Some(items) = save["inventories"][key].as_array() {
                        ui.strong(title);
                        inventory_rows(ui, items);
                    }
                }
            } else if let Some(items) = object["inventory"].as_array()
                && (!items.is_empty()
                    || object["category"].as_str() == Some("Storage")
                    || object["object_kind"].as_str() == Some("Storage"))
            {
                ui.strong("Inventory");
                if matches!(
                    object["inventory_status"].as_str(),
                    Some("unknown" | "partial")
                ) {
                    ui.label("Contents not fully available in this snapshot");
                }
                if !items.is_empty() || object["inventory_status"].as_str() != Some("unknown") {
                    inventory_rows(ui, items);
                }
            }
            if self.names.show_prefab {
                ui.collapsing("Game identifiers", |ui| {
                    if let Some(id) = object["id"].as_str() {
                        ui.label(format!("Object ID: {id}"));
                    }
                    if let Some(id) = object["class_id"].as_str() {
                        ui.label(format!("Prefab ID: {id}"));
                    }
                });
            }
            return;
        }
        if let Some(Pick::SaveSlot(i)) = self.pick
            && let Some(slot) = self
                .save
                .as_ref()
                .and_then(|v| v["slots"].as_array())
                .and_then(|v| v.get(i))
        {
            ui.heading("Loaded possible slot");
            ui.label(format!(
                "Slot type {} · biome {}",
                slot["slot_type"], slot["biome"]
            ));
            return;
        }
        let Some(pick) = self.pick else {
            ui.label("Click a marker to inspect its coordinates and source.");
            return;
        };
        let (pos, source, key) = match pick {
            Pick::Site(_) | Pick::SaveObject(_) | Pick::SaveSlot(_) => {
                unreachable!("Saved marker details handled above")
            }
            Pick::Object(i) => {
                let p = self.objects[i];
                ui.heading(self.names.label(&self.meta.types[p.entity]));
                crate::ui_polish::badge(ui,"Placed object",crate::ui_polish::MUTED);
                if self.names.show_paths {
                    ui.label(
                        egui::RichText::new(&self.meta.types[p.entity].prefab)
                            .small()
                            .weak(),
                    );
                }
                (p.position, p.source, format!("object:{i}"))
            }
            Pick::Slot(i) => {
                let s = self.slots[i];
                ui.heading("Possible spawn slot");
                ui.label(
                    self.meta
                        .slot_biomes
                        .get(&s.biome.to_string())
                        .cloned()
                        .unwrap_or_else(|| s.biome.to_string()),
                );
                ui.label(format!(
                    "Allowed types: {} · Density {:.3}",
                    ["Small", "Medium", "Large", "Tall", "Creature"]
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| s.mask & (1 << i) != 0)
                        .map(|(_, n)| *n)
                        .collect::<Vec<_>>()
                        .join(", "),
                    s.density
                ));
                (s.position, s.source, format!("slot:{i}"))
            }
        };
        crate::ui_polish::coordinates(ui,pos);
        let mut seen = self.visited.contains(&key);
        if ui.checkbox(&mut seen, "Visited / collected").changed() {
            if seen {
                self.visited.insert(key);
            } else {
                self.visited.remove(&key);
            }
        }
        if ui.button("Copy coordinates").clicked() {
            ui.ctx()
                .copy_text(format!("{:.1} {:.1} {:.1}", pos[0], pos[1], pos[2]));
        }
        if self.names.show_paths {
            ui.collapsing("Game source", |ui| {
                ui.label(
                    egui::RichText::new(format!("Build18/{}", self.meta.sources[source]))
                        .small()
                        .weak(),
                );
            });
        }
        if let Pick::Slot(i) = pick {
            let s = self.slots[i];
            ui.separator();
            ui.label(RichText::new("Possible contents").strong().color(GOLD));
            ui.label(egui::RichText::new("Weights below are source weight ÷ slot density, before normalization and player-progress restrictions. These are possibilities, not guaranteed objects.").small().weak());
            if let Some(candidates) = self.meta.candidates.get(&s.biome.to_string()) {
                for c in candidates.iter().filter(|c| eligible(c, &s)) {
                    if ui
                        .selectable_label(
                            self.inspect_entity == Some(c.entity),
                            format!(
                                "{} ×{} · weight {:.4}",
                                self.names.label(&self.meta.types[c.entity]),
                                c.count,
                                c.weight / s.density
                            ),
                        )
                        .clicked()
                    {
                        self.inspect_entity = Some(c.entity);
                    }
                }
            }
        }
    }
}
impl eframe::App for Atlas {
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if let Some(path) = state_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(bytes) = serde_json::to_vec_pretty(&self.pins) {
                let _ = std::fs::write(path.with_file_name("markers.json"), bytes);
            }
        }
        if let Some(path) = state_path()
            && let Some(parent) = path.parent()
            && std::fs::create_dir_all(parent).is_ok()
            && let Ok(bytes) = serde_json::to_vec(&self.visited)
        {
            let _ = std::fs::write(path, bytes);
        }
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.interface(ctx);
    }
}
impl Atlas {
    fn interface(&mut self, ctx: &egui::Context) {
        self.interface_shared(ctx, None);
    }
    /// Both map views own the same controls and inspection state.
    fn interface_shared(
        &mut self,
        ctx: &egui::Context,
        view: Option<(&mut map3d::Viewer, &eframe::Frame)>,
    ) -> bool {
        self.interface_maps(ctx, view, None)
    }
    fn interface_maps(
        &mut self,
        ctx: &egui::Context,
        mut view: Option<(&mut map3d::Viewer, &eframe::Frame)>,
        mut terrain_view: Option<(&mut map3d::Viewer, &eframe::Frame)>,
    ) -> bool {
        if self.aurora_visible && self.aurora_texture && self.layer <= 1 {
            self.aurora_models.ensure(ctx, self.aurora_exploded);
        }
        if self.alien_bases
            || self.degasi_bases
            || self.render_wrecks
            || self.render_lifepods
            || self.render_props
        {
            self.base_models.poll(ctx);
            let ids: Vec<_> = self
                .base_models
                .records()
                .iter()
                .filter(|r| r.visible(self) && r.textured(self))
                .map(|r| r.id.clone())
                .collect();
            self.base_models.ensure_images(ctx, &ids);
        }
        egui::TopBottomPanel::top("panel_toggles").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10., 7.);
                ui.add_space(4.);
                ui.toggle_value(&mut self.left_open, "Explore panel");
                ui.toggle_value(&mut self.right_open, "Information panel");
                if self.placing_site{ui.colored_label(GOLD,"Choose a base site on the map");if ui.button("Cancel").clicked(){self.placing_site=false;}}
                if ui.button("Fit map").clicked() {
                    self.center = [0.0, 0.0];
                    self.zoom = 1.0;
                    if let Some((viewer, _)) = view.as_mut() {
                        viewer.reset();
                    }
                }
            });
        });
        egui::SidePanel::left("controls")
            .default_width(310.0)
            .width_range(270.0..=440.0)
            .show_animated(ctx, self.left_open, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("controls_scroll")
                    .show(ui, |ui| {
                        ui.collapsing("Markers", |ui| {
                            ui.toggle_value(&mut self.placing_pin, "Place marker on map");
                            let mut remove = None;
                            for (index, pin) in self.pins.iter_mut().enumerate() {
                                ui.push_id(index, |ui| {
                                    ui.text_edit_singleline(&mut pin.name);
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::DragValue::new(&mut pin.position[0]).prefix("X "),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut pin.position[1]).prefix("Z "),
                                        );
                                        if let Some(y)=pin.height.as_mut(){ui.add(egui::DragValue::new(y).prefix("Y "));}
                                    });
                                    ui.horizontal(|ui| {
                                        if ui.button("Show").clicked() {
                                            self.center = pin.position;
                                            self.zoom = 5.0;
                                        }
                                        if ui.button("Remove").clicked() {
                                            remove = Some(index);
                                        }
                                    });
                                });
                            }
                            if let Some(index) = remove {
                                self.pins.remove(index);
                            }
                        });
                        egui::CollapsingHeader::new("Go to")
                            .default_open(false)
                            .show(ui, |ui| {
                                ui.label("X / Z");
                                ui.horizontal(|ui| {
                                    ui.add(egui::DragValue::new(&mut self.goto[0]));
                                    ui.add(egui::DragValue::new(&mut self.goto[1]));
                                    if ui.button("Go").clicked() {
                                        self.goto_marker = Some(self.goto);
                                        self.center = self.goto;
                                        self.zoom = 5.0;
                                    }
                                    if ui.add_enabled(self.goto_marker.is_some(), egui::Button::new("Clear hitmarker")).clicked() { self.goto_marker = None; }
                                });
                            });
                        ui.separator();
                        egui::CollapsingHeader::new("Map layer")
                            .default_open(true)
                            .show(ui, |ui| {
                                let old_layer = self.layer;
                                let old_mode = self.small_caves;
                                let old_cave = self.cave_step;
                                ui.horizontal(|ui| {
                                    ui.selectable_value(&mut self.small_caves, false, "Biomes");
                                    ui.selectable_value(&mut self.small_caves, true, "Small Caves");
                                });
                                if self.small_caves {
                                    let names = maps::small_cave_names();
                                    egui::ComboBox::from_id_salt("small_caves_selector")
                                        .selected_text(names.get(self.cave_step).copied().unwrap_or("Height slice"))
                                        .show_ui(ui, |ui| {
                                            for (index, name) in names.iter().enumerate() {
                                                ui.selectable_value(&mut self.cave_step, index, *name);
                                            }
                                            ui.selectable_value(&mut self.cave_step, names.len(), "Height slice");
                                        }).response.on_hover_text("Named cave outlines combine game meshes with authored cave/deep spawn tags. Boundaries outside directly tagged batches are sampled estimates. Height slice separates overlapping spaces.");
                                    self.layer = if self.cave_step == names.len() { 6 } else { 7 };
                                    if self.layer == 7
                                        && (old_layer != 7
                                            || old_mode != self.small_caves
                                            || old_cave != self.cave_step)
                                    {
                                        let view = self.cave_intervals.small_view(
                                            ctx,
                                            &self.meta,
                                            &self.batches,
                                            self.cave_step,
                                        );
                                        if self.maps.len() == 7 {
                                            self.maps.push(view);
                                        } else {
                                            self.maps[7] = view;
                                        }
                                    }
                                } else {
                                    // Surface includes land; preserve the dataset indices for caves.
                                    self.biome_step = self.biome_step.clamp(1, 5);
                                    ui.label(LAYER_NAMES[self.biome_step]);
                                    ui.add(
                                        egui::Slider::new(&mut self.biome_step, 1..=5)
                                            .integer()
                                            .step_by(1.0)
                                            .show_value(false),
                                    );
                                    self.layer = self.biome_step;
                                }
                                let view_changed = old_layer != self.layer
                                    || old_mode != self.small_caves
                                    || old_cave != self.cave_step;
                                if self.layer == 6 {
                                    let changed = ui
                                        .add(
                                            egui::Slider::new(
                                                &mut self.cave_height,
                                                -2200.0..=150.0,
                                            )
                                            .step_by(5.0)
                                            .text("Cave Y (m)"),
                                        )
                                        .changed();
                                    if changed || view_changed {
                                        self.maps[6] = self.cave_intervals.view(
                                            ctx,
                                            &self.meta,
                                            &self.batches,
                                            self.cave_height,
                                        );
                                        self.min_y = self.cave_height - 20.0;
                                        self.max_y = self.cave_height + 20.0;
                                        self.reset_map_selection();
                                    }
                                } else if view_changed {
                                    self.min_y = -2200.0;
                                    self.max_y = 200.0;
                                }
                                if view_changed {
                                    self.reset_map_selection();
                                }
                                if view.is_none(){self.planning.controls(ui,&self.meta);}
                                ui.collapsing("Options", |ui| {
                                    ui.checkbox(&mut self.depth_view, "Terrain Depth");
                                    ui.checkbox(&mut self.biome_map, "Biome Map");
                                    let available = self.map_data_root.join("terrain-colours/index.json").is_file();
                                    ui.add_enabled(available, egui::Checkbox::new(&mut self.terrain_colours, "Terrain Textures"))
                                        .on_hover_text(if available { "Show the game's ground textures in both maps." } else { "Import Terrain Textures in Game data." });
                                    ui.checkbox(&mut self.render_floating_island, "Render floating island");
                                    ui.checkbox(&mut self.terrain_lod, "Distance-based terrain LOD")
                                        .on_hover_text("Turn off to load and render every tile at the selected import’s full detail in both maps. This can use substantially more memory and take longer to load.");
                                    ui.checkbox(&mut self.biome_borders, "Biome borders");
                                    if ui.checkbox(&mut self.only_current_layer, "Only display objects in current layer").changed() { self.reset_map_selection(); }
                                    self.dirty |= ui
                                        .checkbox(&mut self.placed, "Object placements")
                                        .changed();
                                    self.dirty |= ui
                                        .checkbox(&mut self.spawn, "Possible spawn slots")
                                        .changed();
                                    ui.add_enabled_ui(self.spawn, |ui| {
                                        self.dirty |= ui
                                            .checkbox(&mut self.all_slots, "All Slots")
                                            .changed();
                                    });
                                    ui.checkbox(&mut self.grid, "Grid");
                                    if ui
                                        .checkbox(
                                            &mut self.group_markers,
                                            "Group dense map markers",
                                        )
                                        .changed()
                                    {
                                        self.marker_grid = 0.0;
                                    }
                                });
                                if self.object_renders_enabled {
                                  ui.collapsing("Object Renders", |ui| {
                                    ui.checkbox(&mut self.alien_bases,"Alien bases");
                                    if self.alien_bases {ui.checkbox(&mut self.alien_base_textures,"Alien base model textures");}
                                    ui.checkbox(&mut self.degasi_bases,"Degasi bases");
                                    if self.degasi_bases {ui.checkbox(&mut self.degasi_base_textures,"Degasi base model textures");}
                                    if (self.alien_bases||self.degasi_bases)&&!storage::data_dir().join("base-models/index.json").is_file(){ui.weak("Import Alien and Degasi base models in Game data.");}
                                    if let Some(error)=&self.base_models.error {ui.weak(error);}
                                    if self.base_models.records().iter().any(|r| r.dataset=="base-models" && r.material_version<3) {ui.weak("Replace Alien and Degasi base models in Game data to refresh geometry and 2D projections.");}
                                    ui.checkbox(&mut self.aurora_texture,"Aurora model textures");
                                    ui.checkbox(&mut self.render_wrecks, "Wrecks");
                                    ui.checkbox(&mut self.render_lifepods, "Lifepods");
                                    ui.checkbox(&mut self.render_props, "Static props");
                                    ui.checkbox(&mut self.object_textures, "Object model textures");
                                    if (self.render_wrecks || self.render_lifepods || self.render_props) && !storage::data_dir().join("object-models/index.json").is_file() {ui.weak("Import wreck, lifepod and static prop models in Game data.");}
                                });
                                }
                                ui.collapsing("Overlays", |ui| {
                                    ui.checkbox(&mut self.aurora_visible, "Aurora");
                                    if self.aurora_visible
                                        && !self.aurora_shape.intact_polygons.is_empty()
                                    {
                                        ui.horizontal(|ui| {
                                            ui.selectable_value(
                                                &mut self.aurora_exploded,
                                                false,
                                                "Before explosion",
                                            );
                                            ui.selectable_value(
                                                &mut self.aurora_exploded,
                                                true,
                                                "After explosion",
                                            );
                                        });
                                    }
                                    ui.checkbox(&mut self.crater_outline, "Outline crater");
                                    ui.checkbox(&mut self.start_area, "Lifepod 5 start area");
                                    self.dirty |= ui
                                        .checkbox(&mut self.lifepods, "Wrecked Lifepods")
                                        .changed();
                                    if self.alien_arches_enabled {self.overlays.arch_controls(ui);}
                                    self.overlays.controls(ui);
                                });
                            });
                        ui.separator();
                        ui.collapsing("Save Data", |ui| {
                            let active = self.save.is_some();
                            if !active { ui.weak("Load a save in the Saves tab to show saved locations."); }
                            ui.add_enabled_ui(active, |ui| {
                                ui.checkbox(&mut self.save_player, "Player");
                                ui.checkbox(&mut self.save_lifepod, "Lifepod");
                                ui.checkbox(&mut self.save_vehicles, "Vehicles");
                                ui.checkbox(&mut self.save_bases, "Base parts");
                                ui.checkbox(&mut self.save_storage, "Storage");
                                ui.checkbox(&mut self.locators_across_layers, "Player / vehicles across layers");
                                ui.checkbox(&mut self.save_radiation, "Current radiation radius");
                                ui.collapsing("Loaded Slots", |ui| {
                                    ui.add(egui::TextEdit::singleline(&mut self.loaded_search)
                                        .hint_text(egui::RichText::new("Search loaded objects…").weak())
                                        .desired_width(f32::INFINITY));
                                    let query = self.loaded_search.trim().to_lowercase();
                                    for (category, rows) in &self.loaded_groups {
                                        let rows: BTreeMap<_, _> = rows.iter()
                                            .filter(|(key, (name, _))| loaded_matches(&query, category, key, name))
                                            .map(|(key, value)| (key.clone(), value.clone())).collect();
                                        if rows.is_empty() { continue; }
                                        let color = Kind::ALL.iter().find(|kind|kind.label()==category).map(|kind|kind_color(*kind)).unwrap_or_else(||kind_color(Kind::Other));
                                        let id = ui.make_persistent_id(("loaded_category", category));
                                        let mut toggle = false;
                                        let mut header = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                                            .show_header(ui, |ui| {
                                                let mut all = rows.keys().all(|key| self.selected_loaded_types.contains(key));
                                                let (changed, clicked) = right_check(ui, category, &mut all, color, false);
                                                toggle = clicked;
                                                if changed { for key in rows.keys() { if all { self.selected_loaded_types.insert(key.clone()); } else { self.selected_loaded_types.remove(key); } } }
                                            });
                                        if toggle { header.toggle(); }
                                        header.body(|ui| {
                                            for (key, (name,count)) in &rows {
                                                ui.push_id(key, |ui| {
                                                    let mut checked = self.selected_loaded_types.contains(key);
                                                    let (changed, clicked) = right_check(ui, &format!("{name} ({count})"), &mut checked, color, false);
                                                    if changed || clicked {
                                                        if clicked && !changed { checked = !checked; }
                                                        if checked { self.selected_loaded_types.insert(key.clone()); } else { self.selected_loaded_types.remove(key); }
                                                    }
                                                });
                                            }
                                        });
                                    }
                                });
                                if let Some(save) = &self.save { saves::coverage_ui(ui, save); }
                                ui.weak("Loaded types start unchecked. Category controls above also apply.");
                            });
                        });
                        self.filter_panel(ui);
                        egui::CollapsingHeader::new("Objects")
                            .default_open(true)
                            .show(ui, |ui| {
                                if ui.button("Clear selection").clicked() {
                                    self.selected.clear();
                                    self.selected_biome = None;
                                    self.highlight = None;
                                    self.pick = None;
                                    self.inspect_entity = None;
                                    self.dirty = true;
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.search)
                                        .hint_text(egui::RichText::new("Search objects…").color(egui::Color32::from_rgb(144, 164, 176)))
                                        .desired_width(f32::INFINITY),
                                );
                                let query = self.search.to_lowercase();
                                egui::ScrollArea::vertical()
                                    .id_salt("object_list")
                                    .max_height((ui.available_height() - 35.0).clamp(160.0, 520.0))
                                    .show(ui, |ui| {
                                        for category in Kind::ALL {
                                            let matching: Vec<_> = self
                                                .groups
                                                .iter()
                                                .filter(|(kind, name, ids, _, _)| {
                                                    *kind == category
                                                        && ids.iter().any(|i| {
                                                            self.filters
                                                                .matches(&self.meta.types[*i])
                                                        })
                                                        && (query.is_empty()
                                                            || name.to_lowercase().contains(&query)
                                                            || category
                                                                .label()
                                                                .to_lowercase()
                                                                .contains(&query)
                                                            || ids.iter().any(|i| {
                                                                self.meta.types[*i]
                                                                    .name
                                                                    .to_lowercase()
                                                                    .contains(&query)
                                                                    || self.meta.types[*i]
                                                                        .tech
                                                                        .to_lowercase()
                                                                        .contains(&query)
                                                                    || self.names.internal(&self.meta.types[*i]).to_lowercase().contains(&query)
                                                            }))
                                                })
                                                .collect();
                                            if matching.is_empty() {
                                                continue;
                                            }
                                            let ids = self
                                                .groups
                                                .iter()
                                                .filter(|(k, _, _, _, _)| *k == category)
                                                .flat_map(|(_, _, ids, _, _)| ids.iter().copied())
                                                .filter(|i| {
                                                    self.filters.matches(&self.meta.types[*i])
                                                })
                                                .collect();
                                            let rows = matching
                                                .into_iter()
                                                .map(|(_, name, ids, placed, slots)| {
                                                    self.filtered_row(name, ids, *placed, *slots)
                                                })
                                                .collect::<Vec<_>>();
                                            self.category_rows(
                                                ui, category, &rows, &ids, "objects", false,
                                            );
                                        }
                                    });
                                ui.label(egui::RichText::new("(fixed / slots): fixed placements / possible spawn slots").small().weak());
                                ui.collapsing("Unfilled possible slots", |ui| {
                                    ui.add_enabled_ui(self.save.is_some(), |ui| ui.checkbox(&mut self.save_slots, "Show saved slot locations"));
                                    if let Some(save) = &self.save { ui.label(format!("{} cached possible slots", save["slots"].as_array().map_or(0, Vec::len))); }
                                });
                            });
                    });
            });
        egui::SidePanel::right("inspector")
            .default_width(330.0)
            .width_range(270.0..=520.0)
            .show_animated(ctx, self.right_open, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::CollapsingHeader::new("Biome")
                        .default_open(true)
                        .show(ui, |ui| crate::ui_polish::card(ui, |ui| self.biome_panel(ui)));
                    ui.separator();
                    egui::CollapsingHeader::new("Object Data")
                        .default_open(true)
                        .show(ui, |ui| {
                            crate::ui_polish::card(ui, |ui| {
                                self.details(ui);
                                if self.pick.is_some() || self.inspect_entity.is_some() {
                                    ui.separator();
                                    self.tech_panel(ui);
                                }
                            });
                        });
                    ui.separator();
                    ui.collapsing("Marker colors", |ui| {
                        for k in Kind::ALL {
                            ui.colored_label(kind_color(k), k.label());
                        }
                        ui.colored_label(
                            Color32::from_rgb(255, 100, 170),
                            "Lifepod 5 possible start area",
                        );
                        ui.colored_label(
                            Color32::from_rgb(188, 133, 255),
                            "Alien arches and links",
                        );
                        ui.colored_label(Color32::from_rgb(125, 235, 80), "Acidic brine");
                        ui.colored_label(Color32::from_rgb(70, 200, 240), "Non-acidic brine");
                        ui.label(
                            egui::RichText::new(
                                "Dots = placement · Small squares = possible slot · Gray = visited",
                            )
                            .small()
                            .weak(),
                        );
                    });
                    ui.collapsing("Biome legend", |ui| {
                        for (i, name) in self.maps[self.layer].names.iter().enumerate() {
                            ui.colored_label(color(i), name);
                        }
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "{} placements · {} slots",
                            self.objects.len(),
                            self.slots.len()
                        ))
                        .small()
                        .weak(),
                    );
                });
            });
        if self.dirty {
            self.refresh();
        }
        if let Some((viewer, frame)) = view {
            return viewer.ui(ctx, frame, Some(self));
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.scope(|ui| {
                let (response, painter) = ui.allocate_painter(
                    ui.available_size() - Vec2::new(0.0, 28.0),
                    egui::Sense::click_and_drag(),
                );
                let rect = response.rect;
                let mid = rect.center();
                let base = rect.width().min(rect.height()) / self.meta.world_size;
                let mut scale = base * self.zoom;
                if response.dragged() {
                    let d = ctx.input(|i| i.pointer.delta());
                    self.center[0] -= d.x / scale;
                    self.center[1] += d.y / scale;
                }
                if response.hovered() {
                    let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
                    if scroll != 0.0
                        && let Some(pos) = response.hover_pos()
                    {
                        let before = unproject([(pos - mid).x, (pos - mid).y], self.center, scale);
                        self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.4, 150.0);
                        scale = base * self.zoom;
                        let after = unproject([(pos - mid).x, (pos - mid).y], self.center, scale);
                        self.center[0] += before[0] - after[0];
                        self.center[1] += before[1] - after[1];
                    }
                }
                self.rebuild_markers(scale);
                let map_center = self.center;
                let screen = |x: f32, z: f32| {
                    let p = project([x, z], map_center, scale);
                    mid + Vec2::new(p[0], p[1])
                };
                let hovered = response
                    .hover_pos()
                    .and_then(|pos| {
                        let p = unproject([(pos - mid).x, (pos - mid).y], self.center, scale);
                        region_at(&self.meta, &self.maps[self.layer].regions, p[0], p[1])
                    })
                    .filter(|r| Some(*r) != self.selected_biome);
                if hovered != self.hover_biome {
                    self.hover_biome = hovered;
                    self.hover_highlight = self.highlight_texture(ctx, hovered, 22);
                }
                painter.rect_filled(rect, 0.0, Color32::from_rgb(5, 18, 28));
                let minx = self.meta.origin[0];
                let minz = self.meta.origin[2];
                let maxx = minx + self.meta.world_size;
                let maxz = minz + self.meta.world_size;
                self.update_floating_island_depth(ctx);
                let image = if self.depth_view {
                    Some(if self.biome_map {
                        self.maps[self.layer].depth.id()
                    } else {
                        self.maps[self.layer].neutral_depth(ctx, &self.meta)
                    })
                } else {
                    self.biome_map.then(|| self.maps[self.layer].biome.id())
                };
                let textured = self.terrain_colours
                    && terrain_view.as_mut().is_some_and(|(viewer, frame)| {
                        viewer.paint_top_down(ctx, frame, &painter, rect, self.center, scale, self)
                    });
                if let Some(image) = image.filter(|_| !textured) {
                    painter.image(
                        image,
                        Rect::from_min_max(screen(minx, maxz), screen(maxx, minz)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                for segment in self.maps[self.layer]
                    .borders
                    .iter()
                    .filter(|_| self.biome_borders)
                {
                    let point = |p: [f32; 2]| {
                        let world = maps::contour_world(&self.meta, p);
                        screen(world[0], world[1])
                    };
                    let a = point(segment[0]);
                    let b = point(segment[1]);
                    if rect.intersects(Rect::from_two_pos(a, b)) {
                        painter.line_segment(
                            [a, b],
                            Stroke::new(
                                2.65_f32,
                                Color32::from_rgba_unmultiplied(255, 215, 50, 210),
                            ),
                        );
                    }
                }
                if let Some(texture) = &self.hover_highlight {
                    painter.image(
                        texture.id(),
                        Rect::from_min_max(screen(minx, maxz), screen(maxx, minz)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                if let Some(texture) = &self.highlight {
                    painter.image(
                        texture.id(),
                        Rect::from_min_max(screen(minx, maxz), screen(maxx, minz)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                if self.start_area && self.layer == 1 {
                    painter.image(
                        self.start_texture.id(),
                        Rect::from_min_max(screen(minx, maxz), screen(maxx, minz)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                self.planning.paint(ctx,&painter,screen,scale,&self.meta,&self.maps[self.layer],self.layer,&self.objects,&self.slots);
                self.overlays.marker_scale = self.marker_scale;
                self.overlays.paint(&painter, screen, scale, self.layer);
                if self.aurora_visible && self.layer <= 1 {
                    let textured = self.aurora_texture
                        && self
                            .aurora_models
                            .paint(&painter, self.aurora_exploded, screen);
                    if !textured {
                        let mut mesh = egui::Mesh::default();
                        for triangle in self.aurora_shape.triangles(self.aurora_exploded) {
                            let base = mesh.vertices.len() as u32;
                            for p in triangle {
                                mesh.colored_vertex(
                                    screen(p[0], p[1]),
                                    Color32::from_rgba_unmultiplied(255, 193, 87, 77),
                                );
                            }
                            mesh.indices.extend([base, base + 1, base + 2]);
                        }
                        painter.add(egui::Shape::mesh(mesh));
                    }
                }
                let mut painted_bases = std::collections::BTreeSet::new();
                for record in self
                    .base_models
                    .records()
                    .iter()
                    .filter(|r| r.visible(self))
                {
                    if !painted_bases.insert(record.key()) {
                        continue;
                    }
                    if !(record.textured(self) && self.base_models.paint(record, &painter, screen))
                    {
                        record.paint_fill(&painter, screen);
                    }
                }
                if self.grid {
                    let step = if self.zoom > 12.0 {
                        50
                    } else if self.zoom > 4.0 {
                        100
                    } else {
                        500
                    };
                    for t in (-4000..=4000).step_by(step) {
                        let v = t as f32;
                        let a = screen(v, minz);
                        let b = screen(v, maxz);
                        painter.line_segment(
                            [a, b],
                            Stroke::new(0.5_f32, Color32::from_white_alpha(35)),
                        );
                        let a = screen(minx, v);
                        let b = screen(maxx, v);
                        painter.line_segment(
                            [a, b],
                            Stroke::new(0.5_f32, Color32::from_white_alpha(35)),
                        );
                    }
                }

                let mouse = response.hover_pos();
                let (site_nearest, site_count, site_objects) = self.overlays.paint_sites(
                    &painter,
                    screen,
                    mouse,
                    (self.layer, [self.min_y, self.max_y]),
                    &self.visited,
                    |p| self.layer < 6 || self.in_layer(p, self.layer, None),
                );
                let mut nearest: Option<(f32, Pick)> =
                    site_nearest.map(|(d, i)| (d, Pick::Site(i)));
                let mut drawn = site_count;
                let mut saved_drawn = 0;
                let mut saved_cells = std::collections::HashSet::new();
                // Thin dense clouds by screen cell, retaining the nearest raw point for inspection.
                for (is_slot, indices) in [(false, &self.draw_objects), (true, &self.draw_slots)] {
                    for &i in indices {
                        if !is_slot && site_objects.contains(&i) {
                            continue;
                        }
                        let p = if is_slot {
                            self.slots[i].position
                        } else {
                            self.objects[i].position
                        };
                        let xy = screen(p[0], p[2]);
                        if !rect.contains(xy) {
                            continue;
                        }
                        if let Some(mouse) = mouse {
                            let d = mouse.distance_sq(xy);
                            if d < (10.0 * self.marker_scale).powi(2)
                                && nearest.is_none_or(|(old, _)| d < old)
                            {
                                nearest = Some((
                                    d,
                                    if is_slot {
                                        Pick::Slot(i)
                                    } else {
                                        Pick::Object(i)
                                    },
                                ));
                            }
                        }
                        let key = format!("{}:{i}", if is_slot { "slot" } else { "object" });
                        let c = if self.visited.contains(&key) {
                            Color32::GRAY
                        } else if is_slot {
                            let slot = self.slots[i];
                            let kinds: BTreeSet<_> = self
                                .meta
                                .candidates
                                .get(&slot.biome.to_string())
                                .into_iter()
                                .flatten()
                                .filter(|c| {
                                    eligible(c, &slot)
                                        && (self.selected.contains(&c.entity) || self.all_slots)
                                })
                                .map(|c| kind(&self.meta.types[c.entity]))
                                .collect();
                            if kinds.len() == 1 {
                                kind_color(*kinds.first().unwrap())
                            } else {
                                GOLD
                            }
                        } else {
                            kind_color(kind(&self.meta.types[self.objects[i].entity]))
                        };
                        if is_slot {
                            painter.rect_filled(
                                Rect::from_center_size(xy, Vec2::splat(2.4 * self.marker_scale)),
                                0.0,
                                c,
                            );
                        } else {
                            painter.circle_filled(xy, 1.8 * self.marker_scale, c);
                        }
                        drawn += 1;
                    }
                }
                if let Some(save) = &self.save {
                    let objects = save["map_objects"].as_array();
                    for &i in self.save_regular_indices.iter().chain(
                        self.selected_loaded_types
                            .iter()
                            .filter_map(|key| self.loaded_indices.get(key))
                            .flatten(),
                    ) {
                        let Some(object) = objects.and_then(|objects| objects.get(i)) else {
                            continue;
                        };
                        let category = object["category"].as_str().unwrap_or("Other");
                        let semantic_kind = object["object_kind"].as_str().unwrap_or(category);
                        if !self.saved_kind_enabled(semantic_kind)
                            || !self.saved_position_visible(
                                saved_position(object),
                                self.save_object_layers[i],
                                semantic_kind,
                            )
                        {
                            continue;
                        }
                        let a = &object["position"];
                        let xy = screen(
                            a[0].as_f64().unwrap_or_default() as f32,
                            a[2].as_f64().unwrap_or_default() as f32,
                        );
                        if !rect.expand(16.0).contains(xy) {
                            continue;
                        }
                        if mouse.is_some_and(|m| m.distance_sq(xy) < 144.0) {
                            let d = mouse.unwrap().distance_sq(xy);
                            if nearest.is_none_or(|(old, _)| d < old) {
                                nearest = Some((d, Pick::SaveObject(i)));
                            }
                        }
                        let color = self
                            .save_marker_colors
                            .get(i)
                            .copied()
                            .unwrap_or_else(|| kind_color(Kind::Other));
                        // Thin dense saved clouds too, while hit-testing every raw marker above.
                        if self.group_markers
                            && !matches!(semantic_kind, "Player" | "Vehicle")
                            && !saved_cells.insert((
                                self.save_entity_indices[i],
                                (xy.x / 12.0).floor() as i32,
                                (xy.y / 12.0).floor() as i32,
                            ))
                        {
                            continue;
                        }
                        saved_drawn += 1;
                        if matches!(semantic_kind, "Player" | "Vehicle" | "Lifepod") {
                            // Ping-shaped locator is intentionally distinct from static object dots.
                            let head = xy - Vec2::new(0.0, 8.0);
                            painter.add(egui::Shape::convex_polygon(
                                vec![xy, head + Vec2::new(-5.0, 0.0), head + Vec2::new(5.0, 0.0)],
                                color,
                                Stroke::NONE,
                            ));
                            painter.circle_filled(head, 5.0, color);
                            painter.circle_filled(head, 2.0, Color32::BLACK);
                        } else {
                            painter.circle_filled(xy, 1.8 * self.marker_scale, color);
                        }
                    }
                    if self.save_slots {
                        for (i, slot) in save["slots"].as_array().into_iter().flatten().enumerate()
                        {
                            if !self.saved_position_visible(
                                saved_position(slot),
                                self.save_slot_layers[i],
                                "Slot",
                            ) {
                                continue;
                            }
                            let a = &slot["position"];
                            let xy = screen(
                                a[0].as_f64().unwrap_or_default() as f32,
                                a[2].as_f64().unwrap_or_default() as f32,
                            );
                            if !rect.expand(8.0).contains(xy) {
                                continue;
                            }
                            if mouse.is_some_and(|m| m.distance_sq(xy) < 100.0) {
                                let d = mouse.unwrap().distance_sq(xy);
                                if nearest.is_none_or(|(old, _)| d < old) {
                                    nearest = Some((d, Pick::SaveSlot(i)));
                                }
                            }
                            saved_drawn += 1;
                            painter.rect_filled(
                                Rect::from_center_size(xy, Vec2::splat(4.0 * self.marker_scale)),
                                0.0,
                                Color32::LIGHT_BLUE,
                            );
                        }
                    }
                    if self.save_radiation
                        && let Some(rad) = save.get("radiation")
                    {
                        let a = &rad["position"];
                        let center = screen(
                            a[0].as_f64().unwrap_or_default() as f32,
                            a[2].as_f64().unwrap_or_default() as f32,
                        );
                        let radius =
                            rad["current_radius"].as_f64().unwrap_or_default() as f32 * scale;
                        painter.circle_stroke(
                            center,
                            radius,
                            Stroke::new(1.2_f32, Color32::from_rgb(100, 230, 100)),
                        );
                    }
                }
                if self.hover_tooltip
                    && let Some(mouse) = mouse
                {
                    let p = unproject([(mouse - mid).x, (mouse - mid).y], self.center, scale);
                    let region = region_at(&self.meta, &self.maps[self.layer].regions, p[0], p[1]);
                    let slot = self
                        .draw_slots
                        .iter()
                        .filter_map(|i| {
                            let s = self.slots[*i];
                            let distance = mouse.distance_sq(screen(s.position[0], s.position[2]));
                            (distance < 64.0).then_some((distance, *i))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, i)| i);
                    response.clone().on_hover_ui_at_pointer(|ui| {
                        ui.heading(
                            region
                                .map(|r| self.maps[self.layer].names[r].as_str())
                                .unwrap_or("No biome at this point"),
                        );
                        if let Some((_, Pick::Site(i))) = nearest {
                            let site = &self.overlays.sites[i];
                            ui.strong(self.site_name(site));
                            for (key, value) in &site.properties {
                                ui.label(format!("{key}: {value}"));
                            }
                        }
                        if let Some(i) = slot {
                            let s = self.slots[i];
                            ui.label(format!(
                                "Slot · X {:.1} Y {:.1} Z {:.1}",
                                s.position[0], s.position[1], s.position[2]
                            ));
                            if let Some(name) = self.meta.slot_biomes.get(&s.biome.to_string()) {
                                ui.label(name);
                            }
                            let names: BTreeSet<_> = self
                                .meta
                                .candidates
                                .get(&s.biome.to_string())
                                .into_iter()
                                .flatten()
                                .filter(|c| eligible(c, &s))
                                .map(|c| self.names.label(&self.meta.types[c.entity]))
                                .collect();
                            for name in names.iter().take(12) {
                                ui.label(name);
                            }
                            if names.len() > 12 {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "… and {} more possible types",
                                        names.len() - 12
                                    ))
                                    .small()
                                    .weak(),
                                );
                            }
                        }
                    });
                }
                if response.clicked() && self.placing_site {
                    if let Some(mouse)=mouse{
                        let xz=unproject([(mouse-mid).x,(mouse-mid).y],self.center,scale);
                        let y=map_index(&self.meta,xz[0],xz[1]).and_then(|i|self.maps[self.layer].heights.get(i)).copied().filter(|v|v.is_finite()).unwrap_or(0.);
                        self.picked_site=Some([xz[0],y,xz[1]]);self.placing_site=false;
                    }
                } else if response.clicked() && self.planning.placing {
                    if let Some(mouse)=mouse{
                        let xz=unproject([(mouse-mid).x,(mouse-mid).y],self.center,scale);
                        let height=map_index(&self.meta,xz[0],xz[1]).and_then(|i|self.maps[self.layer].heights.get(i)).copied().filter(|h|h.is_finite()).unwrap_or(0.);
                        self.planning.add([xz[0],height,xz[1]]);
                    }
                } else if response.clicked() && self.placing_pin {
                    if let Some(mouse) = mouse {
                        let position =
                            unproject([(mouse - mid).x, (mouse - mid).y], self.center, scale);
                        self.pins.push(CustomPin {
                            name: format!("Marker {}", self.pins.len() + 1),
                            position,
                            height: None,
                        });
                        self.placing_pin = false;
                    }
                } else if response.clicked() {
                    self.pick = nearest.map(|(_, p)| p);
                    match self.pick {
                        Some(Pick::Object(i)) => self.inspect_entity = Some(self.objects[i].entity),
                        Some(Pick::Site(_)) => self.inspect_entity = None,
                        _ => {}
                    }
                    if let Some(mouse) = mouse {
                        let pos = unproject([(mouse - mid).x, (mouse - mid).y], self.center, scale);
                        let region =
                            region_at(&self.meta, &self.maps[self.layer].regions, pos[0], pos[1]);
                        self.select_biome(ctx, region);
                    }
                    ctx.request_repaint();
                }
                for pin in &self.pins {
                    let p = screen(pin.position[0], pin.position[1]);
                    let head = p - Vec2::new(0.0, 10.0);
                    painter.add(egui::Shape::convex_polygon(
                        vec![p, head + Vec2::new(-5.0, 1.0), head + Vec2::new(5.0, 1.0)],
                        GOLD,
                        Stroke::NONE,
                    ));
                    painter.circle_filled(head, 6.0, GOLD);
                    painter.circle_filled(head, 2.3, Color32::from_rgb(9, 28, 43));
                    painter.text(
                        head + Vec2::new(9.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        &pin.name,
                        egui::TextStyle::Small.resolve(ui.style()),
                        GOLD,
                    );
                }
                if let Some(p) = self.goto_marker {
                    let p = screen(p[0], p[1]);
                    for x in [-1.0, 1.0] {
                        for y in [-1.0, 1.0] {
                            painter.line_segment(
                                [
                                    p + Vec2::new(x * 4.0, y * 4.0),
                                    p + Vec2::new(x * 10.0, y * 10.0),
                                ],
                                Stroke::new(2.0_f32, Color32::WHITE),
                            );
                        }
                    }
                }
                if self.crater_outline {
                    for segment in &self.crater_lines {
                        painter.line_segment(
                            [
                                {
                                    let p = maps::contour_world(&self.meta, segment[0]);
                                    screen(p[0], p[1])
                                },
                                {
                                    let p = maps::contour_world(&self.meta, segment[1]);
                                    screen(p[0], p[1])
                                },
                            ],
                            Stroke::new(1.5_f32, GOLD),
                        );
                    }
                }
                if let Some(pick) = self.pick {
                    let p = match pick {
                        Pick::Object(i) => self.objects[i].position,
                        Pick::Slot(i) => self.slots[i].position,
                        Pick::Site(i) => self.overlays.sites[i].position_xyz,
                        Pick::SaveObject(i) => {
                            self.save.as_ref().unwrap()["map_objects"][i]["position"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|v| v.as_f64().unwrap_or_default() as f32)
                                .collect::<Vec<_>>()
                                .try_into()
                                .unwrap_or([0.0; 3])
                        }
                        Pick::SaveSlot(i) => self.save.as_ref().unwrap()["slots"][i]["position"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|v| v.as_f64().unwrap_or_default() as f32)
                            .collect::<Vec<_>>()
                            .try_into()
                            .unwrap_or([0.0; 3]),
                    };
                    let point = screen(p[0], p[2]);
                    let radius=6.+2.*self.marker_scale;
                    painter.circle_stroke(point,radius,Stroke::new(4_f32,Color32::from_rgba_unmultiplied(0,12,20,220)));
                    painter.circle_stroke(point,radius,Stroke::new(2_f32,crate::ui_polish::ACCENT));
                    for dir in [Vec2::X,Vec2::Y] {
                        let points=[point-dir*4.,point+dir*4.];
                        painter.line_segment(points,Stroke::new(3_f32,Color32::BLACK));
                        painter.line_segment(points,Stroke::new(1_f32,Color32::WHITE));
                    }
                }
                crate::ui_polish::map_caption(&painter,rect.left_top()+Vec2::new(14.,14.),egui::Align2::LEFT_TOP,"+Z / NORTH",egui::TextStyle::Body.resolve(ui.style()));
                let bar = 100.0 * scale;
                if bar < rect.width() * 0.8 {
                    let a = rect.left_bottom() + Vec2::new(16.0, -25.0);
                    painter.line_segment(
                        [a, a + Vec2::new(bar, 0.0)],
                        Stroke::new(2.0_f32, Color32::WHITE),
                    );
                    crate::ui_polish::map_caption(&painter,a+Vec2::new(0.,-5.),egui::Align2::LEFT_BOTTOM,"100 m",egui::TextStyle::Small.resolve(ui.style()));
                }
                let coords =
                    mouse.map(|m| unproject([(m - mid).x, (m - mid).y], self.center, scale));
                let depth_label = coords
                    .and_then(|p| map_index(&self.meta, p[0], p[1]))
                    .map(|i| self.maps[self.layer].heights[i])
                    .filter(|h| h.is_finite())
                    .map(|h| {
                        if h > 0.0 {
                            format!(" · Elevation {h:.0} m")
                        } else {
                            format!(" · Terrain Depth {:.0} m", -h)
                        }
                    })
                    .unwrap_or_default();
                self.status = format!(
                    "{} placed · {} slots · {} drawn · {} save markers{}",
                    self.visible_objects.len(),
                    self.visible_slots.len(),
                    drawn,
                    saved_drawn,
                    coords
                        .map(|p| format!(" · X {:.0}, Z {:.0}", p[0], p[1]))
                        .unwrap_or_default()
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some((viewer, _)) = terrain_view.as_mut() {
                        if ui.button("Export Map PNG").clicked() {
                            viewer.request_export(self);
                        }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("{}{}", self.status, depth_label))
                                    .small()
                                    .color(crate::ui_polish::MUTED),
                            )
                            .truncate(),
                        );
                    });
                });
                if !self.terrain_lod
                    && let Some((viewer, _)) = terrain_view.as_ref()
                    && !viewer.detail_status().is_empty()
                {
                    ui.weak(viewer.detail_status());
                }
                if self.terrain_colours
                    && let Some((viewer, _)) = terrain_view.as_ref()
                    && let Some(status) = viewer.terrain_colours_status()
                {
                    ui.weak(status);
                }
            });
        });
        false
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
/// The selected top-level view. Keep screen state in its owning module when switching tabs.
enum AppScreen {
    BasePlanning,
    PlanningTools,
    Map,
    Map3d,
    Encyclopedia,
    Crafting,
    Events,
    GameData,
    Saves,
    Settings,
}

/// Experimental viewers stay opt-in, including for preferences created by older builds.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Unfinished {
    map_3d: bool,
    object_renders: bool,
    alien_arches: bool,
}
/// Coordinates independent screens and app-wide import/preferences state.
struct DistributionApp {
    atlas: Option<Atlas>,
    map3d: map3d::Viewer,
    encyclopedia: encyclopedia::Encyclopedia,
    crafting: crafting::Crafting,
    planning_tools: planning::Tools,
    companion:companion::Dashboard,
    base_planner: base_planner::Planner,
    events: events::Events,
    text_size: f32,
    marker_scale: f32,
    display: identifiers::DisplayOptions,
    unfinished: Unfinished,
    screen: AppScreen,
    setup: setup::Setup,
    show_setup: bool,
    background_imports: Vec<setup::Setup>,
    data_manager: data_manager::Manager,
    map_restart: bool,
    selected_map_profile: String,
    map_error: Option<String>,
    saves: saves::Saves,
    storage: storage::Settings,
}
impl DistributionApp {
    fn companion_action(&mut self, action: companion::Action) {
        match action {
            companion::Action::Import(section) => {
                self.open_setup(setup::Setup::section_import(section.into()))
            }
            companion::Action::PickSite => {
                if let Some(atlas) = &mut self.atlas {
                    atlas.placing_site = true;atlas.planning.placing=false;atlas.placing_pin=false;
                    self.screen = AppScreen::Map;
                } else {
                    self.open_setup(setup::Setup::section_import("map".into()));
                }
            }
            companion::Action::Map { tech, position } => {
                if let Some(atlas) = &mut self.atlas {
                    if let Some(p) = position {
                        atlas.center = [p[0], p[2]];
                        atlas.goto_marker = Some([p[0], p[2]]);atlas.zoom=5.;
                        if let Some(index) = map_index(&atlas.meta, p[0], p[2]) {
                            if let Some((layer, _)) = atlas
                                .maps
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i > 0 && *i < 6)
                                .filter_map(|(i, m)| {
                                    let h = *m.heights.get(index)?;
                                    h.is_finite().then_some((i, (h - p[1]).abs()))
                                })
                                .min_by(|a, b| a.1.total_cmp(&b.1))
                            {
                                atlas.layer = layer;
                                atlas.small_caves = false;
                                atlas.biome_step = layer.saturating_sub(1);
                                atlas.reset_map_selection();
                            }
                        }
                    }
                    if let Some(tech)=tech{
                        let mut available=atlas.object_counts.iter().enumerate().filter(|(_,n)|**n>0).map(|(i,_)|i).collect::<BTreeSet<_>>();
                        for((biome,mask),count)in &atlas.global_slot_counts{if *count==0{continue}if let Some(entries)=atlas.meta.candidates.get(&biome.to_string()){for c in entries{if c.weight>0.&&1u32.checked_shl(c.slot).is_some_and(|m|mask&m!=0){available.insert(c.entity);}}}}
                        let mut targets=BTreeSet::from([tech.clone()]);
                        let select=|targets:&BTreeSet<String>|atlas.meta.types.iter().enumerate().filter(|(i,e)|available.contains(i)&&targets.contains(&e.tech)).map(|(i,_)|i).collect::<BTreeSet<_>>();
                        let mut selected=select(&targets);
                        if selected.is_empty(){targets=self.crafting.map_ingredients(&tech);selected=select(&targets);}
                        if selected.is_empty(){self.companion.report("No imported world locations were found for this item or its ingredients.".into());return}
                        atlas.selected=selected;atlas.filters.selected.clear();atlas.search.clear();atlas.placed=true;atlas.spawn=true;atlas.only_current_layer=false;atlas.dirty=true;
                        if position.is_none(){atlas.center=[0.,0.];atlas.zoom=1.;}
                    }
                    self.screen = AppScreen::Map;
                } else {
                    self.open_setup(setup::Setup::section_import("map".into()));
                }
            }
            companion::Action::Base { plan, replace } => {
                match self.base_planner.load_shared(plan, replace) {
                    Ok(()) => self.screen = AppScreen::BasePlanning,
                    Err(e) => self.companion.report(e),
                }
            }

        }
    }
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let preferences = std::fs::read(setup::app_dir().join("preferences.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .unwrap_or_default();
        let text_size = preferences["text_size"]
            .as_f64()
            .filter(|v| v.is_finite())
            .unwrap_or(18.0)
            .clamp(14.0, 26.0) as f32;
        let marker_scale = preferences["marker_scale"]
            .as_f64()
            .filter(|v| v.is_finite())
            .unwrap_or(1.0)
            .clamp(0.5, 3.0) as f32;
        let unfinished: Unfinished =
            serde_json::from_value(preferences["unfinished"].clone()).unwrap_or_default();
        configure_reading_text(&cc.egui_ctx, text_size);
        let data = storage::data_dir();
        let (mut atlas, mut error) = if data.join("manifest.json").is_file() {
            match assets::load_directory(&data) {
                Ok(()) => (Some(Atlas::from_context(&cc.egui_ctx)), None),
                Err(error) => (None, Some(error)),
            }
        } else {
            (None, None)
        };
        if let Some(atlas) = &mut atlas {
            atlas.terrain_lod = preferences["terrain_lod"].as_bool().unwrap_or(true);
            atlas.render_floating_island = preferences["render_floating_island"]
                .as_bool()
                .unwrap_or(true);
        }
        let available = map_imports::available(&data);
        let selected_map_profile = preferences["selected_map_profile"]
            .as_str()
            .filter(|id| available.iter().any(|status| status.id == *id))
            .unwrap_or("legacy")
            .to_owned();
        let mut selected_map_profile = selected_map_profile;
        let selected_root = map_imports::root_for(&data, &selected_map_profile);
        if selected_map_profile != "legacy"
            && let Some(atlas) = &mut atlas
            && let Err(message) = atlas.select_map_profile(&cc.egui_ctx, &selected_root)
        {
            error = Some(message);
            selected_map_profile = "legacy".into();
        }
        let selected_root = map_imports::root_for(&data, &selected_map_profile);
        let show_setup = !data.join("manifest.json").is_file();
        let initial_screen =
            if unfinished.map_3d && atlas.is_none() && data.join("mesh3d/terrain.bin").is_file() {
                AppScreen::Map3d
            } else {
                AppScreen::Map
            };
        Self {
            atlas,
            map3d: map3d::Viewer::new(selected_root),
            encyclopedia: encyclopedia::Encyclopedia::new(data.clone()),
            crafting: crafting::Crafting::new(data.clone(), setup::app_dir()),
            planning_tools: Default::default(),
            companion:Default::default(),
            base_planner: base_planner::Planner::new(data.clone(), setup::app_dir()),
            events: events::Events::new(data),
            text_size,
            marker_scale,
            display: serde_json::from_value(preferences["display"].clone()).unwrap_or_default(),
            unfinished,
            screen: initial_screen,
            setup: setup::Setup::new(error.clone()),
            show_setup,
            background_imports: Vec::new(),
            data_manager: Default::default(),
            map_restart: false,
            selected_map_profile,
            map_error: error,
            saves: Default::default(),
            storage: Default::default(),
        }
    }
    // Refresh independent tabs after import; an already loaded map may require a restart.
    fn open_setup(&mut self, next: setup::Setup) {
        let previous = std::mem::replace(&mut self.setup, next);
        if previous.has_activity() {
            self.background_imports.push(previous);
        }
        self.show_setup = true;
    }
    fn poll_imports(&mut self, ctx: &egui::Context) {
        let mut completed = Vec::new();
        let mut completed_current = false;
        let mut completed_current_map = false;
        for (index, setup) in std::iter::once(&mut self.setup)
            .chain(self.background_imports.iter_mut())
            .enumerate()
        {
            setup.poll();
            if setup.ready {
                setup.ready = false;
                if index == 0 {
                    completed_current = true;
                    completed_current_map = setup.changes_map();
                }
                completed.push((setup.changed_profile(), setup.changes_map()));
            }
        }
        // Completing a background job must not close another import’s setup page.
        // Only the setup currently being displayed owns this transition.
        if completed_current {
            self.completed_setup_navigation(completed_current_map);
        }
        for (profile, map) in completed {
            if let Some(id) = profile {
                self.profile_changed(ctx, &id);
            } else {
                self.changed_data(ctx, map);
            }
        }
    }
    fn completed_setup_navigation(&mut self, map: bool) {
        let was_displayed = self.show_setup;
        self.show_setup = false;
        if was_displayed && map {
            self.screen = AppScreen::Map;
        }
    }
    fn import_queue_ui(&mut self, ctx: &egui::Context) {
        // Overall script progress sits above the current-operation status row.
        let mut jobs = Vec::new();
        if self.setup.has_activity() {
            jobs.push((None, self.setup.label(), self.setup.is_running()));
        }
        for (index, setup) in self.background_imports.iter().enumerate() {
            jobs.push((Some(index), setup.label(), setup.is_running()));
        }
        if jobs.is_empty() {
            return;
        }
        let active = jobs
            .iter()
            .position(|(_, label, running)| *running && !label.starts_with("Queued"))
            .or_else(|| jobs.iter().position(|(_, _, running)| *running))
            .unwrap_or(jobs.len() - 1);
        let queued = jobs
            .iter()
            .filter(|(_, label, _)| label.starts_with("Queued"))
            .count();
        let (active_id, _, running) = &jobs[active];
        let setup = active_id
            .map(|index| &self.background_imports[index])
            .unwrap_or(&self.setup);
        let (status, progress, mut info, remaining) = setup.footer();
        if queued > 0 {
            info.push_str(&format!(" · {queued} in queue"));
        }
        let mut details = None;
        let mut cancel = false;
        egui::TopBottomPanel::bottom("background_import_queue").show(ctx, |ui| {
            setup.overall_progress_ui(ui);
            crate::status_bar::row(ui, *running, &status, progress, &info, &remaining, |ui| {
                if ui
                    .button(if *running { "Cancel" } else { "Dismiss" })
                    .clicked()
                {
                    cancel = true;
                }
                if jobs.len() == 1 {
                    if ui.button("Details").clicked() {
                        details = Some(*active_id);
                    }
                } else {
                    ui.menu_button("Details", |ui| {
                        for (id, label, _) in &jobs {
                            if ui.button(label).clicked() {
                                details = Some(*id);
                                ui.close();
                            }
                        }
                    });
                }
            });
        });
        if let Some(id) = details {
            if let Some(index) = id {
                let selected = self.background_imports.remove(index);
                self.open_setup(selected);
            } else {
                self.show_setup = true;
            }
        } else if cancel {
            if let Some(index) = active_id {
                if *running {
                    self.background_imports[*index].cancel();
                } else {
                    self.background_imports.remove(*index);
                }
            } else if *running {
                self.setup.cancel();
            } else {
                self.setup = setup::Setup::new(None);
            }
        }
        if jobs.iter().any(|(_, _, running)| *running) {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
    fn changed_data(&mut self, ctx: &egui::Context, map: bool) {
        self.data_manager.invalidate();
        self.map3d.reload();
        if let Some(atlas) = &mut self.atlas {
            atlas.aurora_models = Default::default();
            atlas.base_models = Default::default();
        }
        self.encyclopedia.reload();
        self.crafting.reload();
        self.base_planner.reload();
        self.events.reload();
        if let Some(atlas) = &mut self.atlas
            && let Ok(bytes) = std::fs::read(storage::data_dir().join("tech-info.json"))
            && let Ok(info) = serde_json::from_slice(&bytes)
        {
            atlas.tech_info = info;
        }
        if map {
            if let Some(atlas) = &mut self.atlas {
                eframe::App::on_exit(atlas, None);
            }
            self.atlas = None;
            self.map_restart = assets::is_loaded();
        }
        let root = storage::data_dir();
        if self.atlas.is_none() {
            // Validate the replacement on disk even when the old immutable cache is loaded.
            // Never reopen that cache as though it contained the newly imported files.
            let result = assets::validate_directory(&root);
            self.map_error = result.err();
            if self.map_error.is_none() && !self.map_restart {
                match assets::load_directory(&root) {
                    Ok(()) => self.atlas = Some(Atlas::from_context(ctx)),
                    Err(error) => self.map_error = Some(error),
                }
            }
        }
    }
    fn select_profile(&mut self, ctx: &egui::Context, id: &str) {
        let core = storage::data_dir();
        let root = map_imports::root_for(&core, id);
        if let Some(atlas) = &mut self.atlas
            && let Err(message) = atlas.select_map_profile(ctx, &root)
        {
            self.map_error = Some(message);
            return;
        }
        self.map3d.set_root(root);
        self.selected_map_profile = id.to_owned();
        self.map_error = None;
    }
    fn profile_changed(&mut self, ctx: &egui::Context, id: &str) {
        self.data_manager.invalidate();
        let core = storage::data_dir();
        let still_available = map_imports::available(&core)
            .iter()
            .any(|status| status.id == self.selected_map_profile);
        if !still_available {
            self.select_profile(ctx, "legacy");
        } else if id == "all" || id == self.selected_map_profile {
            let selected = self.selected_map_profile.clone();
            self.select_profile(ctx, &selected);
            // A reimport can replace files while keeping the same directory name.
            self.map3d.reload();
        }
    }
    fn profile_toolbar(&mut self, ctx: &egui::Context) {
        let mut selected = self.selected_map_profile.clone();
        egui::TopBottomPanel::top("map_import_selector").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10., 7.);
                ui.add_space(4.);
                ui.weak("Map import");
                let choices: Vec<_> = map_imports::available(&storage::data_dir())
                    .into_iter()
                    .filter(|s| s.id != "legacy")
                    .collect();
                if selected == "legacy"
                    && let Some(first) = choices.first()
                {
                    selected = first.id.clone();
                }
                let label = choices
                    .iter()
                    .find(|s| s.id == selected)
                    .map(|s| s.label.as_str())
                    .unwrap_or("No map imports");
                egui::ComboBox::from_id_salt("selected_map_profile")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for status in choices {
                            ui.selectable_value(&mut selected, status.id, status.label);
                        }
                    });
                if let Some(error) = &self.map_error {
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Manage map imports").clicked() {
                        self.screen = AppScreen::GameData;
                    }
                });
            });
        });
        if selected != self.selected_map_profile {
            self.select_profile(ctx, &selected);
        }
    }
    fn restart(&mut self, ctx: &egui::Context) {
        // Persist state before the replacement process reads it.
        eframe::App::on_exit(self, None);
        match std::env::current_exe().and_then(|exe| crate::process::command(exe).spawn()) {
            Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(error) => self.map_error = Some(format!("Cannot restart Atlas: {error}")),
        }
    }

    fn settings(&mut self, ctx: &egui::Context) {
        let busy = self.setup.is_running()
            || self.background_imports.iter().any(|job| job.is_running())
            || self.map3d.exports_busy();
        let mut restart = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Settings");
            ui.add_space(12.0);
            restart = self.storage.ui(ui, busy);
            ui.add_space(16.0);
            ui.strong("Appearance");
            ui.add(
                egui::Slider::new(&mut self.marker_scale, 0.5..=3.0)
                    .text("Map marker size")
                    .suffix("×"),
            );
            if ui
                .add(
                    egui::Slider::new(&mut self.text_size, 14.0..=26.0)
                        .step_by(1.0)
                        .text("Text size"),
                )
                .changed()
            {
                configure_reading_text(ctx, self.text_size);
            }
            ui.add_space(16.0);
            ui.strong("Object information");
            ui.checkbox(&mut self.display.tech_name, "Show TechType Name");
            ui.checkbox(&mut self.display.tech_id, "Show TechType ID");
            ui.checkbox(&mut self.display.prefab_info, "Show Prefab Information");
            ui.checkbox(&mut self.display.file_paths, "Show Object file paths");
            ui.add_space(16.0);
            egui::CollapsingHeader::new("About and licenses").show(ui, |ui| {
                ui.label("Atlas — MIT License. Third-party software retains its own licenses.");
                ui.label("Independent, unofficial software. Not affiliated with or endorsed by Unknown Worlds Entertainment, KRAFTON, or any game store.");
                ui.label("No game content is bundled. Imported and exported game content is not covered by Atlas's license. Owning the game and importing locally do not themselves authorize extraction, reverse engineering, or redistribution. Use these features only where permitted by your applicable terms and law.");
                ui.label("Provided without warranty. See LICENSE, DISCLAIMER.md and THIRD-PARTY in the application resources.");
            });
            egui::CollapsingHeader::new("Unfinished")
                .default_open(true)
                .show(ui, |ui| {
                    ui.label("Base Planning: large-room partitions are currently disabled.");
                    ui.checkbox(&mut self.unfinished.map_3d, "3D Map");
                    ui.checkbox(&mut self.unfinished.object_renders, "Object Renders");
                    ui.checkbox(&mut self.unfinished.alien_arches, "Alien Arches");
                });
        });
        if restart {
            self.restart(ctx);
        }
    }

    fn navigation_tab(&mut self, ui: &mut egui::Ui, screen: AppScreen, name: &str) {
        if ui
            .selectable_value(&mut self.screen, screen, name)
            .clicked()
        {
            self.show_setup = false;
            if self.screen!=AppScreen::Map{if let Some(atlas)=&mut self.atlas{atlas.placing_site=false;}}
        }
    }
    fn tabs(&mut self, ctx: &egui::Context) {
        // egui chooses directional focus before widgets are drawn. The planner
        // owns arrow keys, so cancel that navigation before even drawing tabs.
        if matches!(self.screen, AppScreen::BasePlanning)
            && ctx.input(|i| {
                [
                    egui::Key::ArrowUp,
                    egui::Key::ArrowDown,
                    egui::Key::ArrowLeft,
                    egui::Key::ArrowRight,
                ]
                .iter()
                .any(|key| i.key_pressed(*key))
            })
        {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
        let previous = self.screen;
        egui::TopBottomPanel::top("application_tabs").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.navigation_tab(ui, AppScreen::Settings, "Settings");
                    self.navigation_tab(ui, AppScreen::Saves, "Saves");
                    self.navigation_tab(ui, AppScreen::GameData, "Game data");
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        self.navigation_tab(ui, AppScreen::Map, "Map");
                        if self.unfinished.map_3d {
                            self.navigation_tab(ui, AppScreen::Map3d, "3D Map");
                        }
                        self.navigation_tab(ui, AppScreen::Encyclopedia, "Encyclopedia");
                        self.navigation_tab(ui, AppScreen::Crafting, "Crafting");
                        self.navigation_tab(ui, AppScreen::BasePlanning, "Base Planning");
                        self.navigation_tab(ui, AppScreen::PlanningTools, "Tools");
                        self.navigation_tab(ui, AppScreen::Events, "Events");
                    });
                });
            });
        });
        if previous == AppScreen::Encyclopedia && self.screen != previous {self.encyclopedia.stop_audio();}
        if previous == AppScreen::Events && self.screen != previous {
            self.events.stop_audio();
        }
    }
}
impl eframe::App for DistributionApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(all(debug_assertions,feature="game-data-tests"))]
        if let Some(path)=std::env::var_os("ATLAS_REVIEW_STATE"){
            if let Ok(bytes)=std::fs::read(path){if let Ok(value)=serde_json::from_slice::<serde_json::Value>(&bytes){
                self.show_setup=false;
                let id=value["entry"].as_str().unwrap_or("");
                match value["screen"].as_str().unwrap_or("tools") {
                    "encyclopedia"=>{self.screen=AppScreen::Encyclopedia;self.encyclopedia.review_select(id);},
                    "events"=>{self.screen=AppScreen::Events;self.events.review_select(id);},
                    "crafting"=>{self.screen=AppScreen::Crafting;self.crafting.review_select(id);},
                    "base"=>{self.screen=AppScreen::BasePlanning;},
                    "map"=>{self.screen=AppScreen::Map;if let Some(atlas)=&mut self.atlas {if atlas.pick.is_none(){atlas.pick=atlas.objects.iter().position(|o|atlas.meta.types[o.entity].tech==id).map(Pick::Object);}}},
                    _=>{self.screen=AppScreen::PlanningTools;self.companion.review_state(&value,ctx,self.atlas.as_ref(),self.saves.snapshot.as_deref());}
                }
            }}ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }

        if !self.map3d.background_export_ui(ctx)
            && let Some(atlas) = &mut self.atlas
            && self.map3d.export_ui(ctx, frame, atlas)
        {
            return;
        }
        self.poll_imports(ctx);
        self.import_queue_ui(ctx);
        self.data_manager.imports_busy =
            self.setup.is_running() || self.background_imports.iter().any(setup::Setup::is_running);
        self.saves.poll();
        self.encyclopedia.save = self.saves.snapshot.clone();
        if let Some(atlas) = &mut self.atlas {
            atlas.set_save(self.saves.snapshot.clone());
        }
        self.events.save = self.saves.snapshot.clone();
        self.crafting.snapshot = self.saves.snapshot.clone();
        if self.screen == AppScreen::Map3d && !self.unfinished.map_3d {
            self.screen = AppScreen::Map;
        }
        self.tabs(ctx);
        if let Some((key, Ok(()))) = self.data_manager.poll() {
            self.changed_data(ctx, data_manager::affects_map(&key));
        }
        if self.show_setup {
            self.setup.ui(ctx);
            if self.setup.back_requested {
                self.setup.back_requested = false;
                self.show_setup = false;
                ctx.request_repaint();
            }
            // A worker may finish between the update poll and drawing its setup page.
            if self.setup.ready {
                ctx.request_repaint();
            }
            return;
        }
        if matches!(self.screen, AppScreen::Map | AppScreen::Map3d) {
            self.profile_toolbar(ctx);
        }
        if let Some(atlas) = &mut self.atlas {
            self.display.apply(&mut atlas.names);
            atlas.set_save(self.saves.snapshot.clone());
            atlas.update_floating_island_bounds();
            atlas.update_floating_island_depth(ctx);
            atlas.object_renders_enabled = self.unfinished.object_renders;
            atlas.alien_arches_enabled = self.unfinished.alien_arches;
            if !atlas.object_renders_enabled {
                // Turning an experimental feature off also stops its active
                // renders; hidden controls must never leave objects enabled.
                atlas.alien_bases = false;
                atlas.degasi_bases = false;
                atlas.alien_base_textures = false;
                atlas.degasi_base_textures = false;
                atlas.render_wrecks = false;
                atlas.render_lifepods = false;
                atlas.render_props = false;
                atlas.object_textures = false;
                atlas.aurora_texture = false;
            }
            if !atlas.alien_arches_enabled {
                atlas.overlays.disable_arches();
            }
            atlas.group_list = true;
            atlas.landmarks = false;
            atlas.hover_tooltip = false;
        }
        self.encyclopedia.display = self.display;
        self.events.display = self.display;
        if let Some(position)=self.atlas.as_mut().and_then(|a|a.picked_site.take()){
            self.companion.add_site(position);self.screen=AppScreen::PlanningTools;
        }
        match self.screen {
            AppScreen::BasePlanning => {
                if self.base_planner.ui(ctx, frame) {
                    self.open_setup(setup::Setup::section_import("base-planner".into()));
                }
            }
            AppScreen::Settings => self.settings(ctx),
            AppScreen::Map3d => {
                if self.saves.map_toolbar(ctx) {
                    self.screen = AppScreen::Saves;
                }
                let import = if let Some(atlas) = &mut self.atlas {
                    atlas.marker_scale = self.marker_scale;
                    atlas.interface_shared(ctx, Some((&mut self.map3d, frame)))
                } else {
                    self.map3d.ui(ctx, frame, None)
                };
                if import {
                    self.open_setup(setup::Setup::section_import("mesh3d".into()));
                }
            }
            AppScreen::Saves => {
                self.saves.ui(ctx);
            }
            AppScreen::GameData => {
                if let Some(action) =
                    self.data_manager
                        .ui(ctx, &storage::data_dir(), self.map_restart)
                {
                    match action {
                        data_manager::Action::Profile(request) => {
                            let background = request.background;
                            let mut setup = setup::Setup::profile_import(request);
                            if background && setup.start_saved(ctx) {
                                self.background_imports.push(setup);
                                ctx.request_repaint();
                            } else {
                                self.open_setup(setup);
                            }
                        }
                        data_manager::Action::Restart => self.restart(ctx),
                        data_manager::Action::Import(key) => {
                            self.open_setup(setup::Setup::section_import(key));
                        }
                        data_manager::Action::Delete(key) => {
                            self.events.stop_audio();
                            self.data_manager.delete(storage::data_dir(), key);
                        }
                    }
                }
            }

            AppScreen::Map => {
                if self.saves.map_toolbar(ctx) {
                    self.screen = AppScreen::Saves;
                }
                if let Some(atlas) = &mut self.atlas {
                    atlas.marker_scale = self.marker_scale;
                    atlas.interface_maps(ctx, None, Some((&mut self.map3d, frame)));
                } else {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if self.map_restart && self.map_error.is_none() {
                            ui.heading("Map data imported");
                            ui.label("Restart Atlas to open the updated map.");
                            if ui.button("Restart Atlas").clicked() {
                                self.restart(ctx);
                            }
                        } else {
                            ui.heading("Map data is unavailable");
                            if let Some(error) = &self.map_error {
                                ui.label(error);
                            }
                            if ui.button("Open game data").clicked() {
                                self.screen = AppScreen::GameData;
                            }
                        }
                    });
                }
            }
            AppScreen::Encyclopedia => {
                if self.encyclopedia.ui_with_frame(ctx, frame) {
                    self.open_setup(setup::Setup::encyclopedia_import());
                }
            }
            AppScreen::PlanningTools => {
                self.companion.sidebar(ctx);
                if !matches!(self.companion.view,companion::View::Blueprints|companion::View::Fuel){
                    let share=(self.companion.view==companion::View::Sharing).then(||companion::ShareInput{
                        base:self.base_planner.share_plan(),
                    });
                    if let Some(action)=self.companion.ui(ctx,&storage::data_dir(),self.saves.snapshot.as_deref(),self.atlas.as_ref(),share){self.companion_action(action);}
                }else{
                let base_load=self.base_planner.summary().consumption;
                if let Some(action)=self.planning_tools.ui(ctx,&storage::data_dir(),self.saves.snapshot.as_deref(),base_load,if self.companion.view==companion::View::Fuel{planning::ToolPage::Fuel}else{planning::ToolPage::Blueprints}){match action{
                    planning::Action::Import=>self.open_setup(setup::Setup::section_import("planning".into())),
                    planning::Action::Map(tech)=>{
                        if let Some(atlas)=&mut self.atlas{
                            let prefab=tech.strip_prefix("site:").and_then(|id|atlas.overlays.sites.iter().enumerate().find(|(_,site)|site.id==id)).map(|(index,site)|{
                                atlas.center=[site.position_xyz[0],site.position_xyz[2]];atlas.pick=Some(Pick::Site(index));site.prefab.clone()
                            });
                            atlas.selected=atlas.meta.types.iter().enumerate().filter(|(_,e)|prefab.as_ref().map(|p|e.prefab==*p).unwrap_or(e.tech==tech)).map(|(i,_)|i).collect();
                            atlas.placed=true;atlas.spawn=true;atlas.only_current_layer=false;atlas.dirty=true;self.screen=AppScreen::Map;
                        }else{self.open_setup(setup::Setup::section_import("map".into()));}
                    },
                }}
            }
            }
            AppScreen::Crafting => {
                if self.crafting.ui(ctx) {
                    self.open_setup(setup::Setup::crafting_import());
                }
            }
            AppScreen::Events => {
                if self.events.ui(ctx) {
                    self.open_setup(setup::Setup::events_import());
                }
            }
        }
    }
    fn on_exit(&mut self, context: Option<&eframe::glow::Context>) {
        if let Some(atlas) = &mut self.atlas {
            atlas.on_exit(context);
        }
        if let Some(gl) = context {
            self.map3d.destroy(gl);
            self.base_planner.destroy(gl);
        }
        self.setup.cancel();
        for setup in &self.background_imports {
            setup.cancel();
        }
        self.crafting.save();
        let _ = std::fs::create_dir_all(setup::app_dir());
        if let Ok(bytes) = serde_json::to_vec_pretty(
            &serde_json::json!({"text_size":self.text_size,"marker_scale":self.marker_scale,"display":self.display,"unfinished":self.unfinished,"selected_map_profile":self.selected_map_profile,"render_floating_island":self.atlas.as_ref().is_none_or(|a| a.render_floating_island),"terrain_lod":self.atlas.as_ref().is_none_or(|a| a.terrain_lod)}),
        ) {
            let _ = std::fs::write(setup::app_dir().join("preferences.json"), bytes);
        }
    }
}
// Centralize font sizes and secondary text contrast so tabs share the same preferences.
fn configure_reading_text(ctx: &egui::Context, size: f32) {
    ctx.style_mut(|style| {
        style.visuals.override_text_color = None;
        style.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(220, 232, 239);
        style.visuals.weak_text_color = Some(Color32::from_rgb(144, 164, 176));
        style.visuals.weak_text_alpha = 0.8;
        for (kind, points) in [
            (egui::TextStyle::Body, size),
            (egui::TextStyle::Button, size),
            (egui::TextStyle::Small, size - 2.0),
            (egui::TextStyle::Heading, size + 8.0),
            (egui::TextStyle::Monospace, size - 1.0),
        ] {
            if let Some(font) = style.text_styles.get_mut(&kind) {
                font.size = points;
            }
        }
    });
}
fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some("--atlas-base-benchmark") {
        if let Err(error) = base_planner::benchmark_cpu(
            std::env::args_os()
                .skip(2)
                .map(std::path::PathBuf::from)
                .collect(),
        ) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--atlas-export-worker") {
        return map3d::run_export_worker(std::env::args_os().nth(2).map(std::path::PathBuf::from));
    }
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1450.0, 930.0])
        .with_min_inner_size([1050.0, 680.0]);
    // macOS obtains the Dock icon from CFBundleIconFile (Atlas.icns).
    // An explicit empty icon suppresses eframe's default-icon fallback while
    // leaving the native bundle icon untouched (omitting it uses the egui logo).
    #[cfg(target_os = "macos")]
    let viewport = viewport.with_icon(egui::IconData::default());
    #[cfg(not(target_os = "macos"))]
    let viewport = viewport.with_icon(egui::IconData {
        rgba: include_bytes!("../assets/atlas-icon.rgba").to_vec(),
        width: 256,
        height: 256,
    });
    eframe::run_native(
        "Atlas",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(DistributionApp::new(cc)))),
    )
}

#[cfg(test)]
mod interface_tests {
    use super::*;
    #[test]
    fn authored_sites_follow_objects_selection() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        for (needle, expected) in [
            ("/Environment/Geyser.prefab", Kind::Geyser),
            (
                "/Environment/ThermalVent_Dark_Huge.prefab",
                Kind::ThermalVent,
            ),
        ] {
            let index = atlas
                .meta
                .types
                .iter()
                .position(|entity| entity.prefab.ends_with(needle))
                .unwrap();
            assert_eq!(kind(&atlas.meta.types[index]), expected);
            atlas.selected.insert(index);
        }
        atlas.refresh();
        assert!(!atlas.overlays.none_selected());
        atlas.selected.clear();
        atlas.refresh();
        assert!(atlas.overlays.none_selected());
    }
    #[test]
    fn loaded_search_matches_names_categories_and_identifiers() {
        assert!(loaded_matches("peeper", "Fauna", "Peeper:uuid", "Peeper"));
        assert!(loaded_matches("fauna", "Fauna", "Peeper:uuid", "Peeper"));
        assert!(loaded_matches("uuid", "Fauna", "Peeper:uuid", "Peeper"));
        assert!(loaded_matches("", "Fauna", "Peeper:uuid", "Peeper"));
        assert!(!loaded_matches(
            "limestone",
            "Fauna",
            "Peeper:uuid",
            "Peeper"
        ));
    }
    #[test]
    fn saved_object_inspector_keeps_inventories_with_their_owner_and_uses_category_colors() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        let prefab = atlas.meta.types[0].id.clone();
        let expected_color = kind_color(kind(&atlas.meta.types[0]));
        atlas.set_save(Some(std::sync::Arc::new(serde_json::json!({
            "map_objects":[
                {"category":"Loaded Slots","class_id":prefab,"name":"Saved fauna","position":[0,0,0],"inventory":[]},
                {"category":"Player","name":"Player","position":[0,0,0],"inventory":[]},
                {"category":"Storage","name":"Locker","position":[0,0,0],"inventory":["Locker quartz","Locker quartz"]}
            ],"inventories":{"Player":["Player titanium"],"Equipment":[]}
        }))));
        assert_eq!(atlas.save_marker_colors[0], expected_color);
        let mut render = |index| {
            atlas.pick = Some(Pick::SaveObject(index));
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| atlas.details(ui));
            });
            output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        render(0);
        let fauna = render(0);
        assert!(!fauna.contains("Player inventory"));
        assert!(!fauna.contains("Player titanium"));
        assert!(!fauna.contains("Inventory"));
        let player = render(1);
        assert!(player.contains("Player titanium"));
        let locker = render(2);
        assert!(locker.contains("Locker quartz ×2"));
        assert!(!locker.contains("Player titanium"));
    }
    #[test]
    fn loaded_category_expansion_preserves_visible_independent_checkboxes() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let peeper = atlas
            .meta
            .types
            .iter()
            .find(|e| e.tech == "Peeper")
            .unwrap();
        let row = format!("{} (2)", atlas.names.label(peeper));
        let object =
            serde_json::json!({"class_id":peeper.id,"category":"Loaded Slots","position":[0,-1,0]});
        atlas.set_save(Some(std::sync::Arc::new(
            serde_json::json!({"map_objects":[object.clone(),object]}),
        )));
        for label in ["Save Data", "Loaded Slots", "Fauna"] {
            let output = frame(&mut atlas, &ctx, vec![]);
            let pos = text_position(&output, label);
            click(&mut atlas, &ctx, pos);
        }
        assert!(atlas.selected_loaded_types.is_empty());
        let output = frame(&mut atlas, &ctx, vec![]);
        let pos = text_position(&output, &row);
        click(&mut atlas, &ctx, pos);
        assert_eq!(atlas.selected_loaded_types.len(), 1);
        let output = frame(&mut atlas, &ctx, vec![]);
        let pos = text_position(&output, "Fauna");
        click(&mut atlas, &ctx, pos);
        assert_eq!(atlas.selected_loaded_types.len(), 1);
        let output = frame(&mut atlas, &ctx, vec![]);
        let pos = text_position(&output, "Fauna");
        click(&mut atlas, &ctx, pos);
        let output = frame(&mut atlas, &ctx, vec![]);
        text_position(&output, &row);
    }
    #[test]
    fn saved_markers_follow_depth_controls_and_refresh_names_without_a_new_save() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        atlas.layer = 4;
        atlas.min_y = -100.0;
        atlas.max_y = 0.0;
        assert!(!atlas.saved_position_visible([0.0, -20.0, 0.0], 1, "Loaded Slots"));
        assert!(!atlas.saved_position_visible([0.0, -200.0, 0.0], 4, "Loaded Slots"));
        assert!(atlas.saved_position_visible([0.0, -20.0, 0.0], 4, "Loaded Slots"));
        atlas.locators_across_layers = true;
        assert!(atlas.saved_position_visible([0.0, -20.0, 0.0], 1, "Player"));
        atlas.locators_across_layers = false;
        assert!(!atlas.saved_position_visible([0.0, -20.0, 0.0], 1, "Player"));
        atlas.save_storage = false;
        assert!(!atlas.saved_kind_enabled("Storage"));
        let entity = &atlas.meta.types[0];
        let snapshot = std::sync::Arc::new(
            serde_json::json!({"map_objects":[{"category":"Loaded Slots","class_id":entity.id,"position":[0,-20,0]}]}),
        );
        atlas.set_save(Some(snapshot.clone()));
        atlas.names.show_techtype = true;
        atlas.set_save(Some(snapshot));
        let label = &atlas
            .loaded_groups
            .values()
            .next()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .0;
        assert_eq!(label, &atlas.names.label(&atlas.meta.types[0]));
    }
    #[test]
    fn save_overlay_indexes_are_cached_and_default_to_no_loaded_markers() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        let id = atlas.meta.types[0].id.clone();
        let object = serde_json::json!({"class_id":id,"category":"Loaded Slots","name":"Synthetic","position":[0.0,0.0,0.0]});
        let snapshot = std::sync::Arc::new(serde_json::json!({"map_objects":vec![object;20000]}));
        atlas.set_save(Some(snapshot.clone()));
        assert!(atlas.selected_loaded_types.is_empty());
        assert!(atlas.save_regular_indices.is_empty());
        assert_eq!(atlas.loaded_indices.len(), 1);
        assert_eq!(atlas.loaded_indices.values().next().unwrap().len(), 20000);
        let before = atlas.loaded_indices.values().next().unwrap().as_ptr();
        let start = std::time::Instant::now();
        for _ in 0..1000 {
            atlas.set_save(Some(snapshot.clone()));
        }
        eprintln!("1000 unchanged save updates: {:?}", start.elapsed());
        assert_eq!(
            before,
            atlas.loaded_indices.values().next().unwrap().as_ptr()
        );
        let start = std::time::Instant::now();
        for _ in 0..5 {
            frame(&mut atlas, &ctx, vec![]);
        }
        eprintln!(
            "5 map frames with 20000 unchecked saved objects: {:?}",
            start.elapsed()
        );
        atlas.set_save(None);
        assert!(atlas.loaded_indices.is_empty());
    }

    fn frame(atlas: &mut Atlas, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1450.0, 930.0))),
                events,
                ..Default::default()
            },
            |ctx| atlas.interface(ctx),
        )
    }
    fn text_position(output: &egui::FullOutput, label: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing UI label {label}"))
    }
    fn click(atlas: &mut Atlas, ctx: &egui::Context, pos: Pos2) {
        frame(
            atlas,
            ctx,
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
        frame(
            atlas,
            ctx,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    #[test]
    fn unfinished_features_default_off_and_preferences_roundtrip() {
        let flags: Unfinished = serde_json::from_str("{}").unwrap();
        assert!(!flags.map_3d);
        assert!(!flags.object_renders && !flags.alien_arches);
        let flags = Unfinished {
            map_3d: true,
            object_renders: true,
            alien_arches: true,
        };
        let saved = serde_json::to_vec(&flags).unwrap();
        let loaded: Unfinished = serde_json::from_slice(&saved).unwrap();
        assert!(loaded.map_3d);
        assert!(loaded.object_renders && loaded.alien_arches);
    }
    #[test]
    fn top_tabs_switch_screens_and_preserve_map_state() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        atlas.center = [123.0, -456.0];
        let mut app = DistributionApp {
            atlas: Some(atlas),
            map3d: map3d::Viewer::new(std::env::temp_dir().join("atlas-no-3d")),
            encyclopedia: encyclopedia::Encyclopedia::new(
                std::env::temp_dir().join("atlas-no-encyclopedia"),
            ),
            planning_tools: Default::default(),
            companion:Default::default(),
            crafting: crafting::Crafting::new(
                std::env::temp_dir().join("atlas-no-crafting"),
                std::env::temp_dir().join("atlas-crafting-test-state"),
            ),
            base_planner: base_planner::Planner::new(
                std::env::temp_dir().join("atlas-no-planner"),
                std::env::temp_dir().join("atlas-planner-test-state"),
            ),
            events: events::Events::new(std::env::temp_dir().join("atlas-no-events")),
            text_size: 18.0,
            marker_scale: 1.0,
            display: Default::default(),
            unfinished: Unfinished {
                map_3d: true,
                ..Default::default()
            },
            screen: AppScreen::Map,
            setup: setup::Setup::new(None),
            show_setup: false,
            background_imports: Vec::new(),
            data_manager: Default::default(),
            map_restart: false,
            selected_map_profile: "legacy".into(),
            map_error: None,
            saves: Default::default(),
            storage: Default::default(),
        };
        configure_reading_text(&ctx, 22.0);
        app.show_setup = true;
        let mut render = |events| {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1050.0, 750.0))),
                    events,
                    ..Default::default()
                },
                |ctx| app.tabs(ctx),
            );
            (output, app.screen)
        };
        render(vec![]);
        for (label, expected) in [
            ("3D Map", AppScreen::Map3d),
            ("Encyclopedia", AppScreen::Encyclopedia),
            ("Crafting", AppScreen::Crafting),
            ("Events", AppScreen::Events),
            ("Game data", AppScreen::GameData),
            ("Saves", AppScreen::Saves),
            ("Settings", AppScreen::Settings),
            ("Map", AppScreen::Map),
        ] {
            let (output, _) = render(vec![]);
            let position = text_position(&output, label);
            assert!(position.x < 1050.0 && position.y < 100.0);
            if matches!(
                expected,
                AppScreen::GameData | AppScreen::Saves | AppScreen::Settings
            ) {
                assert!(position.x > 650.0, "management tabs should be on the right");
            } else {
                assert!(position.x < 650.0, "content tabs should stay on the left");
            }
            render(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            let (_, screen) = render(vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert!(screen == expected);
        }
        assert!(
            !app.show_setup,
            "Tabs must leave setup even when an import screen was open"
        );
        assert_eq!(app.atlas.as_ref().unwrap().center, [123.0, -456.0]);
        app.show_setup = true;
        app.screen = AppScreen::GameData;
        app.completed_setup_navigation(true);
        assert!(
            !app.show_setup,
            "Completed setup must reveal the Atlas screens"
        );
        assert!(app.screen == AppScreen::Map);
        app.screen = AppScreen::Encyclopedia;
        app.completed_setup_navigation(true);
        assert!(
            app.screen == AppScreen::Encyclopedia,
            "Background completion must preserve the current tab"
        );
        app.show_setup = true;
        app.screen = AppScreen::GameData;
        app.completed_setup_navigation(false);
        assert!(!app.show_setup);
        assert!(app.screen == AppScreen::GameData);
    }
    #[test]
    fn object_layer_toggle_is_shared_across_surface_and_cave_modes() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        assert!(atlas.only_current_layer);
        atlas.layer = 1;
        assert!(!atlas.in_layer([0., -900., 0.], 3, None));
        atlas.only_current_layer = false;
        assert!(atlas.in_layer([0., -900., 0.], 3, None));
        atlas.layer = 7;
        assert!(atlas.in_layer([0., 100., 0.], 0, None));
    }
    #[test]
    fn real_ui_go_pin_placement_and_clear_selection() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.0);
        atlas.pins.clear();
        atlas.goto = [120.0, -350.0];
        let output = frame(&mut atlas, &ctx, vec![]);
        let disclosure = text_position(&output, "Go to");
        click(&mut atlas, &ctx, disclosure);
        let output = frame(&mut atlas, &ctx, vec![]);
        let go = text_position(&output, "Go");
        click(&mut atlas, &ctx, go);
        assert_eq!(atlas.goto_marker, Some([120.0, -350.0]));
        assert_eq!(atlas.center, [120.0, -350.0]);
        let output = frame(&mut atlas, &ctx, vec![]);
        let clear_hitmarker = text_position(&output, "Clear hitmarker");
        click(&mut atlas, &ctx, clear_hitmarker);
        assert!(atlas.goto_marker.is_none());
        assert_eq!(atlas.center, [120.0, -350.0]);
        let output = frame(&mut atlas, &ctx, vec![]);
        let markers = text_position(&output, "Markers");
        click(&mut atlas, &ctx, markers);
        let output = frame(&mut atlas, &ctx, vec![]);
        let place = text_position(&output, "Place marker on map");
        click(&mut atlas, &ctx, place);
        assert!(atlas.placing_pin);
        click(&mut atlas, &ctx, Pos2::new(700.0, 450.0));
        assert_eq!(atlas.pins.len(), 1);
        assert!(!atlas.placing_pin);
        assert!(atlas.pins[0].position.iter().all(|v| v.is_finite()));
        let bytes = serde_json::to_vec(&atlas.pins).unwrap();
        let restored: Vec<CustomPin> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(restored[0].position, atlas.pins[0].position);
        let output = frame(&mut atlas, &ctx, vec![]);
        let markers = text_position(&output, "Markers");
        click(&mut atlas, &ctx, markers);
        atlas.selected.insert(0);
        let output = frame(&mut atlas, &ctx, vec![]);
        let clear = text_position(&output, "Clear selection");
        click(&mut atlas, &ctx, clear);
        assert!(atlas.selected.is_empty());
        assert_eq!(atlas.pins.len(), 1);
    }
    #[test]
    fn searched_category_closes_from_name_and_nearby_area() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.0);
        atlas.search = "Peeper".into();
        let output = frame(&mut atlas, &ctx, vec![]);
        let name = text_position(&output, "Fauna");
        click(&mut atlas, &ctx, name);
        let output = frame(&mut atlas, &ctx, vec![]);
        let has_row = |output: &egui::FullOutput| {
            output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text.starts_with("Peeper (")))
        };
        assert!(has_row(&output));
        click(&mut atlas, &ctx, name + Vec2::new(45.0, 0.0));
        let output = frame(&mut atlas, &ctx, vec![]);
        assert!(!has_row(&output));
        let output = frame(&mut atlas, &ctx, vec![]);
        assert!(!has_row(&output));
    }
    #[test]
    fn side_panels_can_be_hidden_and_reopened() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.0);
        let output = frame(&mut atlas, &ctx, vec![]);
        let toggle = text_position(&output, "Explore panel");
        click(&mut atlas, &ctx, toggle);
        assert!(!atlas.left_open);
        let output = frame(&mut atlas, &ctx, vec![]);
        let toggle = text_position(&output, "Explore panel");
        click(&mut atlas, &ctx, toggle);
        assert!(atlas.left_open);
        let output = frame(&mut atlas, &ctx, vec![]);
        text_position(&output, "Clear selection");
    }
    #[test]
    fn map_modes_keep_main_biomes_separate_from_small_caves_and_slice() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.0);
        let output = frame(&mut atlas, &ctx, vec![]);
        let caves = text_position(&output, "Small Caves");
        click(&mut atlas, &ctx, caves);
        assert!(atlas.small_caves);
        assert_eq!(atlas.layer, 7);
        assert_eq!(atlas.maps[7].names[0], "Grand Reef Deep");
        let orange = atlas
            .meta
            .types
            .iter()
            .position(|e| e.tech == "PrecursorKey_Orange")
            .unwrap();
        atlas.selected.insert(orange);
        atlas.dirty = true;
        frame(&mut atlas, &ctx, vec![]);
        assert!(
            atlas
                .visible_objects
                .iter()
                .any(|i| atlas.objects[*i].entity == orange)
        );
        atlas.cave_step = 1;
        // Drive the same mode transition used by a slider change.
        atlas.small_caves = false;
        let output = frame(&mut atlas, &ctx, vec![]);
        let caves = text_position(&output, "Small Caves");
        click(&mut atlas, &ctx, caves);
        assert_eq!(atlas.maps[7].names[0], "Sparse Reef Deep");
        atlas.cave_step = maps::small_cave_names().len();
        frame(&mut atlas, &ctx, vec![]);
        assert_eq!(atlas.layer, 6);
        let output = frame(&mut atlas, &ctx, vec![]);
        let biomes = text_position(&output, "Biomes");
        click(&mut atlas, &ctx, biomes);
        assert!(!atlas.small_caves);
        assert_eq!(atlas.layer, 1);
        assert!(
            !atlas
                .visible_objects
                .iter()
                .any(|i| atlas.objects[*i].entity == orange)
        );
        assert_eq!(atlas.biome_step, 1);
        assert_eq!(atlas.min_y, -2200.0);
    }
    #[test]
    fn shared_type_filter_controls_allow_multiple_and_clear_to_all() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.0);
        let output = frame(&mut atlas, &ctx, vec![]);
        let header = text_position(&output, "Type filters");
        click(&mut atlas, &ctx, header);
        let output = frame(&mut atlas, &ctx, vec![]);
        let scannable = text_position(&output, "Scannable");
        click(&mut atlas, &ctx, scannable);
        let output = frame(&mut atlas, &ctx, vec![]);
        let item = text_position(&output, "Item");
        click(&mut atlas, &ctx, item);
        assert!(
            atlas.filters.selected.contains("Scannable") && atlas.filters.selected.contains("Item")
        );
        for biome in &atlas.biome_inventory {
            for rows in biome.values() {
                for row in rows.values() {
                    assert!(
                        row.entities
                            .iter()
                            .all(|i| atlas.filters.matches(&atlas.meta.types[*i]))
                    );
                }
            }
        }
        let output = frame(&mut atlas, &ctx, vec![]);
        let clear = text_position(&output, "Clear filters");
        click(&mut atlas, &ctx, clear);
        assert!(atlas.filters.selected.is_empty());
        assert!(atlas.meta.types.iter().all(|e| atlas.filters.matches(e)));
    }
    #[test]
    fn small_caves_dropdown_selects_a_named_region() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.0);
        let output = frame(&mut atlas, &ctx, vec![]);
        let mode = text_position(&output, "Small Caves");
        click(&mut atlas, &ctx, mode);
        let output = frame(&mut atlas, &ctx, vec![]);
        let dropdown = text_position(&output, "Grand Reef Deep");
        click(&mut atlas, &ctx, dropdown);
        let output = frame(&mut atlas, &ctx, vec![]);
        let region = text_position(&output, "Sparse Reef Deep");
        click(&mut atlas, &ctx, region);
        assert_eq!(atlas.cave_step, 1);
        assert_eq!(atlas.maps[7].names[0], "Sparse Reef Deep");
    }
    #[test]
    fn starts_without_selected_objects_or_overlays() {
        if !assets::test_ready() {
            return;
        }
        let mut atlas = Atlas::from_context(&egui::Context::default());
        atlas.refresh();
        assert!(atlas.selected.is_empty());
        assert!(atlas.visible_objects.is_empty() && atlas.visible_slots.is_empty());
        assert!(atlas.selected_biome.is_none() && atlas.inspect_entity.is_none());
        assert!(!atlas.start_area && !atlas.landmarks && !atlas.lifepods);
        assert!(atlas.aurora_visible && atlas.biome_map);
        assert!(!atlas.biome_borders);
        assert!(atlas.overlays.none_selected());
    }
    #[test]
    fn expanded_categories_keep_checkboxes_inside_panel() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let row = ObjectRow {
            name: "Peeper".into(),
            ids: vec![0],
            placed: 0,
            slots: 20,
        };
        for _ in 0..3 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1450.0, 930.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::left("test_controls")
                        .exact_width(310.0)
                        .show(ctx, |ui| {
                            atlas.category_rows(
                                ui,
                                Kind::Fauna,
                                std::slice::from_ref(&row),
                                &BTreeSet::from([0]),
                                "test",
                                true,
                            );
                        });
                },
            );
        }
    }
    #[test]
    fn object_rows_do_not_fill_the_panel_height() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut checked = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 700.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let before = ui.cursor().min.y;
                    right_check(ui, "Peeper (0/20)", &mut checked, Color32::WHITE, false);
                    assert!(ui.cursor().min.y - before < 50.0);
                });
            },
        );
        assert!(!checked);
    }
}
