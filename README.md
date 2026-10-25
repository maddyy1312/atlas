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

The current release archive is for **macOS Apple Silicon**. Windows, Linux and Intel Mac releases must be built on the matching platform. Local builds are unsigned; use your operating system's normal app-opening controls. Public release maintainers can sign and notarize packages with their own certificates.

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

The data path appears in the setup screen. For continuity between updates, local data is stored under the stable folder name `Subnautica Atlas Distribution`:

- macOS: `~/Library/Application Support/Subnautica Atlas Distribution`
- Windows: `%LOCALAPPDATA%\Subnautica Atlas Distribution`
- Linux: `$XDG_DATA_HOME/Subnautica Atlas Distribution`, or `~/.local/share/Subnautica Atlas Distribution`

This folder contains generated map data, downloaded tools, pins and visited state. Keep it private; share the release archive rather than your generated data folder. See [third-party notices](distribution/THIRD_PARTY_NOTICES.md) for extraction-tool licenses and provenance.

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
