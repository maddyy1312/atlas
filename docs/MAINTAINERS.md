# Maintainer guide

This guide describes how Atlas is divided up and the contracts that keep imported game data, personal state, and the map working together. Start with the relevant module before tracing a feature across the whole application.

## Application structure

- `src/main.rs` owns the eframe application, top-level tabs, and the map interaction loop. `Atlas` is the map screen and holds temporary UI state such as the selected objects, map center, zoom, and custom pins. `DistributionApp` owns each tab and routes global actions, including save-location navigation.
- `src/maps.rs`, `src/overlays.rs`, `src/identifiers.rs`, and `src/filters.rs` provide map geometry and the map's extracted object data. `src/lib.rs` and `src/assets.rs` validate and load the imported map cache. Map data is cached globally for a session; replacing it requires the restart flow in Game data.
- `src/encyclopedia.rs`, `src/crafting.rs`, `src/events.rs`, and `src/saves.rs` each own one non-map screen. Keep screen-specific selection and search state inside that screen. Shared save state is passed as an `Arc<serde_json::Value>` snapshot; screens must not independently reread the save folder.
- `src/crafting_model.rs` builds the recipe graph and material plan. It is intentionally separate from egui rendering so recipe expansion, quantity arithmetic, and checklist completion can be reasoned about independently.
- `src/audio.rs` reads only the locally imported audio index and files. It guards media paths before opening files and owns playback state.
- `src/data_manager.rs` presents import/delete actions. `distribution/data-sections.json` is the authored catalog of independently replaceable datasets. Keep that catalog consistent with `importer/data_sections.py`, which resolves dataset ownership, prerequisites, and files for the importer.
- `src/setup.rs` starts imports and locates app resources and the local Python runtime. Import the user's game into the application data directory; do not treat a working-tree fixture as an installed cache.
- `importer/import_game.py` coordinates extraction, validation, and publication. Its extractors under `tools/` read local game files and write generated datasets. Publication is staged so a failed import does not replace the last valid data.
- `distribution/package_release.py` bundles the application and authored tools, then audits the package for game assets. `distribution/tests/` tests the packaging rules.

## Save reader

The save feature has two layers:

1. `tools/read_save.py` reads the game slot's `gameinfo.json`, `scene-objects.bin`, and `global-objects.bin`. It parses only the protobuf fields whose schemas were confirmed from the game's managed code. Unknown components are skipped as length-delimited records; their data is not guessed or executed.
2. `src/saves.rs` launches that reader on a worker thread, receives a JSON snapshot, and renders it. The reader source is embedded into the binary with `include_str!`, so the user does not need a separate script file. `DistributionApp::update` polls the worker and shares the last successful snapshot with the encyclopedia and event screens.

The binary format uses protobuf wire types and length-prefixed object records. Keep parsing bounded: the reader limits input sizes, field counts, component counts, and object counts. It checks the selected save's supported format versions and rechecks file metadata and hashes after reading. A refresh failure leaves the last successful in-memory snapshot available and reports the error. Never write to a save folder or include a real save in a test fixture, release, or source archive.

The snapshot currently covers player condition and position, lifepod position, encyclopedia and PDA records, saved technology additions, scanner progress, story goals, and queued/scheduled radio messages. Saved world time is used only to compare scheduled goal time to the clock captured in that same snapshot. Cached cells are not evidence that a player visited a location. Default blueprints are not stored in the player's `known_tech` list, so that list is explicitly presented as additional saved unlocks. Player inventory and equipment, cached/scene storage, vehicles, constructed objects and possible slots are decoded where their saved identifiers and relationships are available. `inventory_status` distinguishes available, partial and unknown contents.

When extending save coverage, first confirm the field definitions and serialization path in the matching game assembly. Add a small parser function for the specific message, document how the resulting state should be interpreted, and keep the output JSON stable unless the Rust consumer is updated in the same change. Avoid interpreting an absent field as a negative game fact: it may simply not be serialized.

## Imported data and personal state

Imported game-derived files live under the user's application data directory (`data/`). Personal settings and crafting selections live alongside that directory, not inside an imported dataset. The Game data manager removes or replaces only files owned by the selected catalog section. If a new generated file is added, update all of these places:

1. the relevant extractor and its validation;
2. `distribution/data-sections.json` and `importer/data_sections.py` ownership;
3. full import publication and section import behavior in `importer/import_game.py`;
4. release audit exclusions in `distribution/package_release.py` if the file contains game-derived data;
5. documentation for the import/delete behavior.

Keep game-derived content out of GitHub. The packager's audit is a final guard, not a substitute for checking what an extractor writes.

## Making changes safely

Trace a user action from its screen into the model or importer, then check the state owner and data lifecycle before editing. Prefer adding a small named helper when parsing, validation, coordinate conversion, or ownership rules need explanation. Comment on why a rule exists or what evidence supports it; avoid comments that only repeat the next line of code. Keep the map independent of other tabs so the app can start when no map dataset is installed.

The root `README.md` documents build, import, and packaging workflows. `importer/README.md` documents extraction setup. For details of a binary extractor, document its input, output, coordinate convention, and failure conditions next to that tool.

## Saved world contracts

`read_save.py` parses serial and legacy cell data as single object trees. Waiter data is a sequence of trees without an outer length prefix, as written by `EntityCell.SerializeWaiterDataAsync`. Do not feed the full waiter buffer to the single-tree parser. `forest()` checks every tree; malformed groups increment coverage counters with bounded warning examples.

Resolve coordinates by applying local TRS transformations from the object through every ancestor. A missing parent, cycle, excessive depth or non-finite result means the position is unresolved, not a root at local coordinates. Inventory ownership does not depend on the position resolving: collect all objects first, then walk pickupable parent chains to containers/vehicles. Stored items are not plotted as separate world objects.

`category` identifies where a marker came from; `object_kind` identifies semantic controls such as Storage or Vehicle. For a cached marker both its loaded-type checkbox and semantic category control must allow it. Snapshot indexes/layers/colors are rebuilt on snapshot replacement. Name-format changes invalidate presentation caches too; ordinary UI frames must not scan the prefab catalog per saved object.

Coverage and inventory status must be preserved when changing extraction or UI code. Zero contents with unknown status is not proof of an empty container. Save reads bound both ZIP and inner CMP/zlib expansion, then recheck the input file set, metadata and hashes before returning a snapshot. Python workers never write game files.

Condition checks in `saves.rs` recognize the exact predicate wording emitted by our event extractor. Unknown text is never treated as a failed predicate. If the extractor changes that wording or adds a structured predicate format, update evaluation and regression tests together.


## Reference and world-feature extraction

`extract_encyclopedia_prefabs.py` joins `EntTechData` to `prefabs.db`, resolves typed components or native prefab roots when generated TechTags are unreadable, and retains gameplay component defaults. Optional model extraction resolves renderer mesh pointers in serialized-file scope, follows Addressables dependency buckets, and asks SchemaProbe's `--asset-references` mode for the external file table. AssetStudio is loaded from the downloaded tool directory via reflection; it is not bundled into SchemaProbe. Static models use `ATLAS3D1`. Unresolved pointers are not joined by coincidental path IDs. Parsed prefab checkpoints are tied to tool source and input bundle identities.

`extract_encyclopedia_details.py` joins these records to PDA entries, scanner tables, default/analysis/compound technology unlocks, recipes, story effects and literal encyclopedia grants discovered by Cecil. Defaults are distinct from runtime rules; Warper melee uses its evaluated attack curve, while spawner settings remain separately labelled. Base integrity uses named cell/face tables and the game's depth expression, not a fabricated universal per-part total. `encyclopedia-models.json` preserves media choices across statistics-only updates. Deleting models clears those references atomically. `validate_reference_data` checks paths, binary bounds/counts and indices before activation.

`extract_world_features.py` places prefab-local arch and collider geometry through serialized world-instance transforms. `PrecursorTeleporter.warpToPos` is the direct destination. Destination-only markers do not imply a reverse link. Brine bounds distinguish acid triggers from non-acidic atmosphere volumes. Optional `world-features.json` is validated by the cache loader; old imports remain usable.

The 3D viewer filters its element buffer on layer changes. The surface keeps its full submerged shell, while enclosed cave floor/ceiling intervals determine cave membership; a 12-metre tolerance accommodates the 8-metre optimized viewing mesh. Vertical range and manual cuts are shader constraints. Borders never substitute sea level for missing terrain heights. `ModelPreview` shares the renderer while owning a separate camera and GPU resources. Reference extraction tests use synthetic data; real game fixtures stay outside this repository.


### Shared model/texture import batches

`tools/model_bundle_cache.py` partitions Addressables bundles into deterministic
batches (24 files / 32 MiB compressed, two workers). Info exports select hierarchy,
material and gameplay PathIDs before dumping; mesh and texture byte-array dumps
are avoided. Virtual indexes retain serialized-source identity alongside PathIDs.
The model builder preserves OBJ winding/UV handling and produces the same geometry
as the per-prefab path. `model_bundle_cache.VERSION` and the explicit prefab-format token
must be bumped when an incompatible output format changes; comment-only edits do
not invalidate completed imports. Batches checkpoint only after all exports and
external-reference tables succeed. Partial model resumes retain the original batch
partition to reuse completed batches.

Texture imports collect bindings first (one batched recovery for legacy models),
then export only required Texture2D IDs across the union of dependencies. Texture
lookups prefer the serialized source and reject ambiguous numeric IDs. Independent
texture refreshes never write imported model binaries.

Addon activation links unchanged files into its staging directory and copies the
manifest. Every replaced owned path must be unlinked before writing. Never edit an
unchanged linked file in place. Manifest hashes are reused only for unchanged source
inodes, and validation reads only the datasets affected by the addon. This avoids
copying and revalidating terrain when replacing encyclopedia media.

Successful imports retain reusable model/texture batches and parsed model outputs under `data.import-work`; other work is removed unless `--keep-work` is set. Statistics and model checkpoints have separate directories so refreshing statistics does not invalidate model checkpoints. Source fingerprints still invalidate caches on game changes.

### Terrain reuse and concurrency

`importer/terrain_cache.py` owns the bounded local result cache. Restore verifies
all files before copying them into the private build directory; never hard-link
mutable build outputs back to this cache. `cleanup_import_work` preserves the
cache after successful imports. Update its key/version when changing terrain
semantics or new input dependencies. Failed cache writes are optional failures.

Full mesher workers run in separate processes because the selected game's mesher
can use static state. Strided source partitions are consumed in round-robin order
to recover the original sorted sequence. Each worker waits for an acknowledgement,
which bounds temporary geometry and permits safe cancellation. Native processors
share `tools/terrain_mesh_io.h` for bounded binary reads and OBJ numeric parsing.
