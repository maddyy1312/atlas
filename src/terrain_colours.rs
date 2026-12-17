//! Optional local game terrain albedo data. Original mesh vertices are never expanded.
//! Each material draws touching faces with an interpolated vertex membership weight.
//! Additive depth-equal passes blend at most three materials without expanding vertices.
use eframe::glow::{self, HasContext};
use serde::Deserialize;
use std::{io::Read, path::Path};

fn one2() -> [f32; 2] {
    [1.; 2]
}
fn white() -> [f32; 4] {
    [1.; 4]
}
fn threshold() -> f32 {
    0.5
}
fn border() -> f32 {
    0.1
}
fn blend_sharpness() -> f32 {
    2.0
}
#[derive(Clone, Deserialize)]
pub struct Material {
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(default)]
    pub main: Option<String>,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub cap: Option<String>,
    #[serde(default = "one2")]
    pub scale: [f32; 2],
    #[serde(default = "one2")]
    pub side_scale: [f32; 2],
    #[serde(default = "one2")]
    pub cap_scale: [f32; 2],
    #[serde(default)]
    pub offset: [f32; 2],
    #[serde(default)]
    pub side_offset: [f32; 2],
    #[serde(default)]
    pub cap_offset: [f32; 2],
    #[serde(default = "white")]
    pub color: [f32; 4],
    #[serde(default = "white")]
    pub side_color: [f32; 4],
    #[serde(default = "white")]
    pub cap_color: [f32; 4],
    #[serde(default = "threshold")]
    pub cap_threshold: f32,
    #[serde(default = "border")]
    pub cap_border: f32,
    #[serde(default)]
    pub cap_angle: Option<f32>,
    #[serde(default)]
    pub cap_border_offset: f32,
    #[serde(default = "blend_sharpness")]
    pub blend_sharpness: f32,
}
#[derive(Deserialize)]
struct Index {
    version: u32,
    vertex_count: usize,
    index_count: usize,
    geometry_signature: String,
    materials: Vec<Material>,
}
pub struct Data {
    pub types: Vec<u8>,
    pub materials: Vec<Material>,
    pub images: Vec<(String, image::RgbaImage)>,
}
pub fn signature(data: &[u8]) -> String {
    let mut h = 0xcbf29ce484222325u64;
    for b in data {
        h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}
pub fn load(root: &Path, nv: usize, ni: usize) -> Result<Data, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let dir = root
        .join("terrain-colours")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !dir.starts_with(&root) {
        return Err("Terrain colours outside data directory.".into());
    }
    let safe = |path: &Path| -> Result<(), String> {
        if !path
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(&dir)
        {
            return Err("Terrain colour file outside data directory.".into());
        }
        Ok(())
    };
    let index_path = dir.join("index.json");
    safe(&index_path)?;
    if std::fs::metadata(&index_path)
        .map_err(|e| e.to_string())?
        .len()
        > 4 * 1024 * 1024
    {
        return Err("Terrain material index exceeds 4 MiB.".into());
    }
    let index: Index =
        serde_json::from_slice(&std::fs::read(dir.join("index.json")).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    if index.version != 1 || index.vertex_count != nv || index.index_count != ni {
        return Err(
            "Terrain colours belong to a different mesh. Import terrain colours again.".into(),
        );
    }
    let mut file =
        std::fs::File::open(root.join("mesh3d/terrain.bin")).map_err(|e| e.to_string())?;
    let mut hash = 0xcbf29ce484222325u64;
    let mut chunk = [0u8; 65536];
    loop {
        let n = file.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        for b in &chunk[..n] {
            hash = (hash ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    }
    if index.geometry_signature != format!("{hash:016x}") {
        return Err(
            "Terrain colour geometry signature does not match. Import terrain colours again."
                .into(),
        );
    }
    let types_path = dir.join("vertex-types.bin");
    safe(&types_path)?;
    if std::fs::metadata(&types_path)
        .map_err(|e| e.to_string())?
        .len()
        != nv as u64
    {
        return Err("Terrain vertex types do not match original mesh.".into());
    }
    let types = std::fs::read(types_path).map_err(|e| e.to_string())?;
    if types.len() != nv || index.materials.is_empty() || index.materials.len() > 256 {
        return Err("Invalid terrain colour vertex types or materials.".into());
    }
    let mut seen = [false; 256];
    let mut images = vec![];
    let mut decoded_bytes = 0usize;
    for m in &index.materials {
        if seen[m.kind as usize] {
            return Err("Duplicate terrain material type.".into());
        }
        seen[m.kind as usize] = true;
        if m.scale
            .iter()
            .chain(&m.side_scale)
            .chain(&m.cap_scale)
            .chain(&m.color)
            .chain(&m.side_color)
            .chain(&m.cap_color)
            .chain(&m.offset)
            .chain(&m.side_offset)
            .chain(&m.cap_offset)
            .chain([
                &m.cap_threshold,
                &m.cap_border,
                &m.cap_border_offset,
                &m.blend_sharpness,
            ])
            .chain(m.cap_angle.as_ref())
            .any(|v| !v.is_finite())
        {
            return Err("Nonfinite terrain material properties.".into());
        }
        for name in [&m.main, &m.side, &m.cap].into_iter().flatten() {
            if images.iter().any(|(n, _)| n == name) {
                continue;
            }
            if Path::new(name).is_absolute()
                || Path::new(name)
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return Err("Invalid terrain texture path.".into());
            }
            let path = dir.join(name);
            safe(&path)?;
            let mut reader = image::ImageReader::open(path)
                .map_err(|e| format!("Terrain texture {name}: {e}"))?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(4096);
            limits.max_image_height = Some(4096);
            limits.max_alloc =
                Some((512 * 1024 * 1024 - decoded_bytes).min(128 * 1024 * 1024) as u64);
            reader.limits(limits);
            let img = reader
                .decode()
                .map_err(|e| format!("Terrain texture {name}: {e}"))?
                .to_rgba8();
            decoded_bytes += img.as_raw().len();
            if decoded_bytes > 512 * 1024 * 1024 {
                return Err("Terrain textures exceed the 512 MiB decoding budget.".into());
            }
            images.push((name.clone(), img));
        }
    }
    if types.iter().any(|t| !seen[*t as usize]) {
        return Err("Terrain vertex references a missing material.".into());
    }
    Ok(Data {
        types,
        materials: index.materials,
        images,
    })
}
/// Immutable, per-export manifest. Keep geometry validation per tile while parsing
/// the multi-megabyte catalogue only once. No global cache can outlive an import.
#[derive(Deserialize)]
struct TileReport {
    vertex_count: usize,
    index_count: usize,
    geometry_signature: String,
}
#[derive(Deserialize)]
struct TileBinding {
    key: String,
    file: String,
    report: TileReport,
}
pub struct TileMaterials {
    directory: std::path::PathBuf,
    entries: std::collections::HashMap<String, TileBinding>,
}
impl TileMaterials {
    pub fn open(root: &Path) -> Result<Option<Self>, String> {
        let dir = root.join("terrain-colours");
        let path = dir.join("material-sampling-index.json");
        if !path.is_file() {
            return if dir.join("index.json").is_file() {
                Err("Fine terrain texture bindings are missing; import this profile's textures again".into())
            } else {
                Ok(None)
            };
        }
        if path.metadata().map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024 {
            return Err("Detail material index exceeds its size budget".into());
        }
        #[derive(Deserialize)]
        struct Index {
            version: u32,
            tiles: Vec<TileBinding>,
        }
        let data: Index = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if data.version != 1 {
            return Err("Unsupported detail material index".into());
        }
        let mut entries = std::collections::HashMap::with_capacity(data.tiles.len());
        for tile in data.tiles {
            if entries.insert(tile.key.clone(), tile).is_some() {
                return Err("Duplicate tile material key".into());
            }
        }
        Ok(Some(Self {
            directory: dir.canonicalize().map_err(|e| e.to_string())?,
            entries,
        }))
    }
    pub fn types(
        &self,
        key: &str,
        nv: usize,
        ni: usize,
        signature: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let entry = self
            .entries
            .get(key)
            .ok_or("Fine terrain texture binding is missing for this tile")?;
        let report = &entry.report;
        if report.vertex_count != nv
            || report.index_count != ni
            || report.geometry_signature != signature
        {
            return Err("Detail material geometry signature or counts do not match".into());
        }
        let name = &entry.file;
        if Path::new(name)
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err("Invalid detail material path".into());
        }
        let dir = &self.directory;
        let path = dir.join(name).canonicalize().map_err(|e| e.to_string())?;
        if !path.starts_with(dir)
            || std::fs::metadata(&path).map_err(|e| e.to_string())?.len() != nv as u64
        {
            return Err("Invalid detail material type size or path".into());
        }
        Ok(Some(std::fs::read(path).map_err(|e| e.to_string())?))
    }
}
pub fn load_tile_types(
    root: &Path,
    key: &str,
    nv: usize,
    ni: usize,
    signature: &str,
) -> Result<Option<Vec<u8>>, String> {
    match TileMaterials::open(root)? {
        Some(index) => index.types(key, nv, ni, signature),
        None => Ok(None),
    }
}
pub struct Gpu {
    shared_textures: bool,
    pub elements: glow::Buffer,
    type_buffer: glow::Buffer,
    white_texture: glow::Texture,
    pub types: Vec<u8>,
    pub materials: Vec<Material>,
    textures: Vec<(String, glow::Texture)>,
    pub batches: Vec<(usize, i32, i32)>,
}
impl Gpu {
    pub fn new(gl: &glow::Context, data: Data) -> Result<Self, String> {
        // SAFETY: called with a current GL context (egui_glow paint callback or test harness); handles are owned by this struct and slices are sized to the uploads/draws.
        unsafe {
            let elements = gl.create_buffer()?;
            let white_texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(white_texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                1,
                1,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&[255; 4])),
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            let type_buffer = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(type_buffer));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &data.types, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(4);
            gl.vertex_attrib_pointer_f32(4, 1, glow::UNSIGNED_BYTE, false, 1, 0);
            let mut textures = vec![];
            for (name, img) in data.images {
                let t = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    img.width() as i32,
                    img.height() as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(img.as_raw())),
                );
                gl.generate_mipmap(glow::TEXTURE_2D);
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR_MIPMAP_LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                for axis in [glow::TEXTURE_WRAP_S, glow::TEXTURE_WRAP_T] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, axis, glow::REPEAT as i32);
                }
                textures.push((name, t));
            }
            Ok(Self {
                shared_textures: false,
                elements,
                type_buffer,
                white_texture,
                types: data.types,
                materials: data.materials,
                textures,
                batches: vec![],
            })
        }
    }
    /// Tile instances own geometry attributes only; all texture handles belong to the overview.
    pub fn shared(gl: &glow::Context, palette: &Self, types: Vec<u8>) -> Result<Self, String> {
        let mut gpu = Self::new(
            gl,
            Data {
                types,
                materials: palette.materials.clone(),
                images: Vec::new(),
            },
        )?;
        gpu.textures = palette.textures.clone();
        gpu.shared_textures = true;
        Ok(gpu)
    }
    pub fn update(&mut self, gl: &glow::Context, faces: impl Iterator<Item = [u32; 3]>) {
        let mut lookup = [0usize; 256];
        for (i, m) in self.materials.iter().enumerate() {
            lookup[m.kind as usize] = i;
        }
        let mut groups = vec![Vec::<u8>::new(); self.materials.len()];
        for f in faces {
            let kinds = f.map(|v| self.types[v as usize]);
            for j in 0..3 {
                // Type zero explicitly means unavailable source terrain. Its
                // pale placeholder must not leak into crater walls or exports.
                // The resolve pass renormalizes the remaining valid weights.
                if kinds[j] == 0 || kinds[..j].contains(&kinds[j]) {
                    continue;
                }
                for v in f {
                    groups[lookup[kinds[j] as usize]].extend_from_slice(&v.to_ne_bytes());
                }
            }
        }
        let mut bytes = Vec::with_capacity(groups.iter().map(Vec::len).sum());
        self.batches.clear();
        for (i, g) in groups.into_iter().enumerate() {
            if !g.is_empty() {
                self.batches
                    .push((i, bytes.len() as i32, (g.len() / 4) as i32));
                bytes.extend(g);
            }
        }
        // SAFETY: called with a current GL context (egui_glow paint callback or test harness); handles are owned by this struct and slices are sized to the uploads/draws.
        unsafe {
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.elements));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
        }
    }
    // Keep samplers complete even in the depth prepass, where their branches are unused.
    pub unsafe fn bind_fallback(&self, gl: &glow::Context, program: glow::Program) {
        // SAFETY: called with a current GL context (egui_glow paint callback or test harness); handles are owned by this struct and slices are sized to the uploads/draws.
        unsafe {
            for (unit, uniform) in [(0, "u_texture"), (1, "u_cap_texture")] {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.white_texture));
                gl.uniform_1_i32(
                    gl.get_uniform_location(program, uniform).as_ref(),
                    unit as i32,
                );
            }
            gl.active_texture(glow::TEXTURE0);
        }
    }
    pub unsafe fn draw(&self, gl: &glow::Context, program: glow::Program) {
        // SAFETY: called with a current GL context (egui_glow paint callback or test harness); handles are owned by this struct and slices are sized to the uploads/draws.
        unsafe {
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.elements));
            gl.uniform_1_f32(gl.get_uniform_location(program, "u_textured").as_ref(), 2.);
            for &(i, start, count) in &self.batches {
                let m = &self.materials[i];
                gl.uniform_1_f32(
                    gl.get_uniform_location(program, "u_material").as_ref(),
                    m.kind as f32,
                );
                let side = m.side.as_ref().or(m.main.as_ref());
                let cap = m.cap.as_ref().or(side);
                for (unit, uniform, name) in [(0, "u_texture", side), (1, "u_cap_texture", cap)] {
                    gl.active_texture(glow::TEXTURE0 + unit);
                    gl.bind_texture(
                        glow::TEXTURE_2D,
                        name.and_then(|n| {
                            self.textures.iter().find(|(s, _)| s == n).map(|(_, t)| *t)
                        })
                        .or(Some(self.white_texture)),
                    );
                    gl.uniform_1_i32(
                        gl.get_uniform_location(program, uniform).as_ref(),
                        unit as i32,
                    );
                }
                let has_side = side.is_some();
                let has_cap = cap.is_some();
                gl.uniform_2_f32(
                    gl.get_uniform_location(program, "u_has_terrain_tex")
                        .as_ref(),
                    has_side as u8 as f32,
                    has_cap as u8 as f32,
                );
                let (ss, so, sc) = if m.side.is_some() {
                    (&m.side_scale, &m.side_offset, &m.side_color)
                } else {
                    (&m.scale, &m.offset, &m.color)
                };
                let (cs, co, cc) = if m.cap.is_some() {
                    (&m.cap_scale, &m.cap_offset, &m.cap_color)
                } else {
                    (ss, so, sc)
                };
                for (u, v) in [
                    ("u_side_scale", ss),
                    ("u_cap_scale", cs),
                    ("u_side_offset", so),
                    ("u_cap_offset", co),
                ] {
                    gl.uniform_2_f32_slice(gl.get_uniform_location(program, u).as_ref(), v);
                }
                for (u, v) in [("u_side_color", sc), ("u_cap_color", cc)] {
                    gl.uniform_4_f32_slice(gl.get_uniform_location(program, u).as_ref(), v);
                }
                gl.uniform_2_f32(
                    gl.get_uniform_location(program, "u_cap_edge").as_ref(),
                    m.cap_threshold,
                    m.cap_border.max(0.001),
                );
                gl.uniform_3_f32(
                    gl.get_uniform_location(program, "u_cap_params").as_ref(),
                    if m.cap.is_some() {
                        m.cap_angle.unwrap_or(-1.)
                    } else {
                        -2.
                    },
                    m.cap_border_offset,
                    m.blend_sharpness.max(0.01),
                );
                gl.draw_elements(glow::TRIANGLES, count, glow::UNSIGNED_INT, start);
            }
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
        }
    }
    pub fn destroy(self, gl: &glow::Context) {
        // SAFETY: called with a current GL context (egui_glow paint callback or test harness); handles are owned by this struct and slices are sized to the uploads/draws.
        unsafe {
            gl.delete_buffer(self.elements);
            gl.delete_buffer(self.type_buffer);
            gl.delete_texture(self.white_texture);
            if !self.shared_textures {
                for (_, t) in self.textures {
                    gl.delete_texture(t);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tile_manifest_snapshot_keeps_validation_without_reparsing() {
        let root = std::env::temp_dir().join(format!("atlas-tile-manifest-{}", std::process::id()));
        let dir = root.join("terrain-colours");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("types.bin"), [1, 2, 3]).unwrap();
        let entry = serde_json::json!({"key":"a","file":"types.bin","report":{"vertex_count":3,"index_count":3,"geometry_signature":"abc"}});
        let path = dir.join("material-sampling-index.json");
        std::fs::write(
            &path,
            serde_json::json!({"version":1,"tiles":[entry.clone()]}).to_string(),
        )
        .unwrap();
        let index = TileMaterials::open(&root).unwrap().unwrap();
        // The already-loaded snapshot must not touch the multi-MB manifest again.
        std::fs::write(&path, "not JSON").unwrap();
        assert_eq!(index.types("a", 3, 3, "abc").unwrap(), Some(vec![1, 2, 3]));
        assert!(index.types("a", 3, 3, "changed").is_err());
        assert!(index.types("a", 2, 3, "abc").is_err());
        assert!(index.types("missing", 3, 3, "abc").is_err());
        std::fs::write(
            &path,
            serde_json::json!({"version":1,"tiles":[entry.clone(),entry]}).to_string(),
        )
        .unwrap();
        assert!(TileMaterials::open(&root).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn fingerprint_is_standard_fnv1a() {
        assert_eq!(signature(b"hello"), "a430d84680aabd0b");
    }
    #[test]
    fn loader_rejects_geometry_from_another_mesh() {
        let root =
            std::env::temp_dir().join(format!("atlas-terrain-colours-{}", std::process::id()));
        std::fs::create_dir_all(root.join("terrain-colours")).unwrap();
        std::fs::create_dir_all(root.join("mesh3d")).unwrap();
        std::fs::write(root.join("mesh3d/terrain.bin"), b"mesh one").unwrap();
        std::fs::write(root.join("terrain-colours/vertex-types.bin"), [1, 1, 1]).unwrap();
        let index = serde_json::json!({"version":1,"vertex_count":3,"index_count":3,"geometry_signature":signature(b"mesh one"),"materials":[{"type":1,"color":[0.2,0.3,0.4,1.0]}]});
        std::fs::write(root.join("terrain-colours/index.json"), index.to_string()).unwrap();
        assert!(load(&root, 3, 3).is_ok());
        std::fs::write(root.join("mesh3d/terrain.bin"), b"mesh two").unwrap();
        assert!(load(&root, 3, 3).err().unwrap().contains("signature"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
