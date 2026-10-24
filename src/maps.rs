//! Build terrain textures and smoothed biome boundaries from imported raster data.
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
    neutral: Option<egui::TextureHandle>,
}
impl MapView {
    // Allocate uncoloured terrain only when requested, avoiding another texture per layer at startup.
    pub fn neutral_depth(&mut self, ctx: &egui::Context, meta: &Metadata) -> egui::TextureId {
        self.neutral
            .get_or_insert_with(|| {
                let mut pixels = Vec::with_capacity(self.heights.len());
                let range = terrain_range(&self.heights, &self.regions, &self.names);
                for y in (0..meta.height).rev() {
                    for x in 0..meta.width {
                        let h = self.heights[y * meta.width + x];
                        if !h.is_finite()
                            || self.regions[y * meta.width + x] != REGION_NONE
                                && self.names[self.regions[y * meta.width + x] as usize] == "void"
                        {
                            pixels.push(Color32::from_rgb(6, 21, 33));
                            continue;
                        }
                        let shade = (255.0 * relief(&self.heights, meta, x, y, range)) as u8;
                        pixels.push(Color32::from_gray(shade));
                    }
                }
                ctx.load_texture(
                    "Neutral terrain",
                    egui::ColorImage::new([meta.width, meta.height], pixels),
                    egui::TextureOptions::LINEAR,
                )
            })
            .id()
    }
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
                let x = meta.origin[0]
                    + ((i % meta.width) as f32 + 0.5) * (meta.world_size / meta.width as f32);
                let z = meta.origin[2]
                    + ((i / meta.width) as f32 + 0.5) * (meta.world_size / meta.height as f32);
                let name = batches.get(&batch_at(meta, [x, *h + 0.01, z]));
                regions[i] = name
                    .and_then(|n| names.iter().position(|v| v == n))
                    .unwrap_or(names.len() - 1) as u16;
            }
            render(ctx, meta, layer, names, regions, heights)
        })
        .collect()
}

// Blur each region mask before tracing its boundary, smoothing the source raster stair steps.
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

// Percentiles keep isolated mesh spikes and abyss edges from flattening the useful depth range.
fn relief_range(heights: &[f32]) -> [f32; 2] {
    let stride = (heights.len() / 65536).max(1);
    let mut samples: Vec<_> = heights
        .iter()
        .step_by(stride)
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    samples.sort_unstable_by(f32::total_cmp);
    if samples.is_empty() {
        return [0.0, 1.0];
    }
    [
        samples[samples.len() / 50],
        samples[(samples.len() * 49 / 50).min(samples.len() - 1)],
    ]
}

// Exclude the outer void from the depth scale; its abyss would wash out the crater's relief.
fn terrain_range(heights: &[f32], regions: &[u16], names: &[String]) -> [f32; 2] {
    let stride = (heights.len() / 65536).max(1);
    let samples: Vec<_> = heights
        .iter()
        .enumerate()
        .step_by(stride)
        .filter(|(i, _)| regions[*i] == REGION_NONE || names[regions[*i] as usize] != "void")
        .map(|(_, h)| *h)
        .collect();
    relief_range(&samples)
}

// Balance fine hillshade and local relief independently from the overall depth ramp.
// Sampling distances are in metres so detail is consistent across import resolutions.
fn relief(heights: &[f32], meta: &Metadata, x: usize, y: usize, range: [f32; 2]) -> f32 {
    let h = heights[y * meta.width + x];
    let sample = |dx: isize, dy: isize| {
        let xx = (x as isize + dx).clamp(0, meta.width as isize - 1) as usize;
        let yy = (y as isize + dy).clamp(0, meta.height as isize - 1) as usize;
        let v = heights[yy * meta.width + xx];
        if v.is_finite() { v } else { h }
    };
    let pixel = meta.world_size / meta.width as f32;
    let light_at = |metres: f32| {
        let step = (metres / pixel).round().max(1.0) as isize;
        let dx = (sample(step, 0) - sample(-step, 0)) / (2.0 * step as f32 * pixel);
        let dz = (sample(0, step) - sample(0, -step)) / (2.0 * step as f32 * pixel);
        // Upper-left light with ambient fill to preserve slopes facing away from the light.
        let exaggeration = 0.95;
        (-dx * exaggeration * 0.50 + 0.707 + dz * exaggeration * 0.50)
            / (1.0 + exaggeration * exaggeration * (dx * dx + dz * dz)).sqrt()
    };
    let hillshade = (0.65 * light_at(3.0) + 0.35 * light_at(12.0)).clamp(-0.5, 1.0);
    let step = (32.0 / pixel).round().max(1.0) as isize;
    let surroundings =
        (sample(step, 0) + sample(-step, 0) + sample(0, step) + sample(0, -step)) * 0.25;
    // Local height differences remain visible even in an otherwise shallow, bright biome.
    let local_relief = ((h - surroundings) / 120.0).clamp(-0.18, 0.10);
    let depth = (range[1] - h).max(0.0);
    let span = (range[1] - range[0]).max(1.0);
    // A logarithmic depth ramp gives the first tens of metres useful tonal separation.
    let depth_fraction = ((depth / 60.0).ln_1p() / (span / 60.0).ln_1p()).clamp(0.0, 1.0);
    let depth_tone = 0.98 - 0.42 * depth_fraction;
    ((0.63 + 0.37 * hillshade) * depth_tone + local_relief).clamp(0.25, 0.98)
}

/// Contours use raster coordinates; their world extent stays fixed at every import detail.
pub fn contour_world(meta: &Metadata, point: [f32; 2]) -> [f32; 2] {
    [
        meta.origin[0] + point[0] * meta.world_size / meta.width as f32,
        meta.origin[2] + point[1] * meta.world_size / meta.height as f32,
    ]
}

// Bake biome color and terrain shading into one texture rather than stacking opaque maps.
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
    let range = terrain_range(&heights, &regions, &names);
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
            if !h.is_finite() || r != REGION_NONE && names[r as usize] == "void" {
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
            let light = relief(&heights, meta, x, y, range);
            // Stronger biome pigment separates neighbouring regions while sharing the same terrain relief.
            for v in &mut rgb {
                *v = (95.0 + 160.0 * *v / total.max(1.0) / 255.0) * light;
            }
            depth.push(Color32::from_rgb(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8));
        }
    }
    let borders = contours(&regions, meta.width, meta.height, names.len());
    MapView {
        neutral: None,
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
    /// Mesh clipping uses a small tolerance for the optimized viewer's displaced vertices.
    pub fn near_floor_contains(
        &self,
        meta: &Metadata,
        p: [f32; 3],
        floor: f32,
        tolerance: f32,
    ) -> bool {
        let Some(i) = map_index(meta, p[0], p[2]) else {
            return false;
        };
        self.pairs[self.offsets[i] as usize..self.offsets[i + 1] as usize]
            .iter()
            .filter(|v| (v[0] - floor).abs() < 35.0)
            .min_by(|a, b| (a[0] - floor).abs().total_cmp(&(b[0] - floor).abs()))
            .is_some_and(|v| p[1] >= v[0] - tolerance && p[1] <= v[1] + tolerance)
    }
    pub fn slice_contains(
        &self,
        meta: &Metadata,
        p: [f32; 3],
        height: f32,
        tolerance: f32,
    ) -> bool {
        let Some(i) = map_index(meta, p[0], p[2]) else {
            return false;
        };
        self.pairs[self.offsets[i] as usize..self.offsets[i + 1] as usize]
            .iter()
            .any(|v| {
                v[0] <= height
                    && v[1] >= height
                    && p[1] >= v[0] - tolerance
                    && p[1] <= v[1] + tolerance
            })
    }
    pub fn small_contains_mesh(
        &self,
        meta: &Metadata,
        p: [f32; 3],
        group: usize,
        tolerance: f32,
    ) -> bool {
        let Some(i) = map_index(meta, p[0], p[2]) else {
            return false;
        };
        let range = self.offsets[i] as usize..self.offsets[i + 1] as usize;
        let groups = assets::bytes("small-cave-groups.bin");
        if groups[range.clone()]
            .iter()
            .zip(&self.pairs[range])
            .any(|(g, v)| {
                *g as usize == group + 1 && p[1] >= v[0] - tolerance && p[1] <= v[1] + tolerance
            })
        {
            return true;
        }
        if assets::bytes("small-cave-surface-groups.bin")[i] as usize != group + 1 {
            return false;
        }
        let f = assets::bytes("depth-surface.bin");
        let c = assets::bytes("small-cave-surface-ceilings.bin");
        let floor = f32::from_le_bytes(f[i * 4..i * 4 + 4].try_into().unwrap());
        let ceiling = f32::from_le_bytes(c[i * 4..i * 4 + 4].try_into().unwrap());
        p[1] >= floor - tolerance && p[1] <= ceiling + tolerance
    }
    /// Find an open interval near a selected cave floor, avoiding camera starts in its roof.
    pub fn interior_near(&self, meta: &Metadata, position: [f32; 3]) -> Option<([f32; 3], f32)> {
        let i = map_index(meta, position[0], position[2])?;
        self.pairs[self.offsets[i] as usize..self.offsets[i + 1] as usize]
            .iter()
            .filter(|p| (p[0] - position[1]).abs() < 35.0 && p[1] - p[0] > 12.0)
            .min_by(|a, b| {
                (a[0] - position[1])
                    .abs()
                    .total_cmp(&(b[0] - position[1]).abs())
            })
            .map(|p| ([position[0], (p[0] + p[1]) * 0.5, position[2]], p[1] - p[0]))
    }
    /// Camera occupancy includes enclosed intervals and the separately stored shallow cave ceilings.
    /// Strict vertical bounds avoid treating solid floor/roof voxels as open cave space.
    pub fn encloses(&self, meta: &Metadata, position: [f32; 3]) -> bool {
        let Some(i) = map_index(meta, position[0], position[2]) else {
            return false;
        };
        if self.pairs[self.offsets[i] as usize..self.offsets[i + 1] as usize]
            .iter()
            .any(|p| position[1] > p[0] + 1.0 && position[1] < p[1] - 1.0)
        {
            return true;
        }
        let groups = assets::bytes("small-cave-surface-groups.bin");
        if groups[i] == 0 {
            return false;
        }
        let floor = assets::bytes("depth-surface.bin");
        let ceilings = assets::bytes("small-cave-surface-ceilings.bin");
        let floor = f32::from_le_bytes(floor[i * 4..i * 4 + 4].try_into().unwrap());
        let ceiling = f32::from_le_bytes(ceilings[i * 4..i * 4 + 4].try_into().unwrap());
        position[1] > floor + 1.0 && position[1] < ceiling - 1.0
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
                        meta.origin[0] + (x as f32 + 0.5) * (meta.world_size / meta.width as f32),
                        height,
                        meta.origin[2] + (z as f32 + 0.5) * (meta.world_size / meta.height as f32),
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
    fn relief_metadata(size: usize) -> Metadata {
        serde_json::from_value(serde_json::json!({
            "width": size, "height": size, "world_size": 128.0,
            "origin": [0.0, 0.0, 0.0], "biomes": [], "types": [],
            "sources": [], "slot_biomes": {}, "candidates": {}
        }))
        .unwrap()
    }
    #[test]
    fn outer_void_does_not_flatten_crater_depth_contrast() {
        let heights = [-3000.0, -2000.0, -400.0, -200.0, -20.0];
        let regions = [0, 0, 1, 1, 1];
        let names = vec!["void".into(), "safeShallows".into()];
        assert_eq!(terrain_range(&heights, &regions, &names), [-400.0, -20.0]);
    }
    #[test]
    fn shallow_depth_and_small_depressions_keep_visible_contrast() {
        let meta = relief_metadata(128);
        let shallow = vec![-10.0; 128 * 128];
        let deeper = vec![-60.0; 128 * 128];
        let range = [-800.0, 0.0];
        assert!(
            relief(&shallow, &meta, 64, 64, range) - relief(&deeper, &meta, 64, 64, range) > 0.06
        );
        let mut pool = shallow.clone();
        pool[64 * 128 + 64] -= 10.0;
        assert!(
            relief(&shallow, &meta, 64, 64, range) - relief(&pool, &meta, 64, 64, range) > 0.07
        );
    }
    #[test]
    fn terrain_relief_separates_depth_and_depressions_without_nan_edges() {
        let meta = relief_metadata(128);
        let shallow = vec![-20.0; 128 * 128];
        let deep = vec![-400.0; 128 * 128];
        let range = [-500.0, 0.0];
        assert!(
            relief(&shallow, &meta, 64, 64, range) > relief(&deep, &meta, 64, 64, range) + 0.12
        );
        let mut pit = shallow.clone();
        pit[64 * 128 + 64] = -100.0;
        assert!(relief(&pit, &meta, 64, 64, range) < relief(&shallow, &meta, 64, 64, range) * 0.92);
        pit[64 * 128 + 65] = f32::NAN;
        assert!(relief(&pit, &meta, 64, 64, range).is_finite());
        assert!(relief(&pit, &meta, 0, 0, range).is_finite());
    }
    #[test]
    fn relief_uses_world_distances_at_different_resolutions() {
        let mut values = vec![];
        for size in [64, 128, 256] {
            let meta = relief_metadata(size);
            let heights: Vec<_> = (0..size * size)
                .map(|i| {
                    let x = (i % size) as f32 * 128.0 / size as f32;
                    let z = (i / size) as f32 * 128.0 / size as f32;
                    -200.0 + x * 0.4 + z * 0.2
                })
                .collect();
            values.push(relief(&heights, &meta, size / 2, size / 2, [-300.0, 0.0]));
        }
        assert!((values[0] - values[1]).abs() < 0.001);
        assert!((values[1] - values[2]).abs() < 0.001);
    }
    // Optional visual fixture: render imported heights directly without building every map texture.
    #[test]
    fn terrain_relief_game_preview() {
        let (Ok(data), Ok(output)) = (
            std::env::var("ATLAS_RELIEF_DATA"),
            std::env::var("ATLAS_RELIEF_PREVIEW"),
        ) else {
            return;
        };
        let root = std::path::Path::new(&data);
        let meta: Metadata =
            serde_json::from_slice(&std::fs::read(root.join("metadata.json")).unwrap()).unwrap();
        let bytes = std::fs::read(root.join("depth-surface.bin")).unwrap();
        let heights: Vec<_> = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let biomes = std::fs::read(root.join("biomes.bin")).unwrap();
        let regions: Vec<_> = biomes.iter().map(|v| *v as u16).collect();
        let range = terrain_range(&heights, &regions, &meta.biomes);
        let width = 1024;
        let mut image = format!("P6\n{width} {width}\n255\n").into_bytes();
        for z in (0..width).rev() {
            for x in 0..width {
                let xx = x * meta.width / width;
                let zz = z * meta.height / width;
                let h = heights[zz * meta.width + xx];
                let c = if h.is_finite()
                    && meta.biomes[biomes[zz * meta.width + xx] as usize] != "void"
                {
                    (255.0 * relief(&heights, &meta, xx, zz, range)) as u8
                } else {
                    18
                };
                image.extend_from_slice(&[c; 3]);
            }
        }
        std::fs::write(output, image).unwrap();
    }
    #[test]
    fn borders_align_with_terrain_at_every_import_resolution() {
        for resolution in [1024, 2048, 4096] {
            let meta: Metadata = serde_json::from_value(serde_json::json!({
                "width": resolution, "height": resolution, "world_size": 4096.0,
                "origin": [-2048.0, 0.0, -2048.0], "biomes": [], "types": [],
                "sources": [], "slot_biomes": {}, "candidates": {}
            }))
            .unwrap();
            for (fraction, expected) in [(0.0, -2048.0), (0.25, -1024.0), (0.5, 0.0), (1.0, 2048.0)]
            {
                let point = [resolution as f32 * fraction; 2];
                assert_eq!(contour_world(&meta, point), [expected; 2]);
            }
        }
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
