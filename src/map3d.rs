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
            yaw: 0.45,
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
        let right = unit(cross(forward, [0.0, 1.0, 0.0]));
        let up = cross(right, forward);
        let scale = self.distance * 0.85 / height.max(1.0);
        self.target = add(
            self.target,
            add(mul(right, -delta.x * scale), mul(up, delta.y * scale)),
        );
    }
    fn orbit(&mut self, delta: egui::Vec2) {
        let eye = self.eye();
        self.yaw -= delta.x * 0.006;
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
        let s = unit(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(s, f);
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
    vertices: Vec<u8>,
    indices: Vec<u8>,
    count: i32,
    bounds: [f32; 6],
}
fn read_mesh(path: &Path) -> Result<Mesh, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > 400_000_040 {
        return Err("The 3D mesh exceeds the supported viewing budget.".into());
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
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
        if key[0] != key[1] && key[1] != key[2] && seen.insert(key) {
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
            if dot(cross(sub(b, a), sub(c, a)), normal) < 0.0 {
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
        vertices,
        indices,
        count,
        bounds,
    })
}

type TerrainLoad = Result<terrain_colours::Data, String>;

pub struct Viewer {
    root: PathBuf,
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
            root,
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
    pub fn reload(&mut self) {
        self.receiver = None;
        self.terrain_receiver = None;
        self.terrain_started = false;
        self.started = false;
        self.status = None;
        self.invalidated = true;
    }
    pub fn destroy(&mut self, gl: &glow::Context) {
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
                    self.reset();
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
        let range = [atlas.min_y, atlas.max_y];
        let relief = atlas.depth_view;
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
                        biome: false,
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
                        self.camera.yaw = 0.0;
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
                let (response, painter) = ui.allocate_painter(
                    egui::vec2(
                        panel_rect.width(),
                        (panel_rect.bottom() - ui.cursor().top()).max(1.0),
                    ),
                    egui::Sense::click_and_drag(),
                );
                let rect = response.rect;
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
                    let right = [self.camera.yaw.cos(), 0.0, -self.camera.yaw.sin()];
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
                            biome_at(&a.meta, assets::bytes("biomes.bin"), p[0], p[2])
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
        color(biome_at(&a.meta, assets::bytes("biomes.bin"), p[0], p[2]).unwrap_or(11))
    };
    [c.r(), c.g(), c.b()].map(|v| (0.22 + v as f32 / 255.0 * 1.15).min(0.95))
}
#[derive(Default)]
pub(crate) struct Scene {
    points: Vec<f32>,
    lines: Vec<f32>,
    picks: Vec<(V3, Pick)>,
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
        if a.aurora_outline && a.layer <= 1 {
            let polygons = if !a.aurora_exploded && !a.aurora_shape.intact_polygons.is_empty() {
                &a.aurora_shape.intact_polygons
            } else {
                &a.aurora_shape.polygons
            };
            for ring in polygons {
                for i in 0..ring.len() {
                    let p = ring[i];
                    let q = ring[(i + 1) % ring.len()];
                    scene.line([p[0], 0.0, p[1]], [q[0], 0.0, q[1]], crate::GOLD);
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
                    scene.line(
                        [p[0], py, p[1]],
                        [q[0], qy, q[1]],
                        egui::Color32::LIGHT_GRAY,
                    );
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
                "in vec3 v_color;in float v_locator;uniform float u_points;out vec4 out_color;void main(){if(u_points>0.0){vec2 p=gl_PointCoord*2.0-1.0;if(v_locator>0.5){bool head=length(p-vec2(0.0,-0.3))<0.65;bool tail=p.y>0.0&&p.y<1.0&&abs(p.x)<(1.0-p.y)*0.55;if(!head&&!tail)discard;}else if(length(p)>1.0)discard;}out_color=vec4(v_color,1.0);}",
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
    uv: Vec<[f32; 2]>,
    materials: Vec<SurfaceMaterial>,
    batches: Vec<SurfaceBatch>,
}
#[derive(serde::Deserialize)]
struct SurfaceMaterial {
    #[serde(default)]
    texture: Option<String>,
    color: [f32; 4],
    #[serde(default = "unit_uv")]
    scale: [f32; 2],
    #[serde(default)]
    offset: [f32; 2],
    #[serde(skip)]
    pixels: Option<image::RgbaImage>,
}
fn unit_uv() -> [f32; 2] {
    [1.0, 1.0]
}
#[derive(serde::Deserialize)]
struct SurfaceBatch {
    start: i32,
    count: i32,
    material: usize,
}
struct GpuSurface {
    buffer: glow::Buffer,
    materials: Vec<(Option<glow::Texture>, [f32; 4])>,
    batches: Vec<SurfaceBatch>,
}
fn model_surface(
    path: &Path,
    root: &Path,
    mut mesh: Mesh,
) -> Result<(Mesh, Option<ModelSurface>), String> {
    let folder = root.join("encyclopedia-textures");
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
    for m in &mut surface.materials {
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
            let mut reader = image::ImageReader::open(p).map_err(|e| e.to_string())?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            limits.max_alloc = Some(300_000_000);
            reader.limits(limits);
            m.pixels = Some(reader.decode().map_err(|e| e.to_string())?.to_rgba8());
        }
    }
    let mut vertices = Vec::with_capacity(mesh.count as usize * 24);
    for i in mesh.indices.as_chunks::<4>().0 {
        let index = u32::from_le_bytes(*i) as usize;
        vertices.extend_from_slice(&mesh.vertices[index * 24..index * 24 + 24]);
    }
    mesh.vertices = vertices;
    mesh.indices = (0..mesh.count as u32).flat_map(u32::to_ne_bytes).collect();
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
                let result = read_mesh(&path)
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
    layer: usize,
    cave: usize,
    height: u32,
}
impl ViewKey {
    fn of(a: &Atlas) -> Self {
        Self {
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
    let x = ((p[0] - a.meta.origin[0]) / a.meta.world_size * a.meta.width as f32).floor();
    let z = ((p[2] - a.meta.origin[2]) / a.meta.world_size * a.meta.height as f32).floor();
    if x < 0.0 || z < 0.0 || x >= a.meta.width as f32 || z >= a.meta.height as f32 {
        return false;
    }
    let i = z as usize * a.meta.width + x as usize;
    if a.layer == 1 {
        return p[1] > 0.0
            || biome_at(&a.meta, assets::bytes("biomes.bin"), p[0], p[2])
                .is_some_and(|i| !a.meta.biomes[i].eq_ignore_ascii_case("void"));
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
    floor.is_finite() && p[1] <= floor + 8.0
}

struct Gpu {
    program: glow::Program,
    vao: glow::VertexArray,
    vertices: glow::Buffer,
    indices: glow::Buffer,
    framebuffer: glow::Framebuffer,
    color: glow::Texture,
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
        let mut uv = surface.uv;
        for b in &surface.batches {
            let m = &surface.materials[b.material];
            for t in &mut uv[b.start as usize..(b.start + b.count) as usize] {
                for (i, value) in t.iter_mut().enumerate() {
                    *value = *value * m.scale[i] + m.offset[i];
                }
                t[1] = 1.0 - t[1];
            }
        }
        unsafe {
            let buffer = gl.create_buffer()?;
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            let bytes: Vec<u8> = uv.iter().flatten().flat_map(|v| v.to_ne_bytes()).collect();
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 2, glow::FLOAT, false, 8, 0);
            gl.bind_vertex_array(None);
            let mut materials = vec![];
            for m in surface.materials {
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
                materials.push((texture, m.color));
            }
            self.surface = Some(GpuSurface {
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
                    "in float a_type; uniform float u_material; out float v_material_weight; in vec3 a_pos; in vec3 a_normal; in vec3 a_color; in vec2 a_uv; out vec2 v_uv; uniform mat4 u_matrix; out vec3 v_pos; out vec3 v_normal; out vec3 v_color; void main(){v_material_weight=abs(a_type-u_material)<0.5?1.0:0.0;v_uv=a_uv;v_pos=a_pos;v_normal=a_normal;v_color=a_color;gl_Position=u_matrix*vec4(a_pos,1.0);}",
                ),
                (
                    glow::FRAGMENT_SHADER,
                    "in float v_material_weight; uniform sampler2D u_cap_texture; uniform vec2 u_has_terrain_tex; uniform vec2 u_side_scale; uniform vec2 u_cap_scale; uniform vec2 u_side_offset; uniform vec2 u_cap_offset; uniform vec4 u_side_color; uniform vec4 u_cap_color; uniform vec2 u_cap_edge; uniform vec3 u_cap_params; in vec2 v_uv; uniform sampler2D u_texture; uniform float u_textured; uniform vec4 u_tint; in vec3 v_pos; in vec3 v_normal; in vec3 v_color; uniform float u_cut; uniform vec3 u_eye; uniform vec3 u_target; uniform float u_opening; uniform float u_biome; uniform float u_relief; uniform vec2 u_range; out vec4 out_color; vec4 terrain_sample(vec3 n){vec3 w=pow(abs(n),vec3(2.0*u_cap_params.z));w/=max(dot(w,vec3(1.0)),0.0001);vec4 sx=u_has_terrain_tex.x>0.5?texture(u_texture,v_pos.yz*u_side_scale+u_side_offset):vec4(1.0);vec4 sz=u_has_terrain_tex.x>0.5?texture(u_texture,v_pos.yx*u_side_scale+u_side_offset):vec4(1.0);vec4 sy=u_has_terrain_tex.x>0.5?texture(u_texture,v_pos.xz*u_side_scale+u_side_offset):vec4(1.0);vec4 side=(sx*w.x+sy*w.y+sz*w.z)*u_side_color;vec4 cap=(u_has_terrain_tex.y>0.5?texture(u_cap_texture,v_pos.xz*u_cap_scale+u_cap_offset):vec4(1.0));float cap_alpha=cap.a;cap*=u_cap_color;float cw=u_cap_params.x< -1.5?0.0:(u_cap_params.x<0.0?smoothstep(u_cap_edge.x-u_cap_edge.y,u_cap_edge.x+u_cap_edge.y,n.y):1.0-clamp((clamp(1.0-(n.y+u_cap_params.y)*u_cap_params.x-cap_alpha,-1.0,1.0)+u_cap_edge.y)/(2.0*u_cap_edge.y),0.0,1.0));side.a=1.0;cap.a=1.0;return mix(side,cap,cw);} void main(){if(v_pos.y>u_cut || v_pos.y<u_range.x || v_pos.y>u_range.y)discard; vec3 axis=normalize(u_eye-u_target); vec3 rel=v_pos-u_target; float along=dot(rel,axis); if(u_opening>0.0 && along>8.0 && along<length(u_eye-u_target) && length(rel-axis*along)<u_opening)discard; vec3 n=v_normal/max(length(v_normal),0.0001);if(!gl_FrontFacing)n=-n;float light=0.48+0.52*max(dot(n,normalize(vec3(-0.5,1.0,0.4))),0.0);vec3 base=mix(vec3(0.68,0.78,0.80),v_color,u_biome);vec4 albedo=u_textured>2.5?vec4(0.0,0.0,0.0,1.0):(u_textured>1.5?terrain_sample(v_normal/max(length(v_normal),0.0001)):(u_textured>0.5?texture(u_texture,v_uv)*u_tint:(u_textured> -0.5?vec4(base,1.0):u_tint)));if(albedo.a<0.1)discard;out_color=vec4(albedo.rgb*mix(1.0,light,u_relief)*(u_textured>1.5&&u_textured<2.5?v_material_weight:1.0),albedo.a);}",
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
                program,
                vao,
                vertices,
                indices,
                framebuffer: gl.create_framebuffer()?,
                color: gl.create_texture()?,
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
            })
        }
    }
    /// Rebuild only the element buffer on a mode change. Geometry and colours stay uploaded.
    fn set_view(&mut self, gl: &glow::Context, atlas: &Atlas) {
        let key = ViewKey::of(atlas);
        if self.view_key == Some(key) {
            return;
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
                gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, w, h);
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    glow::DEPTH_ATTACHMENT,
                    glow::RENDERBUFFER,
                    Some(self.depth),
                );
                self.size = [w, h];
            }
            gl.viewport(0, 0, w, h);
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.front_face(if self.top_down { glow::CW } else { glow::CCW });
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            gl.depth_func(glow::LESS);
            gl.clear_color(0.02, 0.07, 0.10, 1.0);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.program, "u_matrix").as_ref(),
                false,
                &matrix,
            );
            gl.uniform_1_f32(gl.get_uniform_location(self.program, "u_cut").as_ref(), cut);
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
            gl.bind_vertex_array(Some(self.vao));
            if options.terrain {
                if let Some(surface) = &self.surface {
                    gl.active_texture(glow::TEXTURE0);
                    gl.uniform_1_i32(
                        gl.get_uniform_location(self.program, "u_texture").as_ref(),
                        0,
                    );
                    for batch in &surface.batches {
                        let (texture, tint) = &surface.materials[batch.material];
                        gl.bind_texture(glow::TEXTURE_2D, *texture);
                        gl.uniform_1_f32(
                            gl.get_uniform_location(self.program, "u_textured").as_ref(),
                            if texture.is_some() { 1.0 } else { -1.0 },
                        );
                        gl.uniform_4_f32_slice(
                            gl.get_uniform_location(self.program, "u_tint").as_ref(),
                            tint,
                        );
                        gl.draw_elements(
                            glow::TRIANGLES,
                            batch.count,
                            glow::UNSIGNED_INT,
                            batch.start * 4,
                        );
                    }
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
            if !egui_glow::ShaderVersion::get(gl).is_embedded() {
                gl.disable(glow::PROGRAM_POINT_SIZE);
            }
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.use_program(None);
            gl.disable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.framebuffer));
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
                gl.delete_renderbuffer(self.depth);
            }
            if let Some(surface) = self.surface.take() {
                unsafe {
                    gl.delete_buffer(surface.buffer);
                    for (texture, _) in surface.materials {
                        if let Some(texture) = texture {
                            gl.delete_texture(texture);
                        }
                    }
                }
            }
            if let Some(colours) = self.terrain_colours.take() {
                colours.destroy(gl);
            }
            self.alive = false;
        }
    }
}

#[cfg(test)]
mod tests {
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
            for (name, matrix) in [
                ("terrain-top-down", top),
                ("terrain-angled", camera.matrix(1.)),
            ] {
                gpu.top_down = name == "terrain-top-down";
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
                assert_eq!(gl.get_error(), glow::NO_ERROR);
                let image = image::RgbaImage::from_raw(1024, 1024, bytes).unwrap();
                image::imageops::flip_vertical(&image)
                    .save(output.join(format!("{name}.png")))
                    .unwrap();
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
    fn texture_uv_seams_expand_only_the_preview_copy() {
        let root = std::env::temp_dir().join(format!("atlas-texture-seams-{}", std::process::id()));
        std::fs::create_dir_all(root.join("encyclopedia-textures")).unwrap();
        std::fs::write(root.join("encyclopedia-textures/model.json"),r#"{"uv":[[0,0],[1,0],[0,1]],"materials":[{"color":[1,1,1,1]}],"batches":[{"start":0,"count":3,"material":0}]}"#).unwrap();
        let mesh = Mesh {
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
