# Atlas

Atlas is an unofficial Subnautica companion featuring an **Interactive Map**, **Detailed Encyclopedia**, **Base Planning**, a **Raw Materials and Crafting Calculator**, and **Save Data Importing**.

**No Subnautica content is included.** You must own and install the original game, then import its data into Atlas. Below Zero is supported for the 2D map, encyclopedia, crafting, base planning, events and companion tools. Below Zero saves, the 3D world map and Map Object Renders are not enabled. Atlas reads your game and save files without changing them.

- **Interactive Map:** explore surface and cave layers, find objects and possible spawn locations, add markers, and export maps.
- **Detailed Encyclopedia:** browse PDA entries and images, game-reference information, statistics, and unlock requirements.
- **Base Planning:** plan bases in 3D, connect rooms, add components, and track materials, structural integrity, and power. Save whole plans or individual bases and estimate power storage over day/night cycles.
- **Raw Materials and Crafting Calculator:** select multiple items and quantities, expand recipes down to raw materials, and follow synchronized checklists. Optionally subtract supplies from an imported save.
- **Tools:** plan meals and crops, track completion, compare base sites, follow story progression, look up resource renewal, plan blueprint unlocks and calculate reactor fuel. Share base designs in one `.atlasplan` file.
- **Saved bases:** bring supported base rooms and fittings from a save into the Base Planner. A preview lists any pieces that cannot be reconstructed.
- **Save Data Importing:** view saved objects, inventories, player locations, and progression alongside the imported game information. Saves are read-only.

## Download and set up

1. Download the ZIP for your computer from [Releases](https://github.com/maddyy1312/atlas-downloads/releases): macOS Apple Silicon, macOS Intel, Windows x64, or Linux x64.
2. Extract the entire ZIP. Open **Atlas.app** on macOS, **Atlas.exe** on Windows, or **Atlas** on Linux. Keep the application and its accompanying files together.
3. Select your installed Subnautica folder. On macOS, select the complete **Subnautica.app**, especially if you want to import audio.
4. Choose what to import and allow setup to download any required tools. Start with a lower-detail map for a quicker import.
5. Start the import. You can return to the other tabs while it runs; progress appears at the bottom of the window.

Initial setup needs an internet connection, free disk space, and time to process your game files. More detailed maps take longer and use more storage. After importing, Atlas can be used offline.

### Opening Atlas on macOS

Atlas is not notarized by Apple. If macOS says it cannot verify the app, first confirm you downloaded it from this repository. Move it to Applications, then run this in Terminal:

```sh
xattr -dr com.apple.quarantine "/Applications/Atlas.app"
```

Then open Atlas again. If it is elsewhere, replace the path with its actual location. This removes the downloaded-file quarantine flag for that copy of Atlas; it does not sign or notarize it.

## Using Atlas

Use the **Subnautica / Below Zero** switch at the top centre to choose a game.
Atlas switches games within the same window, keeps each game’s data and settings separate, and
preserves the current planner workspace. Switching waits for imports and exports
to finish. Existing Subnautica data stays in its current folder.

For **Below Zero**, choose the game at the top, then use **Game data** to import
its datasets from **SubnauticaZero.app** or the installed game folder. The shared
Map, Encyclopedia, Crafting, Base Planning, Tools and Events screens use that
game’s own data. Its map offers land/ice, surface, deep-biome and named cave views.
Full terrain is the supported Below Zero map source. Its 3D world map, Map Object
Renders and save support remain deferred. Legacy recipes may appear when enabled;
a recipe existing in game data does not establish normal gameplay availability.

Game-specific features are handled according to the installed game’s rules.
Below Zero has no Aurora or Sea Treader overlays. Its Vehicle Bay placement
checks live obstacles rather than using the original game’s static map mask.
Base Planning supports its Control Room and room power state; charging estimates
can use an explicitly entered vehicle battery capacity. Existing planner preview
limits still apply.

- **Map:** choose a biome or cave layer, search for objects, and enable the overlays you want. Possible spawn slots are not guaranteed object locations. Add personal markers or export a map as a PNG.
- **Detailed Encyclopedia:** browse collapsible PDA categories, read entries and view images. Game Reference adds available item properties and unlock information.
- **Raw Materials and Crafting Calculator:** select items and quantities, then check off the required materials. The crafting-step list and material hierarchy stay in sync.
- **Base Planning:** build a 3D plan, manage interiors and components, review material, integrity and energy requirements, and save or combine bases. This feature is a preview.
- **Events:** browse radio messages and story events, their requirements, and imported audio. Expect spoilers.
- **Saves:** load a save folder to see available progress, inventories and saved objects. Use **Load / Refresh** after saving in-game. Atlas never edits the save.
- **Settings:** adjust text and marker sizes, object labels, and the game-data storage folder.

Existing users can import **Game data → Planning → Farming, food and resource renewal** for the new food and resource tables. Missing reference inputs are prepared automatically. Refresh a loaded save to read its crafting supplies. Temperature and power forecasts are estimates; scanner coverage shows estimates rather than guaranteed finds.

## Tools

Open **Tools** and choose a tool in the left sidebar.

- **Food:** set the trip length and food age to plan supplies, including spoilage.
- **Garden:** plan crops and harvests. Unknown growth and harvest values remain clearly marked.
- **Completion:** load a save for recorded progress. Manual checkmarks are separate and kept per save.
- **Base Locations:** choose up to four positions on the map and compare nearby resources, depth, temperature and solar conditions. Expected resource amounts include spawn probabilities and drop yields.
- **Progression:** follow event links, trigger routes and delays. Saved timers use the clock captured when you refreshed the save.
- **Renewables:** find growing, regrowth, breeding and creature-production rules. Unknown does not mean a resource is finite.
- **Saved bases:** refresh a save, review the recovered layout, then add it to the current plan or replace it. Unsupported furniture and fittings are listed before loading. Base plans are only saved when you save them.
- **Base sharing:** export one `.atlasplan` file. Open it to preview its contents, then choose Add or Replace. Imported game artwork, models, inventories and save files are excluded.

## Manage imported data

Use **Game data** to import, replace or delete individual sections. Entries, images, recipes, icons and audio can be managed separately. Under **Map → Map imports**, manage each map detail and its textures. Imports and PNG exports can run in the background and be queued.

Choose **Settings → Game data storage** to use another storage folder. Changing this setting does not move existing files: copy your imported data to the new location first if you want to keep it.

By default, Atlas stores its files here, with imported content in the `data` subfolder:

- macOS: `~/Library/Application Support/Atlas`
- Windows: `%LOCALAPPDATA%\Atlas`
- Linux: `~/.local/share/Atlas` (or your configured `XDG_DATA_HOME`)

**Keep imported data and saves private. Share the application download, not your generated game-content folder.**

## Unfinished features

These features are experimental and disabled by default. Enable them individually under **Settings → Unfinished**:

- **3D Map:** move around and rotate the terrain, including cave views. Choose Orbit or First person controls.
- **Object Renders:** display models of the Aurora, alien/Degasi bases, wrecks, lifepods and static props. Enabling this reveals **Map layer → Object Renders**. Import the matching models and textures in Game data first. The same options are available for PNG exports.
- **Alien Arches:** show arches and their links under **Map layer → Overlays**, after importing the relevant world data.

Rendering, textures and cave cutaways may be incomplete or incorrect, and these features can use substantial memory. The regular filled Aurora overlay does not require them. All models and textures must still come from your own game installation.


### Base Planning preview

The **Base Planning** tab is available directly. Import its data from **Game data → Base Planning**, then choose a piece from the catalog. Left-click to place, right-click to remove, and use **R** to rotate, **↑/↓** to change layer, and **Escape** to cancel placement and deselect. Base textures and transparency can be toggled in Options. Use Inspect mode or double-click a piece to manage its interior. The right panel tracks materials, depth-dependent integrity, and energy; adjust sunlight, individual thermal-plant temperatures, there. Use **Base Components** to rename bases, select components (Shift-click for several), or remove them and their contents. Large-room partitions are currently disabled. Use **Base Plans** to save the whole plan, or **Save** beside a base in Base Components to save only that base. Saved plans can be added to your workspace or replace it, and you can choose an individual base from a saved plan. A 972-component performance example is included in the saves folder. Use **Cmd** on macOS or **Ctrl** on Windows/Linux with **Z / Shift+Z** for undo/redo and **C / X / V** for copy/cut/paste. Plans are saved only when you choose to save them. Reimport Base Planning data after updating to obtain the new connection models and textures.

This is an early preview. It uses imported building rules and models, ignores terrain, and does not reproduce every live-game placement or power-network behavior. Free-standing furniture is counted in the interior list rather than packed into the room. See the [building-rule findings](docs/BASE_BUILDING_RULES.md) and [placement notes](docs/BASE_PLACEMENT_RULES.md) for the detailed analysis and remaining limits. Like all Atlas game content, the planner's models and data must be imported locally.

## Troubleshooting

If an import fails, open **Details** in the progress bar and check the log. Confirm you selected the installed game rather than a save folder, have enough free space, and can reach the download sites. Audio import needs the complete game installation for your operating system.

Windows and Linux packages are built on those platforms, but game imports and interactive use have not yet been verified there. Linux needs desktop graphics/OpenGL and audio libraries. Close older copies before opening an updated Atlas.

## Build from source

Install [Rust](https://rustup.rs/) and follow the instructions for your platform. Run commands from the repository folder. Building requires an internet connection to download dependencies, but no game files are needed to compile Atlas.

### macOS

Install Xcode Command Line Tools, then build:

```sh
xcode-select --install
cargo build --release --locked
```

The executable is `target/release/atlas`.

### Windows

Install Visual Studio Build Tools with **Desktop development with C++** and the Windows SDK. Use Rust's MSVC toolchain. Run from Developer PowerShell for Visual Studio:

```powershell
cargo build --release --locked
```

The executable is `target\release\atlas.exe`.

### Linux

On Ubuntu or Debian, install the build dependencies and compile:

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libx11-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev libasound2-dev
cargo build --release --locked
```

The executable is `target/release/atlas`.

For complete downloadable packages and automated releases, see the [release guide](docs/RELEASING.md). Source builds still need a local data import before displaying game content.

## Credits and third-party software

Subnautica belongs to Unknown Worlds Entertainment. Atlas is an unofficial companion. It does not include game files, extracted maps, models, textures, dialogue, music or saves.

Atlas uses third-party software. Release packages include license texts and dependency information in **THIRD-PARTY**; setup retains notices for separately downloaded tools. See the [third-party notices](distribution/THIRD_PARTY_NOTICES.md) for credits, licenses and source availability.


## License and disclaimer

Atlas's own code is licensed under the MIT License. Binary distribution does not require disclosure of Atlas's source. Keep the license and copyright notice with copies. Third-party components retain their own licenses and any applicable source requirements.

Atlas is an independent, unofficial companion. It is not affiliated with, endorsed by, or sponsored by Unknown Worlds Entertainment, KRAFTON, or any game store. Subnautica and its associated names, artwork, and content belong to their respective rights holders. The name is used only to identify the supported game.

No game content or decompiled game code is bundled. Imported maps, textures, models, dialogue, music, and other game-derived content are not covered by Atlas's MIT license. Owning the game does not itself grant permission to extract, reverse engineer, redistribute, or publish that content. Use import and export features only where permitted by your applicable game/store terms and law; a local import or this disclaimer does not override those terms. Atlas does not bypass copy protection.

Atlas is provided without warranty under its MIT license. Back up your own data. See DISCLAIMER.md and the third-party notices included with the application.

Settings and default data now live in the **Atlas** application-data folder. Close older copies before updating. An existing legacy folder is renamed when no Atlas folder exists; folders are never merged. Custom data locations remain selected. If the old folder cannot be renamed, Atlas keeps using it to preserve access to your data.

### AI control through MCP

Atlas can expose its existing window to an AI client using standard MCP over
stdio. Enable **Settings → AI control (MCP)** and copy the client configuration
there. The command is the Atlas executable with `--mcp`; keep Atlas running.
Reference queries and view controls are available without editing permission.
Enable **Allow changes** for plans, markers, settings and imports.

Tools cover live status/navigation, imported-data search, resource coordinates,
biomes and temperature, crafting, import progress/cancellation, event audio,
renderer snapshots, and base design/validation/edit/save/load/undo. Base edits
use the same imported rules and material/power calculations as the UI, support
preview, and reject stale plan revisions. No game data is embedded or uploaded
by Atlas. MCP also exposes complete asynchronous biome inventories, region-aware
location pagination, spawn rules, site comparisons, acquisition catalogs,
abundance rankings, report export, companion scenarios and valid room slots.
See [MCP usage and limits](docs/MCP.md) for configuration and examples.
