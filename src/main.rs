mod filters;
mod identifiers;
mod maps;
mod overlays;
mod setup;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2};
use std::collections::{BTreeMap, BTreeSet};
use subnautica_atlas::*;
const GOLD: Color32 = Color32::from_rgb(255, 193, 87);
#[derive(Clone, Copy)]
enum Pick {
    Object(usize),
    Slot(usize),
    Site(usize),
}
#[derive(serde::Serialize, serde::Deserialize)]
struct CustomPin {
    name: String,
    position: [f32; 2],
}
struct Atlas {
    names: identifiers::Names,
    pins: Vec<CustomPin>,
    placing_pin: bool,
    goto_marker: Option<[f32; 2]>,
    crater_outline: bool,
    crater_lines: Vec<[[f32; 2]; 2]>,
    cave_height: f32,
    cave_intervals: maps::CaveIntervals,
    batches: BTreeMap<[i32; 3], String>,
    meta: Metadata,
    objects: Vec<Placement>,
    slots: Vec<Slot>,
    maps: Vec<maps::MapView>,
    layer: usize,
    depth_view: bool,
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
    aurora_outline: bool,
    aurora_exploded: bool,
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
        Kind::PDA => Color32::from_rgb(120, 200, 255),
        Kind::DataBox => Color32::from_rgb(255, 215, 110),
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
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        ctx.set_style(style);
        let meta: Metadata =
            serde_json::from_str(assets::text("metadata.json")).expect("Validated game metadata");
        let objects = placements(assets::bytes("objects.bin")).unwrap();
        let slots = slots(assets::bytes("slots.bin")).unwrap();
        let batch_list: Vec<CaveBatch> =
            serde_json::from_str(assets::text("cave-batches.json")).unwrap();
        let batches: BTreeMap<_, _> = batch_list.into_iter().map(|b| (b.batch, b.biome)).collect();
        let mut maps = maps::load(ctx, &meta, &batches);
        let crater_lines = maps::crater_outline(&meta);
        let cave_intervals = maps::CaveIntervals::load();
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
            names: identifiers::Names::load(),
            pins,
            placing_pin: false,
            goto_marker: None,
            crater_outline: false,
            crater_lines,
            cave_height: -100.0,
            cave_intervals,
            batches,
            meta,
            objects,
            slots,
            maps,
            layer: 1,
            depth_view: true,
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
            overlays,
            aurora_outline: false,
            aurora_exploded: true,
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
            min_y: -2200.0,
            max_y: 200.0,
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
    fn reset_map_selection(&mut self) {
        self.dirty = true;
        self.inventory_layer = usize::MAX;
        self.selected_biome = None;
        self.highlight = None;
        self.hover_biome = None;
        self.hover_highlight = None;
        self.pick = None;
    }
    fn in_layer(&self, position: [f32; 3], layer: usize, slot_tag: Option<&str>) -> bool {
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
            self.layer == layer
        }
    }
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
        egui::CollapsingHeader::new(format!("Type filters ({})", self.filters.selected.len()))
            .id_salt("type_filters")
            .show(ui, |ui| {
                ui.small("Match any selected type. None selected shows all.");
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
        if self.names.show_techtype
            && let Some(entity) = self.meta.types.iter().find(|e| e.prefab == site.prefab)
        {
            self.names.label(entity)
        } else {
            site.name.clone()
        }
    }
    fn tech_panel(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("TechType information")
            .default_open(true)
            .show(ui, |ui| {
                if self.inspect_entity.is_none()
                    && let Some(Pick::Site(i)) = self.pick
                {
                    let site = &self.overlays.sites[i];
                    ui.strong(self.site_name(site));
                    for (key, value) in &site.properties {
                        ui.label(format!("{key}: {value}"));
                    }
                    ui.collapsing("Prefab", |ui| {
                        ui.small(&site.prefab);
                    });
                    return;
                }
                let Some(i) = self.inspect_entity else {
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
                            for id in &variants {
                                ui.selectable_value(
                                    &mut chosen,
                                    *id,
                                    self.meta.types[*id]
                                        .prefab
                                        .rsplit('/')
                                        .next()
                                        .unwrap_or(&self.meta.types[*id].prefab),
                                );
                            }
                        });
                    self.inspect_entity = Some(chosen);
                }
                let e = &self.meta.types[chosen];
                ui.strong(self.names.label(e));
                ui.label(format!("Pickupable: {}", self.filters.pickupable(e))).on_hover_text("Serialized enabled root Pickupable default. Scripts, containment and inventory room can change whether pickup succeeds. Not extracted means prefab coverage is missing.");
                let tech = self.names.tech_name(e).unwrap_or(&e.tech);
                if !tech.is_empty() { ui.label(format!("TechType: {}", self.names.internal(e))); }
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
                            properties.insert(key, value);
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
                ui.collapsing("Prefab", |ui| {
                    ui.small(&e.prefab);
                    ui.small(&e.id);
                });
            });
    }

    fn details(&mut self, ui: &mut egui::Ui) {
        if let Some(Pick::Site(i)) = self.pick {
            let site = &self.overlays.sites[i];
            ui.heading(self.site_name(site));
            let [x, y, z] = site.position_xyz;
            ui.label(format!("X {x:.1}   Y {y:.1}   Z {z:.1}"));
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
            ui.collapsing("Game source", |ui| {
                ui.small(&site.source);
                ui.small(&site.prefab);
            });
            return;
        }

        let Some(pick) = self.pick else {
            ui.label("Click a marker to inspect its coordinates and source.");
            return;
        };
        let (pos, source, key) = match pick {
            Pick::Site(_) => unreachable!("Site details handled above"),
            Pick::Object(i) => {
                let p = self.objects[i];
                ui.heading(self.names.label(&self.meta.types[p.entity]));
                ui.label("Fixed placement");
                ui.small(&self.meta.types[p.entity].prefab);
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
        ui.label(format!(
            "X {:.1}   Y {:.1}   Z {:.1}",
            pos[0], pos[1], pos[2]
        ));
        ui.label(format!("Depth {:.1} m", (-pos[1]).max(0.0)));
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
        ui.collapsing("Game source", |ui| {
            ui.small(format!("Build18/{}", self.meta.sources[source]));
        });
        if let Pick::Slot(i) = pick {
            let s = self.slots[i];
            ui.separator();
            ui.label(RichText::new("Possible contents").strong().color(GOLD));
            ui.small("Weights below are source weight ÷ slot density, before normalization and player-progress restrictions. These are possibilities, not guaranteed objects.");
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
        egui::TopBottomPanel::top("panel_toggles").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.toggle_value(&mut self.left_open, "Explore panel");
                ui.toggle_value(&mut self.right_open, "Information panel");
            });
        });
        egui::SidePanel::left("controls")
            .default_width(310.0)
            .width_range(270.0..=440.0)
            .show_animated(ctx, self.left_open, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("controls_scroll")
                    .show(ui, |ui| {
                        ui.heading("Explore");
                        ui.horizontal(|ui| {
                            if ui.button("Fit map").clicked() {
                                self.center = [0.0, 0.0];
                                self.zoom = 1.0;
                            }
                        });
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
                            .default_open(true)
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
                                    ui.label(LAYER_NAMES[self.biome_step]);
                                    ui.add(
                                        egui::Slider::new(&mut self.biome_step, 0..=5)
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
                                ui.collapsing("Options", |ui| {
                                    ui.checkbox(&mut self.depth_view, "Terrain Depth");
                                    ui.checkbox(&mut self.names.show_techtype, "Show TechType Name, ID")
                                        .on_hover_text("Use symbolic TechType names and numeric game IDs in both object lists and information. Objects without a TechType show their prefab name and explicitly labelled prefab ID.");
                                    self.dirty |= ui
                                        .checkbox(&mut self.placed, "Object placements")
                                        .changed();
                                    self.dirty |= ui
                                        .checkbox(&mut self.spawn, "Possible spawn slots")
                                        .changed();
                                    ui.add_enabled_ui(self.spawn, |ui| {
                                        self.dirty |= ui
                                            .checkbox(&mut self.all_slots, "All spawn slots")
                                            .changed();
                                    });
                                    self.dirty |=
                                        ui.checkbox(&mut self.landmarks, "Landmarks").changed();
                                    ui.checkbox(&mut self.grid, "Coordinate grid");
                                    ui.checkbox(&mut self.hover_tooltip, "Hover tooltip");
                                    ui.checkbox(&mut self.group_list, "Group list by category");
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
                                ui.collapsing("Overlays", |ui| {
                                    ui.checkbox(&mut self.crater_outline, "Outline crater");
                                    ui.checkbox(&mut self.start_area, "Lifepod 5 start area");
                                    ui.checkbox(&mut self.aurora_outline, "Aurora outline");
                                    if self.aurora_outline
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
                                    self.dirty |= ui
                                        .checkbox(&mut self.lifepods, "Wrecked Lifepods")
                                        .changed();
                                    self.overlays.controls(ui);
                                });
                                ui.collapsing("Vertical range", |ui| {
                                    self.dirty |= ui
                                        .add(
                                            egui::Slider::new(&mut self.min_y, -2200.0..=200.0)
                                                .text("Min Y"),
                                        )
                                        .changed();
                                    self.dirty |= ui
                                        .add(
                                            egui::Slider::new(&mut self.max_y, -2200.0..=200.0)
                                                .text("Max Y"),
                                        )
                                        .changed();
                                    if self.min_y > self.max_y {
                                        std::mem::swap(&mut self.min_y, &mut self.max_y);
                                    }
                                });
                            });
                        ui.separator();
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
                                        .hint_text("Search resources, creatures, wrecks…")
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
                                ui.small(
                                    "(fixed / slots): fixed placements / possible spawn slots",
                                );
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
                        .show(ui, |ui| self.biome_panel(ui));
                    ui.separator();
                    ui.collapsing("Location", |ui| self.details(ui));
                    ui.separator();
                    self.tech_panel(ui);
                    ui.separator();
                    ui.collapsing("Marker colors", |ui| {
                        for k in Kind::ALL {
                            ui.colored_label(kind_color(k), k.label());
                        }
                        ui.colored_label(
                            Color32::from_rgb(255, 100, 170),
                            "Lifepod 5 possible start area",
                        );
                        ui.small(
                            "Dots = placement · Small squares = possible slot · Gray = visited",
                        );
                    });
                    ui.collapsing("Biome legend", |ui| {
                        for (i, name) in self.maps[self.layer].names.iter().enumerate() {
                            ui.colored_label(color(i), name);
                        }
                    });
                    ui.small(format!(
                        "{} placements · {} slots",
                        self.objects.len(),
                        self.slots.len()
                    ));
                });
            });
        if self.dirty {
            self.refresh();
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::CollapsingHeader::new("Map")
                .default_open(true)
                .show(ui, |ui| {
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
                            let before =
                                unproject([(pos - mid).x, (pos - mid).y], self.center, scale);
                            self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.4, 150.0);
                            scale = base * self.zoom;
                            let after =
                                unproject([(pos - mid).x, (pos - mid).y], self.center, scale);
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
                    painter.image(
                        if self.depth_view {
                            self.maps[self.layer].depth.id()
                        } else {
                            self.maps[self.layer].biome.id()
                        },
                        Rect::from_min_max(screen(minx, maxz), screen(maxx, minz)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    for segment in &self.maps[self.layer].borders {
                        let point = |p: [f32; 2]| screen(minx + p[0] * 4.0, minz + p[1] * 4.0);
                        let a = point(segment[0]);
                        let b = point(segment[1]);
                        if rect.intersects(Rect::from_two_pos(a, b)) {
                            painter.line_segment(
                                [a, b],
                                Stroke::new(
                                    0.65_f32,
                                    Color32::from_rgba_unmultiplied(220, 240, 235, 95),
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
                    self.overlays.paint(&painter, screen, scale, self.layer);
                    if self.aurora_outline && self.layer <= 1 {
                        let mut bounds = Rect::NOTHING;
                        let polygons = if !self.aurora_exploded
                            && !self.aurora_shape.intact_polygons.is_empty()
                        {
                            &self.aurora_shape.intact_polygons
                        } else {
                            &self.aurora_shape.polygons
                        };
                        for polygon in polygons {
                            if polygon.len() < 3 {
                                continue;
                            }
                            let points: Vec<_> =
                                polygon.iter().map(|p| screen(p[0], p[1])).collect();
                            for point in &points {
                                bounds.extend_with(*point);
                            }
                            painter.add(egui::Shape::closed_line(
                                points,
                                Stroke::new(1.4_f32, Color32::from_rgb(245, 195, 115)),
                            ));
                        }
                        if bounds.is_positive() && rect.intersects(bounds) {
                            painter.text(
                                bounds.center(),
                                egui::Align2::CENTER_CENTER,
                                "AURORA",
                                egui::FontId::proportional(13.0),
                                GOLD,
                            );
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
                    let (site_nearest, site_count) = self.overlays.paint_sites(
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
                    // Thin dense clouds by screen cell, retaining the nearest raw point for inspection.
                    for (is_slot, indices) in
                        [(false, &self.draw_objects), (true, &self.draw_slots)]
                    {
                        for &i in indices {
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
                                if d < 100.0 && nearest.is_none_or(|(old, _)| d < old) {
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
                                    Rect::from_center_size(xy, Vec2::splat(2.4)),
                                    0.0,
                                    c,
                                );
                            } else {
                                painter.circle_filled(xy, 1.8, c);
                            }
                            drawn += 1;
                        }
                    }
                    if self.hover_tooltip
                        && let Some(mouse) = mouse
                    {
                        let p = unproject([(mouse - mid).x, (mouse - mid).y], self.center, scale);
                        let region =
                            region_at(&self.meta, &self.maps[self.layer].regions, p[0], p[1]);
                        let slot = self
                            .draw_slots
                            .iter()
                            .filter_map(|i| {
                                let s = self.slots[*i];
                                let distance =
                                    mouse.distance_sq(screen(s.position[0], s.position[2]));
                                (distance < 64.0).then_some((distance, *i))
                            })
                            .min_by(|a, b| a.0.total_cmp(&b.0))
                            .map(|(_, i)| i);
                        response.clone().on_hover_ui_at_pointer(|ui| {
                            ui.strong(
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
                                if let Some(name) = self.meta.slot_biomes.get(&s.biome.to_string())
                                {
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
                                    ui.small(format!(
                                        "… and {} more possible types",
                                        names.len() - 12
                                    ));
                                }
                            }
                        });
                    }
                    if response.clicked() && self.placing_pin {
                        if let Some(mouse) = mouse {
                            let position =
                                unproject([(mouse - mid).x, (mouse - mid).y], self.center, scale);
                            self.pins.push(CustomPin {
                                name: format!("Marker {}", self.pins.len() + 1),
                                position,
                            });
                            self.placing_pin = false;
                        }
                    } else if response.clicked() {
                        self.pick = nearest.map(|(_, p)| p);
                        match self.pick {
                            Some(Pick::Object(i)) => {
                                self.inspect_entity = Some(self.objects[i].entity)
                            }
                            Some(Pick::Site(_)) => self.inspect_entity = None,
                            _ => {}
                        }
                        if let Some(mouse) = mouse {
                            let pos =
                                unproject([(mouse - mid).x, (mouse - mid).y], self.center, scale);
                            let region = region_at(
                                &self.meta,
                                &self.maps[self.layer].regions,
                                pos[0],
                                pos[1],
                            );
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
                            egui::FontId::proportional(12.0),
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
                                    screen(minx + segment[0][0] * 4.0, minz + segment[0][1] * 4.0),
                                    screen(minx + segment[1][0] * 4.0, minz + segment[1][1] * 4.0),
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
                        };
                        let point = screen(p[0], p[2]);
                        painter.line_segment(
                            [point - Vec2::new(5.0, 0.0), point + Vec2::new(5.0, 0.0)],
                            Stroke::new(1.0_f32, Color32::WHITE),
                        );
                        painter.line_segment(
                            [point - Vec2::new(0.0, 5.0), point + Vec2::new(0.0, 5.0)],
                            Stroke::new(1.0_f32, Color32::WHITE),
                        );
                    }
                    painter.text(
                        rect.left_top() + Vec2::new(14.0, 14.0),
                        egui::Align2::LEFT_TOP,
                        "+Z / NORTH",
                        egui::FontId::proportional(14.0),
                        Color32::WHITE,
                    );
                    let bar = 100.0 * scale;
                    if bar < rect.width() * 0.8 {
                        let a = rect.left_bottom() + Vec2::new(16.0, -25.0);
                        painter.line_segment(
                            [a, a + Vec2::new(bar, 0.0)],
                            Stroke::new(2.0_f32, Color32::WHITE),
                        );
                        painter.text(
                            a + Vec2::new(0.0, -5.0),
                            egui::Align2::LEFT_BOTTOM,
                            "100 m",
                            egui::FontId::proportional(12.0),
                            Color32::WHITE,
                        );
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
                        "{} placed · {} slots · {} drawn{}",
                        self.visible_objects.len(),
                        self.visible_slots.len(),
                        drawn,
                        coords
                            .map(|p| format!(" · X {:.0}, Z {:.0}", p[0], p[1]))
                            .unwrap_or_default()
                    );
                    ui.small(format!("{}{}", self.status, depth_label));
                });
        });
    }
}
struct DistributionApp {
    atlas: Option<Atlas>,
    setup: setup::Setup,
}
impl DistributionApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let data = setup::app_dir().join("data");
        if !data.join("manifest.json").is_file() {
            return Self {
                atlas: None,
                setup: setup::Setup::new(None),
            };
        }
        let result = if data.join("manifest.json").is_file() {
            assets::load_directory(&data)
        } else {
            Err("Select your game folder to create this application's private data cache.".into())
        };
        match result {
            Ok(()) => Self {
                atlas: Some(Atlas::from_context(&cc.egui_ctx)),
                setup: setup::Setup::new(None),
            },
            Err(error) => Self {
                atlas: None,
                setup: setup::Setup::new(Some(error)),
            },
        }
    }
}
impl eframe::App for DistributionApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(atlas) = &mut self.atlas {
            atlas.update(ctx, frame);
            return;
        }
        self.setup.ui(ctx);
        if self.setup.ready {
            self.setup.ready = false;
            match assets::load_directory(&self.setup.data_dir) {
                Ok(()) => self.atlas = Some(Atlas::from_context(ctx)),
                Err(error) => {
                    self.setup = setup::Setup::new(Some(format!(
                        "Imported data could not be loaded: {error}"
                    )))
                }
            }
        }
    }
    fn on_exit(&mut self, context: Option<&eframe::glow::Context>) {
        if let Some(atlas) = &mut self.atlas {
            atlas.on_exit(context);
        } else {
            self.setup.cancel();
        }
    }
}
fn main() -> eframe::Result {
    eframe::run_native(
        "Atlas 1.0",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_icon(egui::IconData {
                    rgba: include_bytes!("../assets/atlas-icon.rgba").to_vec(),
                    width: 256,
                    height: 256,
                })
                .with_inner_size([1450.0, 930.0])
                .with_min_inner_size([1050.0, 680.0]),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(DistributionApp::new(cc)))),
    )
}

#[cfg(test)]
mod interface_tests {
    use super::*;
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
        let header = text_position(&output, "Type filters (0)");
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
        assert!(!atlas.start_area && !atlas.landmarks && !atlas.lifepods && !atlas.aurora_outline);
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
