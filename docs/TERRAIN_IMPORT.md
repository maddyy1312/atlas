# Terrain sources

Atlas keeps two independent import choices:

* **Scanner mesh (Mini2)** exports the game's stored scanner-map meshes. This remains the default and the faster option.
* **Full-resolution terrain** reads the installed world's original one-metre terrain octrees and asks the selected game's managed `VoxelandChunk.BuildMesh` routine to build LOD0 geometry. No downloaded map or reconstructed biome height estimate is used.

The **Terrain import detail** control determines the final two-dimensional map grid (4, 2 or 1 metres per pixel). It is independent of the source mesh choice. Full terrain may therefore be sampled onto a smaller grid to reduce map memory.

## Full terrain pipeline

`importer/TerrainProbe` is an authored adapter, built against game assemblies with copying disabled. At import time it resolves those assemblies from the selected game. The release contains only the adapter DLL and its runtime metadata; Unity and game DLLs remain in the user's installation. The adapter does not create Unity objects, start the game, load a player save, or change the installation.

The currently supported world layout is version 4 compact octrees, 128 × 100 × 128 roots of 32 metres, grouped into batches of 5 × 5 × 5. Each density leaf stores its original type, near-surface density and child offset. Root iteration is Z first, then Y, then X. Nonzero density determines solidity at 126; zero density uses the block type. Invalid versions, dimensions, lengths and reachable child offsets fail the import rather than falling back silently.

Each meshed root includes a three-voxel neighbour halo, including adjoining batches, so the game's density positioning and relaxation can work across root boundaries. The adapter uses the game's high-resolution face subdivision, density intersection, vertex welding, relaxation and normal calculations. It disables grass generation and supplies neutral material metadata because materials do not change these terrain vertex positions. The shipped scene uses density surface value 0 and non-blocky geometry, as used by this adapter.

The mesher writes world-coordinate `ATLASM01` triangle batches. Up to four isolated mesher processes work ahead, each retaining at most one batch. `tools/extract_full_terrain.py` sends batches to the native rasterizers and viewing-mesh builder in the original sorted source order. A worker proceeds only after every consumer acknowledges its previous file. This overlaps meshing and processing without changing floating-point sums or vertex/triangle ordering. Temporary geometry is bounded by the worker count. All children stop before cleanup on failure or cancellation. `--terrain-workers 1` selects serial operation; the importer accepts one to eight workers and defaults to at most four.

The same triangle projections produce surface/island depth, major cave floors, and enclosed floor/ceiling intervals. Existing small-cave processing then runs normally. Map grid metadata and biome labels are staged with those rasters, and validation must pass before cache replacement. A failed import retains the active cache. Mini2 uses its existing export path and never requires the full-terrain adapter.

## Boundaries of the extracted mesh

Full terrain means the terrain's LOD0 geometry, not every rendered object. Separate rocks, structures, flora, wrecks and the Aurora are prefab meshes and do not become terrain in this step. A two-dimensional surface map still shows the highest terrain intersection; cave views use their own floor/ceiling data. Player terrain edits and built bases are not part of the installed world's unmodified octrees.

The adapter uses 32-metre work chunks with the game's overlap rules; the game may choose different runtime streaming chunk sizes and mesh simplification depending on graphics settings. This extraction retains unsimplified LOD0 terrain and does not claim to reproduce a particular frame's material rendering or LOD transitions.

## Validation

`tools/test_atlasmesh.py` checks binary parsing, world coordinate projection, cave classification, malformed streams and streaming acknowledgments. `tools/test_full_terrain.py` checks the one-batch protocol, error cleanup and, when local game fixtures are explicitly supplied, an analytic plane built by the original game mesher. The analytic fixture checks every output vertex height and upward normal. `importer/tests/test_terrain_source.py` verifies that the two import choices keep separate extraction paths and that a missing full helper produces an explicit error.

Game-derived investigation outputs and geometry belong outside the distribution source tree and are never package inputs.

## Interactive 3D cache

`tools/build_view_mesh.cpp` consumes the same world-space triangle batches as the 2D rasterizers, or original Mini2 OBJ exports with their documented coordinate conversion. It clusters vertices into 8m cells, averages positions/normals, removes collapsed and duplicate faces across all source meshes, corrects winding after cell positions settle, and writes a compact indexed `mesh3d/terrain.bin` plus `index.json`. Storage and triangle budgets fail explicitly. This is an optimized viewing mesh, not the unsimplified source export.

`ATLAS3D1` contains an 8-byte magic, two little-endian uint32 counts (vertices and indices), six float32 world bounds, six float32 values per vertex (XYZ and normal XYZ), then uint32 triangle indices. The importer validates lengths, bounds, finite values, references and index metadata before activation. Rust validates the mesh again during asynchronous loading. Source streams remain temporary; the indexed viewing cache remains local in the user's data directory.

The 3D-only import avoids resizing or replacing 2D maps. Importing all terrain updates both datasets atomically. GPU resources are created on the graphics thread, uploaded once, and drawn through an egui glow callback with a private colour/depth framebuffer. An orbit camera supplies a perspective view; panning and zooming operate in world coordinates. The height cut is a fragment clipping plane. A separate camera-facing cylindrical opening clips only the terrain between the camera and cave focus; cave-interval occupancy disables it inside enclosed space. Occupancy uses the imported interval raster (including shallow-cave ceilings), so its precision follows the chosen raster quality. This is not game collision simulation. The first-person camera has its own position; mouse look and movement preserve the orbit target when switching modes. Shared map panels stay owned by `Atlas`; GPU depth-tested point/line buffers consume its current selections. Picking reads one depth sample to reject hidden markers and unprojects terrain hits for inspection and pin placement. Biome colours are computed once from the imported surface and underground biome fields and uploaded as a vertex attribute. The loader also removes duplicate faces from older caches, without rewriting imported data. GPU resources are released on reload and exit. Camera and parsing tests live in `src/map3d.rs`; native geometry tests live in `tools/test_view_mesh.py`.

## Import speed and local reuse

Mini2 readers parse ASCII numeric fields directly rather than creating a stream
and token strings for each OBJ line. Full terrain readers use bounded binary
blocks rather than one I/O call per triangle. The viewing-mesh builder uses flat
cell/face lookup tables, preserving insertion IDs and the original accumulation
order. Mini2 depth, cave and viewing-mesh processors run concurrently. The managed
mesher writes each eight-triangle face in one buffered operation.

Completed terrain results are retained under
`data.import-work/build/work/terrain-cache/`, with at most two variants. Cache keys
include source files and timestamps, processor contents, exporter/mesher identity,
quality, geometry origin, cave slots and labels. Every restored file is checked
against its size and SHA-256 before being copied into staging. Quality/source or
input changes invalidate reuse. Cached and active files do not share writable
inodes. An optional cache-write failure does not fail an otherwise valid import.
Deleting that private cache forces a fresh import and frees its disk space.

Local checks on the inspected installation (timings vary by machine):

| Workload | Before | Optimized |
| --- | ---: | ---: |
| Mini2 viewing-mesh processing, 6,016 meshes | 23.81 s | 10.54 s |
| Mini2 depth rasterization | 31.63 s | 9.56 s |
| Mini2 cave rasterization | 28.97 s | 7.56 s |
| Full LOD0 pipeline sample, 27 batches / 5,155,832 triangles | 4.38 s | 2.33 s |

All generated binary outputs and processing statistics were byte-identical for
those comparisons. The full-resolution figure covers the stated sample, not an
entire-world timing. A complete new Mini2 terrain import, including export,
processing, cave grouping, validation and activation, took 32.40 seconds; its next
validated cached import took 3.68 seconds. The individual processor timings above
are sequential measurements; the actual import runs those processors together.
