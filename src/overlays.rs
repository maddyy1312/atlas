use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use subnautica_atlas::{Metadata, Placement, classify_layer};

#[derive(Deserialize)]
struct Radiation {
    center_xyz: [f32; 3],
    start_radius: f32,
    max_radius: f32,
}
#[derive(Deserialize)]
struct Explosion {
    center_xyz: [f32; 3],
    damage_radius: f32,
    force_radius: f32,
}
#[derive(Deserialize)]
struct Hazards {
    radiation: Radiation,
    explosion: Explosion,
}
#[derive(Deserialize)]
struct Route {
    name: String,
    points_xyz: Vec<[f32; 3]>,
}
#[derive(Deserialize)]
struct Routes {
    paths: Vec<Route>,
}
#[derive(Deserialize)]
struct BuildMap {
    width: usize,
    height: usize,
    world_size: f32,
    origin_xz: [f32; 2],
    mask_orientation: String,
}
#[derive(Deserialize)]
pub struct Site {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub position_xyz: [f32; 3],
    pub prefab: String,
    pub source: String,
    pub properties: BTreeMap<String, String>,
    #[serde(skip)]
    visit_alias: Option<String>,
}
impl Site {
    pub fn visit_key(&self) -> String {
        if let Some(alias) = &self.visit_alias {
            return alias.clone();
        }
        if self.id.starts_with("object:") {
            self.id.clone()
        } else {
            format!("site:{}", self.id)
        }
    }
}
const SITE_COLORS: [Color32; 4] = [
    Color32::from_rgb(255, 140, 70),
    Color32::from_rgb(90, 200, 255),
    Color32::from_rgb(150, 255, 180),
    Color32::from_rgb(220, 150, 255),
];
#[derive(Deserialize)]
struct Sites {
    sites: Vec<Site>,
}
pub struct Overlays {
    site_enabled: [bool; 4],
    pub sites: Vec<Site>,
    site_layers: Vec<usize>,
    radiation: bool,
    radiation_radius: f32,
    explosion: bool,
    treaders: bool,
    build_area: bool,
    hazards: Hazards,
    routes: Routes,
    build_map: BuildMap,
    build_texture: egui::TextureHandle,
}
impl Overlays {
    pub fn new(ctx: &egui::Context, meta: &Metadata, batches: &BTreeMap<[i32; 3], String>) -> Self {
        let sites: Sites =
            serde_json::from_str(subnautica_atlas::assets::text("overlay-sites.json"))
                .expect("Authored overlay sites");
        let site_layers = sites
            .sites
            .iter()
            .map(|s| classify_layer(meta, batches, s.position_xyz, None))
            .collect();
        let hazards: Hazards =
            serde_json::from_str(subnautica_atlas::assets::text("aurora-hazards.json"))
                .expect("Game hazard zones");
        let routes = serde_json::from_str(subnautica_atlas::assets::text("sea-treader-paths.json"))
            .expect("Game Sea Treader paths");
        let build_map: BuildMap =
            serde_json::from_str(subnautica_atlas::assets::text("mvb-placement.json"))
                .expect("Game construction mask");
        let mask = subnautica_atlas::assets::bytes("mvb-placement-mask.bin");
        assert_eq!(mask.len(), build_map.width * build_map.height);
        assert_eq!(build_map.mask_orientation, "row0-maxZ");
        let pixels = mask
            .iter()
            .map(|v| {
                if *v > 0 {
                    Color32::TRANSPARENT
                } else {
                    Color32::from_rgba_unmultiplied(255, 90, 110, 90)
                }
            })
            .collect();
        let build_texture = ctx.load_texture(
            "Vehicle Bay build mask",
            egui::ColorImage::new([build_map.width, build_map.height], pixels),
            egui::TextureOptions::NEAREST,
        );
        Self {
            site_enabled: [false; 4],
            sites: sites.sites,
            site_layers,
            radiation: false,
            radiation_radius: hazards.radiation.max_radius,
            explosion: false,
            treaders: false,
            build_area: false,
            hazards,
            routes,
            build_map,
            build_texture,
        }
    }
    pub fn link_placements(
        &mut self,
        meta: &Metadata,
        objects: &[Placement],
        visited: &mut BTreeSet<String>,
    ) {
        let prefabs: BTreeSet<_> = self.sites.iter().map(|s| s.prefab.as_str()).collect();
        let mut positions: std::collections::BTreeMap<&str, Vec<(usize, [f32; 3])>> =
            std::collections::BTreeMap::new();
        for (i, object) in objects.iter().enumerate() {
            let prefab = meta.types[object.entity].prefab.as_str();
            if prefabs.contains(prefab) {
                positions
                    .entry(prefab)
                    .or_default()
                    .push((i, object.position));
            }
        }
        for site in &mut self.sites {
            if site.id.starts_with("object:") {
                continue;
            }
            if let Some((index, _)) = positions
                .get(site.prefab.as_str())
                .into_iter()
                .flatten()
                .find(|(_, p)| {
                    p.iter()
                        .zip(site.position_xyz)
                        .all(|(a, b)| (*a - b).abs() < 0.02)
                })
            {
                let old = site.visit_key();
                let key = format!("object:{index}");
                if visited.remove(&old) {
                    visited.insert(key.clone());
                }
                site.visit_alias = Some(key);
            }
        }
    }
    #[cfg(test)]
    pub fn none_selected(&self) -> bool {
        !(self.radiation
            || self.explosion
            || self.treaders
            || self.build_area
            || self.site_enabled.iter().any(|v| *v))
    }
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        for (index, (kind, label)) in [
            ("ThermalVent", "Thermal vents"),
            ("Geyser", "Geysers"),
            ("PDA", "PDAs"),
            ("DataBox", "Data boxes"),
        ]
        .iter()
        .enumerate()
        {
            let count = self.sites.iter().filter(|s| s.kind == *kind).count();
            ui.checkbox(&mut self.site_enabled[index],egui::RichText::new(format!("{label} ({count})")).color(SITE_COLORS[index])).on_hover_text("Recorded authored locations within the current layer and Y range. Includes wreck/base prefab placeholders. Spawning, collection and blueprint progress are not simulated.");
        }
        ui.checkbox(&mut self.radiation,"Radiation leak radius").on_hover_text("Manual preview of the radiation sphere's horizontal reach across all depths. Actual exposure depends on depth, protection and game state; this does not read your save. Shown on islands / surface layers.");
        if self.radiation {
            ui.add(
                egui::Slider::new(
                    &mut self.radiation_radius,
                    0.0..=self.hazards.radiation.max_radius,
                )
                .suffix(" m"),
            );
            ui.horizontal(|ui| {
                if ui.button("Initial").clicked() {
                    self.radiation_radius = self.hazards.radiation.start_radius;
                }
                if ui.button("Maximum").clicked() {
                    self.radiation_radius = self.hazards.radiation.max_radius;
                }
                if ui.button("Cleared").clicked() {
                    self.radiation_radius = 0.0;
                }
            });
        }
        ui.checkbox(&mut self.explosion,"Explosion damage zone").on_hover_text(format!("One-time {} m damage sphere, projected across all depths. Not a persistent hazard. The separate {} m force wave is not drawn as a damage zone. Islands / surface layers.",self.hazards.explosion.damage_radius,self.hazards.explosion.force_radius));
        ui.checkbox(&mut self.treaders,"Sea Treader paths").on_hover_text("Authored route waypoints, traversed back and forth; creatures can graze and wander around them. Surface layer.");
        ui.checkbox(&mut self.build_area,"Vehicle Bay exclusion zone").on_hover_text("Exact Cyclops / rocket spawn-position mask: red excluded. The spawn point is offset from the bay and rotates with it. This is not a bay deployment guarantee. Seamoth and Prawn bypass this mask. Surface layer.");
        if self.build_area {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::from_rgb(255, 90, 110), "Excluded");
            });
        }
    }
    pub fn paint_sites(
        &self,
        painter: &egui::Painter,
        screen: impl Fn(f32, f32) -> Pos2,
        mouse: Option<Pos2>,
        view: (usize, [f32; 2]),
        visited: &BTreeSet<String>,
        visible: impl Fn([f32; 3]) -> bool,
    ) -> (Option<(f32, usize)>, usize) {
        let (layer, range) = view;
        let mut nearest = None;
        let mut count = 0;
        for (i, site) in self.sites.iter().enumerate() {
            let index = match site.kind.as_str() {
                "ThermalVent" => 0,
                "Geyser" => 1,
                "PDA" => 2,
                "DataBox" => 3,
                _ => continue,
            };
            if !self.site_enabled[index]
                || (layer < 6 && self.site_layers[i] != layer)
                || !visible(site.position_xyz)
                || site.position_xyz[1] < range[0]
                || site.position_xyz[1] > range[1]
            {
                continue;
            }
            let p = screen(site.position_xyz[0], site.position_xyz[2]);
            if !painter.clip_rect().contains(p) {
                continue;
            }
            count += 1;
            let color = if visited.contains(&site.visit_key()) {
                Color32::GRAY
            } else {
                SITE_COLORS[index]
            };
            if index == 0 {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        p + egui::vec2(0.0, -3.5),
                        p + egui::vec2(-3.0, 2.5),
                        p + egui::vec2(3.0, 2.5),
                    ],
                    color,
                    Stroke::NONE,
                ));
            } else if index == 1 {
                painter.circle_filled(p, 3.0, color);
            } else {
                painter.rect_filled(
                    Rect::from_center_size(p, egui::vec2(5.0, if index == 2 { 7.0 } else { 5.0 })),
                    0.5,
                    color,
                );
            }
            if let Some(mouse) = mouse {
                let distance = mouse.distance_sq(p);
                if distance < 100.0 && nearest.is_none_or(|(d, _)| distance < d) {
                    nearest = Some((distance, i));
                }
            }
        }
        (nearest, count)
    }
    pub fn paint(
        &self,
        painter: &egui::Painter,
        screen: impl Fn(f32, f32) -> Pos2,
        scale: f32,
        layer: usize,
    ) {
        if self.build_area && layer == 1 {
            let [x, z] = self.build_map.origin_xz;
            let span = self.build_map.world_size;
            painter.image(
                self.build_texture.id(),
                Rect::from_min_max(screen(x, z + span), screen(x + span, z)),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if layer <= 1 {
            for (enabled, pos, radius, color, label) in [
                (
                    self.radiation,
                    self.hazards.radiation.center_xyz,
                    self.radiation_radius,
                    Color32::from_rgb(240, 130, 240),
                    "Radiation",
                ),
                (
                    self.explosion,
                    self.hazards.explosion.center_xyz,
                    self.hazards.explosion.damage_radius,
                    Color32::from_rgb(255, 100, 90),
                    "Explosion damage",
                ),
            ] {
                if !enabled || radius <= 0.0 {
                    continue;
                }
                let point = screen(pos[0], pos[2]);
                let r = radius * scale;
                painter.circle_filled(point, r, color.gamma_multiply(0.10));
                painter.circle_stroke(point, r, Stroke::new(1.4_f32, color));
                painter.text(
                    point + egui::vec2(0.0, -r + 15.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{label} · {radius:.0} m"),
                    egui::FontId::proportional(12.0),
                    color,
                );
            }
        }
        if self.treaders && layer == 1 {
            for (index, route) in self.routes.paths.iter().enumerate() {
                let color = if index == 0 {
                    Color32::from_rgb(255, 220, 100)
                } else {
                    Color32::from_rgb(255, 155, 90)
                };
                let points: Vec<_> = route
                    .points_xyz
                    .iter()
                    .map(|p| screen(p[0], p[2]))
                    .collect();
                for p in &points {
                    painter.circle_filled(*p, 1.5, color);
                }
                if let Some(p) = points.get(points.len() / 2) {
                    painter.text(
                        *p + egui::vec2(8.0, -10.0),
                        egui::Align2::LEFT_BOTTOM,
                        route.name.replace("TreaderPath", "Sea Treader path "),
                        egui::FontId::proportional(12.0),
                        color,
                    );
                }
                painter.add(egui::Shape::line(points, Stroke::new(1.6_f32, color)));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enabled_overlays_render_finite_geometry() {
        if !subnautica_atlas::assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let meta: Metadata =
            serde_json::from_str(subnautica_atlas::assets::text("metadata.json")).unwrap();
        let mut overlays = Overlays::new(&ctx, &meta, &BTreeMap::new());
        overlays.radiation = true;
        overlays.explosion = true;
        overlays.treaders = true;
        overlays.build_area = true;
        overlays.site_enabled = [true; 4];
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 600.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (_, painter) =
                        ui.allocate_painter(egui::vec2(580.0, 580.0), egui::Sense::hover());
                    let screen = |x: f32, z: f32| Pos2::new(300.0 + x * 0.14, 300.0 - z * 0.14);
                    overlays.paint(&painter, screen, 0.14, 1);
                    let (_, count) = overlays.paint_sites(
                        &painter,
                        screen,
                        None,
                        (1, [-2200.0, 200.0]),
                        &BTreeSet::new(),
                        |_| true,
                    );
                    assert!(count > 100);
                });
            },
        );
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        assert!(!primitives.is_empty());
        for primitive in primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                assert!(
                    mesh.vertices
                        .iter()
                        .all(|v| v.pos.x.is_finite() && v.pos.y.is_finite())
                );
            }
        }
    }
    #[test]
    fn promoted_pda_visits_sync_with_object_placements_and_keep_old_checks() {
        if !subnautica_atlas::assets::test_ready() {
            return;
        }
        let meta: Metadata =
            serde_json::from_str(subnautica_atlas::assets::text("metadata.json")).unwrap();
        let objects =
            subnautica_atlas::placements(subnautica_atlas::assets::bytes("objects.bin")).unwrap();
        let mut overlays = Overlays::new(&egui::Context::default(), &meta, &BTreeMap::new());
        let site = overlays
            .sites
            .iter()
            .position(|s| s.kind == "PDA" && !s.id.starts_with("object:"))
            .unwrap();
        let old = overlays.sites[site].visit_key();
        let mut visited = BTreeSet::from([old.clone()]);
        overlays.link_placements(&meta, &objects, &mut visited);
        let key = overlays.sites[site].visit_key();
        assert!(key.starts_with("object:"));
        assert!(visited.contains(&key) && !visited.contains(&old));
        let index: usize = key.strip_prefix("object:").unwrap().parse().unwrap();
        assert_eq!(
            meta.types[objects[index].entity].prefab,
            overlays.sites[site].prefab
        );
    }
    #[test]
    fn source_overlays_load_without_default_selection() {
        if !subnautica_atlas::assets::test_ready() {
            return;
        }
        let meta: Metadata =
            serde_json::from_str(subnautica_atlas::assets::text("metadata.json")).unwrap();
        let overlays = Overlays::new(&egui::Context::default(), &meta, &BTreeMap::new());
        assert!(overlays.none_selected());
        assert_eq!(overlays.routes.paths.len(), 2);
        assert!(
            overlays
                .routes
                .paths
                .iter()
                .all(|r| !r.name.is_empty() && r.points_xyz.len() > 2)
        );
        assert!(overlays.hazards.radiation.max_radius > overlays.hazards.radiation.start_radius);
        assert!(overlays.hazards.explosion.force_radius > overlays.hazards.explosion.damage_radius);
    }
}
