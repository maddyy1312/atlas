*This is AI slop but it works pretty well*

# Atlas

A Subnautica companion with four tools: an interactive world map, PDA encyclopedia, crafting calculator, and radio/story-event reference. All game data is imported locally from your own installation.

Atlas creates its maps from **your installed copy of Subnautica**. The download contains no game assets or pre-extracted map data. An internet connection is needed for initial tool setup; after a successful import, the atlas works offline.

## Get started

1. Extract the complete release archive. On macOS, open **Atlas.app**; on Windows, open **Atlas.exe**; on Linux, run **Atlas**. Keep the executable and its resources folder together.
2. Choose your Subnautica installation using **Browse…**, or paste its path. You can select the installation folder, `Subnautica_Data`, or `Subnautica.app`.
3. Leave **Download missing extraction tools** enabled and choose **Import game data**.
4. Wait for the import to finish. Atlas opens automatically when its data is ready. Later launches open the saved atlas directly.

Initial import can take several minutes and needs several gigabytes of free disk space. The game files are read only. You can cancel and retry; an incomplete import does not replace a previously completed atlas.

Download the ZIP for your platform from [GitHub Releases](https://github.com/maddyy1312/atlas/releases): macOS Apple Silicon (`osx-arm64`), macOS Intel (`osx-x64`), Linux x64, or Windows x64. Extract the entire archive. Packages are unsigned; macOS builds use an ad-hoc signature. Release maintainers can sign and notarize with their own certificates. Linux requires OpenGL, ALSA, and X11 or Wayland runtime libraries. This repository is private, so downloads require repository access.

## Explore

Use the **Map**, **Encyclopedia**, **Crafting**, **Events**, **Game data**, **Saves**, and **Settings** tabs at the top to switch screens. Reading text is larger by default; adjust **Text size** on the **Settings** page. Your preferred size is saved locally. The encyclopedia uses the game's nested categories; select an entry to read it and open its image for a larger view. Search finds entries without changing their category structure.

Existing imports made before encyclopedia support remain usable. Open **Encyclopedia**, choose **Import encyclopedia**, and select the installed game. This adds the encyclopedia without rebuilding the map or changing pins and visited state. New full imports populate the standard screens automatically. The Crafting and Events tabs each offer their own import button for existing installations, preserving map data and exploration state.

- Use **Biomes** for the main regions, or **Small Caves** for named cave regions and height slices.
- Search and select objects or entire categories. Type filters can be combined; no filters selected means all types are shown.
- Click a biome to inspect its contents. Enable overlays for landmarks, hazards, paths and other world information.
- Place personal markers and mark locations as visited. These are saved locally between sessions.

Slot markers show possible spawn positions, rather than guaranteed occupants. Atlas reads the installed base game's world data; it does not simulate your save, modded spawns, or the current state of the Aurora.

Existing imports can use **Import item icons** in Crafting and **Import audio** in Events to refresh those tabs without rebuilding terrain. If audio was imported with an earlier version and starts late, use **Refresh events** once to regenerate it. Audio is decoded locally using the selected game’s FMOD library; no game media or audio library is included in releases. Import using a game installation for the same operating system and CPU as Atlas. On macOS, a copied Data folder can reuse the native audio library from a local Steam installation with an identical FMOD binding; otherwise select the complete installed app.

## Crafting and events

**Crafting** provides a searchable item list and category browser. Select several items with individual quantities, then switch between the material hierarchy and leveled crafting-step list. Both checklists share completion state; checking an item also checks its ingredients. Recipe output quantities are respected, including extra output from partial batches. Item icons are extracted from the game’s Items atlas. Your plan is saved in `crafting.json` in Atlas's application-support folder.

**Events** lists radio transcripts, Sea Emperor contacts, Sunbeam and Aurora sequences, blueprint unlocks and other story goals. Search messages, conditions and effects, or browse the collapsible categories. Details come from localization, serialized fields and extracted code. Play imported voice, event sounds and associated music using Play/Pause, seek, volume and Stop. Playback stops when changing entries or leaving Events. This is a spoiler-filled reference.

## Game data manager

Use **Game data** to see storage usage and import, replace or delete an entire section or an individual dataset. Recipes and icons, encyclopedia entries and images, and event entries and audio have separate controls. Map controls include objects/biomes, terrain and cave depth, item properties, sites, and individual overlays. Import parent entries before their images/audio/icons. Map data changes require restarting Atlas; the manager provides a restart button. Missing map datasets do not prevent using the other tabs.

Deletion asks for confirmation and removes generated data only. Saved crafting plans, pins and checklists are kept. Replacements and deletions activate atomically; a failed operation retains the previous data. Material-plan rows use text and checkboxes; item icons appear in the item selector.

## Requirements and troubleshooting

The importer currently supports the original game's managed Unity/Addressables layout, including `Assembly-CSharp.dll`, `prefabs.db`, `resources.assets` and `Standalone*` bundles. Below Zero and other layouts are not supported.

Release packages include Python, terrain processors and the assembly-reading helper. Setup downloads a verified AssetStudioMod CLI archive, a private .NET runtime if needed, and Python dependencies into Atlas's own tool folder. No global SDK or ILSpy desktop installation is needed. Advanced users can disable downloads and supply existing compatible tools under **Tool locations**; AssetStudio must be the portable net8 CLI with its native dependencies.

If setup fails, expand **Import log** and check the displayed error. Confirm that you selected the installed game rather than its save folder, have enough free space, and can access the tool download hosts. Close older running copies before opening an updated release and retrying the import.

Choose **Settings → Game data storage → Choose folder… → Use folder and restart** to select where imported datasets are stored. Select an empty folder for new imports, or an existing Atlas data folder containing `manifest.json`. Atlas restarts to reopen its cache, and storage changes are unavailable while imports are running or queued. Existing files are not moved or deleted: to relocate them, copy the contents of the current imported data folder into your new folder before selecting it. All dataset imports, map profiles, deletion controls, and save-data lookups use the selected location.

The current imported-data path also appears in setup. By default it is the `data` subfolder beneath the stable application folder `Subnautica Atlas Distribution`:

- macOS: `~/Library/Application Support/Subnautica Atlas Distribution`
- Windows: `%LOCALAPPDATA%\Subnautica Atlas Distribution`
- Linux: `$XDG_DATA_HOME/Subnautica Atlas Distribution`, or `~/.local/share/Subnautica Atlas Distribution`

The application folder holds preferences, the saved storage location (`storage.json`), downloaded tools, pins and visited state. Imported game content stays in the selected data folder; import staging work is created beside it. Keep it private; share the release archive rather than your generated data folder. See [third-party notices](distribution/THIRD_PARTY_NOTICES.md) for extraction-tool licenses and provenance.

## Build from source

Install stable Rust and a C++17 compiler. Keep this project in its `atlas-distribution` folder.

- **Windows x64:** install Visual Studio Build Tools with Desktop development with C++ and the Windows SDK. Use Rust's MSVC toolchain and run commands from Developer PowerShell so `cl.exe` and `rc.exe` are available.
- **Linux:** install the system development packages needed by eframe/winit. On Debian/Ubuntu: `build-essential pkg-config libx11-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev libasound2-dev`.
- **macOS:** install Xcode Command Line Tools.

```sh
cargo build --release --locked
```

The binary is `target/release/subnautica-atlas-distribution` (`.exe` on Windows). Its window title is **Atlas**. The internal executable and storage names stay stable across releases.

## Package a release

The build machine also needs Python 3.11+ and a .NET SDK capable of targeting .NET 8. Obtain AssetStudioMod CLI v0.19.0 from its official release and retain its full directory. Publish the helper, replacing the Mono.Cecil path below:

```sh
dotnet publish importer/SchemaProbe/SchemaProbe.csproj -c Release -o importer/SchemaProbe/published -p:MonoCecilPath=/absolute/path/to/AssetStudio/Mono.Cecil.dll
python3 distribution/package_release.py --game-managed "/path/to/Subnautica/Managed"
```

On Windows, use `python` instead of `python3` and quote the full `-p:MonoCecilPath=...` argument if it contains spaces. Previously published helpers can be supplied with `--schema-probe-dir PATH` and `--terrain-probe-dir PATH`. TerrainProbe is built against the selected game’s managed assemblies with copying disabled. Only its own DLL and runtime metadata enter the release; no game assemblies are bundled. End users need the runtime, not a .NET SDK.

The packager bundles the icon and pinned Python runtime, compiles terrain helpers, gathers dependency licenses, and audits for game data. It writes `Atlas-<platform>.zip`, `Atlas-source.zip` and `release-audit.json` to `outputs/`. The macOS app is named **Atlas.app**. `--binary PATH` selects another release binary; `--no-bundle-python` creates a developer package requiring Python 3.10–3.13 on PATH.

Build and test separately on each OS and CPU. The scripts cover macOS ARM64/x64, Linux ARM64/x64 and Windows x64. Windows ARM64 needs the x64 build under emulation or separately built extraction dependencies. Only macOS Apple Silicon has been tested for this release.

## Development checks

```sh
cargo test --locked
python3 -m unittest discover -s importer/tests
python3 -m unittest discover -s distribution/tests
```

To run the full map integration tests, set `ATLAS_TEST_DATA` to a completed local import and add `--features game-data-tests` to the Rust test command. No game fixtures are included in the source archive.

## Repository contents

This repository contains application source, authored extraction tools, the original Atlas icon, and third-party tool notices. Build outputs (`target/`), release archives (`outputs/`), .NET publish outputs, private tool environments, and imported game data are excluded by `.gitignore`. Keep the ignore rules when creating the GitHub repository. Distribute packaged apps through release downloads rather than committing binaries or generated game data.

## Save game integration

Open **Saves**, choose a Subnautica slot folder containing `gameinfo.json`, then use **Load / Refresh** after saving in-game. The folder is read in place; Atlas never edits it. Snapshots stay in memory and **Unload** clears the loaded snapshot. Switching tabs preserves it for the current Atlas session.

The Saves screen shows play time and saved progress. Player condition and object inventories appear in Object Data on the map. Discovered encyclopedia entries, PDA recordings, scanner progress, additional unlocked technology, completed goals, queued radio messages and scheduled goals remain searchable in Saves. **Show on map** centers the map at a saved location and uses the existing location marker. Encyclopedia and event details display status from the loaded save. Refresh errors keep the previous snapshot visible and label it accordingly.

This reader supports the game's protobuf save version 13 and validates scene/player versions. Unsupported, truncated or changing saves produce an error. Refresh after the game finishes saving. Scheduled times are relative to the saved world clock, rather than a live countdown. Saved technology additions exclude default unlocks, so an empty list does not mean no blueprints are available. IDs are shown where no localized save label exists. The map can display player and lifepod markers, saved constructed parts, storage, vehicles and time capsules when their saved prefab data identifies them. Clicking a saved marker opens its inventory when the save contains it. Slot locations are read from supported cached-cell records; some streamed records are skipped when they use an unknown format. These save markers are separate from discovered/visited map placements.

The save reader uses the packaged Python runtime (or Python on PATH for development). To run its tests, use `python3 -m unittest discover -s tools -p test_read_save.py`. Set `ATLAS_TEST_SAVE` to a local slot folder to include the optional read-only integration check. Player saves must never be committed or bundled.

## Maintaining Atlas

See [the maintainer guide](docs/MAINTAINERS.md) for the application/module map, save-reader format assumptions, data ownership rules, and guidance for extending imports safely.

### Save reader coverage and developer fixtures

The snapshot includes a coverage summary. The map toolbar shows the selected save, refresh state, and partial-read status; **Save details** lists skipped records and unresolved coordinates. Scene and cached object trees share one ownership pass, so cached storage contents are assigned to their containers. Unknown contents are labelled explicitly. Unresolved parent transforms are omitted from the map instead of treating local coordinates as world coordinates.

Loaded types remain unchecked by default. Category controls also apply to cached vehicles, storage and base parts. Saved markers follow the current layer and vertical range; **Player / vehicles across layers** optionally keeps those locators visible across layers while retaining the vertical range. TechType name changes update the loaded list without another save read.

Event prerequisites show **Met**, **Unmet**, or **Unknown**. Explicit completed-goal predicates can be checked against a save. Conditions requiring unavailable history, such as biome dwell time, remain Unknown. Remaining times use the saved clock.

Run all extractor/save-reader tests with `python3 -m unittest discover -s tools`. Generated-data tests accept `ATLAS_TEST_DATA`; tests needing private extraction evidence accept `ATLAS_TEST_EVIDENCE`. Missing optional fixtures are reported as skipped, not missing-file errors. Keep these fixtures outside the repository and use data/evidence from the same game import.

### Terrain import detail

When importing all game data, the Map section, or **Terrain mesh and cave depth**,
choose **Terrain import detail**: Standard is 1024 × 1024 (4 m per pixel), High
is 2048 × 2048 (2 m), and Ultra is 4096 × 4096 (1 m). High is the default for new
imports. Existing data stays unchanged until reimported. To upgrade it, use
**Game data → Terrain mesh and cave depth → Replace…**, choose the detail,
then restart Atlas when requested. Ultra has sixteen times Standard's raster
samples and can use several gigabytes of memory during import and display.

The default Scanner mesh source rasterizes the selected game's `WorldMeshes/Mini2` triangles.
Full-resolution terrain instead reconstructs geometry from the original voxel data.
Grid detail determines raster sampling independently of the source geometry. Cave interval rasters
and biome lookup dimensions change together in the staged import, and the last
active cache is retained if extraction or validation fails. The importer CLI
accepts `--terrain-resolution 1024`, `2048`, or `4096`.

### Full-resolution terrain

Choose **Terrain source → Full-resolution terrain** when importing the Map or Terrain section. This reconstructs terrain from the game’s full voxel data rather than its reduced scanner meshes. **Scanner mesh (Mini2)** remains the default. **Terrain import detail** independently controls the output map grid resolution; increasing the grid alone does not add mesh detail. Full terrain takes longer to import. Temporary meshes are processed one batch at a time and removed immediately; the full mesh export is not retained.

Release builders can prepublish the helper with:

```sh
dotnet publish importer/TerrainProbe/TerrainProbe.csproj -c Release -o /path/to/terrain-probe "-p:GameManaged=/path/to/Subnautica/Managed"
python3 distribution/package_release.py --terrain-probe-dir /path/to/terrain-probe --schema-probe-dir /path/to/schema-probe
```

The app loads required game assemblies locally from the installation selected for import. Older packages without TerrainProbe can continue importing Mini2; full terrain requires the complete updated application. See [Terrain import internals](docs/TERRAIN_IMPORT.md) for the pipeline, validation and geometry boundaries.

### 3D Map

The **3D Map** tab displays an optimized indexed mesh made from the actual extracted terrain triangles, including underground surfaces. Drag to orbit, right-drag or Shift-drag to pan, and scroll to zoom. Select **First person** for a camera that moves with WASD, Space (up) and C (down); hold left mouse to look around, and Shift to move faster. Scrolling never zooms in this mode. **Reset view** fits the terrain; **Top view** changes orientation.

Both map tabs share the Explore and Information panels, object selections, type filters, saves, marker size and overlay settings. Markers are depth tested against terrain and can be clicked for Object Data. Place custom markers on the terrain using the shared Markers controls. Ctrl-click (Command-click on macOS) focuses the orbit camera at a terrain point.

Choose a main cave layer or Small Caves in the shared Map layer panel. **Focus selected cave** finds a point in the selected cave. **Cave opening** opens a view-facing section of wall/ceiling around that point; moving around changes the opening direction. Cutting stops automatically when the camera lies inside an imported cave interval. **Width (m)** controls its width; **Height cut** is available separately. Biome map toggles the game-derived terrain colours; Terrain Depth toggles relief lighting. With both disabled, the view shows enabled markers and overlays.

Existing imports need **3D Map → Import 3D terrain…**, or **Game data → 3D terrain mesh → Import…**. Choose Mini2 or full-resolution terrain as its source. This dataset can be imported or deleted independently of the 2D map and loads without restarting Atlas. Future terrain imports also build it automatically.

The interactive mesh uses 8-metre vertex clustering to keep GPU memory and drawing costs bounded. It retains three-dimensional geometry rather than converting the depth map into a flat surface; small features can be simplified. Changing the layer hides unrelated terrain, including surface overburden above selected caves. Land retains above-water terrain; surface and cave views use their imported floor/ceiling fields. Objects, slots, save locations and overlays share the map controls. Separate prefabs are displayed as markers. Mesh loading happens in the background when the tab is opened. No extracted geometry is bundled with Atlas.

### Arches, brine and the expanded encyclopedia

Import **Game data → Map → Alien arch links and brine pools** to add the **Alien arches and links** and **Brine pools** overlay options. Purple arrows follow authored teleport destinations. Green boxes mark acidic brine triggers; blue boxes mark non-acidic water atmosphere volumes. These are the game’s authored bounds, rather than a traced visible-fluid surface. Select their markers for object data. Links can cross map layers.

Import **Game data → Encyclopedia → Statistics and acquisition rules** and **3D object models**, or reimport the Encyclopedia group. PDA entries keep their original categories, text and images. Additional Game reference entries cover technologies without a PDA page. Entries show extracted prefab defaults, scanner/default/story unlock routes, recipes and code-derived rules where available. Shared PDA pages offer a model selector when several technologies reference the same entry. WarperSpawner reports the mobile Warper’s actor statistics separately from its spawn-controller settings.

Models are static geometry previews with authored transforms. The separate **Model textures** import adds authored base-colour textures and material tint. Animation, game-specific shader effects, dynamically constructed base geometry and runtime simulation are outside this preview. Missing values and unsupported model references remain absent. Statistics, models and model textures can be replaced or deleted independently through Game data; all extracted content stays local.

Model textures are shown beside the PDA image. Import or replace **Game data → Encyclopedia → Model textures** without replacing geometry. Older models need a one-time UV/material binding recovery during the first texture import; subsequent texture imports reuse those bindings and exported texture caches. Deleting textures leaves models available with neutral shading.

Model and texture imports share bounded source-bundle batches and retain private
extraction checkpoints. Reimports can reuse completed work. Texture imports decode
only referenced base-colour textures; updating encyclopedia media no longer copies
the unchanged terrain cache. The first import still needs to read the game bundles.

Settings is a separate page. **Settings → Unfinished** contains **3D Map** and
**Encyclopedia Models**; both are off by default and your choices are saved locally.
Enable 3D Map to reveal its tab, or Encyclopedia Models to show the model panel
beside the PDA image. Encyclopedia navigation separates collapsible **PDA Entries**
and **Game Reference** lists; search applies to both.

### Terrain colours

In **Game data → Map → Terrain colours and textures**, import the terrain's
material palette and ground textures from your game installation. Then enable
**Terrain colours** in either map's **Map layer → Options**. The toggle is shared
between the 2D and 3D views and starts off. **Terrain Depth** controls relief
lighting; biome boundaries and markers remain available over the ground colours.

This import samples the existing viewing mesh without rebuilding terrain. You can
delete or replace terrain colours independently of the mesh. After replacing the
viewing mesh, import terrain colours again: bindings are checked against that exact
geometry. Ground textures do not include separate plants, props, water or the
game's animated lighting effects. Parts of the older scanner mesh without source
voxel data retain a neutral colour.

### Saved map imports

The initial **Set up Atlas** screen offers a checklist of map imports and optional data sections. Mini2 supports 4 m, 2 m and 1 m; Full Mesh also supports 1/2 m, 1/3 m and 1/4 m. Open **Game data → Map imports** to manage them individually. Each row has independent Mesh and Textures import, reimport, and delete actions. The global controls apply to all nine choices; importing all can require substantial time and disk space. Textures require that row's mesh. Deleting a mesh also removes its dependent textures, while deleting textures preserves geometry.

Use the **Map import** dropdown above either map to switch between imported choices and **Existing map**. Atlas remembers the selection. Switching or refreshing an independent map preserves object data, saves, plans, pins, and checklists and does not require restarting the app. Existing core datasets remain the default until a different map is selected.

Sub-metre settings retain finer smoothed surfaces from the source's 1 m voxels; they do not create new source terrain detail. Fine geometry streams in nearby tiles, while height and cave grids are capped at 1 m sampling. Mini2 retains the limitations of the game's scanner mesh. Full Mesh reconstructs the game's terrain and generally takes longer.

For local automation, the importer accepts `--map-profile mini2-1m --profile-part mesh --profile-action import` (also `reimport` and `delete`). Use profile `all` for global actions, part `textures` or `all` for the corresponding datasets, and `--list --output /path/to/data` for JSON status without game extraction tools. Deletes need only `--output`, the selected profile, part, and action. Saved variants live under `data/map-imports/`; these generated game files are excluded from release packages.

To bypass terrain LOD transitions, turn off **Map layer → Options → Distance-based terrain LOD**. Both maps then load every tile at the selected import’s saved detail and render without the coarse overview. Tiles appear progressively; this mode can require substantially more memory. Imports without detail tiles keep their existing mesh.

**Export Map PNG** in the map toolbar exports the whole selected layer, north up, at the finest mesh detail saved in that map import. Terrain textures are always included; Terrain Depth and Biome map follow their current toggles. Markers, labels and overlays are omitted. Choose a destination filename, then Export. Rendering and PNG writing proceed in bounded sections with progress and cancellation; existing destination files are not overwritten. Terrain textures must be imported for the selected map first.

PNG export runs in a separate background renderer. Continue using any tab while its progress bar remains at the bottom; Cancel export stops it and removes unfinished output. Layer, import and colour/depth settings are captured when export starts. Closing Atlas also stops its export.

Imports run in the background through a shared first-in, first-out queue. Press **Back** while importing to return to Atlas, then start another map or data import to queue it. The **Imports** panel shows queued/running/completed jobs, with Details, Cancel and Dismiss controls. Extraction jobs run one at a time to protect shared staging files.

Each map row in initial setup has separate **Mesh** and **Textures** checkboxes. Textures automatically select their required mesh; clearing Mesh also clears Textures. Mesh-only selections skip texture extraction.

Initial setup separates event/radio entries from optional audio and music. Audio starts unchecked and requires the complete installed game, including its native FMOD Studio library. Selecting audio checks this requirement before terrain/model extraction; entries can be imported independently and audio added later from Game data.

In **Game data → Map imports**, enable **Import in background** to queue map imports/reimports immediately using the saved game installation path. If that path is missing or invalid, Atlas opens the import form to correct it. Tabs remain available during imports, and **Back** is always shown above the form. Game Data file counts/sizes are calculated in the background and cached; **Refresh sizes** rescans external file changes.

Map import management is under **Game data → Map → Map imports**. Background jobs use a single-line status bar; Details opens job selection and logs. **Only display objects in current layer** defaults on and applies to both maps. Crafting offers **Show icons**. The 3D camera uses game-coordinate handedness so top view agrees with 2D north/east. Fixed-resolution terrain loading validates the selected source/detail and prefetches bounded chunks in a background queue; its status names that import rather than calling it Full detail.

With distance-based LOD disabled, loading prioritises visible chunks and the camera centre, and updates those priorities as the camera moves. Offscreen chunks are omitted from rendering; visible chunks draw front-to-back while sharing terrain textures. LOD transitions preserve overview coverage where detail is absent and keep buried terrain behind the ground above it. These renderer changes do not require reimporting data.

### Custom PNG exports and job estimates

**Export Map PNG** opens a configuration window. Choose an imported Mini2 or Full Mesh detail, independently of the current map import. Toggle 100 m gridlines, 20 m sub-gridlines, biome colours, yellow biome borders, terrain textures, depth shading, and a translucent Aurora fill (before or after explosion, without an outline). The currently selected map layer/cave is exported. Resolutions not yet imported are shown as unavailable. Terrain textures are required only when their export option is enabled.

The export window shows pixel dimensions, metres per pixel, and broad PNG-size/time estimates. Background exports show an approximate remaining time from observed rendering progress. Import setup and map-import management also show estimated stored size/time; running import details and the status bar show remaining time from importer progress. These are planning estimates, not guarantees: compression, hardware, cached work, tool downloads and changes between extraction phases affect them. A new import phase resets its progress-rate estimate.

The **Export Map PNG** button sits at the right end of the stats row below the map. Exports use a session queue: configure another PNG while one is running to add it to the waiting list. Each request retains its own map import, layer and appearance options. One renderer runs at a time. The export status bar shows the number waiting and **View Queue**, which provides cancellation/removal and recent results. Cancelling one job allows the next to proceed; closing Atlas cancels the active renderer and discards waiting exports. Duplicate queued output paths are rejected, and existing PNGs are never overwritten. Import and export status bars use the same single-line layout with progress, details and remaining time on the left and action buttons on the right.

### Aurora display

The **Aurora** overlay uses a translucent gold fill with no outline on the 2D/3D maps and in PNG exports. **Aurora model textures** switches it to the authored ship appearance, with separate **Before explosion** and **After explosion** states. Import **Game data → Map → Aurora models and textures** first; it can be imported, replaced or deleted independently of terrain and other overlays.

The optional import resolves scene transforms, high-detail ship meshes, per-submesh UV/material bindings, and base-colour textures from the selected game installation. The 3D map draws the model in world coordinates with terrain depth occlusion. The 2D map and PNG exports use a north-up projection of the highest visible textured triangles at 0.5 m/pixel (scaled to the selected output resolution). These are static material previews: game lighting, normal maps, emissive/animated shaders, fire and particles are not simulated. Assets remain in the selected private data folder; none are bundled with Atlas.

### Alien and Degasi bases

Import **Game data → Map → Alien and Degasi base models**, then enable **Alien bases** or **Degasi bases** under **Map layer → Object Renders**. Each offers a translucent fill or **model textures**. The controls apply to 2D and 3D and follow the current layer; PNG export offers the same choices. Imports are independent of terrain and can be replaced/deleted separately. Static game geometry and source materials are used, with no bundled game assets. See [model rendering and other supported candidates](docs/MODEL_RENDERING.md) for extraction details, limitations and the assessment of future model types.

Wrecks, lifepods and static props are also available under **Object Renders**. Import **Game data → Map → Wreck, lifepod and static prop models** to enable their geometry and textures. These options work in 2D, 3D and PNG export and start disabled. Only fixed, authored placements are rendered; possible random spawn slots remain markers.

After upgrading from an older base-model import, replace **Alien and Degasi base models** once to regenerate material opacity metadata and 2D projections. Opaque texture alpha is preserved as surface data, while cutouts and transparent/additive materials use their authored render settings.

PNG exports use larger rendering blocks, a per-export material index, and a bounded prepared-mesh cache. **Fast PNG compression** trades larger files for faster lossless encoding; disable it in the export dialog for smaller files. Existing terrain imports do not need replacing for these improvements.

Alien base model format 3 removes depth/shadow masks and fake light volumes, respects authored renderer activation, retains the best available exterior LOD, and includes the containment aquarium architecture. Replace **Game data → Map → Alien and Degasi base models** after upgrading to regenerate geometry and cached 2D projections; other game-data imports can be retained.

Enable experimental **Object Renders** and **Alien Arches** independently in **Settings → Unfinished** (both default off). This reveals **Map layer → Object Renders** and the **Alien arches and links** control under **Map layer → Overlays**, respectively. Disabling a feature hides its controls and stops its active renders. The filled Aurora overlay remains under Overlays. Object lists always use categories. **Settings → Object information** independently controls TechType names, numeric IDs, prefab metadata and source paths. These preferences are shared between map views and saved between launches. Encyclopedia and Events use the same native collapsible category headers as the other screens.

## Automated GitHub releases

Pushing a `v<version>` tag builds native packages on macOS ARM64, macOS Intel, Linux x64 and Windows x64. The tag must match the version in `Cargo.toml`. GitHub publishes the release only after all four builds and package audits succeed, with ZIP downloads, SHA-256 checksums, source code and per-platform audit reports. Failed runs can be rerun from Actions; the Release Atlas workflow also accepts an existing version tag manually.

CI builds SchemaProbe from source using the checksum-pinned upstream AssetStudio archive. TerrainProbe needs the selected game's managed assemblies at compile time, so its architecture-independent authored helper is supplied through a separate `atlas-build-tools-v1` prerelease. Only `TerrainProbe.dll`, its dependencies manifest and runtime configuration are included, with no game DLLs. `distribution/build-tools.json` pins the helper archive checksum and source hashes; CI refuses stale helpers. After changing TerrainProbe, rebuild locally with the game references, audit the three-file helper archive, publish a new tools prerelease, and update that manifest before tagging another application release. Do not upload the game's Managed folder to GitHub.

Only macOS Apple Silicon has been exercised locally. Native CI packaging does not validate game import or interactive graphics/audio on other platforms.
