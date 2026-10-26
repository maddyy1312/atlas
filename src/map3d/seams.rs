//! Imported chunks are simplified independently. A shared clustering cell can
//! therefore have different centroids on opposite sides of a chunk boundary.
//! Recover a deterministic centroid/normal from the original neighbouring chunks,
//! irrespective of which chunks are currently resident or which one loaded first.
//! Vertex counts, ordering, material IDs and the stored import remain unchanged.
use super::{Mesh, TileEntry, TileIndex, read_mesh};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io::{BufReader, Read},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};

type Cell = [i32; 3];
type Vertex = [f32; 6];
type Boundary = HashMap<Cell, Vertex>;
const CACHE_BYTES: usize = 64 * 1024 * 1024;

fn coordinate(key: &str) -> Option<(Cell, f32)> {
    let (key, stride) = if let Some(v) = key.strip_prefix("batch-") {
        (v, 160.)
    } else {
        (key.strip_prefix("Chunk-")?, 128.)
    };
    let values: Vec<_> = key
        .split('-')
        .map(str::parse::<i32>)
        .collect::<Result<_, _>>()
        .ok()?;
    (values.len() == 3).then(|| ([values[0], values[1], values[2]], stride))
}
fn vertex(bytes: &[u8]) -> Vertex {
    std::array::from_fn(|i| f32::from_ne_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap()))
}
fn cell(v: Vertex, detail: f32) -> Cell {
    std::array::from_fn(|i| (v[i] / detail).floor() as i32)
}

#[derive(Default)]
struct Cache {
    entries: HashMap<String, Arc<Boundary>>,
    order: VecDeque<String>,
    bytes: usize,
}
fn bytes(map: &Boundary) -> usize {
    map.capacity() * 64
}
impl Cache {
    fn get(&mut self, key: &str) -> Option<Arc<Boundary>> {
        let result = self.entries.get(key)?.clone();
        self.order.retain(|v| v != key);
        self.order.push_back(key.into());
        Some(result)
    }
    fn put(&mut self, key: &str, boundary: Boundary) -> Arc<Boundary> {
        let boundary = Arc::new(boundary);
        if let Some(old) = self.entries.insert(key.into(), boundary.clone()) {
            self.bytes -= bytes(&old);
        }
        self.bytes += bytes(&boundary);
        self.order.retain(|v| v != key);
        self.order.push_back(key.into());
        while self.bytes > CACHE_BYTES || self.entries.len() > 64 {
            let Some(key) = self.order.pop_front() else {
                break;
            };
            if let Some(old) = self.entries.remove(&key) {
                self.bytes -= bytes(&old);
            }
        }
        boundary
    }
}
struct Source {
    root: PathBuf,
    origin: [f32; 3],
    stride: f32,
    entries: BTreeMap<Cell, TileEntry>,
    cache: Mutex<Cache>,
}
impl Source {
    fn on_boundary(&self, coordinate: Cell, v: Vertex, detail: f32) -> bool {
        (0..3).any(|i| {
            let low = self.origin[i] + coordinate[i] as f32 * self.stride;
            let high = low + self.stride;
            // Include the game's smoothing halo and cells straddling the cut.
            (v[i] - low).abs().min((v[i] - high).abs()) <= detail * 2. + 4.
        })
    }
    fn boundary(&self, entry: &TileEntry, mesh: &Mesh) -> Boundary {
        let coordinate = coordinate(&entry.key).unwrap().0;
        mesh.vertices
            .as_chunks::<24>()
            .0
            .iter()
            .filter_map(|b| {
                let v = vertex(b);
                self.on_boundary(coordinate, v, entry.cell_metres)
                    .then(|| (cell(v, entry.cell_metres), v))
            })
            .collect()
    }
    fn load(&self, entry: &TileEntry) -> Result<Arc<Boundary>, String> {
        if let Some(found) = self.cache.lock().unwrap().get(&entry.key) {
            return Ok(found);
        }
        let directory = self
            .root
            .join("mesh3d")
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let path = directory
            .join(&entry.file)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !path.starts_with(directory) {
            return Err("Neighbour mesh escapes its import".into());
        }
        let mesh = read_mesh(&path)?;
        if mesh.vertices.len() / 24 != entry.vertices || mesh.original_indices != entry.indices {
            return Err("Neighbour mesh does not match its index".into());
        }
        let boundary = self.boundary(entry, &mesh);
        Ok(self.cache.lock().unwrap().put(&entry.key, boundary))
    }
    fn weld(&self, entry: &TileEntry, mesh: &mut Mesh) -> Result<usize, String> {
        let own = coordinate(&entry.key).unwrap().0;
        let detail = entry.cell_metres;
        let boundary = self.boundary(entry, mesh);
        if boundary.is_empty() {
            return Ok(0);
        }
        let mut sums: HashMap<Cell, ([f64; 6], usize)> =
            boundary.keys().map(|k| (*k, ([0.; 6], 0))).collect();
        self.cache.lock().unwrap().put(&entry.key, boundary);
        // Always traverse neighbours in global coordinate order. The canonical
        // result is identical when either side is loaded first, including corners.
        for x in own[0] - 1..=own[0] + 1 {
            for y in own[1] - 1..=own[1] + 1 {
                for z in own[2] - 1..=own[2] + 1 {
                    let Some(neighbour) = self.entries.get(&[x, y, z]) else {
                        continue;
                    };
                    if (neighbour.cell_metres - detail).abs() > 0.00001 {
                        continue;
                    }
                    if !(0..3).all(|i| {
                        entry.bounds[i] <= neighbour.bounds[i + 3] + detail + 0.01
                            && neighbour.bounds[i] <= entry.bounds[i + 3] + detail + 0.01
                    }) {
                        continue;
                    }
                    let vertices = self.load(neighbour)?;
                    for (key, (sum, count)) in &mut sums {
                        if let Some(v) = vertices.get(key) {
                            for i in 0..6 {
                                sum[i] += v[i] as f64;
                            }
                            *count += 1;
                        }
                    }
                }
            }
        }
        let mut changed = 0;
        for b in mesh.vertices.as_chunks_mut::<24>().0 {
            let v = vertex(b);
            if !self.on_boundary(own, v, detail) {
                continue;
            }
            let Some((sum, count)) = sums.get(&cell(v, detail)) else {
                continue;
            };
            if *count < 2 {
                continue;
            }
            let length = (sum[3] * sum[3] + sum[4] * sum[4] + sum[5] * sum[5]).sqrt();
            for i in 0..6 {
                let value = if i < 3 {
                    sum[i] / (*count as f64)
                } else if length > 1e-9 {
                    sum[i] / length
                } else {
                    v[i] as f64
                } as f32;
                b[i * 4..i * 4 + 4].copy_from_slice(&value.to_ne_bytes());
                if i < 3 {
                    mesh.bounds[i] = mesh.bounds[i].min(value);
                    mesh.bounds[i + 3] = mesh.bounds[i + 3].max(value);
                }
            }
            changed += 1;
        }
        // Preserve winding after moving a small boundary triangle. The signature
        // continues to identify the validated original stream, not transient data.
        for face in mesh.indices.as_chunks_mut::<12>().0 {
            let ids: [usize; 3] = std::array::from_fn(|i| {
                u32::from_ne_bytes(face[i * 4..i * 4 + 4].try_into().unwrap()) as usize
            });
            let v: [Vertex; 3] = ids.map(|i| vertex(&mesh.vertices[i * 24..i * 24 + 24]));
            let a = std::array::from_fn(|i| v[1][i] - v[0][i]);
            let b = std::array::from_fn(|i| v[2][i] - v[0][i]);
            let n = super::cross(a, b);
            if (0..3)
                .map(|i| n[i] * (v[0][i + 3] + v[1][i + 3] + v[2][i + 3]))
                .sum::<f32>()
                < 0.
            {
                for i in 0..4 {
                    face.swap(4 + i, 8 + i);
                }
            }
        }
        Ok(changed)
    }
}
struct Slot {
    root: PathBuf,
    modified: Option<SystemTime>,
    length: u64,
    source: Arc<Source>,
}
fn source(root: &Path) -> Result<Option<Arc<Source>>, String> {
    static SOURCES: OnceLock<Mutex<VecDeque<Slot>>> = OnceLock::new();
    let slots = SOURCES.get_or_init(Default::default);
    let index = root.join("mesh3d/index.json");
    let Ok(meta) = index.metadata() else {
        return Ok(None);
    };
    let modified = meta.modified().ok();
    let length = meta.len();
    if let Some(slot) = slots
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.root == root && s.modified == modified && s.length == length)
    {
        return Ok(Some(slot.source.clone()));
    }
    if length > 64 * 1024 * 1024 {
        return Err("Oversized seam index".into());
    }
    let index: TileIndex = serde_json::from_reader(BufReader::new(
        std::fs::File::open(index).map_err(|e| e.to_string())?,
    ))
    .map_err(|e| e.to_string())?;
    let mut entries = BTreeMap::new();
    let mut stride = 0.;
    for entry in index.tiles {
        if let Some((key, spacing)) = coordinate(&entry.key) {
            if !Path::new(&entry.file)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
            {
                return Err("Invalid seam mesh path".into());
            }
            if stride != 0. && stride != spacing {
                return Err("Mixed terrain sources in one import".into());
            }
            stride = spacing;
            entries.insert(key, entry);
        }
    }
    if entries.is_empty() {
        return Ok(None);
    }
    #[derive(serde::Deserialize)]
    struct Metadata {
        origin: [f32; 3],
    }
    let metadata: Metadata = serde_json::from_reader(BufReader::new(
        std::fs::File::open(root.join("metadata.json"))
            .map_err(|e| e.to_string())?
            .take(64 * 1024 * 1024),
    ))
    .map_err(|e| e.to_string())?;
    let source = Arc::new(Source {
        root: root.into(),
        origin: metadata.origin,
        stride,
        entries,
        cache: Mutex::new(Cache::default()),
    });
    let mut slots = slots.lock().unwrap();
    slots.retain(|s| s.root != root);
    slots.push_back(Slot {
        root: root.into(),
        modified,
        length,
        source: source.clone(),
    });
    while slots.len() > 2 {
        slots.pop_front();
    }
    Ok(Some(source))
}
pub(super) fn weld(root: &Path, entry: &TileEntry, mesh: &mut Mesh) -> Result<usize, String> {
    if coordinate(&entry.key).is_none() {
        return Ok(0);
    }
    if let Some(source) = source(root)? {
        source.weld(entry, mesh)
    } else {
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_welding_is_deterministic_and_preserves_interior() {
        let entry = |x, point: Vertex| TileEntry {
            key: format!("batch-{x}-0-0"),
            file: format!("{x}.z"),
            bounds: [point[0], point[1], point[2], point[0], point[1], point[2]],
            vertices: 2,
            indices: 0,
            cell_metres: 1.,
        };
        let va = [160.1, 20.2, 20.3, 0., 1., 0.];
        let vb = [160.8, 20.6, 20.7, 0., 0.8, 0.6];
        let a = entry(0, va);
        let b = entry(1, vb);
        let mesh = |v: Vertex, interior: Vertex| Mesh {
            signature: "original".into(),
            original_indices: 0,
            vertices: [v, interior]
                .into_iter()
                .flatten()
                .flat_map(f32::to_ne_bytes)
                .collect(),
            indices: vec![],
            count: 0,
            bounds: a.bounds,
        };
        let interior = [80., 80., 80., 0., 1., 0.];
        let mut ma = mesh(va, interior);
        let mut mb = mesh(vb, interior);
        let source = Source {
            root: PathBuf::new(),
            origin: [0.; 3],
            stride: 160.,
            entries: BTreeMap::from([([0, 0, 0], a.clone()), ([1, 0, 0], b.clone())]),
            cache: Mutex::new(Cache::default()),
        };
        source
            .cache
            .lock()
            .unwrap()
            .put(&a.key, source.boundary(&a, &ma));
        source
            .cache
            .lock()
            .unwrap()
            .put(&b.key, source.boundary(&b, &mb));
        assert_eq!(source.weld(&a, &mut ma).unwrap(), 1);
        assert_eq!(source.weld(&b, &mut mb).unwrap(), 1);
        assert_eq!(&ma.vertices[..24], &mb.vertices[..24]);
        assert_eq!(vertex(&ma.vertices[24..]), interior);
        assert_eq!(ma.signature, "original");
    }

    /// Exercise the actual independently simplified sections without changing imports.
    #[test]
    #[ignore = "requires a local Full Mesh import in ATLAS_SEAM_DATA"]
    fn imported_neighbours_share_boundary_positions() {
        let root = PathBuf::from(std::env::var_os("ATLAS_SEAM_DATA").unwrap());
        let source = source(&root).unwrap().unwrap();
        let a = source.entries.get(&[13, 18, 13]).unwrap();
        let b = source.entries.get(&[14, 18, 13]).unwrap();
        let mut ma = read_mesh(&root.join("mesh3d").join(&a.file)).unwrap();
        let mut mb = read_mesh(&root.join("mesh3d").join(&b.file)).unwrap();
        let original_a = source.boundary(a, &ma);
        let original_b = source.boundary(b, &mb);
        let shared: Vec<_> = original_a
            .keys()
            .filter(|k| original_b.contains_key(*k))
            .copied()
            .collect();
        assert!(shared.len() > 100);
        let gap = |a: Vertex, b: Vertex| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
        let before = shared
            .iter()
            .map(|k| gap(original_a[k], original_b[k]))
            .fold(0f32, f32::max);
        let signatures = (ma.signature.clone(), mb.signature.clone());
        let lengths = (
            ma.vertices.len(),
            ma.indices.len(),
            mb.vertices.len(),
            mb.indices.len(),
        );
        source.weld(a, &mut ma).unwrap();
        source.weld(b, &mut mb).unwrap();
        let corrected_a = source.boundary(a, &ma);
        let corrected_b = source.boundary(b, &mb);
        let after = shared
            .iter()
            .map(|k| gap(corrected_a[k], corrected_b[k]))
            .fold(0f32, f32::max);
        eprintln!(
            "{} shared cells: maximum crack {before:.6} m -> {after:.6} m",
            shared.len()
        );
        assert!(before > 0.5);
        assert!(after < 0.00001);
        for k in shared {
            assert_eq!(corrected_a[&k], corrected_b[&k]);
        }
        assert_eq!(signatures, (ma.signature, mb.signature));
        assert_eq!(
            lengths,
            (
                ma.vertices.len(),
                ma.indices.len(),
                mb.vertices.len(),
                mb.indices.len()
            )
        );
    }
}
