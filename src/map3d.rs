//! Lazy 3D terrain viewer. CPU file loading runs off the UI thread; OpenGL work stays on its thread.
//! A dedicated depth framebuffer isolates 3D depth testing from egui's 2D painter.
use eframe::{egui, egui_glow, glow};
use glow::HasContext;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
};

use crate::{Atlas, Pick, color, kind_color, saved_position};
use subnautica_atlas::*;

use crate::terrain_colours;
mod export;
pub(crate) mod planner;
mod seams;
pub use export::run_export_worker;

/// Keep large GL uploads out of interactive navigation frames. The bounded
/// decoder can retain its completed result until input is released.
fn camera_input_active(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.pointer.primary_down()
            || i.pointer.secondary_down()
            || i.pointer.middle_down()
            || i.smooth_scroll_delta != egui::Vec2::ZERO
            || [
                egui::Key::W,
                egui::Key::A,
                egui::Key::S,
                egui::Key::D,
                egui::Key::C,
                egui::Key::Space,
            ]
            .iter()
            .any(|k| i.key_down(*k))
    })
}
type V3 = [f32; 3];
fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: V3, s: f32) -> V3 {
    a.map(|v| v * s)
}
fn dot(a: V3, b: V3) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V3) -> V3 {
    mul(a, 1.0 / dot(a, a).sqrt().max(1e-8))
}
fn matrix_mul(a: [f32; 16], b: [f32; 16]) -> [f32; 16] {
    std::array::from_fn(|i| (0..4).map(|k| a[k * 4 + i % 4] * b[i / 4 * 4 + k]).sum())
}

#[derive(Clone, Copy, Default)]
struct Hit {
    pick: Option<Pick>,
    position: Option<V3>,
    clicked: bool,
    focus: bool,
}
/// Invert a projection/view transform to recover the terrain point under the cursor.
fn world_from_depth(matrix: [f32; 16], ndc: V3) -> Option<V3> {
    let mut a = [[0.0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = matrix[c * 4 + r] as f64;
        }
        a[r][r + 4] = 1.0;
    }
    for c in 0..4 {
        let pivot = (c..4).max_by(|&r, &s| a[r][c].abs().total_cmp(&a[s][c].abs()))?;
        if a[pivot][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, pivot);
        let scale = a[c][c];
        for x in &mut a[c] {
            *x /= scale;
        }
        for r in 0..4 {
            if r != c {
                let scale = a[r][c];
                let pivot_row = a[c];
                for (value, pivot) in a[r].iter_mut().zip(pivot_row) {
                    *value -= scale * pivot;
                }
            }
        }
    }
    let v = [ndc[0] as f64, ndc[1] as f64, ndc[2] as f64, 1.0];
    let p: [f64; 4] = std::array::from_fn(|r| (0..4).map(|c| a[r][c + 4] * v[c]).sum());
    if p[3].abs() < 1e-12 {
        return None;
    }
    Some(std::array::from_fn(|i| (p[i] / p[3]) as f32))
}

#[derive(Clone)]
struct Camera {
    target: V3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    first_person: bool,
    position: V3,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            target: [0.0, -300.0, 0.0],
            yaw: std::f32::consts::PI - 0.45,
            pitch: 0.85,
            distance: 6000.0,
            first_person: false,
            position: [0.0, 100.0, 0.0],
        }
    }
}
impl Camera {
    fn eye(&self) -> V3 {
        if self.first_person {
            return self.position;
        }
        add(
            self.target,
            mul(
                [
                    self.pitch.cos() * self.yaw.sin(),
                    self.pitch.sin(),
                    self.pitch.cos() * self.yaw.cos(),
                ],
                self.distance,
            ),
        )
    }
    fn pan(&mut self, delta: egui::Vec2, height: f32) {
        let forward = unit(sub(self.target, self.eye()));
        let right = unit(cross([0.0, 1.0, 0.0], forward));
        let up = cross(forward, right);
        let scale = self.distance * 0.85 / height.max(1.0);
        self.target = add(
            self.target,
            add(mul(right, -delta.x * scale), mul(up, delta.y * scale)),
        );
    }
    fn orbit(&mut self, delta: egui::Vec2) {
        let eye = self.eye();
        self.yaw += delta.x * 0.006;
        self.pitch = (self.pitch + delta.y * 0.006).clamp(-1.52, 1.52);
        if self.first_person {
            self.position = eye;
        }
    }
    fn zoom(&mut self, scroll: f32) {
        if self.first_person {
            return;
        }
        self.distance = (self.distance * (-scroll * 0.002).exp()).clamp(5.0, 16000.0);
    }
    fn forward(&self) -> V3 {
        [
            -self.pitch.cos() * self.yaw.sin(),
            -self.pitch.sin(),
            -self.pitch.cos() * self.yaw.cos(),
        ]
    }
    fn set_first_person(&mut self, enabled: bool) {
        let eye = self.eye();
        if self.first_person && !enabled {
            self.target = add(eye, mul(self.forward(), self.distance));
        }
        self.position = eye;
        self.first_person = enabled;
    }
    fn matrix(&self, aspect: f32) -> [f32; 16] {
        let eye = self.eye();
        let f = self.forward();
        // Unity terrain uses a left-handed world: +X east, +Y up, +Z north.
        // Reflect the camera basis when projecting into OpenGL so north and east
        // agree with the 2D map, markers and picking transform.
        let s = unit(cross([0.0, 1.0, 0.0], f));
        let u = cross(f, s);
        let view = [
            s[0],
            u[0],
            -f[0],
            0.0,
            s[1],
            u[1],
            -f[1],
            0.0,
            s[2],
            u[2],
            -f[2],
            0.0,
            -dot(s, eye),
            -dot(u, eye),
            dot(f, eye),
            1.0,
        ];
        let near = if self.first_person {
            0.1
        } else {
            (self.distance * 0.0001).clamp(0.1, 1.0)
        };
        let far = 30000.0;
        let scale = 1.0 / (45.0_f32.to_radians() * 0.5).tan();
        matrix_mul(
            [
                scale / aspect.max(0.01),
                0.0,
                0.0,
                0.0,
                0.0,
                scale,
                0.0,
                0.0,
                0.0,
                0.0,
                (far + near) / (near - far),
                -1.0,
                0.0,
                0.0,
                2.0 * far * near / (near - far),
                0.0,
            ],
            view,
        )
    }
}

struct Mesh {
    signature: String,
    original_indices: usize,
    vertices: Vec<u8>,
    indices: Vec<u8>,
    count: i32,
    bounds: [f32; 6],
}
fn read_mesh(path: &Path) -> Result<Mesh, String> {
    read_mesh_data(path, true)
}
// Authored material batches index the original face order, including two-sided faces.
fn read_authored_mesh(path: &Path) -> Result<Mesh, String> {
    read_mesh_data(path, false)
}
fn read_mesh_data(path: &Path, clean_terrain: bool) -> Result<Mesh, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > 400_000_040 {
        return Err("The 3D mesh exceeds the supported viewing budget.".into());
    }
    let data = if path.extension().is_some_and(|e| e == "z") {
        use std::io::Read;
        let decoder =
            flate2::read::ZlibDecoder::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
        let mut bytes = Vec::new();
        decoder
            .take(128 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > 128 * 1024 * 1024 {
            return Err("Detail tile exceeds its decode budget".into());
        }
        bytes
    } else {
        std::fs::read(path).map_err(|e| e.to_string())?
    };
    if data.len() < 40 || &data[..8] != b"ATLAS3D1" {
        return Err("Invalid 3D mesh. Import the 3D terrain again.".into());
    }
    let nv = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
    let ni = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    if nv == 0
        || nv > 10_000_000
        || ni == 0
        || ni > 36_000_000
        || !ni.is_multiple_of(3)
        || data.len() != 40 + nv * 24 + ni * 4
    {
        return Err("Truncated or unsupported 3D terrain mesh.".into());
    }
    let mut bounds = [0.0; 6];
    for (i, v) in bounds.iter_mut().enumerate() {
        *v = f32::from_le_bytes(data[16 + 4 * i..20 + 4 * i].try_into().unwrap());
    }
    if bounds.iter().any(|v| !v.is_finite()) || (0..3).any(|i| bounds[i] > bounds[i + 3]) {
        return Err("Invalid 3D terrain bounds.".into());
    }
    let split = 40 + nv * 24;
    for v in data[40..split].as_chunks::<4>().0 {
        let f = f32::from_le_bytes(*v);
        if !f.is_finite() || f.abs() > 10000.0 {
            return Err("Invalid 3D terrain vertex.".into());
        }
    }
    for i in data[split..].as_chunks::<4>().0 {
        if u32::from_le_bytes(*i) as usize >= nv {
            return Err("Invalid 3D terrain face reference.".into());
        }
    }
    // OpenGL buffers use native-endian floats/indices; source files are always little-endian.
    let mut vertices = data[40..split].to_vec();
    let mut indices = Vec::with_capacity(data.len() - split);
    let mut seen = std::collections::HashSet::new();
    for face in data[split..].as_chunks::<12>().0 {
        let mut ids = std::array::from_fn::<_, 3, _>(|i| {
            u32::from_le_bytes(face[i * 4..i * 4 + 4].try_into().unwrap())
        });
        let mut key = ids;
        key.sort_unstable();
        if !clean_terrain || key[0] != key[1] && key[1] != key[2] && seen.insert(key) {
            let vertex = |id: u32, offset: usize| {
                std::array::from_fn(|j| {
                    f32::from_le_bytes(
                        data[40 + id as usize * 24 + offset + j * 4
                            ..44 + id as usize * 24 + offset + j * 4]
                            .try_into()
                            .unwrap(),
                    )
                })
            };
            let [a, b, c] = ids.map(|id| vertex(id, 0));
            let normal = ids.iter().fold([0.0; 3], |n, id| add(n, vertex(*id, 12)));
            // Clustering can fold a tiny face and reverse its winding. Orient the final face
            // against its smooth normal so back-face lighting cannot create dark slivers.
            if clean_terrain && dot(cross(sub(b, a), sub(c, a)), normal) < 0.0 {
                ids.swap(1, 2);
            }
            for id in ids {
                indices.extend_from_slice(&id.to_le_bytes());
            }
        }
    }
    let count = (indices.len() / 4) as i32;
    if cfg!(target_endian = "big") {
        for word in vertices
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .chain(indices.as_chunks_mut::<4>().0.iter_mut())
        {
            word.reverse();
        }
    }
    Ok(Mesh {
        signature: terrain_colours::signature(&data),
        original_indices: ni,
        vertices,
        indices,
        count,
        bounds,
    })
}

// A dropped profile receiver cannot leave another decoder competing for the memory budget.
static TILE_DECODING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct TileDecodeGuard;
impl Drop for TileDecodeGuard {
    fn drop(&mut self) {
        TILE_DECODING.store(false, std::sync::atomic::Ordering::Release);
    }
}
#[derive(Clone, serde::Deserialize)]
struct TileEntry {
    key: String,
    file: String,
    bounds: [f32; 6],
    vertices: usize,
    indices: usize,
    cell_metres: f32,
}
#[derive(serde::Deserialize)]
struct TileIndex {
    version: u32,
    #[serde(default)]
    tiles: Vec<TileEntry>,
}
/// LOD budgets apply only to distance-based mode. Full detail must never silently
/// substitute the overview because a tile is distant or a world exceeds that budget.
fn wanted_detail_tiles(
    index: &[TileEntry],
    full_detail: bool,
    radius: f32,
    distance: impl Fn([f32; 6]) -> f32,
) -> Vec<&TileEntry> {
    let mut candidates: Vec<_> = index
        .iter()
        .filter(|t| full_detail || radius < 1600. && distance(t.bounds) < radius.max(80.))
        .collect();
    candidates.sort_by(|a, b| distance(a.bounds).total_cmp(&distance(b.bounds)));
    let mut budget = 0usize;
    let mut memory = 0usize;
    candidates
        .into_iter()
        .take(if full_detail { usize::MAX } else { 24 })
        .take_while(|t| {
            budget += t.indices;
            memory += t.vertices * 37 + t.indices * 16;
            full_detail || budget <= 9_000_000 && memory <= 192 * 1024 * 1024
        })
        .collect()
}
struct DetailGeometry {
    colours: Option<terrain_colours::Gpu>,
    key: String,
    bounds: [f32; 6],
    vao: glow::VertexArray,
    buffers: [glow::Buffer; 3],
    count: i32,
    bytes: usize,
}
impl DetailGeometry {
    fn new(
        gl: &glow::Context,
        entry: &TileEntry,
        mut mesh: Mesh,
        atlas: Option<&Atlas>,
        top_down: bool,
        types: Option<Vec<u8>>,
        palette: Option<&terrain_colours::Gpu>,
    ) -> Result<Self, String> {
        if let Some(a) = atlas {
            let visible: Vec<bool> = mesh
                .vertices
                .as_chunks::<24>()
                .0
                .iter()
                .map(|v| {
                    let p = std::array::from_fn(|i| {
                        f32::from_ne_bytes(v[i * 4..i * 4 + 4].try_into().unwrap())
                    });
                    terrain_in_view(a, p) && (!top_down || top_down_in_view(a, p))
                })
                .collect();
            mesh.indices = mesh
                .indices
                .as_chunks::<12>()
                .0
                .iter()
                .filter(|f| {
                    f.as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|id| visible[u32::from_ne_bytes(**id) as usize])
                        .count()
                        >= 2
                })
                .flat_map(|f| f.iter().copied())
                .collect();
            mesh.count = (mesh.indices.len() / 4) as i32;
        }
        unsafe {
            let vao = gl.create_vertex_array()?;
            let buffers = [
                gl.create_buffer()?,
                gl.create_buffer()?,
                gl.create_buffer()?,
            ];
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffers[0]));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &mesh.vertices, glow::STATIC_DRAW);
            for (a, o) in [(0, 0), (1, 12)] {
                gl.enable_vertex_attrib_array(a);
                gl.vertex_attrib_pointer_f32(a, 3, glow::FLOAT, false, 24, o);
            }
            let mut colors = Vec::with_capacity(mesh.vertices.len() / 2);
            for v in mesh.vertices.as_chunks::<24>().0 {
                let p = std::array::from_fn(|i| {
                    f32::from_ne_bytes(v[i * 4..i * 4 + 4].try_into().unwrap())
                });
                for c in atlas
                    .map(|a| biome_color(a, p))
                    .unwrap_or([0.65, 0.79, 0.82])
                {
                    colors.extend_from_slice(&c.to_ne_bytes());
                }
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffers[2]));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &colors, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 3, glow::FLOAT, false, 12, 0);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(buffers[1]));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &mesh.indices, glow::STATIC_DRAW);
            let mut colours = if let (Some(types), Some(palette)) = (types, palette) {
                if types
                    .iter()
                    .any(|t| !palette.materials.iter().any(|m| m.kind == *t))
                {
                    return Err("Tile references missing material".into());
                }
                Some(terrain_colours::Gpu::shared(gl, palette, types)?)
            } else {
                None
            };
            if let Some(c) = &mut colours {
                c.update(
                    gl,
                    mesh.indices
                        .as_chunks::<4>()
                        .0
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|f| std::array::from_fn(|i| u32::from_ne_bytes(f[i]))),
                );
            }
            gl.bind_vertex_array(None);
            Ok(Self {
                colours,
                key: entry.key.clone(),
                bounds: mesh.bounds,
                vao,
                buffers,
                count: mesh.count,
                bytes: mesh.vertices.len() + mesh.indices.len() * 4 + colors.len() + entry.vertices,
            })
        }
    }
    fn destroy(self, gl: &glow::Context) {
        if let Some(c) = self.colours {
            c.destroy(gl);
        }
        unsafe {
            gl.delete_vertex_array(self.vao);
            for b in self.buffers {
                gl.delete_buffer(b);
            }
        }
    }
}

/// A continuously updated camera snapshot for the bounded fixed-detail worker.
#[derive(Clone, Copy, PartialEq)]
struct LoadPriority {
    focus: V3,
    radius: f32,
    top_down: bool,
    matrix: Option<[f32; 16]>,
}
impl LoadPriority {
    fn visible(&self, bounds: [f32; 6]) -> bool {
        if let Some(matrix) = self.matrix {
            let corners: [[f32; 4]; 8] = std::array::from_fn(|bits| {
                let p = [
                    bounds[if bits & 1 == 0 { 0 } else { 3 }],
                    bounds[if bits & 2 == 0 { 1 } else { 4 }],
                    bounds[if bits & 4 == 0 { 2 } else { 5 }],
                    1.,
                ];
                std::array::from_fn(|r| (0..4).map(|c| matrix[c * 4 + r] * p[c]).sum())
            });
            // Reject only boxes wholly beyond one frustum plane. Intersecting
            // chunks stay high priority even if their centres are off screen.
            for axis in 0..3 {
                for sign in [-1., 1.] {
                    if corners.iter().all(|p| sign * p[axis] > p[3] * 1.1) {
                        return false;
                    }
                }
            }
            true
        } else {
            let d = [0, 2]
                .iter()
                .map(|&i| (self.focus[i] - self.focus[i].clamp(bounds[i], bounds[i + 3])).powi(2))
                .sum::<f32>();
            d <= self.radius * self.radius
        }
    }
    fn rank(&self, bounds: [f32; 6]) -> (u8, u32) {
        let distance = (0..3)
            .map(|i| {
                let delta = self.focus[i] - self.focus[i].clamp(bounds[i], bounds[i + 3]);
                delta * delta * if self.top_down && i == 1 { 0.25 } else { 1. }
            })
            .sum::<f32>();
        // Positive float bits have numeric ordering, allowing cached sort keys.
        ((!self.visible(bounds)) as u8, distance.to_bits())
    }
}
type TerrainLoad = Result<terrain_colours::Data, String>;
type DetailLoad = (TileEntry, Result<(Mesh, Option<Vec<u8>>), String>);

fn read_detail(root: &Path, entry: &TileEntry) -> Result<(Mesh, Option<Vec<u8>>), String> {
    read_detail_for_export(root, entry, None, true)
}
fn read_detail_for_export(
    root: &Path,
    entry: &TileEntry,
    materials: Option<&terrain_colours::TileMaterials>,
    textured: bool,
) -> Result<(Mesh, Option<Vec<u8>>), String> {
    let path = root
        .join("mesh3d")
        .join(&entry.file)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let directory = root
        .join("mesh3d")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !path.starts_with(directory) {
        return Err("Tile outside profile directory".into());
    }
    let mut mesh = read_mesh(&path)?;
    if mesh.vertices.len() / 24 != entry.vertices
        || mesh.original_indices != entry.indices
        || !mesh
            .bounds
            .iter()
            .zip(entry.bounds)
            .all(|(a, b)| (*a - b).abs() < 0.1)
    {
        return Err("Tile does not match the selected map import".into());
    }
    let types = if !textured {
        None
    } else if let Some(index) = materials {
        index.types(&entry.key, entry.vertices, entry.indices, &mesh.signature)?
    } else {
        terrain_colours::load_tile_types(
            root,
            &entry.key,
            entry.vertices,
            entry.indices,
            &mesh.signature,
        )?
    };
    // Validate material bindings against the original bytes before transient welding.
    seams::weld(root, entry, &mut mesh)?;
    Ok((mesh, types))
}

pub struct Viewer {
    export: Option<export::ExportState>,
    export_worker: bool,
    export_options: export::Options,
    export_queue: export::Queue,
    aurora_receiver: Option<mpsc::Receiver<(bool, Result<(Mesh, Option<ModelSurface>), String>)>>,
    aurora_attempted: [bool; 2],
    base_receiver: Option<mpsc::Receiver<(String, Result<(Mesh, Option<ModelSurface>), String>)>>,
    base_attempted: std::collections::HashSet<String>,
    root: PathBuf,
    tile_view_key: Option<(Option<ViewKey>, bool, bool, bool)>,
    tile_failed: std::collections::HashSet<String>,
    tile_index: Vec<TileEntry>,
    tile_index_loaded: bool,
    tile_receiver: Option<mpsc::Receiver<DetailLoad>>,
    tile_pending: Option<String>,
    preserve_camera: bool,
    detail_status: String,
    detail_label: String,
    fixed_receiver: Option<mpsc::Receiver<DetailLoad>>,
    fixed_started: bool,
    fixed_cancel: Arc<std::sync::atomic::AtomicBool>,
    fixed_priority: Arc<Mutex<LoadPriority>>,
    load_aspect: f32,
    receiver: Option<mpsc::Receiver<Result<Mesh, String>>>,
    terrain_receiver: Option<mpsc::Receiver<TerrainLoad>>,
    terrain_started: bool,
    gpu: Option<Arc<Mutex<Gpu>>>,
    camera: Camera,
    bounds: [f32; 6],
    status: Option<String>,
    started: bool,
    invalidated: bool,
    cutaway: bool,
    cut_height: f32,
    cave_cutaway: bool,
    cut_radius: f32,
    speed: f32,
    last_layer: Option<(usize, usize)>,
    pick_result: Arc<Mutex<Option<Hit>>>,
    hover: Option<V3>,
    last_goto: Option<([f32; 2], f32)>,
}
impl Viewer {
    pub fn new(root: PathBuf) -> Self {
        Self {
            export: None,
            export_worker: false,
            export_options: Default::default(),
            export_queue: Default::default(),
            aurora_receiver: None,
            aurora_attempted: [false; 2],
            base_receiver: None,
            base_attempted: Default::default(),
            root,
            tile_failed: Default::default(),
            tile_view_key: None,
            tile_index: Vec::new(),
            tile_index_loaded: false,
            tile_receiver: None,
            tile_pending: None,
            preserve_camera: false,
            detail_status: String::new(),
            detail_label: String::new(),
            load_aspect: 1.,
            fixed_receiver: None,
            fixed_started: false,
            fixed_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            fixed_priority: Arc::new(Mutex::new(LoadPriority {
                focus: [0.; 3],
                radius: f32::INFINITY,
                top_down: false,
                matrix: None,
            })),
            receiver: None,
            terrain_receiver: None,
            terrain_started: false,
            gpu: None,
            camera: Camera::default(),
            bounds: [-2048.0, -1800.0, -2048.0, 2048.0, 160.0, 2048.0],
            status: None,
            started: false,
            invalidated: false,
            cutaway: false,
            cut_height: 0.0,
            cave_cutaway: true,
            cut_radius: 160.0,
            speed: 60.0,
            last_layer: None,
            pick_result: Arc::new(Mutex::new(None)),
            hover: None,
            last_goto: None,
        }
    }
    pub fn set_root(&mut self, root: PathBuf) {
        if self.root != root {
            self.root = root;
            self.preserve_camera = true;
            self.reload();
        }
    }
    pub fn detail_status(&self) -> &str {
        &self.detail_status
    }
    fn stream_detail(
        &mut self,
        ctx: &egui::Context,
        gl: &glow::Context,
        atlas: Option<&Atlas>,
        focus: V3,
        radius: f32,
    ) {
        if !self.tile_index_loaded {
            self.tile_index_loaded = true;
            if let Ok(bytes) = std::fs::read(self.root.join("mesh3d/index.json")) {
                match serde_json::from_slice::<TileIndex>(&bytes) {
                    Ok(index) if index.version == 1 => {
                        self.tile_index = index
                            .tiles
                            .into_iter()
                            .filter(|t| {
                                t.bounds.iter().all(|v| v.is_finite())
                                    && (0..3).all(|i| t.bounds[i] <= t.bounds[i + 3])
                                    && t.cell_metres > 0.
                                    && t.vertices <= 2_000_000
                                    && t.indices <= 9_000_000
                                    && Path::new(&t.file)
                                        .components()
                                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                            })
                            .collect();
                        let profile = std::fs::read(self.root.join("profile.json"))
                            .ok()
                            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
                        if let Some(first) = self.tile_index.first() {
                            let source = profile
                                .as_ref()
                                .and_then(|p| p["source"].as_str())
                                .unwrap_or(if first.key.starts_with("Chunk-") {
                                    "mini2"
                                } else {
                                    "full"
                                });
                            let cell = profile
                                .as_ref()
                                .and_then(|p| p["cell_metres"].as_f64())
                                .unwrap_or(first.cell_metres as f64);
                            if !self.tile_index.iter().all(|t| {
                                (t.cell_metres as f64 - cell).abs() < 0.00001
                                    && (source != "mini2" || t.key.starts_with("Chunk-"))
                                    && (source != "full" || t.key.starts_with("batch-"))
                            }) {
                                self.tile_index.clear();
                                self.detail_status = "Map tiles do not match the selected import. Reimport this map.".into();
                                return;
                            }
                            let resolution = profile
                                .as_ref()
                                .and_then(|p| p["label"].as_str())
                                .map(str::to_owned)
                                .unwrap_or_else(|| {
                                    format!(
                                        "{} · {} m",
                                        if source == "mini2" {
                                            "Mini2"
                                        } else {
                                            "Full Mesh"
                                        },
                                        cell
                                    )
                                });
                            self.detail_label = resolution;
                        }
                    }
                    _ => self.detail_status = "Unsupported detail tile index".into(),
                }
            }
        }
        let Some(gpu) = &self.gpu else { return };
        let mut g = gpu.lock().unwrap();
        // Full-detail mode retains every imported tile, independent of camera distance.
        let full_detail = atlas.is_some_and(|a| !a.terrain_lod) && !self.tile_index.is_empty();
        g.full_detail = full_detail;
        let key = (
            atlas.map(ViewKey::of),
            g.top_down,
            g.terrain_colours.is_some(),
            full_detail,
        );
        if self.tile_view_key != Some(key) {
            for tile in g.tiles.drain(..) {
                tile.destroy(gl);
            }
            self.fixed_cancel
                .store(true, std::sync::atomic::Ordering::Release);
            self.fixed_receiver = None;
            self.fixed_started = false;
            self.fixed_cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            self.tile_receiver = None;
            self.tile_pending = None;
            self.tile_failed.clear();
            self.tile_view_key = Some(key);
        }
        if full_detail {
            *self.fixed_priority.lock().unwrap() = LoadPriority {
                focus,
                radius,
                top_down: g.top_down,
                matrix: if g.top_down {
                    None
                } else {
                    Some(self.camera.matrix(self.load_aspect))
                },
            };
            if !self.fixed_started {
                self.fixed_started = true;
                let (tx, rx) = mpsc::sync_channel(2);
                self.fixed_receiver = Some(rx);
                let mut entries = self.tile_index.clone();
                let priority = self.fixed_priority.clone();
                let root = self.root.clone();
                let cancel = self.fixed_cancel.clone();
                let repaint = ctx.clone();
                thread::spawn(move || {
                    while TILE_DECODING
                        .compare_exchange(
                            false,
                            true,
                            std::sync::atomic::Ordering::AcqRel,
                            std::sync::atomic::Ordering::Acquire,
                        )
                        .is_err()
                    {
                        if cancel.load(std::sync::atomic::Ordering::Acquire) {
                            return;
                        }
                        thread::sleep(std::time::Duration::from_millis(5));
                    }
                    let _guard = TileDecodeGuard;
                    let mut previous = None;
                    while !entries.is_empty() {
                        if cancel.load(std::sync::atomic::Ordering::Acquire) {
                            break;
                        }
                        let latest = *priority.lock().unwrap();
                        if previous != Some(latest) {
                            entries
                                .sort_by_cached_key(|e| std::cmp::Reverse(latest.rank(e.bounds)));
                            previous = Some(latest);
                        }
                        let entry = entries.pop().unwrap();
                        let result = read_detail(&root, &entry);
                        if tx.send((entry, result)).is_err() {
                            break;
                        }
                        repaint.request_repaint();
                    }
                });
            }
            // Upload several ready chunks per frame without spawning thousands of
            // threads or decoding files on the UI thread. Prefetch remains bounded.
            let start = std::time::Instant::now();
            for _ in 0..8 {
                let Some((entry, result)) =
                    self.fixed_receiver.as_ref().and_then(|r| r.try_recv().ok())
                else {
                    break;
                };
                match result.and_then(|(mesh, types)| {
                    DetailGeometry::new(
                        gl,
                        &entry,
                        mesh,
                        atlas,
                        g.top_down,
                        types,
                        g.terrain_colours.as_ref(),
                    )
                }) {
                    Ok(tile) => g.tiles.push(tile),
                    Err(error) => {
                        self.tile_failed.insert(entry.key);
                        self.detail_status = error;
                    }
                }
                if start.elapsed() >= std::time::Duration::from_millis(8) {
                    break;
                }
            }
            if self.tile_failed.is_empty() {
                self.detail_status = format!(
                    "{} · fixed resolution · {} / {} sections · {} triangles",
                    self.detail_label,
                    g.tiles.len(),
                    self.tile_index.len(),
                    g.tiles.iter().map(|t| t.count as usize / 3).sum::<usize>()
                );
            }
            if g.tiles.len() + self.tile_failed.len() < self.tile_index.len() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
            return;
        }
        if g.top_down || !camera_input_active(ctx) {
            if let Some((entry, result)) =
                self.tile_receiver.as_ref().and_then(|r| r.try_recv().ok())
            {
                self.tile_receiver = None;
                self.tile_pending = None;
                match result.and_then(|(m, types)| {
                    DetailGeometry::new(
                        gl,
                        &entry,
                        m,
                        atlas,
                        g.top_down,
                        types,
                        g.terrain_colours.as_ref(),
                    )
                }) {
                    Ok(tile) => g.tiles.push(tile),
                    Err(e) => {
                        self.tile_failed.insert(entry.key);
                        self.detail_status = e;
                    }
                }
            }
        }
        let top_down = g.top_down;
        let distance = |b: [f32; 6]| {
            (0..3)
                .filter(|i| !top_down || *i != 1)
                .map(|i| (focus[i] - focus[i].clamp(b[i], b[i + 3])).powi(2))
                .sum::<f32>()
                .sqrt()
        };
        let wanted = wanted_detail_tiles(&self.tile_index, full_detail, radius, distance);
        g.tiles.sort_by_cached_key(|t| {
            (
                !wanted.iter().any(|w| w.key == t.key),
                distance(t.bounds).to_bits(),
            )
        });
        let mut used = 0usize;
        let mut keep = Vec::new();
        for tile in g.tiles.drain(..) {
            let needed = wanted.iter().any(|e| e.key == tile.key);
            let nearby = distance(tile.bounds) < radius.max(80.) * 1.6;
            if (needed || nearby) && (full_detail || used + tile.bytes <= 192 * 1024 * 1024) {
                used += tile.bytes;
                keep.push(tile)
            } else {
                tile.destroy(gl);
            }
        }
        g.tiles = keep;
        if self.tile_pending.is_none() {
            if TILE_DECODING.load(std::sync::atomic::Ordering::Acquire) {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            if let Some(entry) = wanted.into_iter().find(|t| {
                !self.tile_failed.contains(&t.key) && !g.tiles.iter().any(|g| g.key == t.key)
            }) {
                let entry = entry.clone();
                self.tile_pending = Some(entry.key.clone());
                let root = self.root.clone();
                let (tx, rx) = mpsc::channel();
                self.tile_receiver = Some(rx);
                let ctx = ctx.clone();
                if TILE_DECODING.swap(true, std::sync::atomic::Ordering::AcqRel) {
                    self.tile_receiver = None;
                    self.tile_pending = None;
                    return;
                }
                thread::spawn(move || {
                    let _decode_guard = TileDecodeGuard;
                    let mesh = read_detail(&root, &entry);
                    let _ = tx.send((entry, mesh));
                    ctx.request_repaint();
                });
            }
        }
        if !self.tile_index.is_empty() && self.tile_failed.is_empty() {
            self.detail_status = format!(
                "{} / {} detail tiles loaded · {} triangles{}",
                g.tiles.len(),
                self.tile_index.len(),
                g.tiles.iter().map(|t| t.count as usize / 3).sum::<usize>(),
                " · distance-based LOD"
            );
        }
    }
    pub fn reload(&mut self) {
        self.aurora_receiver = None;
        self.aurora_attempted = [false; 2];
        self.base_receiver = None;
        self.base_attempted.clear();
        self.fixed_cancel
            .store(true, std::sync::atomic::Ordering::Release);
        self.fixed_receiver = None;
        self.fixed_started = false;
        self.detail_label.clear();
        self.detail_status.clear();
        self.tile_view_key = None;
        self.tile_failed.clear();
        self.tile_index.clear();
        self.tile_index_loaded = false;
        self.tile_receiver = None;
        self.tile_pending = None;
        self.receiver = None;
        self.terrain_receiver = None;
        self.terrain_started = false;
        self.started = false;
        self.status = None;
        self.invalidated = true;
    }
    pub fn destroy(&mut self, gl: &glow::Context) {
        self.fixed_cancel
            .store(true, std::sync::atomic::Ordering::Release);
        self.fixed_receiver = None;
        if let Some(gpu) = self.gpu.take() {
            gpu.lock().unwrap().destroy(gl);
        }
    }
    pub(crate) fn reset(&mut self) {
        self.camera = Camera {
            target: std::array::from_fn(|i| (self.bounds[i] + self.bounds[i + 3]) * 0.5),
            distance: (0.5
                * ((self.bounds[3] - self.bounds[0]).powi(2)
                    + (self.bounds[4] - self.bounds[1]).powi(2)
                    + (self.bounds[5] - self.bounds[2]).powi(2))
                .sqrt()
                / (22.5_f32.to_radians().sin())
                * 1.05)
                .max(50.0),
            ..Default::default()
        };
    }
    fn focus_cave(&mut self, atlas: &Atlas) {
        let map = &atlas.maps[atlas.layer];
        let mut sum = [0.0; 3];
        let mut count = 0.0;
        for (i, h) in map.heights.iter().enumerate().step_by(8) {
            if !h.is_finite() {
                continue;
            }
            let p = [
                atlas.meta.origin[0]
                    + (i % atlas.meta.width) as f32 * atlas.meta.world_size
                        / atlas.meta.width as f32,
                *h + 25.0,
                atlas.meta.origin[2]
                    + (i / atlas.meta.width) as f32 * atlas.meta.world_size
                        / atlas.meta.height as f32,
            ];
            sum = add(sum, p);
            count += 1.0;
        }
        if count > 0.0 {
            let mean = mul(sum, 1.0 / count);
            // Pick a real cave pixel near the centroid, which may itself lie outside curved caves.
            let mut nearest = (f32::INFINITY, mean);
            for (i, h) in map.heights.iter().enumerate().step_by(8) {
                if !h.is_finite() {
                    continue;
                }
                let p = [
                    atlas.meta.origin[0]
                        + (i % atlas.meta.width) as f32 * atlas.meta.world_size
                            / atlas.meta.width as f32,
                    *h + 25.0,
                    atlas.meta.origin[2]
                        + (i / atlas.meta.width) as f32 * atlas.meta.world_size
                            / atlas.meta.height as f32,
                ];
                let floor = [p[0], *h, p[2]];
                let Some((p, clearance)) = atlas.cave_intervals.interior_near(&atlas.meta, floor)
                else {
                    continue;
                };
                let d = dot(sub(p, mean), sub(p, mean)) / clearance.min(100.0);
                if d < nearest.0 {
                    nearest = (d, p);
                }
            }
            self.camera.target = nearest.1;
            self.camera.distance = 450.0;
            if self.camera.first_person {
                self.camera.position = nearest.1;
                self.camera.pitch = 0.0;
            }
        }
    }
    fn ensure_loaded(&mut self, ctx: &egui::Context, frame: &eframe::Frame, atlas: Option<&Atlas>) {
        if self.invalidated {
            if let Some(gl) = frame.gl() {
                self.destroy(gl);
            }
            self.invalidated = false;
        }
        let path = self.root.join("mesh3d/terrain.bin");
        if !self.started && path.is_file() {
            self.started = true;
            let (tx, rx) = mpsc::channel();
            self.receiver = Some(rx);
            let ctx = ctx.clone();
            thread::spawn(move || {
                let _ = tx.send(read_mesh(&path));
                ctx.request_repaint();
            });
        }
        if let Some(result) = self.receiver.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.receiver = None;
            match result {
                Ok(mesh) => {
                    self.bounds = mesh.bounds;
                    if !self.preserve_camera {
                        self.reset();
                    }
                    self.preserve_camera = false;
                    if let Some(gl) = frame.gl() {
                        match Gpu::new(gl, &mesh, atlas) {
                            Ok(gpu) => self.gpu = Some(Arc::new(Mutex::new(gpu))),
                            Err(e) => self.status = Some(e),
                        }
                    } else {
                        self.status = Some("The 3D view requires the OpenGL renderer.".into());
                    }
                }
                Err(error) => self.status = Some(error),
            }
        }
        // Decode/upload optional assets only after colours are requested; retain them
        // across later toggles. The geometry and encyclopedia previews load independently.
        if !self.terrain_started
            && atlas.is_some_and(|a| a.terrain_colours)
            && self.root.join("terrain-colours/index.json").is_file()
            && let Some(gpu) = &self.gpu
        {
            self.terrain_started = true;
            let nv = gpu.lock().unwrap().source_positions.len();
            let root = self.root.clone();
            let repaint = ctx.clone();
            let (tx, rx) = mpsc::channel();
            self.terrain_receiver = Some(rx);
            thread::spawn(move || {
                let ni = (std::fs::metadata(root.join("mesh3d/terrain.bin"))
                    .map(|m| m.len())
                    .unwrap_or(0) as usize)
                    .saturating_sub(40 + nv * 24)
                    / 4;
                let _ = tx.send(terrain_colours::load(&root, nv, ni));
                repaint.request_repaint();
            });
        }
        if let Some(result) = self
            .terrain_receiver
            .as_ref()
            .and_then(|r| r.try_recv().ok())
        {
            self.terrain_receiver = None;
            if let (Some(gpu), Some(gl)) = (&self.gpu, frame.gl()) {
                if let Err(e) = result.and_then(|data| gpu.lock().unwrap().attach_terrain(gl, data))
                {
                    self.status = Some(format!("Terrain colours: {e}"));
                }
                ctx.request_repaint();
            }
        }
    }
    fn ensure_aurora(&mut self, ctx: &egui::Context, frame: &eframe::Frame, atlas: &Atlas) {
        if camera_input_active(ctx) {
            return;
        }
        if let Some((state, result)) = self
            .aurora_receiver
            .as_ref()
            .and_then(|rx| rx.try_recv().ok())
        {
            self.aurora_receiver = None;
            if let (Some(gpu), Some(gl)) = (&self.gpu, frame.gl()) {
                match result.and_then(|(mesh, surface)| {
                    let mut model = Gpu::new(gl, &mesh, None)?;
                    if let Some(surface) = surface {
                        if let Err(error) = model.attach_surface(gl, surface) {
                            model.destroy(gl);
                            return Err(error);
                        }
                    } else {
                        model.destroy(gl);
                        return Err("Missing Aurora texture bindings".into());
                    }
                    Ok(model)
                }) {
                    Ok(model) => {
                        gpu.lock().unwrap().aurora[usize::from(state)] = Some(Box::new(model))
                    }
                    Err(error) => self.status = Some(format!("Aurora: {error}")),
                }
            }
        }
        let state = atlas.aurora_exploded;
        if self.gpu.is_some()
            && atlas.aurora_visible
            && atlas.aurora_texture
            && atlas.layer <= 1
            && !self.aurora_attempted[usize::from(state)]
            && self.aurora_receiver.is_none()
        {
            self.aurora_attempted[usize::from(state)] = true;
            let root = assets::loaded_directory()
                .map(Path::to_path_buf)
                .unwrap_or_else(crate::storage::data_dir);
            let (tx, rx) = mpsc::channel();
            self.aurora_receiver = Some(rx);
            let repaint = ctx.clone();
            thread::spawn(move || {
                let folder = root.join("aurora-models");
                let path = folder.join(if state { "exploded.bin" } else { "intact.bin" });
                let result = read_authored_mesh(&path).and_then(|mesh| {
                    model_surface_folder(&path, &folder, &folder.join("textures"), mesh)
                });
                let _ = tx.send((state, result));
                repaint.request_repaint();
            });
        }
    }
    fn ensure_bases(&mut self, ctx: &egui::Context, frame: &eframe::Frame, atlas: &Atlas) {
        if !atlas.object_renders_enabled {
            return;
        }
        if camera_input_active(ctx) {
            return;
        }
        if let Some((id, result)) = self
            .base_receiver
            .as_ref()
            .and_then(|rx| rx.try_recv().ok())
        {
            self.base_receiver = None;
            if let (Some(gl), Some(gpu)) = (frame.gl(), &self.gpu) {
                let mut owner = gpu.lock().unwrap();
                match result.and_then(|(mesh, surface)| {
                    let mut model = Gpu::new(gl, &mesh, None)?;
                    if let Some(surface) = surface {
                        if let Err(e) = model.attach_surface_cached(
                            gl,
                            surface,
                            Some(&mut owner.model_textures),
                        ) {
                            model.destroy(gl);
                            return Err(e);
                        }
                    } else {
                        model.destroy(gl);
                        return Err("Missing base model materials".into());
                    }
                    Ok(model)
                }) {
                    Ok(model) => {
                        owner.structures.insert(id, Box::new(model));
                    }
                    Err(e) => self.status = Some(format!("Base models: {e}")),
                }
            }
        }
        if self.gpu.is_some() && self.base_receiver.is_none() {
            let priority = LoadPriority {
                focus: self.camera.eye(),
                radius: f32::INFINITY,
                top_down: false,
                matrix: Some(self.camera.matrix(self.load_aspect)),
            };
            if let Some(record) = atlas
                .base_models
                .records()
                .iter()
                .filter(|r| {
                    r.visible(atlas)
                        && r.textured(atlas)
                        && !self.base_attempted.contains(&r.id)
                        && priority.visible(r.bounds_xyz)
                })
                .min_by(|a, b| {
                    let distance = |r: &crate::structures::Record| {
                        (0..3)
                            .map(|i| {
                                (priority.focus[i]
                                    - priority.focus[i].clamp(r.bounds_xyz[i], r.bounds_xyz[i + 3]))
                                .powi(2)
                            })
                            .sum::<f32>()
                    };
                    distance(a).total_cmp(&distance(b))
                })
            {
                let id = record.id.clone();
                self.base_attempted.insert(id.clone());
                let known: std::collections::HashSet<String> = self
                    .gpu
                    .as_ref()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .model_textures
                    .keys()
                    .cloned()
                    .collect();
                let filename = record.mesh.clone();
                let dataset = record.dataset.clone();
                let root = assets::loaded_directory()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(crate::storage::data_dir);
                let (tx, rx) = mpsc::channel();
                self.base_receiver = Some(rx);
                let repaint = ctx.clone();
                thread::spawn(move || {
                    let folder = root.join(dataset);
                    let path = folder.join(filename);
                    let result = read_authored_mesh(&path).and_then(|mesh| {
                        model_surface_folder_known(
                            &path,
                            &folder,
                            &folder.join("textures"),
                            mesh,
                            Some(&known),
                        )
                    });
                    let _ = tx.send((id, result));
                    repaint.request_repaint();
                });
            }
        }
    }
    pub fn terrain_colours_status(&self) -> Option<&str> {
        self.status.as_deref()
    }
    pub fn terrain_colours_ready(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| g.lock().unwrap().terrain_colours.is_some())
    }
    /// Paints only the local terrain. Caller draws existing 2D markers afterwards.
    /// Returns false during loading or if the optional dataset is unavailable.
    // egui supplies the painter/context/frame separately; keep the map coordinates explicit.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_top_down(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        painter: &egui::Painter,
        rect: egui::Rect,
        center: [f32; 2],
        scale: f32,
        atlas: &Atlas,
    ) -> bool {
        self.ensure_loaded(ctx, frame, Some(atlas));
        if let Some(gl) = frame.gl() {
            if let Some(gpu) = &self.gpu {
                let mut g = gpu.lock().unwrap();
                if !g.top_down {
                    g.top_down = true;
                    g.view_key = None;
                }
            }
            self.stream_detail(
                ctx,
                gl,
                Some(atlas),
                [
                    center[0],
                    map_index(&atlas.meta, center[0], center[1])
                        .and_then(|i| atlas.maps[atlas.layer].heights.get(i).copied())
                        .filter(|h| h.is_finite())
                        .unwrap_or(0.),
                    center[1],
                ],
                rect.width().max(rect.height()) / scale * 0.6,
            );
        }
        if !self.terrain_colours_ready() || rect.width() <= 0. || rect.height() <= 0. || scale <= 0.
        {
            return false;
        }
        let Some(gl) = frame.gl() else {
            return false;
        };
        let gpu = self.gpu.as_ref().unwrap().clone();
        {
            let mut g = gpu.lock().unwrap();
            if !g.top_down {
                g.top_down = true;
                g.view_key = None;
            }
            g.set_view(gl, atlas);
        }
        let sx = 2. * scale / rect.width();
        let sz = 2. * scale / rect.height();
        // North is up, high surfaces win the ordinary depth test.
        let matrix = [
            sx,
            0.,
            0.,
            0.,
            0.,
            0.,
            -1. / 10000.,
            0.,
            0.,
            sz,
            0.,
            0.,
            -center[0] * sx,
            -center[1] * sz,
            0.,
            1.,
        ];
        // The selected air space determines its floor, which may be far below a
        // height slice's marker range. Match the 2D height map rather than cutting
        // away that floor using the object/slot vertical filter.
        let range = [-10000.0, 10000.0];
        let relief = atlas.depth_view;
        let biome = atlas.biome_map;
        painter.add(egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                gpu.lock().unwrap().paint(
                    painter.gl(),
                    painter.intermediate_fbo(),
                    info,
                    matrix,
                    10000.,
                    RenderOptions {
                        eye: [center[0], 10000., center[1]],
                        target: [center[0], 0., center[1]],
                        opening: 0.,
                        biome,
                        relief,
                        terrain: true,
                        terrain_colours: true,
                        range,
                        scene: &Scene::default(),
                        pick: None,
                        cursor: None,
                        clicked: false,
                        focus: false,
                    },
                );
            })),
        });
        true
    }
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        mut atlas: Option<&mut Atlas>,
    ) -> bool {
        let mut import = false;
        if let Some(result) = self.pick_result.lock().unwrap().take()
            && let Some(a) = atlas.as_deref_mut()
        {
            self.hover = result.position;
            if result.clicked {
                ctx.request_repaint();
                if a.placing_pin {
                    if let Some(p) = result.position {
                        a.pins.push(crate::CustomPin {
                            name: format!("Marker {}", a.pins.len() + 1),
                            position: [p[0], p[2]],
                            height: Some(p[1]),
                        });
                        a.placing_pin = false;
                    }
                } else {
                    a.pick = result.pick;
                    a.inspect_entity = match result.pick {
                        Some(Pick::Object(i)) => Some(a.objects[i].entity),
                        Some(Pick::SaveObject(i)) => a.save_entity_indices[i],
                        _ => None,
                    };
                    if let Some(p) = result.position {
                        let region = region_at(&a.meta, &a.maps[a.layer].regions, p[0], p[2]);
                        a.select_biome(ctx, region);
                        if result.focus {
                            self.camera.target = p;
                            self.camera.distance = 150.0;
                        }
                    }
                }
            }
        }
        self.ensure_loaded(ctx, frame, atlas.as_deref());
        if let Some(a) = atlas.as_deref() {
            self.ensure_aurora(ctx, frame, a);
            self.ensure_bases(ctx, frame, a);
        }
        if let Some(gl) = frame.gl() {
            if let Some(gpu) = &self.gpu {
                let mut g = gpu.lock().unwrap();
                if g.top_down {
                    g.top_down = false;
                    g.view_key = None;
                }
            }
            let mut focus = if self.camera.first_person {
                add(self.camera.eye(), mul(self.camera.forward(), 100.))
            } else {
                self.camera.target
            };
            if !self.camera.first_person
                && let Some(a) = atlas.as_deref()
                && let Some(index) = map_index(&a.meta, focus[0], focus[2])
            {
                let floor = a.maps[a.layer].heights[index];
                if floor.is_finite() {
                    focus[1] = floor;
                }
            }
            self.stream_detail(
                ctx,
                gl,
                atlas.as_deref(),
                focus,
                self.camera.distance * 0.65,
            );
        }
        if let (Some(gpu), Some(a), Some(gl)) = (&self.gpu, atlas.as_deref(), frame.gl()) {
            let mut gpu = gpu.lock().unwrap();
            if gpu.top_down {
                gpu.top_down = false;
                gpu.view_key = None;
            }
            gpu.set_view(gl, a);
            if let Some(bounds) = gpu.view_bounds {
                self.bounds = bounds;
            }
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            let panel_rect = ui.max_rect();
            if let Some(gpu) = self.gpu.clone() {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Reset view").clicked() {
                        self.reset();
                    }
                    if ui.button("Top view").clicked() {
                        self.camera.pitch = 1.5;
                        self.camera.yaw = std::f32::consts::PI;
                    }
                    let mut fp = self.camera.first_person;
                    ui.selectable_value(&mut fp, false, "Orbit");
                    ui.selectable_value(&mut fp, true, "First person");
                    if fp != self.camera.first_person {
                        self.camera.set_first_person(fp);
                    }
                    if fp {
                        ui.add(egui::Slider::new(&mut self.speed, 5.0..=400.0).text("Speed (m/s)"));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.cave_cutaway, "Cave opening");
                    if self.cave_cutaway {
                        ui.add(
                            egui::Slider::new(&mut self.cut_radius, 20.0..=600.0).text("Width (m)"),
                        );
                    }
                    ui.checkbox(&mut self.cutaway, "Height cut");
                    if self.cutaway {
                        ui.add(
                            egui::Slider::new(
                                &mut self.cut_height,
                                self.bounds[1]..=self.bounds[4],
                            )
                            .text("Hide above")
                            .suffix(" m"),
                        );
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Focus selected cave").clicked() && let Some(a)=atlas.as_deref(){self.focus_cave(a);}
                    ui.add(egui::Label::new(egui::RichText::new(if self.camera.first_person {
                        "Hold left mouse to look · WASD move · Space up · C down · Shift faster"
                    } else { "Drag to rotate · Right-drag or Shift-drag to pan · Scroll to zoom" }).weak()).wrap());
                });
                if !self.detail_status.is_empty(){ui.weak(&self.detail_status);}
                let (response, painter) = ui.allocate_painter(
                    egui::vec2(
                        panel_rect.width(),
                        (panel_rect.bottom() - ui.cursor().top() - ui.spacing().interact_size.y - ui.spacing().item_spacing.y).max(1.0),
                    ),
                    egui::Sense::click_and_drag(),
                );
                let rect = response.rect;
                self.load_aspect = rect.aspect_ratio();
                if response.clicked() || response.drag_started() {
                    response.request_focus();
                }
                let delta = ctx.input(|i| i.pointer.delta());
                if !self.camera.first_person
                    && (response.dragged_by(egui::PointerButton::Secondary)
                        || response.dragged_by(egui::PointerButton::Middle)
                        || response.dragged() && ctx.input(|i| i.modifiers.shift))
                {
                    self.camera.pan(delta, rect.height());
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    self.camera.orbit(delta);
                }
                if response.hovered() {
                    self.camera.zoom(ctx.input(|i| i.smooth_scroll_delta.y));
                }
                if response.double_clicked() {
                    self.reset();
                }
                if response.has_focus() {
                    let step = ctx.input(|i| {
                        i.stable_dt.min(0.1) * if i.modifiers.shift { 3.0 } else { 1.0 }
                    }) * if self.camera.first_person {
                        self.speed
                    } else {
                        self.camera.distance * 0.5
                    };
                    let mut movement = [0.0; 3];
                    let right = [-self.camera.yaw.cos(), 0.0, self.camera.yaw.sin()];
                    let forward = [-self.camera.yaw.sin(), 0.0, -self.camera.yaw.cos()];
                    for (key, direction) in [
                        (egui::Key::W, forward),
                        (egui::Key::S, mul(forward, -1.0)),
                        (egui::Key::D, right),
                        (egui::Key::A, mul(right, -1.0)),
                        (egui::Key::Space, [0.0, 1.0, 0.0]),
                        (egui::Key::C, [0.0, -1.0, 0.0]),
                    ] {
                        if ctx.input(|i| i.key_down(key)) {
                            movement = add(movement, mul(direction, step));
                        }
                    }
                    if movement != [0.0; 3] {
                        if self.camera.first_person {
                            self.camera.position = add(self.camera.position, movement);
                        } else {
                            self.camera.target = add(self.camera.target, movement);
                        }
                        ctx.request_repaint();
                    }
                }
                if let Some(a) = atlas.as_deref() {
                    let layer = (a.layer, a.cave_step);
                    if self.last_layer != Some(layer) {
                        if a.layer >= 2 {
                            self.focus_cave(a);
                        } else { self.reset(); }
                        self.last_layer = Some(layer);
                    }
                    // Go-to and marker "Show" actions use the same shared target in either view.
                    if a.zoom == 5.0 && self.last_goto != Some((a.center, a.zoom)) {
                        self.camera.target[0] = a.center[0];
                        self.camera.target[2] = a.center[1];
                        if self.camera.first_person {
                            self.camera.position = self.camera.target;
                        }
                    }
                    self.last_goto = Some((a.center, a.zoom));
                }
                let matrix = self.camera.matrix(rect.aspect_ratio());
                let inside = atlas
                    .as_deref()
                    .is_some_and(|a| a.cave_intervals.encloses(&a.meta, self.camera.eye()));
                let opening = if self.cave_cutaway
                    && !inside
                    && atlas.as_deref().is_some_and(|a| a.layer >= 2)
                {
                    self.cut_radius
                } else {
                    0.0
                };
                let inside_label = inside;
                let scene = atlas
                    .as_deref_mut()
                    .map(|a| Scene::from_atlas(a, self.camera.distance))
                    .unwrap_or_default();
                let pick = if response.clicked() {
                    response.interact_pointer_pos().and_then(|mouse| {
                        scene.nearest(matrix, rect, mouse, ctx.pixels_per_point())
                    })
                } else {
                    None
                };
                let cursor = response
                    .hover_pos()
                    .map(|p| {
                        [
                            (p.x - rect.left()) * ctx.pixels_per_point(),
                            (rect.bottom() - p.y) * ctx.pixels_per_point(),
                        ]
                    })
                    .map(|p| p.map(|v| v as i32));
                let clicked = response.clicked();
                let focus = clicked && ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
                if let Some(a) = atlas.as_deref()
                    && a.hover_tooltip
                    && let Some(p) = self.hover
                {
                    let name = a
                        .batches
                        .get(&batch_at(&a.meta, p))
                        .cloned()
                        .or_else(|| {
                            biome_at(&a.meta, &a.map_biomes, p[0], p[2])
                                .map(|i| a.meta.biomes[i].clone())
                        })
                        .unwrap_or_default();
                    response.clone().on_hover_ui_at_pointer(|ui| {
                        ui.heading(name);
                        ui.weak(format!("X {:.1} · Y {:.1} · Z {:.1}", p[0], p[1], p[2]));
                    });
                }
                let output = self.pick_result.clone();
                let eye = self.camera.eye();
                let target = self.camera.target;
                let biome = atlas.as_deref().is_none_or(|a| a.biome_map);
                let relief=atlas.as_deref().is_none_or(|a|a.depth_view);
                let terrain_colours=atlas.as_deref().is_some_and(|a|a.terrain_colours);
                let terrain=atlas.as_deref().is_none_or(|a|a.biome_map||a.depth_view||a.terrain_colours);
                let range=atlas.as_deref().map(|a|[a.min_y,a.max_y]).unwrap_or([-10000.0,10000.0]);
                let repaint = ctx.clone();
                let cut = if self.cutaway && !inside {
                    self.cut_height
                } else {
                    10000.0
                };
                painter.add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                        gpu.lock().unwrap().paint(
                            painter.gl(),
                            painter.intermediate_fbo(),
                            info,
                            matrix,
                            cut,
                            RenderOptions {
                                eye,
                                target,
                                opening,
                                biome,
                                relief, terrain, terrain_colours, range,
                                scene: &scene,
                                pick,
                                cursor,
                                clicked,
                                focus,
                            },
                        );
                        if cursor.is_some() {
                            let hit = gpu.lock().unwrap().hit;
                            let mut output = output.lock().unwrap();
                            let changed = output
                                .as_ref()
                                .is_none_or(|old| old.position != hit.position)
                                || clicked;
                            *output = Some(hit);
                            if clicked || changed && focus {
                                repaint.request_repaint();
                            }
                        }
                    })),
                });
                if inside_label {
                    painter.text(
                        rect.left_top() + egui::vec2(10.0, 10.0),
                        egui::Align2::LEFT_TOP,
                        "Inside cave",
                        egui::FontId::proportional(14.0),
                        egui::Color32::LIGHT_GRAY,
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(a) = atlas.as_deref() {
                        if ui.button("Export Map PNG").clicked() { self.request_export(a); }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(&self.detail_status).small().weak()).truncate());
                    });
                });
            } else {
                ui.heading("3D Map");
                if self.receiver.is_some() {
                    ui.spinner();
                    ui.label("Loading terrain mesh…");
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                } else {
                    if let Some(status) = &self.status {
                        ui.label(status);
                    } else {
                        ui.label("Import a 3D terrain mesh from your game to explore it here.");
                    }
                    if ui.button("Import 3D terrain…").clicked() {
                        import = true;
                    }
                    if self.started && ui.button("Retry loading").clicked() {
                        self.reload();
                    }
                }
            }
        });
        import
    }
}

/// Vertex colours use the same palettes and game-derived biome fields as the 2D map.
fn biome_color(a: &Atlas, p: V3) -> V3 {
    let layer = classify_layer(&a.meta, &a.batches, p, None);
    let c = if layer >= 2 {
        let name = a.batches.get(&batch_at(&a.meta, p));
        let i = name
            .and_then(|n| a.maps[layer].names.iter().position(|v| v == n))
            .unwrap_or(a.maps[layer].names.len().saturating_sub(1));
        color(i)
    } else if let Some(group) = a.cave_intervals.small_group(&a.meta, p, None) {
        color(group + 4)
    } else {
        color(biome_at(&a.meta, &a.map_biomes, p[0], p[2]).unwrap_or(11))
    };
    [c.r(), c.g(), c.b()].map(|v| (0.22 + v as f32 / 255.0 * 1.15).min(0.95))
}
#[derive(Default)]
pub(crate) struct Scene {
    points: Vec<f32>,
    lines: Vec<f32>,
    borders: Vec<f32>,
    picks: Vec<(V3, Pick)>,
    fills: Vec<f32>,
    aurora: Option<bool>,
    structures: Vec<String>,
}
impl Scene {
    pub(crate) fn point(&mut self, p: V3, c: egui::Color32, size: f32, pick: Option<Pick>) {
        self.points.extend([
            p[0],
            p[1],
            p[2],
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            size,
        ]);
        if let Some(pick) = pick {
            self.picks.push((p, pick));
        }
    }
    pub(crate) fn line(&mut self, a: V3, b: V3, c: egui::Color32) {
        for p in [a, b] {
            self.lines.extend([
                p[0],
                p[1],
                p[2],
                c.r() as f32 / 255.0,
                c.g() as f32 / 255.0,
                c.b() as f32 / 255.0,
                1.0,
            ]);
        }
    }
    fn from_atlas(a: &mut Atlas, distance: f32) -> Self {
        a.rebuild_markers(600.0 / distance.max(1.0));
        let mut scene = Self::default();
        let mut cells = std::collections::HashSet::new();
        for &i in &a.visible_objects {
            let object = a.objects[i];
            let cell = (distance / 150.0).clamp(2.0, 32.0);
            if a.group_markers
                && !cells.insert((
                    Some(object.entity),
                    (object.position[0] / cell).floor() as i32,
                    (object.position[1] / cell).floor() as i32,
                    (object.position[2] / cell).floor() as i32,
                ))
            {
                continue;
            }
            scene.point(
                object.position,
                kind_color(kind(&a.meta.types[object.entity])),
                3.6 * a.marker_scale,
                Some(Pick::Object(i)),
            );
        }
        cells.clear();
        for &i in &a.visible_slots {
            let slot = a.slots[i];
            let cell = (distance / 150.0).clamp(2.0, 32.0);
            if a.group_markers
                && !cells.insert((
                    Some(slot.biome as usize),
                    (slot.position[0] / cell).floor() as i32,
                    (slot.position[1] / cell).floor() as i32,
                    (slot.position[2] / cell).floor() as i32,
                ))
            {
                continue;
            }
            let kinds: std::collections::BTreeSet<_> = a
                .meta
                .candidates
                .get(&slot.biome.to_string())
                .into_iter()
                .flatten()
                .filter(|c| eligible(c, &slot) && (a.selected.contains(&c.entity) || a.all_slots))
                .map(|c| kind(&a.meta.types[c.entity]))
                .collect();
            let c = if kinds.len() == 1 {
                kind_color(*kinds.first().unwrap())
            } else {
                crate::GOLD
            };
            scene.point(slot.position, c, 3.0 * a.marker_scale, Some(Pick::Slot(i)));
        }
        cells.clear();
        if let Some(save) = &a.save {
            for &i in a.save_regular_indices.iter().chain(
                a.selected_loaded_types
                    .iter()
                    .filter_map(|k| a.loaded_indices.get(k))
                    .flatten(),
            ) {
                let Some(object) = save["map_objects"].get(i) else {
                    continue;
                };
                let k = object["object_kind"]
                    .as_str()
                    .or(object["category"].as_str())
                    .unwrap_or("Other");
                let p = saved_position(object);
                if !a.saved_kind_enabled(k)
                    || !a.saved_position_visible(p, a.save_object_layers[i], k)
                {
                    continue;
                }
                if a.group_markers
                    && !matches!(k, "Player" | "Vehicle" | "Lifepod")
                    && !cells.insert((
                        a.save_entity_indices[i],
                        (p[0] / 8.0) as i32,
                        (p[1] / 8.0) as i32,
                        (p[2] / 8.0) as i32,
                    ))
                {
                    continue;
                }
                scene.point(
                    p,
                    a.save_marker_colors[i],
                    if matches!(k, "Player" | "Vehicle" | "Lifepod") {
                        -12.0
                    } else {
                        3.6 * a.marker_scale
                    },
                    Some(Pick::SaveObject(i)),
                );
            }
            if a.save_slots {
                for (i, slot) in save["slots"].as_array().into_iter().flatten().enumerate() {
                    let p = saved_position(slot);
                    if a.saved_position_visible(p, a.save_slot_layers[i], "Slot") {
                        scene.point(
                            p,
                            egui::Color32::LIGHT_BLUE,
                            4.0 * a.marker_scale,
                            Some(Pick::SaveSlot(i)),
                        );
                    }
                }
            }
            if a.save_radiation
                && let Some(rad) = save.get("radiation")
            {
                scene.sphere(
                    saved_position(rad),
                    rad["current_radius"].as_f64().unwrap_or_default() as f32,
                    egui::Color32::LIGHT_GREEN,
                );
            }
        }
        a.overlays
            .append_3d(&mut scene, a.layer, [a.min_y, a.max_y], |p, known| {
                a.in_layer(p, known, None)
            });
        let terrain_height = |p: [f32; 2]| -> Option<f32> {
            let x = ((p[0] - a.meta.origin[0]) / a.meta.world_size * a.meta.width as f32).floor();
            let z = ((p[1] - a.meta.origin[2]) / a.meta.world_size * a.meta.height as f32).floor();
            if x < 0.0 || z < 0.0 || x >= a.meta.width as f32 || z >= a.meta.height as f32 {
                return None;
            }
            let h = a.maps[a.layer].heights[z as usize * a.meta.width + x as usize];
            h.is_finite().then_some(h + 3.0)
        };
        let terrain_y = |p| terrain_height(p).unwrap_or(0.0);
        if a.aurora_visible && a.layer <= 1 {
            if a.aurora_texture {
                scene.aurora = Some(a.aurora_exploded);
            } else {
                for triangle in a.aurora_shape.triangles(a.aurora_exploded) {
                    for p in triangle {
                        scene
                            .fills
                            .extend([p[0], 1., p[1], 1., 193. / 255., 87. / 255., 1.]);
                    }
                }
            }
        }
        let mut filled_facilities = std::collections::BTreeSet::new();
        for record in a.base_models.records().iter().filter(|r| r.visible(a)) {
            if record.textured(a) {
                scene.structures.push(record.id.clone());
            } else {
                if !filled_facilities.insert(record.key()) {
                    continue;
                }
                let c = record.colour();
                let y = record.positions.iter().map(|p| p[1]).sum::<f32>()
                    / record.positions.len() as f32;
                for tri in record.triangles() {
                    for p in tri {
                        scene.fills.extend([
                            p[0],
                            y,
                            p[1],
                            c.r() as f32 / 255.,
                            c.g() as f32 / 255.,
                            c.b() as f32 / 255.,
                            1.,
                        ]);
                    }
                }
            }
        }
        if a.crater_outline {
            for segment in &a.crater_lines {
                let p = crate::maps::contour_world(&a.meta, segment[0]);
                let q = crate::maps::contour_world(&a.meta, segment[1]);
                scene.line(
                    [p[0], 0.0, p[1]],
                    [q[0], 0.0, q[1]],
                    egui::Color32::LIGHT_GRAY,
                );
            }
        }
        if a.biome_borders {
            for segment in &a.maps[a.layer].borders {
                let p = crate::maps::contour_world(&a.meta, segment[0]);
                let q = crate::maps::contour_world(&a.meta, segment[1]);
                if let (Some(py), Some(qy)) = (terrain_height(p), terrain_height(q))
                    && (py - qy).abs() < 64.0
                {
                    for point in [[p[0], py, p[1]], [q[0], qy, q[1]]] {
                        scene.borders.extend(point);
                    }
                }
            }
        }
        for pin in &a.pins {
            scene.point(
                [
                    pin.position[0],
                    pin.height.unwrap_or_else(|| terrain_y(pin.position)),
                    pin.position[1],
                ],
                crate::GOLD,
                -12.0,
                None,
            );
        }
        if let Some(p) = a.goto_marker {
            let y = terrain_y(p);
            for d in [[8.0, 0.0, 8.0], [8.0, 0.0, -8.0]] {
                scene.line(
                    sub([p[0], y, p[1]], d),
                    add([p[0], y, p[1]], d),
                    egui::Color32::WHITE,
                );
            }
        }
        if a.grid {
            for n in (-2000..=2000).step_by(500) {
                let n = n as f32;
                scene.line(
                    [n, 0.0, -2048.0],
                    [n, 0.0, 2048.0],
                    egui::Color32::DARK_GRAY,
                );
                scene.line(
                    [-2048.0, 0.0, n],
                    [2048.0, 0.0, n],
                    egui::Color32::DARK_GRAY,
                );
            }
        }
        if a.start_area && a.layer == 1 {
            let mask = assets::bytes("lifepod-start-mask.bin");
            // RandomStart is its own north-first 512px mask, independent of terrain resolution.
            let side = (mask.len() as f64).sqrt() as usize;
            let step = 4;
            for z in (0..side).step_by(step) {
                for x in (0..side).step_by(step) {
                    let i = z * side + x;
                    if mask.get(i).is_some_and(|v| *v > 0) {
                        let p = north_mask_point(&a.meta, side, x, z);
                        scene.point(p, egui::Color32::from_rgb(255, 100, 170), 2.0, None);
                    }
                }
            }
        }
        scene
    }
    pub(crate) fn sphere(&mut self, center: V3, r: f32, c: egui::Color32) {
        for plane in 0..3 {
            for i in 0..96 {
                let p = |i: usize| {
                    let angle = i as f32 * std::f32::consts::TAU / 96.0;
                    let mut v = center;
                    v[(plane + 1) % 3] += r * angle.cos();
                    v[(plane + 2) % 3] += r * angle.sin();
                    v
                };
                self.line(p(i), p(i + 1), c);
            }
        }
    }
    fn nearest(
        &self,
        matrix: [f32; 16],
        rect: egui::Rect,
        mouse: egui::Pos2,
        ppp: f32,
    ) -> Option<(Pick, [i32; 2], f32)> {
        self.picks
            .iter()
            .filter_map(|(p, pick)| {
                let v = [p[0], p[1], p[2], 1.0];
                let clip: [f32; 4] =
                    std::array::from_fn(|r| (0..4).map(|c| matrix[c * 4 + r] * v[c]).sum());
                if clip[3] <= 0.0 {
                    return None;
                }
                let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
                if ndc.iter().any(|v| v.abs() > 1.0) {
                    return None;
                }
                let xy = rect.center()
                    + egui::vec2(ndc[0] * rect.width() * 0.5, -ndc[1] * rect.height() * 0.5);
                let d = mouse.distance_sq(xy);
                (d < 100.0).then_some((
                    d,
                    ndc[2],
                    *pick,
                    [(xy.x - rect.left()) * ppp, (rect.bottom() - xy.y) * ppp],
                ))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, z, p, xy)| (p, xy.map(|v| v as i32), z * 0.5 + 0.5))
    }
}
struct RenderOptions<'a> {
    eye: V3,
    target: V3,
    opening: f32,
    biome: bool,
    relief: bool,
    terrain: bool,
    terrain_colours: bool,
    range: [f32; 2],
    scene: &'a Scene,
    pick: Option<(Pick, [i32; 2], f32)>,
    cursor: Option<[i32; 2]>,
    clicked: bool,
    focus: bool,
}
/// Tiny shared shader for depth-tested markers and geographic overlay lines.
fn marker_program(gl: &glow::Context, header: &str) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        for (kind, source) in [
            (
                glow::VERTEX_SHADER,
                "in vec3 a_pos;in vec3 a_color;in float a_size;uniform mat4 u_matrix;uniform float u_pixels;out vec3 v_color;out float v_locator;void main(){v_color=a_color;v_locator=a_size<0.0?1.0:0.0;gl_Position=u_matrix*vec4(a_pos,1.0);gl_PointSize=abs(a_size)*u_pixels;}",
            ),
            (
                glow::FRAGMENT_SHADER,
                "in vec3 v_color;in float v_locator;uniform float u_points;uniform float u_alpha;out vec4 out_color;void main(){if(u_points>0.0){vec2 p=gl_PointCoord*2.0-1.0;if(v_locator>0.5){bool head=length(p-vec2(0.0,-0.3))<0.65;bool tail=p.y>0.0&&p.y<1.0&&abs(p.x)<(1.0-p.y)*0.55;if(!head&&!tail)discard;}else if(length(p)>1.0)discard;}out_color=vec4(v_color,u_alpha);}",
            ),
        ] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &format!("{header}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let error = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                gl.delete_program(program);
                return Err(error);
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        for (i, name) in ["a_pos", "a_color", "a_size"].iter().enumerate() {
            gl.bind_attrib_location(program, i as u32, name);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            let error = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(error);
        }
        Ok(program)
    }
}

/// Inline local-model renderer used by the encyclopedia. It shares the terrain renderer,
/// but has independent camera/resources and never reads or changes map selections.
// UVs are stored per index, preserving seams without rewriting imported geometry.
#[derive(serde::Deserialize)]
struct ModelSurface {
    #[serde(default)]
    uv: Vec<[f32; 2]>,
    #[serde(default)]
    uv_file: Option<String>,
    #[serde(skip)]
    uv_bytes: Vec<u8>,
    materials: Vec<SurfaceMaterial>,
    batches: Vec<SurfaceBatch>,
}
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(default)]
struct MaterialPolicy {
    alpha_mode: u8,
    cutoff: f32,
    blend_src: u32,
    blend_dst: u32,
    depth_write: bool,
    /// Unity CullMode: 0 off, 1 front, 2 back. Old imports remain two-sided.
    cull_mode: u8,
    premultiply: bool,
    hidden: bool,
}
impl Default for MaterialPolicy {
    fn default() -> Self {
        Self {
            alpha_mode: 0,
            cutoff: 0.5,
            blend_src: 1,
            blend_dst: 0,
            depth_write: true,
            cull_mode: 0,
            premultiply: false,
            hidden: false,
        }
    }
}
fn blend_factor(value: u32) -> u32 {
    match value {
        0 => glow::ZERO,
        1 => glow::ONE,
        2 => glow::DST_COLOR,
        3 => glow::SRC_COLOR,
        4 => glow::ONE_MINUS_DST_COLOR,
        5 => glow::SRC_ALPHA,
        6 => glow::ONE_MINUS_SRC_COLOR,
        7 => glow::DST_ALPHA,
        8 => glow::ONE_MINUS_DST_ALPHA,
        9 => glow::SRC_ALPHA_SATURATE,
        _ => glow::ONE_MINUS_SRC_ALPHA,
    }
}
#[derive(serde::Deserialize)]
struct SurfaceMaterial {
    #[serde(default)]
    texture: Option<String>,
    color: [f32; 4],
    #[serde(default)]
    material_name: String,
    #[serde(default)]
    shader_name: String,
    #[serde(default = "unit_uv")]
    scale: [f32; 2],
    #[serde(default)]
    offset: [f32; 2],
    #[serde(skip)]
    pixels: Option<Arc<image::RgbaImage>>,
    #[serde(flatten)]
    policy: MaterialPolicy,
}
fn unit_uv() -> [f32; 2] {
    [1.0, 1.0]
}
#[derive(serde::Deserialize)]
struct SurfaceBatch {
    start: i32,
    count: i32,
    material: usize,
    #[serde(skip)]
    center: V3,
    #[serde(skip)]
    bounds: [f32; 6],
}
struct GpuSurface {
    shared_textures: bool,
    buffer: glow::Buffer,
    materials: Vec<(Option<glow::Texture>, [f32; 4], MaterialPolicy)>,
    batches: Vec<SurfaceBatch>,
}
fn model_surface(
    path: &Path,
    root: &Path,
    mesh: Mesh,
) -> Result<(Mesh, Option<ModelSurface>), String> {
    model_surface_folder(path, root, &root.join("encyclopedia-textures"), mesh)
}
fn model_surface_folder(
    path: &Path,
    root: &Path,
    folder: &Path,
    mesh: Mesh,
) -> Result<(Mesh, Option<ModelSurface>), String> {
    model_surface_folder_known(path, root, folder, mesh, None)
}
fn model_surface_folder_known(
    path: &Path,
    root: &Path,
    folder: &Path,
    mut mesh: Mesh,
    known: Option<&std::collections::HashSet<String>>,
) -> Result<(Mesh, Option<ModelSurface>), String> {
    let sidecar = folder
        .join(path.file_stem().ok_or("Invalid model name")?)
        .with_extension("json");
    if !sidecar.exists() {
        return Ok((mesh, None));
    }
    let safe = |p: &Path| -> Result<(), String> {
        if !p
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(root.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("Texture outside data directory".into());
        }
        Ok(())
    };
    safe(&sidecar)?;
    if std::fs::metadata(&sidecar)
        .map_err(|e| e.to_string())?
        .len()
        > 300_000_000
    {
        return Err("Texture bindings exceed budget".into());
    }
    let mut surface: ModelSurface =
        serde_json::from_slice(&std::fs::read(&sidecar).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    if let Some(name) = &surface.uv_file {
        if Path::new(name).components().count() != 1 {
            return Err("Invalid model UV path".into());
        }
        let path = folder.join(name);
        safe(&path)?;
        let expected = (mesh.count as usize)
            .checked_mul(8)
            .ok_or("UV size overflow")?;
        if expected > 288_000_000
            || std::fs::metadata(&path).map_err(|e| e.to_string())?.len() != expected as u64
        {
            return Err("Model UV data does not match geometry".into());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        surface.uv = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|v| {
                [
                    f32::from_le_bytes(v[..4].try_into().unwrap()),
                    f32::from_le_bytes(v[4..].try_into().unwrap()),
                ]
            })
            .collect();
    }
    if surface.uv.len() != mesh.count as usize
        || surface.uv.iter().flatten().any(|v| !v.is_finite())
    {
        return Err("Textures do not match model geometry".into());
    }
    let mut covered = 0;
    for b in &surface.batches {
        if b.start != covered
            || b.count <= 0
            || b.count % 3 != 0
            || b.material >= surface.materials.len()
        {
            return Err("Invalid material range".into());
        }
        covered = covered
            .checked_add(b.count)
            .ok_or("Material range overflow")?;
    }
    if covered != mesh.count {
        return Err("Incomplete material ranges".into());
    }
    let mut decoded = std::collections::HashMap::<String, Arc<image::RgbaImage>>::new();
    for m in &mut surface.materials {
        if m.policy.alpha_mode > 2
            || m.policy.blend_src > 10
            || m.policy.blend_dst > 10
            || !m.policy.cutoff.is_finite()
        {
            return Err("Invalid material render state".into());
        }
        if m.color
            .iter()
            .chain(&m.scale)
            .chain(&m.offset)
            .any(|v| !v.is_finite())
        {
            return Err("Invalid material values".into());
        }
        if let Some(name) = &m.texture {
            if Path::new(name).components().count() != 1 || !name.ends_with(".png") {
                return Err("Invalid texture path".into());
            }
            let p = folder.join(name);
            safe(&p)?;
            if known.is_some_and(|names| names.contains(name)) {
                continue;
            }
            if let Some(pixels) = decoded.get(name) {
                m.pixels = Some(pixels.clone());
                continue;
            }
            let mut reader = image::ImageReader::open(p).map_err(|e| e.to_string())?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            limits.max_alloc = Some(300_000_000);
            reader.limits(limits);
            let pixels = Arc::new(reader.decode().map_err(|e| e.to_string())?.to_rgba8());
            decoded.insert(name.clone(), pixels.clone());
            m.pixels = Some(pixels);
        }
    }
    let mut vertices = Vec::with_capacity(mesh.count as usize * 24);
    for i in mesh.indices.as_chunks::<4>().0 {
        let index = u32::from_le_bytes(*i) as usize;
        vertices.extend_from_slice(&mesh.vertices[index * 24..index * 24 + 24]);
    }
    mesh.vertices = vertices;
    mesh.indices = (0..mesh.count as u32).flat_map(u32::to_ne_bytes).collect();
    for batch in &mut surface.batches {
        let material = &surface.materials[batch.material];
        let start = batch.start as usize;
        let end = start + batch.count as usize;
        for uv in &mut surface.uv[start..end] {
            for i in 0..2 {
                uv[i] = uv[i] * material.scale[i] + material.offset[i];
            }
            uv[1] = 1. - uv[1];
        }
        let mut center = [0.; 3];
        let mut bounds = [f32::INFINITY; 6];
        bounds[3..].fill(f32::NEG_INFINITY);
        for vertex in mesh.vertices[start * 24..end * 24].as_chunks::<24>().0 {
            for i in 0..3 {
                let value = f32::from_ne_bytes(vertex[i * 4..i * 4 + 4].try_into().unwrap());
                center[i] += value;
                bounds[i] = bounds[i].min(value);
                bounds[i + 3] = bounds[i + 3].max(value);
            }
        }
        batch.center = mul(center, 1. / batch.count as f32);
        batch.bounds = bounds;
    }
    surface.uv_bytes = surface
        .uv
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    surface.uv.clear();
    Ok((mesh, Some(surface)))
}

type PreviewLoad = Result<(Mesh, Option<ModelSurface>), String>;
pub(crate) struct ModelPreview {
    root: PathBuf,
    path: Option<String>,
    receiver: Option<mpsc::Receiver<PreviewLoad>>,
    gpu: Option<Arc<Mutex<Gpu>>>,
    camera: Camera,
    error: Option<String>,
    invalidated: bool,
}
impl ModelPreview {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            path: None,
            receiver: None,
            gpu: None,
            camera: Camera::default(),
            error: None,
            invalidated: false,
        }
    }
    pub(crate) fn reload(&mut self) {
        self.path = None;
        self.receiver = None;
        self.error = None;
        self.invalidated = true;
    }
    pub(crate) fn destroy(&mut self, gl: &glow::Context) {
        if let Some(gpu) = self.gpu.take() {
            gpu.lock().unwrap().destroy(gl);
        }
    }
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, gl: Option<&Arc<glow::Context>>, model: &str) {
        let Some(gl) = gl else {
            ui.weak("3D model viewing requires the OpenGL renderer.");
            return;
        };
        if self.path.as_deref() != Some(model) || self.invalidated {
            self.destroy(gl);
            self.invalidated = false;
            self.error = None;
            self.path = Some(model.to_owned());
            let relative = Path::new(model);
            if !relative.starts_with("encyclopedia-models")
                || relative.extension().is_none_or(|v| v != "bin")
                || relative.is_absolute()
                || relative
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                self.error = Some("Invalid local model path.".into());
                return;
            }
            let path = match self.root.join(relative).canonicalize().and_then(|path| {
                let root = self.root.canonicalize()?;
                if path.starts_with(root) {
                    Ok(path)
                } else {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "Model is outside the local model cache",
                    ))
                }
            }) {
                Ok(path) => path,
                Err(error) => {
                    self.error = Some(error.to_string());
                    return;
                }
            };
            let (tx, rx) = mpsc::channel();
            self.receiver = Some(rx);
            let ctx = ui.ctx().clone();
            let root = self.root.clone();
            thread::spawn(move || {
                let result = read_authored_mesh(&path)
                    .and_then(|mesh| model_surface(&path, &root, mesh))
                    .and_then(|(mesh, surface)| normalize_model(mesh).map(|m| (m, surface)));
                let _ = tx.send(result);
                ctx.request_repaint();
            });
            self.camera = Camera {
                target: [0.0; 3],
                distance: 480.0,
                ..Default::default()
            };
        }
        if let Some(result) = self.receiver.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.receiver = None;
            match result.and_then(|(mesh, surface)| {
                let mut gpu = Gpu::new(gl, &mesh, None)?;
                if let Some(surface) = surface {
                    gpu.attach_surface(gl, surface)?;
                }
                Ok(gpu)
            }) {
                Ok(gpu) => self.gpu = Some(Arc::new(Mutex::new(gpu))),
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(error) = &self.error {
            ui.weak(error);
            return;
        }
        let Some(gpu) = self.gpu.clone() else {
            ui.spinner();
            ui.weak("Loading model…");
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button("Reset model").clicked() {
                self.camera = Camera {
                    target: [0.0; 3],
                    distance: 480.0,
                    ..Default::default()
                };
            }
            ui.weak("Drag to rotate · Right-drag to pan · Scroll to zoom");
        });
        let (response, painter) = ui.allocate_painter(
            egui::vec2(ui.available_width(), 360.0),
            egui::Sense::click_and_drag(),
        );
        let rect = response.rect;
        let delta = ui.input(|i| i.pointer.delta());
        if response.dragged_by(egui::PointerButton::Secondary) {
            self.camera.pan(delta, rect.height());
        } else if response.dragged() {
            self.camera.orbit(delta);
        }
        if response.hovered() {
            let scroll = ui.input_mut(|i| {
                let delta = i.smooth_scroll_delta.y;
                i.smooth_scroll_delta = egui::Vec2::ZERO;
                i.raw_scroll_delta = egui::Vec2::ZERO;
                delta
            });
            self.camera.zoom(scroll);
        }
        let matrix = self.camera.matrix(rect.aspect_ratio());
        let eye = self.camera.eye();
        let target = self.camera.target;
        painter.add(egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                gpu.lock().unwrap().paint(
                    painter.gl(),
                    painter.intermediate_fbo(),
                    info,
                    matrix,
                    10000.0,
                    RenderOptions {
                        eye,
                        target,
                        opening: 0.0,
                        biome: false,
                        relief: true,
                        terrain: true,
                        terrain_colours: false,
                        range: [-10000.0, 10000.0],
                        scene: &Scene::default(),
                        pick: None,
                        cursor: None,
                        clicked: false,
                        focus: false,
                    },
                );
            })),
        });
    }
}
/// Normalize only the preview copy, keeping tiny items and huge structures equally navigable.
fn normalize_model(mut mesh: Mesh) -> Result<Mesh, String> {
    let center: V3 = std::array::from_fn(|i| (mesh.bounds[i] + mesh.bounds[i + 3]) * 0.5);
    let span = (0..3)
        .map(|i| mesh.bounds[i + 3] - mesh.bounds[i])
        .fold(0.0f32, f32::max);
    if span < 1e-6 {
        return Err("The imported model has no spatial extent.".into());
    }
    for v in mesh.vertices.as_chunks_mut::<24>().0 {
        for i in 0..3 {
            let p = f32::from_ne_bytes(v[i * 4..i * 4 + 4].try_into().unwrap());
            v[i * 4..i * 4 + 4].copy_from_slice(&((p - center[i]) * 200.0 / span).to_ne_bytes());
        }
    }
    mesh.bounds = std::array::from_fn(|i| (mesh.bounds[i] - center[i % 3]) * 200.0 / span);
    Ok(mesh)
}

fn north_mask_point(meta: &Metadata, side: usize, x: usize, z: usize) -> V3 {
    [
        meta.origin[0] + (x as f32 + 0.5) * meta.world_size / side as f32,
        0.0,
        meta.origin[2] + meta.world_size - (z as f32 + 0.5) * meta.world_size / side as f32,
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ViewKey {
    floating_island: bool,
    layer: usize,
    cave: usize,
    height: u32,
}
impl ViewKey {
    fn of(a: &Atlas) -> Self {
        Self {
            floating_island: a.render_floating_island,
            layer: a.layer,
            cave: a.cave_step,
            height: if a.layer == 6 {
                a.cave_height.to_bits()
            } else {
                0
            },
        }
    }
}
/// Cave views isolate their selected interval. The surface view retains the complete
/// terrain shell, including islands: its opaque roof naturally occludes enclosed caves. A 2D
/// height or coarse biome volume cannot separate overhangs without punching holes.
fn terrain_in_view(a: &Atlas, p: V3) -> bool {
    // Restrict the cut to the isolated landmass and its shallow underside;
    // retain the Grand Reef terrain below it and all other islands.
    if !a.render_floating_island
        && p[1] > -100.0
        && a.floating_island_bounds
            .is_some_and(|b| p[0] >= b[0] && p[2] >= b[1] && p[0] <= b[2] && p[2] <= b[3])
    {
        return false;
    }
    let x = ((p[0] - a.meta.origin[0]) / a.meta.world_size * a.meta.width as f32).floor();
    let z = ((p[2] - a.meta.origin[2]) / a.meta.world_size * a.meta.height as f32).floor();
    if x < 0.0 || z < 0.0 || x >= a.meta.width as f32 || z >= a.meta.height as f32 {
        return false;
    }
    let i = z as usize * a.meta.width + x as usize;
    if a.layer == 1 {
        // The authored crater wall descends into the Void. Biome labels are not
        // geometry clipping planes: rejecting its vertices tears the cliff edge.
        return true;
    }
    let floor = a.maps[a.layer].heights[i];
    if !floor.is_finite() {
        return false;
    }
    match a.layer {
        0 => p[1] >= -2.0,
        2..=5 => a
            .cave_intervals
            .near_floor_contains(&a.meta, p, floor, 12.0),
        6 => a
            .cave_intervals
            .slice_contains(&a.meta, p, a.cave_height, 12.0),
        7 => a
            .cave_intervals
            .small_contains_mesh(&a.meta, p, a.cave_step, 12.0),
        _ => false,
    }
}

/// In 2D show the selected floor rather than an opaque cave roof above it.
fn top_down_in_view(a: &Atlas, p: V3) -> bool {
    if a.layer < 2 {
        return true;
    }
    let x = ((p[0] - a.meta.origin[0]) / a.meta.world_size * a.meta.width as f32).floor();
    let z = ((p[2] - a.meta.origin[2]) / a.meta.world_size * a.meta.height as f32).floor();
    if x < 0. || z < 0. || x >= a.meta.width as f32 || z >= a.meta.height as f32 {
        return false;
    }
    let floor = a.maps[a.layer].heights[z as usize * a.meta.width + x as usize];
    floor.is_finite()
        && p[1]
            <= a.cave_intervals
                .floor_cut(z as usize * a.meta.width + x as usize, floor)
                + 8.0
}

/// Resolve weighted terrain layers before rendering ordinary objects. Equal-depth
/// duplicate triangles can contribute more than once; normalize their weights in
/// a floating-point target instead of clipping their RGB sum to white.
fn terrain_resolve_program(gl: &glow::Context, header: &str) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        for (kind, body) in [
            (
                glow::VERTEX_SHADER,
                "void main(){vec2 p=vec2(float((gl_VertexID<<1)&2),float(gl_VertexID&2));gl_Position=vec4(p*2.0-1.0,0.0,1.0);}",
            ),
            (
                glow::FRAGMENT_SHADER,
                "uniform sampler2D u_accum;out vec4 out_color;void main(){vec4 c=texelFetch(u_accum,ivec2(gl_FragCoord.xy),0);out_color=vec4(c.rgb/max(c.a,1e-20),1.0);}",
            ),
        ] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &format!("{header}{body}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let e = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                gl.delete_program(program);
                return Err(e);
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            let e = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(e);
        }
        Ok(program)
    }
}

/// Resolve shader names once. Authored facilities contain thousands of batches;
/// querying the GL driver for each uniform on every draw stalls camera frames.
struct AuthoredUniforms {
    biome: Option<glow::UniformLocation>,
    floor_view: Option<glow::UniformLocation>,
    cut: Option<glow::UniformLocation>,
    opening: Option<glow::UniformLocation>,
    range: Option<glow::UniformLocation>,
    texture: Option<glow::UniformLocation>,
    alpha_mode: Option<glow::UniformLocation>,
    alpha_cutoff: Option<glow::UniformLocation>,
    premultiply: Option<glow::UniformLocation>,
    textured: Option<glow::UniformLocation>,
    tint: Option<glow::UniformLocation>,
}
impl AuthoredUniforms {
    fn new(gl: &glow::Context, program: glow::Program) -> Self {
        unsafe {
            Self {
                biome: gl.get_uniform_location(program, "u_biome"),
                floor_view: gl.get_uniform_location(program, "u_floor_view"),
                cut: gl.get_uniform_location(program, "u_cut"),
                opening: gl.get_uniform_location(program, "u_opening"),
                range: gl.get_uniform_location(program, "u_range"),
                texture: gl.get_uniform_location(program, "u_texture"),
                alpha_mode: gl.get_uniform_location(program, "u_alpha_mode"),
                alpha_cutoff: gl.get_uniform_location(program, "u_alpha_cutoff"),
                premultiply: gl.get_uniform_location(program, "u_premultiply"),
                textured: gl.get_uniform_location(program, "u_textured"),
                tint: gl.get_uniform_location(program, "u_tint"),
            }
        }
    }
}
struct Gpu {
    export_pass: bool,
    export_clear: bool,
    full_detail: bool,
    bounds: [f32; 6],
    tiles: Vec<DetailGeometry>,
    export_tiles: std::collections::VecDeque<DetailGeometry>,
    program: glow::Program,
    authored_uniforms: AuthoredUniforms,
    vao: glow::VertexArray,
    vertices: glow::Buffer,
    indices: glow::Buffer,
    framebuffer: glow::Framebuffer,
    color: glow::Texture,
    resolved: glow::Framebuffer,
    resolved_color: glow::Texture,
    resolve_program: glow::Program,
    resolve_vao: glow::VertexArray,
    depth: glow::Renderbuffer,
    count: i32,
    size: [i32; 2],
    alive: bool,
    colors: glow::Buffer,
    marker_program: glow::Program,
    marker_vao: glow::VertexArray,
    marker_buffer: glow::Buffer,
    hit: Hit,
    source_positions: Vec<V3>,
    source_indices: Vec<u32>,
    view_key: Option<ViewKey>,
    view_bounds: Option<[f32; 6]>,
    surface: Option<GpuSurface>,
    terrain_colours: Option<terrain_colours::Gpu>,
    top_down: bool,
    floor_clip: glow::Texture,
    floor_clip_enabled: bool,
    floor_origin: [f32; 2],
    floor_span: f32,
    aurora: [Option<Box<Gpu>>; 2],
    structures: std::collections::HashMap<String, Box<Gpu>>,
    model_textures: std::collections::HashMap<String, glow::Texture>,
}
impl Gpu {
    fn attach_terrain(
        &mut self,
        gl: &glow::Context,
        data: terrain_colours::Data,
    ) -> Result<(), String> {
        unsafe {
            gl.bind_vertex_array(Some(self.vao));
        }
        self.terrain_colours = Some(terrain_colours::Gpu::new(gl, data)?);
        unsafe {
            gl.bind_vertex_array(None);
        }
        self.view_key = None;
        Ok(())
    }
    fn attach_surface(&mut self, gl: &glow::Context, surface: ModelSurface) -> Result<(), String> {
        self.attach_surface_cached(gl, surface, None)
    }
    fn attach_surface_cached(
        &mut self,
        gl: &glow::Context,
        surface: ModelSurface,
        mut shared: Option<&mut std::collections::HashMap<String, glow::Texture>>,
    ) -> Result<(), String> {
        let shared_textures = shared.is_some();
        unsafe {
            let buffer = gl.create_buffer()?;
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &surface.uv_bytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 2, glow::FLOAT, false, 8, 0);
            gl.bind_vertex_array(None);
            let mut materials = vec![];
            let mut local = std::collections::HashMap::new();
            let uploaded = shared.as_deref_mut().unwrap_or(&mut local);
            for mut m in surface.materials {
                // Older imports retained these names but not shader visibility.
                // Hide technical render passes immediately; refreshed imports
                // also remove them from geometry and cached 2D projections.
                let name = m.material_name.to_ascii_lowercase();
                let shader = m.shader_name.to_ascii_lowercase();
                m.policy.hidden |= name == "depthonly"
                    || name.starts_with("x_atmolight_")
                    || name.contains("shadowcaster")
                    || shader.contains("depthonly")
                    || shader.contains("fakevolumetriclight");
                if let Some(texture) = m
                    .texture
                    .as_ref()
                    .and_then(|name| uploaded.get(name))
                    .copied()
                {
                    materials.push((Some(texture), m.color, m.policy));
                    continue;
                }
                let texture = if let Some(pixels) = m.pixels {
                    let texture = gl.create_texture()?;
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA as i32,
                        pixels.width() as i32,
                        pixels.height() as i32,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(Some(pixels.as_raw())),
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
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_WRAP_S,
                        glow::REPEAT as i32,
                    );
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_WRAP_T,
                        glow::REPEAT as i32,
                    );
                    Some(texture)
                } else {
                    None
                };
                if let (Some(name), Some(texture)) = (&m.texture, texture) {
                    uploaded.insert(name.clone(), texture);
                }
                materials.push((texture, m.color, m.policy));
            }
            self.surface = Some(GpuSurface {
                shared_textures,
                buffer,
                materials,
                batches: surface.batches,
            });
        }
        Ok(())
    }
    fn new(gl: &glow::Context, mesh: &Mesh, atlas: Option<&Atlas>) -> Result<Self, String> {
        unsafe {
            let version = egui_glow::ShaderVersion::get(gl);
            if !version.is_new_shader_interface() {
                return Err("The 3D map requires OpenGL 3 or newer.".into());
            }
            let header = format!(
                "{}{}",
                version.version_declaration(),
                if version.is_embedded() {
                    "precision highp float;\n"
                } else {
                    ""
                }
            );
            let sources = [
                (
                    glow::VERTEX_SHADER,
                    "in float a_type; uniform float u_material; out float v_material_weight; out float v_material_known; in vec3 a_pos; in vec3 a_normal; in vec3 a_color; in vec2 a_uv; out vec2 v_uv; uniform mat4 u_matrix; uniform vec3 u_eye; uniform float u_coverage_bias; uniform float u_coverage_top; out vec3 v_pos; out vec3 v_normal; out vec3 v_color; void main(){v_material_known=a_type>0.5?1.0:0.0;v_material_weight=abs(a_type-u_material)<0.5?1.0:0.0;v_uv=a_uv;v_pos=a_pos;v_normal=a_normal;v_color=a_color;gl_Position=u_matrix*vec4(a_pos,1.0);if(u_coverage_bias>0.0){vec3 direction=u_coverage_top>0.5?vec3(0.0,1.0,0.0):normalize(u_eye-a_pos);vec4 shifted=u_matrix*vec4(a_pos+direction*u_coverage_bias,1.0);gl_Position.z=shifted.w>0.0?shifted.z/shifted.w*gl_Position.w:-gl_Position.w;}}",
                ),
                (
                    glow::FRAGMENT_SHADER,
                    "uniform sampler2D u_floor_clip; uniform float u_floor_view; uniform vec2 u_floor_origin; uniform float u_floor_span; in float v_material_weight; in float v_material_known; uniform sampler2D u_cap_texture; uniform vec2 u_has_terrain_tex; uniform vec2 u_side_scale; uniform vec2 u_cap_scale; uniform vec2 u_side_offset; uniform vec2 u_cap_offset; uniform vec4 u_side_color; uniform vec4 u_cap_color; uniform vec2 u_cap_edge; uniform vec3 u_cap_params; in vec2 v_uv; uniform sampler2D u_texture; uniform float u_textured; uniform float u_alpha_mode;uniform float u_alpha_cutoff;uniform float u_premultiply; uniform vec4 u_tint; in vec3 v_pos; in vec3 v_normal; in vec3 v_color; uniform float u_cut; uniform vec3 u_eye; uniform vec3 u_target; uniform float u_opening; uniform float u_biome; uniform float u_relief; uniform vec2 u_range; out vec4 out_color; vec4 terrain_sample(vec3 n){vec3 w=pow(abs(n),vec3(2.0*u_cap_params.z));w/=max(dot(w,vec3(1.0)),0.0001);vec4 sx=u_has_terrain_tex.x>0.5?texture(u_texture,v_pos.yz*u_side_scale+u_side_offset):vec4(1.0);vec4 sz=u_has_terrain_tex.x>0.5?texture(u_texture,v_pos.yx*u_side_scale+u_side_offset):vec4(1.0);vec4 sy=u_has_terrain_tex.x>0.5?texture(u_texture,v_pos.xz*u_side_scale+u_side_offset):vec4(1.0);vec4 side=(sx*w.x+sy*w.y+sz*w.z)*u_side_color;vec4 cap=(u_has_terrain_tex.y>0.5?texture(u_cap_texture,v_pos.xz*u_cap_scale+u_cap_offset):vec4(1.0));float cap_alpha=cap.a;cap*=u_cap_color;float cw=u_cap_params.x< -1.5?0.0:(u_cap_params.x<0.0?smoothstep(u_cap_edge.x-u_cap_edge.y,u_cap_edge.x+u_cap_edge.y,n.y):1.0-clamp((clamp(1.0-(n.y+u_cap_params.y)*u_cap_params.x-cap_alpha,-1.0,1.0)+u_cap_edge.y)/(2.0*u_cap_edge.y),0.0,1.0));side.a=1.0;cap.a=1.0;return mix(side,cap,cw);} void main(){if(u_textured>1.5&&v_material_known<0.000001)discard;if(u_floor_view>0.5){vec2 uv=(v_pos.xz-u_floor_origin)/u_floor_span;if(any(lessThan(uv,vec2(0.0)))||any(greaterThanEqual(uv,vec2(1.0))))discard;float limit=texture(u_floor_clip,uv).r;if(limit< -9999.0||v_pos.y>limit)discard;}if(v_pos.y>u_cut || v_pos.y<u_range.x || v_pos.y>u_range.y)discard; vec3 axis=normalize(u_eye-u_target); vec3 rel=v_pos-u_target; float along=dot(rel,axis); if(u_opening>0.0 && along>8.0 && along<length(u_eye-u_target) && length(rel-axis*along)<u_opening)discard; vec3 n=v_normal/max(length(v_normal),0.0001);if(!gl_FrontFacing)n=-n;float light=0.48+0.52*max(dot(n,normalize(vec3(-0.5,1.0,0.4))),0.0);vec3 base=mix(vec3(0.68,0.78,0.80),v_color,u_biome);vec4 albedo=u_textured>2.5?vec4(0.0,0.0,0.0,1.0):(u_textured>1.5?terrain_sample(v_normal/max(length(v_normal),0.0001)):(u_textured>0.5?texture(u_texture,v_uv)*u_tint:(u_textured> -0.5?vec4(base,1.0):u_tint)));if(u_textured<1.5){if(u_alpha_mode<0.5)albedo.a=1.0;else if(u_alpha_mode<1.5){if(albedo.a<u_alpha_cutoff)discard;albedo.a=1.0;}else{if(albedo.a<0.001)discard;if(u_premultiply>0.5)albedo.rgb*=albedo.a;}}if(u_textured>1.5&&u_textured<2.5){albedo.rgb=mix(albedo.rgb,albedo.rgb*0.55+v_color*0.45,u_biome*0.6);}out_color=vec4(albedo.rgb*mix(1.0,light,u_relief)*(u_textured>1.5&&u_textured<2.5?v_material_weight:1.0),u_textured>2.5?0.0:(u_textured>1.5?v_material_weight:albedo.a));}",
                ),
            ];
            let program = gl.create_program()?;
            let mut shaders = vec![];
            for (kind, source) in sources {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{header}{source}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    let error = gl.get_shader_info_log(shader);
                    gl.delete_shader(shader);
                    for s in shaders {
                        gl.delete_shader(s);
                    }
                    gl.delete_program(program);
                    return Err(error);
                }
                gl.attach_shader(program, shader);
                shaders.push(shader);
            }
            gl.bind_attrib_location(program, 0, "a_pos");
            gl.bind_attrib_location(program, 1, "a_normal");
            gl.bind_attrib_location(program, 2, "a_color");
            gl.bind_attrib_location(program, 3, "a_uv");
            gl.bind_attrib_location(program, 4, "a_type");
            gl.link_program(program);
            for shader in shaders {
                gl.detach_shader(program, shader);
                gl.delete_shader(shader);
            }
            if !gl.get_program_link_status(program) {
                let error = gl.get_program_info_log(program);
                gl.delete_program(program);
                return Err(error);
            }
            let vao = gl.create_vertex_array()?;
            let vertices = gl.create_buffer()?;
            let indices = gl.create_buffer()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &mesh.vertices, glow::STATIC_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &mesh.indices, glow::STATIC_DRAW);
            for (attribute, offset) in [(0, 0), (1, 12)] {
                gl.enable_vertex_attrib_array(attribute);
                gl.vertex_attrib_pointer_f32(attribute, 3, glow::FLOAT, false, 24, offset);
            }
            let colors = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(colors));
            let mut bytes = Vec::with_capacity(mesh.vertices.len() / 2);
            for vertex in mesh.vertices.as_chunks::<24>().0 {
                let p = std::array::from_fn(|i| {
                    f32::from_ne_bytes(vertex[i * 4..i * 4 + 4].try_into().unwrap())
                });
                let c = atlas
                    .map(|a| biome_color(a, p))
                    .unwrap_or([0.65, 0.79, 0.82]);
                for v in c {
                    bytes.extend_from_slice(&v.to_ne_bytes());
                }
            }
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 3, glow::FLOAT, false, 12, 0);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            let floor_clip = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(floor_clip));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R32F as i32,
                1,
                1,
                0,
                glow::RED,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(Some(&10000.0f32.to_ne_bytes())),
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::NEAREST as i32,
            );
            let marker_program = marker_program(gl, &header)?;
            let marker_vao = gl.create_vertex_array()?;
            let marker_buffer = gl.create_buffer()?;
            gl.bind_vertex_array(Some(marker_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(marker_buffer));
            for (a, n, offset) in [(0, 3, 0), (1, 3, 12), (2, 1, 24)] {
                gl.enable_vertex_attrib_array(a);
                gl.vertex_attrib_pointer_f32(a, n, glow::FLOAT, false, 28, offset);
            }
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            Ok(Self {
                aurora: [None, None],
                structures: Default::default(),
                model_textures: Default::default(),
                export_pass: false,
                export_clear: true,
                bounds: mesh.bounds,
                full_detail: false,
                tiles: Vec::new(),
                export_tiles: Default::default(),
                program,
                authored_uniforms: AuthoredUniforms::new(gl, program),
                vao,
                vertices,
                indices,
                framebuffer: gl.create_framebuffer()?,
                color: gl.create_texture()?,
                resolved: gl.create_framebuffer()?,
                resolved_color: gl.create_texture()?,
                resolve_program: terrain_resolve_program(gl, &header)?,
                resolve_vao: gl.create_vertex_array()?,
                depth: gl.create_renderbuffer()?,
                count: mesh.count,
                size: [0, 0],
                alive: true,
                colors,
                marker_program,
                marker_vao,
                marker_buffer,
                hit: Hit::default(),
                source_positions: mesh
                    .vertices
                    .as_chunks::<24>()
                    .0
                    .iter()
                    .map(|v| {
                        std::array::from_fn(|i| {
                            f32::from_ne_bytes(v[i * 4..i * 4 + 4].try_into().unwrap())
                        })
                    })
                    .collect(),
                source_indices: mesh
                    .indices
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|v| u32::from_ne_bytes(*v))
                    .collect(),
                view_key: None,
                view_bounds: None,
                surface: None,
                terrain_colours: None,
                top_down: false,
                floor_clip,
                floor_clip_enabled: false,
                floor_origin: [0.0; 2],
                floor_span: 4096.0,
            })
        }
    }
    /// Rebuild only the element buffer on a mode change. Geometry and colours stay uploaded.
    fn set_view(&mut self, gl: &glow::Context, atlas: &Atlas) {
        let key = ViewKey::of(atlas);
        if self.view_key == Some(key) {
            return;
        }
        self.floor_clip_enabled = self.top_down && atlas.layer >= 2;
        self.floor_origin = [atlas.meta.origin[0], atlas.meta.origin[2]];
        self.floor_span = atlas.meta.world_size;
        if self.floor_clip_enabled {
            let cuts: Vec<u8> = atlas.maps[atlas.layer]
                .heights
                .iter()
                .enumerate()
                .flat_map(|(i, h)| {
                    let cut = atlas.cave_intervals.floor_cut(i, *h);
                    // Finite sentinel avoids driver-specific NaN texture handling.
                    (if cut.is_finite() { cut } else { -10000.0 }).to_ne_bytes()
                })
                .collect();
            unsafe {
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.floor_clip));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::R32F as i32,
                    atlas.meta.width as i32,
                    atlas.meta.height as i32,
                    0,
                    glow::RED,
                    glow::FLOAT,
                    glow::PixelUnpackData::Slice(Some(&cuts)),
                );
                for axis in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, axis, glow::NEAREST as i32);
                }
                for axis in [glow::TEXTURE_WRAP_S, glow::TEXTURE_WRAP_T] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, axis, glow::CLAMP_TO_EDGE as i32);
                }
                gl.active_texture(glow::TEXTURE0);
            }
        }
        let visible: Vec<bool> = self
            .source_positions
            .iter()
            .map(|p| terrain_in_view(atlas, *p) && (!self.top_down || top_down_in_view(atlas, *p)))
            .collect();
        let mut bounds = [f32::INFINITY; 6];
        bounds[3..].fill(f32::NEG_INFINITY);
        let mut any = false;
        for (p, visible) in self.source_positions.iter().zip(&visible) {
            if *visible {
                any = true;
                for i in 0..3 {
                    bounds[i] = bounds[i].min(p[i]);
                    bounds[i + 3] = bounds[i + 3].max(p[i]);
                }
            }
        }
        self.view_bounds = any.then_some(bounds);
        let mut indices = Vec::with_capacity(self.source_indices.len() * 2);
        for face in self.source_indices.as_chunks::<3>().0 {
            // Majority membership retains boundary triangles without unrelated overburden.
            if face.iter().filter(|i| visible[**i as usize]).count() >= 2 {
                for id in face {
                    indices.extend_from_slice(&id.to_ne_bytes());
                }
            }
        }
        self.count = (indices.len() / 4) as i32;
        unsafe {
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &indices, glow::STATIC_DRAW);
            if let Some(colours) = &mut self.terrain_colours {
                colours.update(
                    gl,
                    self.source_indices
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .copied()
                        .filter(|f| f.iter().filter(|i| visible[**i as usize]).count() >= 2),
                );
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            }
            gl.bind_vertex_array(None);
        }
        self.view_key = Some(key);
    }
    fn resolve_terrain(&self, gl: &glow::Context) {
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.resolved));
            // The hidden worker's egui pass may have changed the viewport since
            // the last source mesh was drawn into this output block.
            gl.viewport(0, 0, self.size[0], self.size[1]);
            gl.disable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            gl.disable(glow::BLEND);
            gl.disable(glow::STENCIL_TEST);
            gl.disable(glow::SCISSOR_TEST);
            gl.color_mask(true, true, true, true);
            gl.use_program(Some(self.resolve_program));
            gl.bind_vertex_array(Some(self.resolve_vao));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.color));
            gl.uniform_1_i32(
                gl.get_uniform_location(self.resolve_program, "u_accum")
                    .as_ref(),
                0,
            );
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
    /// Draw an already uploaded static object into the terrain framebuffer/depth.
    fn draw_authored(
        gl: &glow::Context,
        uniforms: &AuthoredUniforms,
        model: &Gpu,
        eye: V3,
        transparent: bool,
        matrix: [f32; 16],
    ) {
        let Some(surface) = &model.surface else {
            return;
        };
        unsafe {
            for (location, value) in [
                (uniforms.biome.as_ref(), 0.),
                (uniforms.floor_view.as_ref(), 0.),
                (uniforms.cut.as_ref(), 10000.),
                (uniforms.opening.as_ref(), 0.),
            ] {
                gl.uniform_1_f32(location, value);
            }
            gl.uniform_2_f32_slice(uniforms.range.as_ref(), &[-10000., 10000.]);
            gl.disable(glow::CULL_FACE);
            gl.active_texture(glow::TEXTURE0);
            gl.uniform_1_i32(uniforms.texture.as_ref(), 0);
            gl.bind_vertex_array(Some(model.vao));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(model.indices));
            let visibility = LoadPriority {
                focus: eye,
                radius: f32::INFINITY,
                top_down: false,
                matrix: Some(matrix),
            };
            let mut batches: Vec<_> = surface
                .batches
                .iter()
                .filter(|b| {
                    visibility.visible(b.bounds)
                        && !surface.materials[b.material].2.hidden
                        && (surface.materials[b.material].2.alpha_mode == 2) == transparent
                })
                .collect();
            if transparent {
                batches.sort_by(|a, b| {
                    dot(sub(b.center, eye), sub(b.center, eye))
                        .total_cmp(&dot(sub(a.center, eye), sub(a.center, eye)))
                });
            }
            gl.depth_func(if transparent {
                glow::LEQUAL
            } else {
                glow::LESS
            });
            for batch in batches {
                let (texture, tint, policy) = &surface.materials[batch.material];
                gl.uniform_1_f32(uniforms.alpha_mode.as_ref(), policy.alpha_mode as f32);
                gl.uniform_1_f32(uniforms.alpha_cutoff.as_ref(), policy.cutoff);
                gl.uniform_1_f32(
                    uniforms.premultiply.as_ref(),
                    if policy.premultiply { 1. } else { 0. },
                );
                if transparent {
                    gl.enable(glow::BLEND);
                    gl.blend_func_separate(
                        blend_factor(policy.blend_src),
                        blend_factor(policy.blend_dst),
                        glow::ONE,
                        glow::ONE_MINUS_SRC_ALPHA,
                    );
                } else {
                    gl.disable(glow::BLEND);
                }
                gl.depth_mask(policy.depth_write);
                gl.bind_texture(glow::TEXTURE_2D, *texture);
                gl.uniform_1_f32(
                    uniforms.textured.as_ref(),
                    if texture.is_some() { 1. } else { -1. },
                );
                gl.uniform_4_f32_slice(uniforms.tint.as_ref(), tint);
                gl.draw_elements(
                    glow::TRIANGLES,
                    batch.count,
                    glow::UNSIGNED_INT,
                    batch.start * 4,
                );
            }
            gl.depth_mask(true);
            gl.depth_func(glow::LESS);
            gl.disable(glow::BLEND);
            gl.uniform_1_f32(uniforms.alpha_mode.as_ref(), 0.);
            gl.uniform_1_f32(uniforms.premultiply.as_ref(), 0.);
        }
    }
    fn paint(
        &mut self,
        gl: &glow::Context,
        destination: Option<glow::Framebuffer>,
        info: egui::PaintCallbackInfo,
        matrix: [f32; 16],
        cut: f32,
        options: RenderOptions<'_>,
    ) {
        unsafe {
            if !self.alive {
                return;
            }
            let viewport = info.viewport_in_pixels();
            let w = viewport.width_px;
            let h = viewport.height_px;
            if w <= 0 || h <= 0 {
                return;
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            if self.size != [w, h] {
                gl.bind_texture(glow::TEXTURE_2D, Some(self.color));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA32F as i32,
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::FLOAT,
                    glow::PixelUnpackData::Slice(None),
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
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(self.color),
                    0,
                );
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(self.depth));
                gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH24_STENCIL8, w, h);
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    glow::DEPTH_STENCIL_ATTACHMENT,
                    glow::RENDERBUFFER,
                    Some(self.depth),
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.resolved));
                gl.bind_texture(glow::TEXTURE_2D, Some(self.resolved_color));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::NEAREST as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::NEAREST as i32,
                );
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(self.resolved_color),
                    0,
                );
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    glow::DEPTH_STENCIL_ATTACHMENT,
                    glow::RENDERBUFFER,
                    Some(self.depth),
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
                self.size = [w, h];
            }
            gl.viewport(0, 0, w, h);
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.front_face(glow::CW);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            gl.depth_func(glow::LESS);
            gl.clear_color(0.02, 0.07, 0.10, 1.0);
            gl.clear_depth_f32(1.0);
            gl.disable(glow::STENCIL_TEST);
            gl.stencil_mask(0xff);
            gl.clear_stencil(0);
            if !self.export_pass || self.export_clear {
                gl.clear(
                    glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT | glow::STENCIL_BUFFER_BIT,
                );
            }
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.program, "u_matrix").as_ref(),
                false,
                &matrix,
            );
            gl.uniform_1_f32(gl.get_uniform_location(self.program, "u_cut").as_ref(), cut);
            gl.uniform_1_f32(
                gl.get_uniform_location(self.program, "u_coverage_bias")
                    .as_ref(),
                0.,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.program, "u_coverage_top")
                    .as_ref(),
                if self.top_down { 1. } else { 0. },
            );
            gl.uniform_3_f32_slice(
                gl.get_uniform_location(self.program, "u_eye").as_ref(),
                &options.eye,
            );
            gl.uniform_3_f32_slice(
                gl.get_uniform_location(self.program, "u_target").as_ref(),
                &options.target,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.program, "u_opening").as_ref(),
                options.opening,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.program, "u_biome").as_ref(),
                if options.biome { 1.0 } else { 0.0 },
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.program, "u_relief").as_ref(),
                if options.relief { 1.0 } else { 0.0 },
            );
            gl.uniform_2_f32_slice(
                gl.get_uniform_location(self.program, "u_range").as_ref(),
                &options.range,
            );
            gl.uniform_1_i32(
                gl.get_uniform_location(self.program, "u_floor_clip")
                    .as_ref(),
                2,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.program, "u_floor_view")
                    .as_ref(),
                if self.floor_clip_enabled { 1.0 } else { 0.0 },
            );
            gl.uniform_2_f32_slice(
                gl.get_uniform_location(self.program, "u_floor_origin")
                    .as_ref(),
                &self.floor_origin,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.program, "u_floor_span")
                    .as_ref(),
                self.floor_span,
            );
            gl.active_texture(glow::TEXTURE2);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.floor_clip));
            gl.active_texture(glow::TEXTURE0);
            let visibility = LoadPriority {
                focus: options.eye,
                radius: f32::INFINITY,
                top_down: self.top_down,
                matrix: Some(matrix),
            };
            let mut visible_tiles: Vec<_> = self
                .tiles
                .iter()
                .filter(|tile| visibility.visible(tile.bounds))
                .collect();
            let distance = |tile: &DetailGeometry| {
                (0..3)
                    .map(|i| {
                        (options.eye[i] - options.eye[i].clamp(tile.bounds[i], tile.bounds[i + 3]))
                            .powi(2)
                    })
                    .sum::<f32>()
            };
            visible_tiles.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
            if options.terrain && !self.full_detail && !visible_tiles.is_empty() {
                // First measure the overview depth. A deeply buried fine chunk
                // must not remove a surface that lies in front of it.
                gl.color_mask(false, false, false, false);
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.program, "u_textured").as_ref(),
                    0.,
                );
                gl.bind_vertex_array(Some(self.vao));
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
                gl.draw_elements(glow::TRIANGLES, self.count, glow::UNSIGNED_INT, 0);
                // Mark actual fine coverage close to that depth. The 16 m tolerance
                // bridges the 8 m overview's displacement without exposing caves
                // behind opaque ground. Only clip-space depth is biased; XY is exact.
                gl.enable(glow::STENCIL_TEST);
                gl.stencil_func(glow::ALWAYS, 1, 0xff);
                gl.stencil_op(glow::KEEP, glow::KEEP, glow::REPLACE);
                gl.depth_mask(false);
                gl.depth_func(glow::LEQUAL);
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.program, "u_coverage_bias")
                        .as_ref(),
                    16.,
                );
                for tile in &visible_tiles {
                    gl.bind_vertex_array(Some(tile.vao));
                    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(tile.buffers[1]));
                    gl.draw_elements(glow::TRIANGLES, tile.count, glow::UNSIGNED_INT, 0);
                }
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.program, "u_coverage_bias")
                        .as_ref(),
                    0.,
                );
                gl.depth_mask(true);
                gl.depth_func(glow::LESS);
                gl.color_mask(true, true, true, true);
                gl.clear(glow::DEPTH_BUFFER_BIT);
                gl.stencil_mask(0);
                gl.stencil_func(glow::EQUAL, 0, 0xff);
                gl.stencil_op(glow::KEEP, glow::KEEP, glow::KEEP);
            }
            gl.bind_vertex_array(Some(self.vao));
            if options.terrain && !self.full_detail {
                if self.surface.is_some() {
                    Self::draw_authored(
                        gl,
                        &self.authored_uniforms,
                        self,
                        options.eye,
                        false,
                        matrix,
                    );
                    Self::draw_authored(
                        gl,
                        &self.authored_uniforms,
                        self,
                        options.eye,
                        true,
                        matrix,
                    );
                } else if let Some(colours) = self
                    .terrain_colours
                    .as_ref()
                    .filter(|_| options.terrain_colours)
                {
                    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
                    colours.bind_fallback(gl, self.program);
                    gl.uniform_1_f32(
                        gl.get_uniform_location(self.program, "u_textured").as_ref(),
                        3.0,
                    );
                    gl.draw_elements(glow::TRIANGLES, self.count, glow::UNSIGNED_INT, 0);
                    gl.depth_mask(false);
                    gl.depth_func(glow::EQUAL);
                    gl.enable(glow::BLEND);
                    gl.blend_func(glow::ONE, glow::ONE);
                    colours.draw(gl, self.program);
                    gl.disable(glow::BLEND);
                    gl.depth_mask(true);
                    gl.depth_func(glow::LESS);
                    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
                } else {
                    gl.uniform_1_f32(
                        gl.get_uniform_location(self.program, "u_textured").as_ref(),
                        0.0,
                    );
                    gl.draw_elements(glow::TRIANGLES, self.count, glow::UNSIGNED_INT, 0);
                }
            }
            gl.disable(glow::STENCIL_TEST);
            gl.stencil_mask(0xff);
            if options.terrain {
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.program, "u_textured").as_ref(),
                    0.0,
                );
                for tile in &visible_tiles {
                    gl.bind_vertex_array(Some(tile.vao));
                    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(tile.buffers[1]));
                    if let Some(c) = tile.colours.as_ref().filter(|_| options.terrain_colours) {
                        c.bind_fallback(gl, self.program);
                        gl.uniform_1_f32(
                            gl.get_uniform_location(self.program, "u_textured").as_ref(),
                            3.0,
                        );
                        gl.draw_elements(glow::TRIANGLES, tile.count, glow::UNSIGNED_INT, 0);
                        gl.depth_mask(false);
                        gl.depth_func(glow::EQUAL);
                        gl.enable(glow::BLEND);
                        gl.blend_func(glow::ONE, glow::ONE);
                        c.draw(gl, self.program);
                        gl.disable(glow::BLEND);
                        gl.depth_mask(true);
                        gl.depth_func(glow::LESS);
                    } else {
                        gl.uniform_1_f32(
                            gl.get_uniform_location(self.program, "u_textured").as_ref(),
                            0.0,
                        );
                        gl.draw_elements(glow::TRIANGLES, tile.count, glow::UNSIGNED_INT, 0);
                    }
                }
                gl.bind_vertex_array(Some(self.vao));
            }
            if !self.export_pass {
                self.resolve_terrain(gl);
                gl.use_program(Some(self.program));
                gl.enable(glow::DEPTH_TEST);
                gl.depth_mask(true);
                gl.depth_func(glow::LESS);
            }
            let mut authored = Vec::new();
            if let Some(state) = options.scene.aurora {
                if let Some(model) = &self.aurora[usize::from(state)] {
                    authored.push(model.as_ref());
                }
            }
            for id in &options.scene.structures {
                if let Some(model) = self
                    .structures
                    .get(id)
                    .filter(|m| visibility.visible(m.bounds))
                {
                    authored.push(model.as_ref());
                }
            }
            for model in &authored {
                Self::draw_authored(
                    gl,
                    &self.authored_uniforms,
                    model,
                    options.eye,
                    false,
                    matrix,
                );
            }
            let distance = |model: &Gpu| {
                let center = std::array::from_fn(|i| (model.bounds[i] + model.bounds[i + 3]) * 0.5);
                dot(sub(center, options.eye), sub(center, options.eye))
            };
            authored.sort_by(|a, b| distance(b).total_cmp(&distance(a)));
            for model in &authored {
                Self::draw_authored(
                    gl,
                    &self.authored_uniforms,
                    model,
                    options.eye,
                    true,
                    matrix,
                );
            }
            self.hit = Hit {
                clicked: options.clicked,
                focus: options.focus,
                ..Default::default()
            };
            if let Some(pixel) = options.cursor {
                let mut bytes = [0u8; 4];
                gl.read_pixels(
                    pixel[0].clamp(0, w - 1),
                    pixel[1].clamp(0, h - 1),
                    1,
                    1,
                    glow::DEPTH_COMPONENT,
                    glow::FLOAT,
                    glow::PixelPackData::Slice(Some(&mut bytes)),
                );
                let depth = f32::from_ne_bytes(bytes);
                self.hit.position = world_from_depth(
                    matrix,
                    [
                        (pixel[0] as f32 + 0.5) / w as f32 * 2.0 - 1.0,
                        (pixel[1] as f32 + 0.5) / h as f32 * 2.0 - 1.0,
                        depth * 2.0 - 1.0,
                    ],
                )
                .filter(|_| depth < 1.0);
            }
            if let Some((pick, pixel, depth)) = options.pick {
                let mut bytes = [0u8; 4];
                gl.read_pixels(
                    pixel[0].clamp(0, w - 1),
                    pixel[1].clamp(0, h - 1),
                    1,
                    1,
                    glow::DEPTH_COMPONENT,
                    glow::FLOAT,
                    glow::PixelPackData::Slice(Some(&mut bytes)),
                );
                if depth <= f32::from_ne_bytes(bytes) + 0.0001 {
                    self.hit.pick = Some(pick);
                }
            }
            gl.use_program(Some(self.marker_program));
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.marker_program, "u_matrix")
                    .as_ref(),
                false,
                &matrix,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.marker_program, "u_pixels")
                    .as_ref(),
                info.pixels_per_point,
            );
            gl.bind_vertex_array(Some(self.marker_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.marker_buffer));
            if !egui_glow::ShaderVersion::get(gl).is_embedded() {
                gl.enable(glow::PROGRAM_POINT_SIZE);
            }
            if !options.scene.fills.is_empty() {
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.marker_program, "u_points")
                        .as_ref(),
                    0.,
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.marker_program, "u_alpha")
                        .as_ref(),
                    0.30,
                );
                gl.enable(glow::BLEND);
                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                gl.disable(glow::DEPTH_TEST);
                let bytes: Vec<u8> = options
                    .scene
                    .fills
                    .iter()
                    .flat_map(|v| v.to_ne_bytes())
                    .collect();
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STREAM_DRAW);
                gl.draw_arrays(glow::TRIANGLES, 0, (options.scene.fills.len() / 7) as i32);
                gl.disable(glow::BLEND);
                gl.enable(glow::DEPTH_TEST);
            }
            gl.uniform_1_f32(
                gl.get_uniform_location(self.marker_program, "u_alpha")
                    .as_ref(),
                1.,
            );
            // Draw in the same depth buffer as terrain, so objects behind walls stay hidden.
            gl.depth_func(glow::LEQUAL);
            for (primitive, vertices) in [
                (glow::LINES, &options.scene.lines),
                (glow::POINTS, &options.scene.points),
            ] {
                let bytes: Vec<u8> = vertices.iter().flat_map(|v| v.to_ne_bytes()).collect();
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STREAM_DRAW);
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.marker_program, "u_points")
                        .as_ref(),
                    if primitive == glow::POINTS { 1.0 } else { 0.0 },
                );
                gl.draw_arrays(primitive, 0, (vertices.len() / 7) as i32);
            }
            // Screen-space quads keep biome borders visibly wider on drivers that
            // restrict native line widths to one pixel (including macOS).
            let mut border_vertices = Vec::new();
            for edge in options.scene.borders.as_chunks::<6>().0 {
                let mut ends = [[0.; 3]; 2];
                let mut valid = true;
                for j in 0..2 {
                    let v = [edge[j * 3], edge[j * 3 + 1], edge[j * 3 + 2], 1.];
                    let clip: [f32; 4] =
                        std::array::from_fn(|r| (0..4).map(|c| matrix[c * 4 + r] * v[c]).sum());
                    if clip[3] <= 0. {
                        valid = false;
                        break;
                    }
                    ends[j] = [
                        clip[0] / clip[3],
                        clip[1] / clip[3],
                        clip[2] / clip[3] - 0.00001,
                    ];
                }
                if !valid {
                    continue;
                }
                let dx = (ends[1][0] - ends[0][0]) * w as f32;
                let dy = (ends[1][1] - ends[0][1]) * h as f32;
                let length = (dx * dx + dy * dy).sqrt().max(0.001);
                let offset = [
                    -dy / length * 2.65 * info.pixels_per_point / w as f32,
                    dx / length * 2.65 * info.pixels_per_point / h as f32,
                ];
                let corners = [
                    [ends[0][0] + offset[0], ends[0][1] + offset[1], ends[0][2]],
                    [ends[0][0] - offset[0], ends[0][1] - offset[1], ends[0][2]],
                    [ends[1][0] + offset[0], ends[1][1] + offset[1], ends[1][2]],
                    [ends[1][0] - offset[0], ends[1][1] - offset[1], ends[1][2]],
                ];
                for i in [0, 1, 2, 2, 1, 3] {
                    border_vertices.extend(corners[i]);
                    border_vertices.extend([1., 215. / 255., 50. / 255., 1.]);
                }
            }
            if !border_vertices.is_empty() {
                gl.uniform_matrix_4_f32_slice(
                    gl.get_uniform_location(self.marker_program, "u_matrix")
                        .as_ref(),
                    false,
                    &[
                        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
                    ],
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.marker_program, "u_points")
                        .as_ref(),
                    0.,
                );
                let bytes: Vec<u8> = border_vertices
                    .iter()
                    .flat_map(|v| v.to_ne_bytes())
                    .collect();
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STREAM_DRAW);
                gl.draw_arrays(glow::TRIANGLES, 0, (border_vertices.len() / 7) as i32);
            }
            if !egui_glow::ShaderVersion::get(gl).is_embedded() {
                gl.disable(glow::PROGRAM_POINT_SIZE);
            }
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.use_program(None);
            gl.disable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            if self.export_pass {
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.front_face(glow::CCW);
                gl.enable(glow::SCISSOR_TEST);
                return;
            }
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.resolved));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, destination);
            gl.blit_framebuffer(
                0,
                0,
                w,
                h,
                viewport.left_px,
                viewport.from_bottom_px,
                viewport.left_px + w,
                viewport.from_bottom_px + h,
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, destination);
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.front_face(glow::CCW);
            gl.enable(glow::SCISSOR_TEST);
            let clip = info.clip_rect_in_pixels();
            gl.scissor(
                clip.left_px,
                clip.from_bottom_px,
                clip.width_px,
                clip.height_px,
            );
        }
    }
    fn destroy(&mut self, gl: &glow::Context) {
        if self.alive {
            for (_, mut model) in self.structures.drain() {
                model.destroy(gl);
            }
            for model in &mut self.aurora {
                if let Some(mut model) = model.take() {
                    model.destroy(gl);
                }
            }
            unsafe {
                gl.delete_program(self.program);
                gl.delete_vertex_array(self.vao);
                gl.delete_buffer(self.vertices);
                gl.delete_buffer(self.indices);
                gl.delete_buffer(self.colors);
                gl.delete_program(self.marker_program);
                gl.delete_vertex_array(self.marker_vao);
                gl.delete_buffer(self.marker_buffer);
                gl.delete_framebuffer(self.framebuffer);
                gl.delete_texture(self.color);
                gl.delete_framebuffer(self.resolved);
                gl.delete_texture(self.resolved_color);
                gl.delete_program(self.resolve_program);
                gl.delete_vertex_array(self.resolve_vao);
                gl.delete_texture(self.floor_clip);
                gl.delete_renderbuffer(self.depth);
            }
            for tile in self.export_tiles.drain(..) {
                tile.destroy(gl);
            }
            for tile in self.tiles.drain(..) {
                tile.destroy(gl);
            }
            if let Some(surface) = self.surface.take() {
                unsafe {
                    gl.delete_buffer(surface.buffer);
                    let mut deleted = std::collections::HashSet::new();
                    for (texture, _, _) in surface.materials {
                        if let Some(texture) = texture
                            .filter(|texture| !surface.shared_textures && deleted.insert(*texture))
                        {
                            gl.delete_texture(texture);
                        }
                    }
                }
            }
            if let Some(colours) = self.terrain_colours.take() {
                colours.destroy(gl);
            }
            for (_, texture) in self.model_textures.drain() {
                unsafe {
                    gl.delete_texture(texture);
                }
            }
            self.alive = false;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn load_priority_prefers_visible_chunks_then_camera_centre_and_reorders() {
        let mut priority = LoadPriority {
            focus: [0.; 3],
            radius: 100.,
            top_down: true,
            matrix: None,
        };
        let near = [-10., -10., -10., 10., 10., 10.];
        let far = [500., -10., 500., 510., 10., 510.];
        assert!(priority.rank(near) < priority.rank(far));
        priority.focus = [505., 0., 505.];
        assert!(priority.rank(far) < priority.rank(near));
        priority.matrix = Some([
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
        ]);
        assert!(priority.visible([-0.5, -0.5, -0.5, 0.5, 0.5, 0.5]));
        assert!(!priority.visible([2., 2., 2., 3., 3., 3.]));
        assert!(
            priority.visible([-2., -0.5, -0.5, 2., 0.5, 0.5]),
            "Crossing chunks must not be culled by their centres"
        );
    }
    #[test]
    fn top_view_matches_2d_north_up_and_east_right() {
        let camera = Camera {
            target: [0.; 3],
            yaw: std::f32::consts::PI,
            pitch: 1.5,
            distance: 1000.,
            ..Default::default()
        };
        let matrix = camera.matrix(1.);
        let project = |p: [f32; 3]| {
            let v = [p[0], p[1], p[2], 1.];
            let clip: [f32; 4] =
                std::array::from_fn(|r| (0..4).map(|c| matrix[c * 4 + r] * v[c]).sum());
            [clip[0] / clip[3], clip[1] / clip[3]]
        };
        let origin = project([0.; 3]);
        assert!(
            project([100., 0., 0.])[0] > origin[0],
            "+X east must be on the right"
        );
        assert!(
            project([0., 0., 100.])[1] > origin[1],
            "+Z north must be above the origin"
        );
        assert!(project([0., 0., -100.])[1] < origin[1]);
    }
    #[test]
    fn authored_binary_uvs_preserve_duplicate_face_batches() {
        let root = std::env::temp_dir().join(format!("atlas-authored-uv-{}", std::process::id()));
        std::fs::create_dir_all(root.join("textures")).unwrap();
        let path = root.join("duplicate.bin");
        let mut bytes = b"ATLAS3D1".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(6u32.to_le_bytes());
        for v in [0f32, 0., 0., 1., 0., 1.] {
            bytes.extend(v.to_le_bytes());
        }
        for p in [[0f32, 0., 0.], [1., 0., 0.], [0., 0., 1.]] {
            for v in p.into_iter().chain([0., 1., 0.]) {
                bytes.extend(v.to_le_bytes());
            }
        }
        for i in [0u32, 1, 2, 0, 1, 2] {
            bytes.extend(i.to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        std::fs::write(root.join("textures/uv.bin"), vec![0u8; 48]).unwrap();
        std::fs::write(root.join("textures/duplicate.json"),serde_json::json!({"uv_file":"uv.bin","materials":[{"color":[1.,1.,1.,1.]}],"batches":[{"start":0,"count":6,"material":0}]}).to_string()).unwrap();
        assert_eq!(read_mesh(&path).unwrap().count, 3);
        let (mesh, surface) = model_surface_folder(
            &path,
            &root,
            &root.join("textures"),
            read_authored_mesh(&path).unwrap(),
        )
        .unwrap();
        assert_eq!(mesh.count, 6);
        let surface = surface.unwrap();
        assert_eq!(surface.uv_bytes.len(), 48);
        assert_eq!(
            f32::from_ne_bytes(surface.uv_bytes[4..8].try_into().unwrap()),
            1.0
        );
        assert_eq!(surface.batches[0].bounds, [0., 0., 0., 1., 0., 1.]);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn legacy_map_index_without_tiles_remains_exportable() {
        let index: super::TileIndex =
            serde_json::from_str(r#"{"version":1,"vertices":123,"indices":456}"#).unwrap();
        assert_eq!(index.version, 1);
        assert!(index.tiles.is_empty());
    }
    #[test]
    fn full_detail_ignores_distance_tile_count_and_lod_budgets() {
        let entries: Vec<_> = (0..40)
            .map(|i| super::TileEntry {
                key: i.to_string(),
                file: format!("{i}.bin.z"),
                bounds: [0.; 6],
                vertices: 1_000_000,
                indices: 3_000_000,
                cell_metres: 0.25,
            })
            .collect();
        assert!(super::wanted_detail_tiles(&entries, false, 2000., |_| 5000.).is_empty());
        assert_eq!(
            super::wanted_detail_tiles(&entries, true, 2000., |_| 5000.).len(),
            40
        );
        assert!(super::wanted_detail_tiles(&entries, false, 100., |_| 0.).len() < 40);
    }

    /// Manual integration check: opt-in local game cache, real driver and renderer.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires local terrain assets and a desktop OpenGL connection"]
    fn local_terrain_gpu_renders_full_map() {
        use std::ffi::{CString, c_char, c_void};
        #[link(name = "OpenGL", kind = "framework")]
        unsafe extern "C" {
            fn CGLChoosePixelFormat(a: *const i32, p: *mut *mut c_void, n: *mut i32) -> i32;
            fn CGLCreateContext(p: *mut c_void, share: *mut c_void, c: *mut *mut c_void) -> i32;
            fn CGLSetCurrentContext(c: *mut c_void) -> i32;
            fn CGLDestroyContext(c: *mut c_void) -> i32;
            fn CGLDestroyPixelFormat(p: *mut c_void) -> i32;
            fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }
        let root = PathBuf::from(
            std::env::var("ATLAS_TERRAIN_GPU_DATA")
                .expect("Set ATLAS_TERRAIN_GPU_DATA to the local validation cache"),
        );
        let output = PathBuf::from(
            std::env::var("ATLAS_TERRAIN_GPU_OUTPUT")
                .unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into()),
        );
        std::fs::create_dir_all(&output).unwrap();
        let path = root.join("mesh3d/terrain.bin");
        let mesh = read_mesh(&path).unwrap();
        let original_indices =
            (std::fs::metadata(&path).unwrap().len() as usize - 40 - mesh.vertices.len()) / 4;
        let data =
            terrain_colours::load(&root, mesh.vertices.len() / 24, original_indices).unwrap();
        eprintln!(
            "Full map: {} vertices, {} original indices, {} materials, {} decoded images",
            mesh.vertices.len() / 24,
            original_indices,
            data.materials.len(),
            data.images.len()
        );
        unsafe {
            let mut pf = std::ptr::null_mut();
            let mut context = std::ptr::null_mut();
            let mut n = 0;
            assert_eq!(
                CGLChoosePixelFormat([99, 0x3200, 73, 0].as_ptr(), &mut pf, &mut n),
                0
            );
            assert_eq!(CGLCreateContext(pf, std::ptr::null_mut(), &mut context), 0);
            assert_eq!(CGLSetCurrentContext(context), 0);
            let gl = glow::Context::from_loader_function(|name| {
                dlsym(-2isize as *mut c_void, CString::new(name).unwrap().as_ptr())
            });
            let mut gpu = Gpu::new(&gl, &mesh, None).unwrap();
            gpu.attach_terrain(&gl, data).unwrap();
            // Full surface shell: same majority-vertex clipping used by the live view.
            let faces: Vec<_> = gpu
                .source_indices
                .as_chunks::<3>()
                .0
                .iter()
                .copied()
                .filter(|f| {
                    f.iter()
                        .filter(|i| gpu.source_positions[**i as usize][1] <= 2.)
                        .count()
                        >= 2
                })
                .collect();
            let indices: Vec<u8> = faces
                .iter()
                .flatten()
                .flat_map(|i| i.to_ne_bytes())
                .collect();
            gpu.count = (indices.len() / 4) as i32;
            gl.bind_vertex_array(Some(gpu.vao));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(gpu.indices));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &indices, glow::STATIC_DRAW);
            gpu.terrain_colours
                .as_mut()
                .unwrap()
                .update(&gl, faces.into_iter());
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(gpu.indices));
            gl.bind_vertex_array(None);
            let target = gl.create_framebuffer().unwrap();
            let target_texture = gl.create_texture().unwrap();
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
            gl.bind_texture(glow::TEXTURE_2D, Some(target_texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                1024,
                1024,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(target_texture),
                0,
            );
            let camera = Camera::default();
            let top = [
                1. / 2200.,
                0.,
                0.,
                0.,
                0.,
                0.,
                -1. / 10000.,
                0.,
                0.,
                1. / 2200.,
                0.,
                0.,
                0.,
                0.,
                0.,
                1.,
            ];
            let mut overview_pixels = Vec::new();
            for (name, matrix) in [
                ("terrain-top-down", top),
                ("terrain-overlap-proof", top),
                ("terrain-angled", camera.matrix(1.)),
                ("terrain-tint-proof", top),
                ("terrain-border-proof", top),
                ("terrain-detail-proof", top),
                ("terrain-buried-detail-proof", top),
                ("terrain-full-detail-proof", top),
                ("terrain-missing-material-proof", top),
                ("aurora-intact-top", top),
                ("aurora-exploded-top", top),
                ("aurora-intact-angled", camera.matrix(1.)),
                ("aurora-exploded-angled", camera.matrix(1.)),
            ] {
                if name == "terrain-overlap-proof" {
                    let colours = gpu.terrain_colours.as_mut().unwrap();
                    colours.batches.extend(colours.batches.clone());
                }
                if name.starts_with("aurora-") {
                    let state = name.contains("exploded");
                    let folder = root.join("aurora-models");
                    if !folder.join("index.json").is_file() {
                        continue;
                    }
                    for tile in gpu.tiles.drain(..) {
                        tile.destroy(&gl);
                    }
                    if gpu.aurora[usize::from(state)].is_none() {
                        let path = folder.join(if state { "exploded.bin" } else { "intact.bin" });
                        let (mesh, surface) = model_surface_folder(
                            &path,
                            &folder,
                            &folder.join("textures"),
                            read_authored_mesh(&path).unwrap(),
                        )
                        .unwrap();
                        let mut model = Gpu::new(&gl, &mesh, None).unwrap();
                        model.attach_surface(&gl, surface.unwrap()).unwrap();
                        gpu.aurora[usize::from(state)] = Some(Box::new(model));
                    }
                }
                if name == "terrain-detail-proof"
                    || name == "terrain-buried-detail-proof"
                    || name == "terrain-missing-material-proof"
                {
                    for tile in gpu.tiles.drain(..) {
                        tile.destroy(&gl);
                    }
                    let tile_y = if name == "terrain-buried-detail-proof" {
                        -3000.
                    } else {
                        100.
                    };
                    let vertices: Vec<u8> = [
                        [-600f32, tile_y, -600.],
                        [600., tile_y, -600.],
                        [0., tile_y, 600.],
                    ]
                    .into_iter()
                    .flat_map(|p| p.into_iter().chain([0., 1., 0.]).flat_map(f32::to_ne_bytes))
                    .collect();
                    let entry = TileEntry {
                        key: "gpu-proof".into(),
                        file: "unused".into(),
                        bounds: [-600., -2000., -600., 600., 200., 600.],
                        vertices: 3,
                        indices: 3,
                        cell_metres: 0.25,
                    };
                    let mesh = Mesh {
                        vertices,
                        indices: [0u32, 1, 2]
                            .into_iter()
                            .flat_map(u32::to_ne_bytes)
                            .collect(),
                        count: 3,
                        bounds: entry.bounds,
                        signature: String::new(),
                        original_indices: 3,
                    };
                    let palette = gpu.terrain_colours.as_ref().unwrap();
                    let kind = palette
                        .materials
                        .iter()
                        .find(|m| {
                            m.kind != 0 && (m.main.is_some() || m.side.is_some() || m.cap.is_some())
                        })
                        .unwrap()
                        .kind;
                    gpu.tiles.push(
                        DetailGeometry::new(
                            &gl,
                            &entry,
                            mesh,
                            None,
                            false,
                            Some(vec![
                                if name == "terrain-missing-material-proof" {
                                    0
                                } else {
                                    kind
                                };
                                3
                            ]),
                            Some(palette),
                        )
                        .unwrap(),
                    );
                }
                gpu.full_detail =
                    name == "terrain-full-detail-proof" || name == "terrain-missing-material-proof";
                gpu.top_down = !name.ends_with("angled");
                let mut proof_scene = Scene::default();
                if name.starts_with("aurora-") {
                    proof_scene.aurora = Some(name.contains("exploded"));
                }
                if name == "terrain-border-proof" {
                    proof_scene
                        .borders
                        .extend([-1600., 300., 0., 1600., 300., 0.]);
                }
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024., 1024.));
                gpu.paint(
                    &gl,
                    Some(target),
                    egui::PaintCallbackInfo {
                        viewport: rect,
                        clip_rect: rect,
                        pixels_per_point: 1.,
                        screen_size_px: [1024, 1024],
                    },
                    matrix,
                    10000.,
                    RenderOptions {
                        eye: camera.eye(),
                        target: camera.target,
                        opening: 0.,
                        biome: name == "terrain-tint-proof",
                        relief: true,
                        terrain: true,
                        terrain_colours: true,
                        range: [-10000., 10000.],
                        scene: &proof_scene,
                        pick: None,
                        cursor: None,
                        clicked: false,
                        focus: false,
                    },
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
                let mut bytes = vec![0; 1024 * 1024 * 4];
                gl.read_pixels(
                    0,
                    0,
                    1024,
                    1024,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelPackData::Slice(Some(&mut bytes)),
                );
                assert_eq!(gl.get_error(), glow::NO_ERROR);
                if name == "terrain-top-down" {
                    overview_pixels = bytes.clone();
                }
                if name == "terrain-overlap-proof" {
                    let max_error = bytes
                        .iter()
                        .zip(&overview_pixels)
                        .map(|(a, b)| a.abs_diff(*b))
                        .max()
                        .unwrap();
                    let mean_error = bytes
                        .iter()
                        .zip(&overview_pixels)
                        .map(|(a, b)| a.abs_diff(*b) as f64)
                        .sum::<f64>()
                        / bytes.len() as f64;
                    assert!(
                        max_error <= 6 && mean_error < 0.02,
                        "Duplicated terrain changed brightness: max={max_error}, mean={mean_error}"
                    );
                    let colours = gpu.terrain_colours.as_mut().unwrap();
                    colours.batches.truncate(colours.batches.len() / 2);
                }
                if name.starts_with("aurora-") && name.ends_with("top") {
                    let changed = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(overview_pixels.as_chunks::<4>().0.iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    assert!(changed > 1000, "Aurora model did not change map pixels");
                }
                if name == "terrain-tint-proof" {
                    let changed = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(overview_pixels.as_chunks::<4>().0.iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    assert!(
                        changed > 1000,
                        "Biome tint did not alter textured terrain pixels"
                    );
                }
                if name == "terrain-border-proof" {
                    let yellow = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| {
                            p[0] > 245 && (205..225).contains(&p[1]) && (40..60).contains(&p[2])
                        })
                        .count();
                    assert!(
                        yellow > 1000,
                        "Yellow biome border quad did not render at visible width"
                    );
                }
                if name == "terrain-detail-proof" {
                    let changed = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(overview_pixels.as_chunks::<4>().0.iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    assert!(
                        changed > 1000,
                        "Fine geometry did not change the rendered framebuffer"
                    );
                    assert!(
                        !gpu.tiles[0].colours.as_ref().unwrap().batches.is_empty(),
                        "Fine shared texture material was not drawn"
                    );
                    let index = (628 * 1024 + 628) * 4;
                    assert_eq!(
                        &bytes[index..index + 4],
                        &overview_pixels[index..index + 4],
                        "Overview must fill uncovered pixels inside the detail bounds"
                    );
                }
                if name == "terrain-buried-detail-proof" {
                    let index = (512 * 1024 + 512) * 4;
                    assert_eq!(
                        &bytes[index..index + 4],
                        &overview_pixels[index..index + 4],
                        "Buried fine geometry must remain occluded by the overview surface"
                    );
                }
                if name == "terrain-missing-material-proof" {
                    let background = &bytes[..4];
                    assert!(
                        bytes
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .all(|pixel| pixel == background),
                        "Unavailable terrain must not paint pale triangles"
                    );
                }
                if name == "terrain-full-detail-proof" {
                    let pixel =
                        |x: usize, y: usize| &bytes[(y * 1024 + x) * 4..(y * 1024 + x + 1) * 4];
                    assert_eq!(
                        pixel(300, 300),
                        pixel(0, 0),
                        "Full detail must omit coarse terrain outside the loaded tile"
                    );
                    assert_ne!(
                        pixel(512, 512),
                        pixel(0, 0),
                        "Full detail must still render its fine tile"
                    );
                }
                let image = image::RgbaImage::from_raw(1024, 1024, bytes).unwrap();
                image::imageops::flip_vertical(&image)
                    .save(output.join(format!("{name}.png")))
                    .unwrap();
            }
            for tile in gpu.tiles.drain(..) {
                tile.destroy(&gl);
            }
            gpu.full_detail = false;
            if root.join("base-models/index.json").is_file() {
                let records = crate::structures::read_indexes(&root).unwrap();
                for (category, facility) in [
                    ("alien", "alien-gun"),
                    ("alien", "alien-thermal"),
                    ("alien", "alien-prison"),
                    ("degasi", "degasi-deep-grand-reef"),
                    ("wreck", ""),
                    ("lifepod", ""),
                    ("prop", ""),
                ] {
                    if !records.iter().any(|r| r.category == category) {
                        continue;
                    }
                    let record = records
                        .iter()
                        .filter(|r| {
                            r.category == category && (facility.is_empty() || r.key() == facility)
                        })
                        .max_by_key(|r| {
                            std::fs::metadata(root.join(&r.dataset).join(&r.mesh))
                                .unwrap()
                                .len()
                        })
                        .unwrap();
                    let folder = root.join(&record.dataset);
                    let path = folder.join(&record.mesh);
                    let (mesh, surface) = model_surface_folder(
                        &path,
                        &folder,
                        &folder.join("textures"),
                        read_authored_mesh(&path).unwrap(),
                    )
                    .unwrap();
                    let mut model = Gpu::new(&gl, &mesh, None).unwrap();
                    model
                        .attach_surface_cached(&gl, surface.unwrap(), Some(&mut gpu.model_textures))
                        .unwrap();
                    let b = mesh.bounds;
                    let center = std::array::from_fn(|i| (b[i] + b[i + 3]) * 0.5);
                    let diagonal = (0..3)
                        .map(|i| (b[i + 3] - b[i]).powi(2))
                        .sum::<f32>()
                        .sqrt();
                    let camera = Camera {
                        target: center,
                        distance: (diagonal * 1.6).max(10.),
                        ..Default::default()
                    };
                    gpu.structures.insert(record.id.clone(), Box::new(model));
                    let scene = Scene {
                        structures: vec![record.id.clone()],
                        ..Default::default()
                    };
                    let rect =
                        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024., 1024.));
                    gpu.paint(
                        &gl,
                        Some(target),
                        egui::PaintCallbackInfo {
                            viewport: rect,
                            clip_rect: rect,
                            pixels_per_point: 1.,
                            screen_size_px: [1024, 1024],
                        },
                        camera.matrix(1.),
                        10000.,
                        RenderOptions {
                            eye: camera.eye(),
                            target: center,
                            opening: 0.,
                            biome: false,
                            relief: true,
                            terrain: false,
                            terrain_colours: false,
                            range: [-10000., 10000.],
                            scene: &scene,
                            pick: None,
                            cursor: None,
                            clicked: false,
                            focus: false,
                        },
                    );
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
                    let mut bytes = vec![0; 1024 * 1024 * 4];
                    gl.read_pixels(
                        0,
                        0,
                        1024,
                        1024,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelPackData::Slice(Some(&mut bytes)),
                    );
                    assert_eq!(gl.get_error(), glow::NO_ERROR);
                    let background = &bytes[..4];
                    assert!(
                        bytes
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .filter(|p| *p != background)
                            .count()
                            > 1000,
                        "Base geometry did not render: {}",
                        record.name
                    );
                    let image = image::RgbaImage::from_raw(1024, 1024, bytes).unwrap();
                    image::imageops::flip_vertical(&image)
                        .save(output.join(format!("base-{category}-{facility}-model.png")))
                        .unwrap();
                    gpu.structures.remove(&record.id).unwrap().destroy(&gl);
                    assert!(
                        gpu.model_textures
                            .values()
                            .all(|texture| gl.is_texture(*texture)),
                        "Dropping a model must retain shared textures for other chunks"
                    );
                }
            }
            if assets::test_ready() {
                let ctx = egui::Context::default();
                let mut atlas = Atlas::from_context(&ctx);
                for (layer, name) in [
                    (2, "jellyshroom"),
                    (3, "lost-river"),
                    (4, "ilz"),
                    (5, "lava-lakes"),
                    (6, "height-slice"),
                    (7, "small-cave"),
                    (7, "kelp-cave"),
                ] {
                    if let Ok(filter) = std::env::var("ATLAS_CAVE_GPU_FILTER")
                        && !filter.split(',').any(|selected| selected == name)
                    {
                        continue;
                    }
                    atlas.layer = layer;
                    if layer == 7 {
                        atlas.cave_step = if name == "kelp-cave" { 3 } else { 0 };
                        let view = atlas.cave_intervals.small_view(
                            &ctx,
                            &atlas.meta,
                            &atlas.batches,
                            atlas.cave_step,
                        );
                        if atlas.maps.len() == 7 {
                            atlas.maps.push(view);
                        } else {
                            atlas.maps[7] = view;
                        }
                    }
                    gpu.top_down = true;
                    gpu.view_key = None;
                    gpu.set_view(&gl, &atlas);
                    let b = gpu
                        .view_bounds
                        .expect("Cave must have drawable floor geometry");
                    let center = [(b[0] + b[3]) * 0.5, (b[2] + b[5]) * 0.5];
                    let span = (b[3] - b[0]).max(b[5] - b[2]) * 1.1;
                    let matrix = [
                        2. / span,
                        0.,
                        0.,
                        0.,
                        0.,
                        0.,
                        -1. / 10000.,
                        0.,
                        0.,
                        2. / span,
                        0.,
                        0.,
                        -center[0] * 2. / span,
                        -center[1] * 2. / span,
                        0.,
                        1.,
                    ];
                    let rect =
                        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024., 1024.));
                    gpu.paint(
                        &gl,
                        Some(target),
                        egui::PaintCallbackInfo {
                            viewport: rect,
                            clip_rect: rect,
                            pixels_per_point: 1.,
                            screen_size_px: [1024, 1024],
                        },
                        matrix,
                        10000.,
                        RenderOptions {
                            eye: [center[0], 10000., center[1]],
                            target: [center[0], 0., center[1]],
                            opening: 0.,
                            biome: false,
                            relief: true,
                            terrain: true,
                            terrain_colours: true,
                            range: [-10000., 10000.],
                            scene: &Scene::default(),
                            pick: None,
                            cursor: None,
                            clicked: false,
                            focus: false,
                        },
                    );
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
                    let mut bytes = vec![0; 1024 * 1024 * 4];
                    gl.read_pixels(
                        0,
                        0,
                        1024,
                        1024,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelPackData::Slice(Some(&mut bytes)),
                    );
                    image::imageops::flip_vertical(
                        &image::RgbaImage::from_raw(1024, 1024, bytes).unwrap(),
                    )
                    .save(output.join(format!("floor-{name}.png")))
                    .unwrap();
                    // Read actual rendered depth and check every visible fragment against
                    // the selected air-space cut, catching roof leaks at triangle edges.
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(gpu.framebuffer));
                    let mut depth = vec![0; 1024 * 1024 * 4];
                    gl.read_pixels(
                        0,
                        0,
                        1024,
                        1024,
                        glow::DEPTH_COMPONENT,
                        glow::FLOAT,
                        glow::PixelPackData::Slice(Some(&mut depth)),
                    );
                    let mut visible = 0;
                    for (i, word) in depth.as_chunks::<4>().0.iter().enumerate() {
                        let d = f32::from_ne_bytes(*word);
                        if d >= 1. {
                            continue;
                        }
                        let x = center[0] + ((i % 1024) as f32 + 0.5 - 512.) * span / 1024.;
                        let z = center[1] + ((i / 1024) as f32 + 0.5 - 512.) * span / 1024.;
                        if let Some(index) = map_index(&atlas.meta, x, z) {
                            let floor = atlas.maps[layer].heights[index];
                            let mut cut = atlas.cave_intervals.floor_cut(index, floor);
                            // GPU interpolation can choose the neighbouring texel when a
                            // fragment falls within a few millimetres of a grid edge.
                            // Allow only those adjacent cells, not arbitrary height error.
                            let gx = (x - atlas.meta.origin[0]) * atlas.meta.width as f32
                                / atlas.meta.world_size;
                            let gz = (z - atlas.meta.origin[2]) * atlas.meta.height as f32
                                / atlas.meta.world_size;
                            let xs = [
                                0,
                                if gx.fract() < 0.002 {
                                    -1
                                } else if gx.fract() > 0.998 {
                                    1
                                } else {
                                    0
                                },
                            ];
                            let zs = [
                                0,
                                if gz.fract() < 0.002 {
                                    -1
                                } else if gz.fract() > 0.998 {
                                    1
                                } else {
                                    0
                                },
                            ];
                            for dx in xs {
                                for dz in zs {
                                    let xx = (index % atlas.meta.width) as isize + dx;
                                    let zz = (index / atlas.meta.width) as isize + dz;
                                    if xx >= 0
                                        && zz >= 0
                                        && xx < atlas.meta.width as isize
                                        && zz < atlas.meta.height as isize
                                    {
                                        let j = zz as usize * atlas.meta.width + xx as usize;
                                        let other = atlas
                                            .cave_intervals
                                            .floor_cut(j, atlas.maps[layer].heights[j]);
                                        if other.is_finite() {
                                            cut = if cut.is_finite() {
                                                cut.max(other)
                                            } else {
                                                other
                                            };
                                        }
                                    }
                                }
                            }
                            let actual = (0.5 - d) * 20000.;
                            assert!(
                                cut.is_finite() && actual <= cut + 0.05,
                                "{name}: roof fragment {actual} above floor cut {cut}"
                            );
                            visible += 1;
                        }
                    }
                    assert!(visible > 1000, "{name}: floor was lost during clipping");
                    assert_eq!(gl.get_error(), glow::NO_ERROR);
                    eprintln!("{name}: checked {visible} rendered floor pixels");
                }
            }
            // Exercise the real fixed-resolution queue against an explicitly
            // selected local profile, independently of the coarse map renderer.
            if let Some(root) = std::env::var_os("ATLAS_PROFILE_TEST_DATA") {
                let root = PathBuf::from(root);
                let ctx = egui::Context::default();
                let mut atlas = Atlas::from_context(&ctx);
                atlas.terrain_lod = false;
                let mesh = read_mesh(&root.join("mesh3d/terrain.bin")).unwrap();
                let mut viewer = Viewer::new(root);
                viewer.gpu = Some(Arc::new(Mutex::new(
                    Gpu::new(&gl, &mesh, Some(&atlas)).unwrap(),
                )));
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
                loop {
                    viewer.stream_detail(&ctx, &gl, Some(&atlas), [0.; 3], 5000.);
                    let loaded = viewer.gpu.as_ref().unwrap().lock().unwrap().tiles.len();
                    if loaded == viewer.tile_index.len() && loaded > 0 {
                        break;
                    }
                    assert!(viewer.tile_failed.is_empty(), "{}", viewer.detail_status);
                    assert!(
                        std::time::Instant::now() < deadline,
                        "Fixed resolution decode did not finish: {}",
                        viewer.detail_status
                    );
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert!(viewer.detail_status.contains("Mini2"));
                assert!(viewer.detail_status.contains("4 m"));
                assert!(!viewer.detail_status.contains("Full detail"));
                viewer.destroy(&gl);
            }
            gpu.destroy(&gl);
            gl.delete_framebuffer(target);
            gl.delete_texture(target_texture);
            CGLSetCurrentContext(std::ptr::null_mut());
            CGLDestroyContext(context);
            CGLDestroyPixelFormat(pf);
        }
    }

    use super::*;
    #[test]
    #[ignore = "requires an explicitly imported local detail profile"]
    fn local_detail_index_load() {
        let root = PathBuf::from(
            std::env::var_os("ATLAS_PROFILE_TEST_DATA").expect("Set ATLAS_PROFILE_TEST_DATA"),
        );
        let index: TileIndex =
            serde_json::from_slice(&std::fs::read(root.join("mesh3d/index.json")).unwrap())
                .unwrap();
        assert_eq!(index.version, 1);
        assert!(!index.tiles.is_empty());
        for entry in index.tiles.iter().take(2) {
            let mesh = read_mesh(&root.join("mesh3d").join(&entry.file)).unwrap();
            assert_eq!(mesh.vertices.len() / 24, entry.vertices);
            assert_eq!(mesh.original_indices, entry.indices);
            assert!(
                mesh.bounds
                    .iter()
                    .zip(entry.bounds)
                    .all(|(a, b)| (*a - b).abs() < 0.1)
            );
            let _types = terrain_colours::load_tile_types(
                &root,
                &entry.key,
                entry.vertices,
                entry.indices,
                &mesh.signature,
            )
            .unwrap();
            eprintln!(
                "Detail {}: {} vertices, {} original triangles, cell {}m",
                entry.key,
                entry.vertices,
                entry.indices / 3,
                entry.cell_metres
            );
        }
    }
    #[test]
    fn compressed_detail_preserves_canonical_binding_and_rejects_wrong_types() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("atlas-detail-test-{}", std::process::id()));
        std::fs::create_dir_all(root.join("mesh3d/tiles")).unwrap();
        std::fs::create_dir_all(root.join("terrain-colours/tiles")).unwrap();
        let mut canonical = b"ATLAS3D1".to_vec();
        canonical.extend(3u32.to_le_bytes());
        canonical.extend(3u32.to_le_bytes());
        for x in [0f32, 0., 0., 1., 0., 1.] {
            canonical.extend(x.to_le_bytes());
        }
        for p in [[0f32, 0., 0.], [1., 0., 0.], [0., 0., 1.]] {
            for f in p.into_iter().chain([0., 1., 0.]) {
                canonical.extend(f.to_le_bytes());
            }
        }
        for id in [0u32, 1, 2] {
            canonical.extend(id.to_le_bytes());
        }
        let signature = terrain_colours::signature(&canonical);
        let path = root.join("mesh3d/tiles/test.bin.z");
        let mut encoder = flate2::write::ZlibEncoder::new(
            std::fs::File::create(&path).unwrap(),
            flate2::Compression::default(),
        );
        encoder.write_all(&canonical).unwrap();
        encoder.finish().unwrap();
        let mesh = read_mesh(&path).unwrap();
        assert_eq!(mesh.signature, signature);
        assert_eq!(mesh.count, 3);
        std::fs::write(root.join("terrain-colours/tiles/types.bin"), [1u8, 1, 1]).unwrap();
        let index = serde_json::json!({"version":1,"tiles":[{"key":"test","file":"tiles/types.bin","report":{"vertex_count":3,"index_count":3,"geometry_signature":signature}}]});
        std::fs::write(
            root.join("terrain-colours/material-sampling-index.json"),
            index.to_string(),
        )
        .unwrap();
        assert_eq!(
            terrain_colours::load_tile_types(&root, "test", 3, 3, &mesh.signature).unwrap(),
            Some(vec![1; 3])
        );
        assert!(terrain_colours::load_tile_types(&root, "test", 3, 3, "bad").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn texture_uv_seams_expand_only_the_preview_copy() {
        let root = std::env::temp_dir().join(format!("atlas-texture-seams-{}", std::process::id()));
        std::fs::create_dir_all(root.join("encyclopedia-textures")).unwrap();
        std::fs::write(root.join("encyclopedia-textures/model.json"),r#"{"uv":[[0,0],[1,0],[0,1]],"materials":[{"color":[1,1,1,1]}],"batches":[{"start":0,"count":3,"material":0}]}"#).unwrap();
        let mesh = Mesh {
            signature: String::new(),
            original_indices: 0,
            vertices: vec![0; 48],
            indices: [0u32, 1, 0]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
            count: 3,
            bounds: [0.; 6],
        };
        let (mesh, surface) = model_surface(Path::new("model.bin"), &root, mesh).unwrap();
        assert_eq!(mesh.vertices.len(), 72);
        assert!(surface.is_some());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn start_area_uses_its_own_resolution_and_north_first_rows() {
        if !assets::test_ready() {
            return;
        }
        let mut meta: Metadata = serde_json::from_str(assets::text("metadata.json")).unwrap();
        let p = north_mask_point(&meta, 512, 0, 0);
        assert_eq!(p[0], meta.origin[0] + 4.0);
        assert_eq!(p[2], meta.origin[2] + meta.world_size - 4.0);
        meta.width = 4096;
        meta.height = 4096;
        assert_eq!(north_mask_point(&meta, 512, 0, 0), p);
    }
    #[test]
    fn surface_mesh_keeps_cliffs_and_roofs_in_cave_tagged_batches() {
        if !assets::test_ready() {
            return;
        }
        let mut atlas = Atlas::from_context(&egui::Context::default());
        atlas.layer = 1;
        // A synthetic cliff crosses the viewer's clustering cells. Its low side must
        // survive even when a vertex shifts onto the upper raster cell.
        atlas.maps[1].heights.fill(-20.0);
        let x = atlas.meta.width / 2;
        let z = atlas.meta.height / 2;
        atlas.maps[1].heights[z * atlas.meta.width + x + 1] = -100.0;
        let p = [
            atlas.meta.origin[0]
                + (x as f32 + 0.5) * atlas.meta.world_size / atlas.meta.width as f32,
            -95.0,
            atlas.meta.origin[2]
                + (z as f32 + 0.5) * atlas.meta.world_size / atlas.meta.height as f32,
        ];
        atlas
            .batches
            .insert(batch_at(&atlas.meta, p), "JellyshroomCaves".into());
        assert!(terrain_in_view(&atlas, p));
        assert!(terrain_in_view(&atlas, [p[0], -400.0, p[2]]));
    }
    #[test]
    fn selected_layer_removes_overburden_and_unrelated_cave_geometry() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        atlas.layer = 2;
        let mut cave = None;
        for (i, h) in atlas.maps[2].heights.iter().enumerate().step_by(3) {
            if !h.is_finite() {
                continue;
            }
            let p = [
                atlas.meta.origin[0]
                    + (i % atlas.meta.width) as f32 * atlas.meta.world_size
                        / atlas.meta.width as f32,
                *h,
                atlas.meta.origin[2]
                    + (i / atlas.meta.width) as f32 * atlas.meta.world_size
                        / atlas.meta.height as f32,
            ];
            if terrain_in_view(&atlas, p) {
                cave = Some(p);
                break;
            }
        }
        let p = cave.expect("Imported Jellyshroom floor must remain visible");
        assert!(!terrain_in_view(&atlas, [p[0], 200.0, p[2]]));
        assert!(!terrain_in_view(&atlas, [p[0], -1500.0, p[2]]));
        atlas.layer = 0;
        assert!(!terrain_in_view(&atlas, p));
        atlas.layer = 1;
        // Cave geometry is occluded by the complete surface shell rather than deleted.
        assert!(terrain_in_view(&atlas, p));
        let first = ViewKey::of(&atlas);
        atlas.layer = 6;
        atlas.cave_height = -200.0;
        let second = ViewKey::of(&atlas);
        atlas.cave_height = -500.0;
        assert!(first != second && second != ViewKey::of(&atlas));
    }
    #[test]
    fn tiny_and_huge_models_normalize_to_the_same_preview_extent() {
        for span in [0.001f32, 5000.0] {
            let mut vertices = Vec::new();
            for p in [[0.0; 3], [span, span, span]] {
                for f in p.into_iter().chain([0.0, 1.0, 0.0]) {
                    vertices.extend(f.to_ne_bytes());
                }
            }
            let mesh = normalize_model(Mesh {
                signature: String::new(),
                original_indices: 0,
                vertices,
                indices: vec![],
                count: 0,
                bounds: [0.0, 0.0, 0.0, span, span, span],
            })
            .unwrap();
            assert_eq!(mesh.bounds, [-100.0, -100.0, -100.0, 100.0, 100.0, 100.0]);
        }
    }
    #[test]
    fn first_person_look_keeps_position_and_scroll_does_not_zoom() {
        let mut camera = Camera::default();
        let eye = camera.eye();
        camera.set_first_person(true);
        camera.orbit(egui::vec2(70.0, -40.0));
        camera.zoom(900.0);
        assert_eq!(camera.eye(), eye);
        assert_eq!(camera.distance, 6000.0);
        let direction = camera.forward();
        camera.set_first_person(false);
        for (a, b) in camera.eye().into_iter().zip(eye) {
            assert!((a - b).abs() < 0.002);
        }
        assert!(dot(direction, camera.forward()) > 0.999);
    }
    #[test]
    fn depth_unprojection_matches_camera_target() {
        let camera = Camera::default();
        let matrix = camera.matrix(1.3);
        let p = [camera.target[0], camera.target[1], camera.target[2], 1.0];
        let clip: [f32; 4] =
            std::array::from_fn(|r| (0..4).map(|c| matrix[c * 4 + r] * p[c]).sum());
        let recovered = world_from_depth(
            matrix,
            [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]],
        )
        .unwrap();
        // 24-bit depth and a distant whole-world camera have metre-scale precision.
        assert!(dot(sub(recovered, camera.target), sub(recovered, camera.target)).sqrt() < 5.0);
        assert!(world_from_depth([0.0; 16], [0.0; 3]).is_none());
    }
    #[test]
    fn old_cache_duplicate_faces_are_removed_without_touching_the_file() {
        let root = std::env::temp_dir().join(format!("atlas-3d-dedup-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("mesh.bin");
        let mut bytes = b"ATLAS3D1".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(6u32.to_le_bytes());
        for v in [0f32, 0., 0., 10., 0., 10.] {
            bytes.extend(v.to_le_bytes());
        }
        for v in [
            [0f32, 0., 0., 0., 1., 0.],
            [10., 0., 0., 0., 1., 0.],
            [0., 0., 10., 0., 1., 0.],
        ] {
            for f in v {
                bytes.extend(f.to_le_bytes());
            }
        }
        for i in [0u32, 1, 2, 2, 1, 0] {
            bytes.extend(i.to_le_bytes());
        }
        std::fs::write(&path, &bytes).unwrap();
        let mesh = read_mesh(&path).unwrap();
        assert_eq!(mesh.count, 3);
        assert_eq!(
            mesh.indices
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| u32::from_ne_bytes(*v))
                .collect::<Vec<_>>(),
            vec![0, 2, 1]
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn scene_uses_shared_selection_and_cave_occupancy() {
        if !assets::test_ready() {
            return;
        }
        let ctx = egui::Context::default();
        let mut atlas = Atlas::from_context(&ctx);
        atlas.selected.insert(0);
        atlas.dirty = true;
        atlas.refresh();
        let scene = Scene::from_atlas(&mut atlas, 1000.0);
        assert_eq!(scene.points.len() / 7, scene.picks.len());
        for (p, pick) in scene.picks {
            if let Pick::Object(i) = pick {
                assert_eq!(p, atlas.objects[i].position);
                assert!(atlas.visible_objects.contains(&i));
            }
        }
        atlas.layer = 2;
        let mut viewer = Viewer::new(PathBuf::new());
        viewer.focus_cave(&atlas);
        assert!(
            atlas
                .cave_intervals
                .encloses(&atlas.meta, viewer.camera.target)
        );
        assert!(!atlas.cave_intervals.encloses(&atlas.meta, [0., 1000., 0.]));
    }
    #[test]
    fn extracted_game_mesh_loads_without_height_map_reconstruction() {
        let Some(path) = std::env::var_os("ATLAS_TEST_MESH3D") else {
            return;
        };
        let mesh = read_mesh(Path::new(&path)).expect("Valid extracted 3D terrain");
        assert!(mesh.count > 0 && mesh.bounds[1] < mesh.bounds[4]);
    }
    #[test]
    fn reset_fits_all_bounds_inside_the_view() {
        let mut viewer = Viewer::new(PathBuf::new());
        viewer.bounds = [-2048.0, -3040.0, -2048.0, 2048.0, 160.0, 2048.0];
        viewer.reset();
        let matrix = viewer.camera.matrix(1.4);
        for corner in 0..8 {
            let p = [
                viewer.bounds[if corner & 1 == 0 { 0 } else { 3 }],
                viewer.bounds[if corner & 2 == 0 { 1 } else { 4 }],
                viewer.bounds[if corner & 4 == 0 { 2 } else { 5 }],
                1.0,
            ];
            let clip: Vec<f32> = (0..4)
                .map(|r| (0..4).map(|c| matrix[c * 4 + r] * p[c]).sum())
                .collect();
            assert!(clip[3] > 0.0 && clip[0].abs() < clip[3] && clip[1].abs() < clip[3]);
        }
    }
    #[test]
    fn camera_stays_finite_at_zoom_and_orbit_limits() {
        let mut camera = Camera::default();
        camera.orbit(egui::vec2(10000.0, 10000.0));
        camera.zoom(100000.0);
        camera.pan(egui::vec2(50.0, -20.0), 600.0);
        assert!(camera.matrix(1.5).iter().all(|v| v.is_finite()));
        assert_eq!(camera.distance, 5.0);
        camera.zoom(-100000.0);
        assert_eq!(camera.distance, 16000.0);
    }
    #[test]
    fn orbit_does_not_move_focus_and_pan_does() {
        let mut camera = Camera::default();
        let target = camera.target;
        camera.orbit(egui::vec2(30.0, 15.0));
        assert_eq!(camera.target, target);
        camera.pan(egui::vec2(20.0, 0.0), 600.0);
        assert_ne!(camera.target, target);
    }
    #[test]
    fn target_projects_to_the_center_of_the_view() {
        let camera = Camera::default();
        let matrix = camera.matrix(1.0);
        let p = [camera.target[0], camera.target[1], camera.target[2], 1.0];
        let clip: Vec<f32> = (0..4)
            .map(|r| (0..4).map(|c| matrix[c * 4 + r] * p[c]).sum())
            .collect();
        assert!(clip[0].abs() < 0.01 && clip[1].abs() < 0.01 && clip[3] > 0.0);
    }
    #[test]
    fn mesh_rejects_truncation_and_invalid_indices() {
        let root = std::env::temp_dir().join(format!("atlas-3d-reader-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("mesh.bin");
        std::fs::write(&path, b"ATLAS3D1").unwrap();
        assert!(read_mesh(&path).is_err());
        let mut bytes = b"ATLAS3D1".to_vec();
        bytes.extend(1u32.to_le_bytes());
        bytes.extend(3u32.to_le_bytes());
        for _ in 0..12 {
            bytes.extend(0f32.to_le_bytes());
        }
        for i in [0u32, 0, 1] {
            bytes.extend(i.to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        assert!(read_mesh(&path).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
