use eframe::egui::{self, Color32};
use std::collections::{BTreeMap, BTreeSet};
use subnautica_atlas::*;
pub struct MapView {
    pub names: Vec<String>,
    pub regions: Vec<u16>,
    pub heights: Vec<f32>,
    pub biome: egui::TextureHandle,
    pub borders: Vec<[[f32; 2]; 2]>,
    pub depth: egui::TextureHandle,
}
pub fn load(
    ctx: &egui::Context,
    meta: &Metadata,
    batches: &BTreeMap<[i32; 3], String>,
) -> Vec<MapView> {
    let datasets: [&[u8]; 6] = [
        subnautica_atlas::assets::bytes("depth-islands.bin"),
        subnautica_atlas::assets::bytes("depth-surface.bin"),
        subnautica_atlas::assets::bytes("depth-jellyshroom.bin"),
        subnautica_atlas::assets::bytes("depth-lost-river.bin"),
        subnautica_atlas::assets::bytes("depth-ilz.bin"),
        subnautica_atlas::assets::bytes("depth-lava-lakes.bin"),
    ];
    datasets
        .iter()
        .enumerate()
        .map(|(layer, bytes)| {
            let heights: Vec<f32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            assert_eq!(heights.len(), meta.width * meta.height);
            let mut names: Vec<String> = if layer == 1 {
                meta.biomes.clone()
            } else if layer == 0 {
                vec!["Land".into()]
            } else {
                batches
                    .values()
                    .filter(|name| cave_layer(name) == Some(layer))
                    .cloned()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            };
            if layer > 1 {
                names.push(LAYER_NAMES[layer].into());
            }
            let mut regions = vec![REGION_NONE; heights.len()];
            for (i, h) in heights.iter().enumerate() {
                if layer == 1 {
                    regions[i] = subnautica_atlas::assets::bytes("biomes.bin")[i] as u16;
                    continue;
                }
                if !h.is_finite() {
                    continue;
                }
                if layer == 0 {
                    regions[i] = 0;
                    continue;
                }
                let x = meta.origin[0] + ((i % meta.width) as f32 + 0.5) * 4.0;
                let z = meta.origin[2] + ((i / meta.width) as f32 + 0.5) * 4.0;
                let name = batches.get(&batch_at(meta, [x, *h + 0.01, z]));
                regions[i] = name
                    .and_then(|n| names.iter().position(|v| v == n))
                    .unwrap_or(names.len() - 1) as u16;
            }
            render(ctx, meta, layer, names, regions, heights)
        })
        .collect()
}

fn contours(regions: &[u16], w: usize, h: usize, count: usize) -> Vec<[[f32; 2]; 2]> {
    let mut result = Vec::new();
    let present: BTreeSet<_> = regions.iter().copied().collect();
    for region in 0..count {
        if !present.contains(&(region as u16)) {
            continue;
        }
        let mut horizontal = vec![0.0f32; w * h];
        let mut field = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                for ox in -2isize..=2 {
                    let xx = (x as isize + ox).clamp(0, w as isize - 1) as usize;
                    if regions[y * w + xx] == region as u16 {
                        horizontal[y * w + x] += (3 - ox.abs()) as f32 / 9.0;
                    }
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                for oy in -2isize..=2 {
                    let yy = (y as isize + oy).clamp(0, h as isize - 1) as usize;
                    field[y * w + x] += horizontal[yy * w + x] * (3 - oy.abs()) as f32 / 9.0;
                }
            }
        }
        for y in 0..h - 1 {
            for x in 0..w - 1 {
                let values = [
                    field[y * w + x],
                    field[y * w + x + 1],
                    field[(y + 1) * w + x + 1],
                    field[(y + 1) * w + x],
                ];
                if values.iter().all(|v| *v >= 0.5) || values.iter().all(|v| *v < 0.5) {
                    continue;
                }
                let corners = [
                    [x as f32 + 0.5, y as f32 + 0.5],
                    [x as f32 + 1.5, y as f32 + 0.5],
                    [x as f32 + 1.5, y as f32 + 1.5],
                    [x as f32 + 0.5, y as f32 + 1.5],
                ];
                let mut points = Vec::new();
                for a in 0..4 {
                    let b = (a + 1) % 4;
                    if (values[a] >= 0.5) != (values[b] >= 0.5) {
                        let t = (0.5 - values[a]) / (values[b] - values[a]);
                        points.push([
                            corners[a][0] + t * (corners[b][0] - corners[a][0]),
                            corners[a][1] + t * (corners[b][1] - corners[a][1]),
                        ]);
                    }
                }
                for pair in points.as_chunks::<2>().0 {
                    result.push([pair[0], pair[1]]);
                }
            }
        }
    }
    result
}

fn render(
    ctx: &egui::Context,
    meta: &Metadata,
    layer: usize,
    names: Vec<String>,
    regions: Vec<u16>,
    heights: Vec<f32>,
) -> MapView {
    let mut bio = vec![];
    let mut depth = vec![];
    for y in (0..meta.height).rev() {
        for x in 0..meta.width {
            let i = y * meta.width + x;
            let h = heights[i];
            let r = regions[i];
            bio.push(if r == REGION_NONE {
                Color32::TRANSPARENT
            } else {
                super::color(r as usize)
            });
            if !h.is_finite() {
                depth.push(Color32::from_rgb(6, 21, 33));
                continue;
            }
            // Biome pigment is part of the terrain color, modulated by real height.
            let mut rgb = [0.0; 3];
            let mut total = 0.0;
            for oy in -2isize..=2 {
                for ox in -2isize..=2 {
                    let xx = (x as isize + ox).clamp(0, meta.width as isize - 1) as usize;
                    let yy = (y as isize + oy).clamp(0, meta.height as isize - 1) as usize;
                    let r = regions[yy * meta.width + xx];
                    if r == REGION_NONE {
                        continue;
                    }
                    let weight = ((3 - ox.abs()) * (3 - oy.abs())) as f32;
                    let c = super::color(r as usize);
                    for (v, channel) in rgb.iter_mut().zip([c.r(), c.g(), c.b()]) {
                        *v += channel as f32 * weight;
                    }
                    total += weight;
                }
            }
            let elevation = 1.35 - (-h / 3040.0).clamp(0.0, 1.0) * 0.55;
            for v in &mut rgb {
                *v = *v / total.max(1.0) * elevation;
            }
            let sample = |j: usize| {
                if heights[j].is_finite() {
                    heights[j]
                } else {
                    h
                }
            };
            let dx = sample(y * meta.width + (x + 1).min(meta.width - 1))
                - sample(y * meta.width + x.saturating_sub(1));
            let dz = sample((y + 1).min(meta.height - 1) * meta.width + x)
                - sample(y.saturating_sub(1) * meta.width + x);
            let dot = (-dx * 0.4 + 8.0 * 0.8 + dz * 0.4) / (dx * dx + 64.0 + dz * dz).sqrt();
            let light = (0.65 + 0.35 * dot).clamp(0.3, 1.0);
            depth.push(Color32::from_rgb(
                (rgb[0] * light) as u8,
                (rgb[1] * light) as u8,
                (rgb[2] * light) as u8,
            ));
        }
    }
    let borders = contours(&regions, meta.width, meta.height, names.len());
    MapView {
        borders,
        names,
        regions,
        heights,
        biome: ctx.load_texture(
            format!("Biomes {layer}"),
            egui::ColorImage::new([meta.width, meta.height], bio),
            egui::TextureOptions::NEAREST,
        ),
        depth: ctx.load_texture(
            format!("Depth {layer}"),
            egui::ColorImage::new([meta.width, meta.height], depth),
            egui::TextureOptions::LINEAR,
        ),
    }
}

pub fn crater_outline(meta: &Metadata) -> Vec<[[f32; 2]; 2]> {
    let void = meta
        .biomes
        .iter()
        .position(|v| v == "void")
        .expect("Game void biome");
    let regions: Vec<_> = subnautica_atlas::assets::bytes("biomes.bin")
        .iter()
        .map(|b| if *b as usize == void { REGION_NONE } else { 0 })
        .collect();
    contours(&regions, meta.width, meta.height, 1)
}
pub struct CaveIntervals {
    offsets: Vec<u32>,
    pairs: Vec<[f32; 2]>,
}
impl CaveIntervals {
    pub fn load() -> Self {
        let offsets = subnautica_atlas::assets::bytes("cave-interval-offsets.bin")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        let pairs = subnautica_atlas::assets::bytes("cave-intervals.bin")
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| {
                [
                    f32::from_le_bytes(b[..4].try_into().unwrap()),
                    f32::from_le_bytes(b[4..].try_into().unwrap()),
                ]
            })
            .collect();
        Self { offsets, pairs }
    }
    pub fn contains(&self, meta: &Metadata, position: [f32; 3], height: f32) -> bool {
        map_index(meta, position[0], position[2]).is_some_and(|i| {
            self.pairs[self.offsets[i] as usize..self.offsets[i + 1] as usize]
                .iter()
                .any(|p| {
                    p[0] <= height
                        && p[1] >= height
                        && position[1] >= p[0] - 2.0
                        && position[1] <= p[1] + 2.0
                })
        })
    }
    pub fn view(
        &self,
        ctx: &egui::Context,
        meta: &Metadata,
        batches: &BTreeMap<[i32; 3], String>,
        height: f32,
    ) -> MapView {
        let mut names: Vec<String> = batches
            .values()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        names.push("Cave".into());
        let mut heights = vec![f32::NAN; meta.width * meta.height];
        let mut regions = vec![REGION_NONE; heights.len()];
        for z in 0..meta.height {
            for x in 0..meta.width {
                let j = z * meta.width + x;
                let floor = self.pairs[self.offsets[j] as usize..self.offsets[j + 1] as usize]
                    .iter()
                    .find(|p| p[0] <= height && p[1] >= height)
                    .map(|p| p[0]);
                if let Some(floor) = floor {
                    let world = [
                        meta.origin[0] + x as f32 * 4.0 + 2.0,
                        height,
                        meta.origin[2] + z as f32 * 4.0 + 2.0,
                    ];
                    let region = batches
                        .get(&batch_at(meta, world))
                        .and_then(|n| names.iter().position(|v| v == n))
                        .unwrap_or(names.len() - 1) as u16;
                    heights[j] = floor;
                    regions[j] = region;
                }
            }
        }
        render(ctx, meta, 6, names, regions, heights)
    }
}

const SMALL_CAVES: [&str; 15] = [
    "Grand Reef Deep",
    "Sparse Reef Deep",
    "Safe Shallows Caves",
    "Kelp Forest Caves",
    "Grassy Plateaus Caves",
    "Mushroom Forest Caves",
    "Bulb Zone Caves",
    "Underwater Islands Caves",
    "Grand Reef Caves",
    "Sparse Reef Caves",
    "Blood Kelp Caves",
    "Mountains Caves",
    "Mountain Island Caves",
    "Dunes Caves",
    "Sea Treader Caves",
];
pub fn small_cave_names() -> &'static [&'static str] {
    &SMALL_CAVES
}
fn small_slot_group(name: &str) -> usize {
    let n = name.to_ascii_lowercase();
    if n.starts_with("deepgrandreef_") {
        return 1;
    }
    if n.starts_with("sparsereef_deep") {
        return 2;
    }
    if !n.contains("cave") && !n.contains("shelltunnel") {
        return 0;
    }
    for (prefix, group) in [
        ("safeshallows_", 3),
        ("kelp_", 4),
        ("grassyplateaus_", 5),
        ("mushroomforest_", 6),
        ("kooshzone_", 7),
        ("underwaterislands_", 8),
        ("grandreef_", 9),
        ("sparsereef_", 10),
        ("bloodkelp_", 11),
        ("mountains_island", 13),
        ("mountains_", 12),
        ("dunes_", 14),
        ("seatreaderpath_", 15),
    ] {
        if n.starts_with(prefix) {
            return group;
        }
    }
    0
}
impl CaveIntervals {
    pub fn small_view(
        &self,
        ctx: &egui::Context,
        meta: &Metadata,
        _batches: &BTreeMap<[i32; 3], String>,
        index: usize,
    ) -> MapView {
        assert!(index < SMALL_CAVES.len());
        let groups = subnautica_atlas::assets::bytes("small-cave-groups.bin");
        let surface_groups = subnautica_atlas::assets::bytes("small-cave-surface-groups.bin");
        let surface = subnautica_atlas::assets::bytes("depth-surface.bin");
        let mut heights = vec![f32::NAN; meta.width * meta.height];
        let mut regions = vec![REGION_NONE; heights.len()];
        for i in 0..heights.len() {
            let range = self.offsets[i] as usize..self.offsets[i + 1] as usize;
            for (group, pair) in groups[range.clone()].iter().zip(&self.pairs[range]) {
                if *group as usize == index + 1 && (!heights[i].is_finite() || pair[0] > heights[i])
                {
                    heights[i] = pair[0];
                }
            }
            if surface_groups[i] as usize == index + 1 {
                let value = f32::from_le_bytes(surface[i * 4..i * 4 + 4].try_into().unwrap());
                if !heights[i].is_finite() || value > heights[i] {
                    heights[i] = value;
                }
            }
            if heights[i].is_finite() {
                regions[i] = 0;
            }
        }
        render(
            ctx,
            meta,
            index + 7,
            vec![SMALL_CAVES[index].into()],
            regions,
            heights,
        )
    }
    pub fn contains_small(
        &self,
        meta: &Metadata,
        _batches: &BTreeMap<[i32; 3], String>,
        position: [f32; 3],
        index: usize,
        slot_tag: Option<&str>,
    ) -> bool {
        self.small_group(meta, position, slot_tag) == Some(index)
    }
    pub fn small_group(
        &self,
        meta: &Metadata,
        position: [f32; 3],
        slot_tag: Option<&str>,
    ) -> Option<usize> {
        let i = map_index(meta, position[0], position[2])?;
        if let Some(tag) = slot_tag {
            let group = small_slot_group(tag);
            if group != 0 {
                return Some(group - 1);
            }
        }
        let groups = subnautica_atlas::assets::bytes("small-cave-groups.bin");
        let range = self.offsets[i] as usize..self.offsets[i + 1] as usize;
        for (group, pair) in groups[range.clone()].iter().zip(&self.pairs[range]) {
            if *group > 0 && position[1] >= pair[0] - 2.0 && position[1] <= pair[1] + 2.0 {
                return Some(*group as usize - 1);
            }
        }
        let group = subnautica_atlas::assets::bytes("small-cave-surface-groups.bin")[i];
        if group == 0 {
            return None;
        }
        let floor = subnautica_atlas::assets::bytes("depth-surface.bin");
        let ceilings = subnautica_atlas::assets::bytes("small-cave-surface-ceilings.bin");
        let floor = f32::from_le_bytes(floor[i * 4..i * 4 + 4].try_into().unwrap());
        let ceiling = f32::from_le_bytes(ceilings[i * 4..i * 4 + 4].try_into().unwrap());
        (position[1] >= floor - 4.0 && position[1] <= ceiling).then_some(group as usize - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_caves_have_distinct_authored_regions_and_vertical_membership() {
        if !subnautica_atlas::assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let meta: Metadata =
            serde_json::from_str(subnautica_atlas::assets::text("metadata.json")).unwrap();
        let batches = BTreeMap::new();
        let cave = CaveIntervals::load();
        let groups = subnautica_atlas::assets::bytes("small-cave-groups.bin");
        assert_eq!(groups.len(), cave.pairs.len());
        assert_eq!(small_cave_names()[0], "Grand Reef Deep");
        assert_eq!(small_cave_names()[1], "Sparse Reef Deep");
        for index in 0..small_cave_names().len() {
            let j = groups
                .iter()
                .position(|g| *g as usize == index + 1)
                .expect("Nonempty game cave family");
            let i = cave.offsets.partition_point(|offset| *offset as usize <= j) - 1;
            let position = [
                meta.origin[0] + (i % meta.width) as f32 * 4.0 + 2.0,
                cave.pairs[j][0] + 1.0,
                meta.origin[2] + (i / meta.width) as f32 * 4.0 + 2.0,
            ];
            assert!(cave.contains_small(&meta, &batches, position, index, None));
            assert!(!cave.contains_small(
                &meta,
                &batches,
                [position[0], 10000.0, position[2]],
                index,
                None
            ));
        }
        assert_eq!(small_slot_group("DeepGrandReef_Ground"), 1);
        assert_eq!(small_slot_group("SparseReef_DeepWall"), 2);
        assert_ne!(small_slot_group("SparseReef_CaveWall"), 2);
        assert_eq!(small_slot_group("LostRiver_Corridor_Ground"), 0);
        for index in [0, 1, 3] {
            let view = cave.small_view(&ctx, &meta, &batches, index);
            assert!(view.heights.iter().any(|h| h.is_finite()));
            assert_eq!(view.names, vec![small_cave_names()[index]]);
            assert!(!view.borders.is_empty());
        }
    }
    #[test]
    fn cave_slices_preserve_overlaps_and_crater_outline() {
        if !subnautica_atlas::assets::test_ready() {
            return;
        }
        let cave = CaveIntervals::load();
        assert_eq!(cave.offsets.len(), 1024 * 1024 + 1);
        assert_eq!(*cave.offsets.last().unwrap() as usize, cave.pairs.len());
        assert!(cave.offsets.windows(2).all(|v| v[0] <= v[1]));
        assert!(cave.offsets.windows(2).any(|v| v[1] - v[0] >= 3));
        assert!(
            cave.pairs
                .iter()
                .all(|p| p[0].is_finite() && p[1].is_finite() && p[1] - p[0] >= 2.0)
        );
        let meta: Metadata =
            serde_json::from_str(subnautica_atlas::assets::text("metadata.json")).unwrap();
        let batches: Vec<CaveBatch> =
            serde_json::from_str(subnautica_atlas::assets::text("cave-batches.json")).unwrap();
        let batches = batches.into_iter().map(|b| (b.batch, b.biome)).collect();
        let ctx = egui::Context::default();
        for height in [-100.0, -500.0, -1200.0] {
            let view = cave.view(&ctx, &meta, &batches, height);
            assert!(view.heights.iter().filter(|h| h.is_finite()).count() > 100);
            assert!(
                view.heights
                    .iter()
                    .filter(|h| h.is_finite())
                    .all(|h| *h <= height)
            );
            assert!(!view.borders.is_empty());
        }
        assert!(!crater_outline(&meta).is_empty());
    }
    #[test]
    fn contour_smoothing_produces_subpixel_lines() {
        let mut regions = vec![REGION_NONE; 16 * 16];
        for y in 4..12 {
            for x in 4..12 {
                regions[y * 16 + x] = 0;
            }
        }
        let lines = contours(&regions, 16, 16, 1);
        assert!(!lines.is_empty());
        assert!(
            lines
                .iter()
                .flatten()
                .flatten()
                .all(|v| v.is_finite() && *v >= 0.0 && *v <= 16.0)
        );
        assert!(
            lines
                .iter()
                .flatten()
                .any(|p| (p[0].fract() - 0.5).abs() > 0.01)
        );
        assert!(contours(&vec![0; 256], 16, 16, 1).is_empty());
    }
    #[test]
    fn all_layers_load_with_valid_regions_and_geometry() {
        if !subnautica_atlas::assets::test_ready() {
            return;
        }
        let meta: Metadata =
            serde_json::from_str(subnautica_atlas::assets::text("metadata.json")).unwrap();
        let batches: Vec<CaveBatch> =
            serde_json::from_str(subnautica_atlas::assets::text("cave-batches.json")).unwrap();
        let batches = batches.into_iter().map(|b| (b.batch, b.biome)).collect();
        let maps = load(&egui::Context::default(), &meta, &batches);
        assert_eq!(maps.len(), 6);
        for map in maps {
            assert_eq!(map.heights.len(), meta.width * meta.height);
            assert!(map.heights.iter().any(|h| h.is_finite()));
            assert!(
                map.regions
                    .iter()
                    .all(|r| *r == REGION_NONE || (*r as usize) < map.names.len())
            );
        }
    }
}
