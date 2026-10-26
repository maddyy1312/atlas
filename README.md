# Atlas

Atlas is a Subnautica companion with an interactive map, PDA encyclopedia, crafting calculator, and radio/story-event viewer.

**No Subnautica content is included.** You must own and install the original game, then import its data into Atlas. Below Zero is not supported. Atlas reads your game and save files without changing them.

## Download and set up

1. Download the ZIP for your computer from [Releases](https://github.com/maddyy1312/atlas/releases): macOS Apple Silicon, macOS Intel, Windows x64, or Linux x64.
2. Extract the entire ZIP. Open **Atlas.app** on macOS, **Atlas.exe** on Windows, or **Atlas** on Linux. Keep the application and its accompanying files together.
3. Select your installed Subnautica folder. On macOS, select the complete **Subnautica.app**, especially if you want to import audio.
4. Choose what to import and allow setup to download any required tools. Start with a lower-detail map for a quicker import.
5. Start the import. You can return to the other tabs while it runs; progress appears at the bottom of the window.

Initial setup needs an internet connection, free disk space, and time to process your game files. More detailed maps take longer and use more storage. After importing, Atlas can be used offline. The repository is private, so downloads require access.

### Opening Atlas on macOS

Atlas is not notarized by Apple. If macOS says it cannot verify the app, first confirm you downloaded it from this repository. Move it to Applications, then run this in Terminal:

```sh
xattr -dr com.apple.quarantine "/Applications/Atlas.app"
```

Then open Atlas again. If it is elsewhere, replace the path with its actual location. This removes the downloaded-file quarantine flag for that copy of Atlas; it does not sign or notarize it.

## Using Atlas

- **Map:** choose a biome or cave layer, search for objects, and enable the overlays you want. Possible spawn slots are not guaranteed object locations. Add personal markers or export a map as a PNG.
- **Encyclopedia:** browse collapsible PDA categories, read entries and view images. Game Reference adds available item properties and unlock information.
- **Crafting:** select items and quantities, then check off the required materials. The crafting-step list and material hierarchy stay in sync.
- **Events:** browse radio messages and story events, their requirements, and imported audio. Expect spoilers.
- **Saves:** load a save folder to see available progress, inventories and saved objects. Use **Load / Refresh** after saving in-game. Atlas never edits the save.
- **Settings:** adjust text and marker sizes, object labels, and the game-data storage folder.

## Manage imported data

Use **Game data** to import, replace or delete individual sections. Entries, images, recipes, icons and audio can be managed separately. Under **Map → Map imports**, manage each map detail and its textures. Imports and PNG exports can run in the background and be queued.

Choose **Settings → Game data storage** to use another storage folder. Changing this setting does not move existing files: copy your imported data to the new location first if you want to keep it.

By default, Atlas stores its files here, with imported content in the `data` subfolder:

- macOS: `~/Library/Application Support/Subnautica Atlas Distribution`
- Windows: `%LOCALAPPDATA%\Subnautica Atlas Distribution`
- Linux: `~/.local/share/Subnautica Atlas Distribution` (or your configured `XDG_DATA_HOME`)

**Keep imported data and saves private. Share the application download, not your generated game-content folder.**

## Unfinished features

These features are experimental and disabled by default. Enable them individually under **Settings → Unfinished**:

- **3D Map:** move around and rotate the terrain, including cave views. Choose Orbit or First person controls.
- **Encyclopedia Models:** preview imported models beside PDA images. Model geometry and textures can be imported or removed separately in Game data.
- **Object Renders:** display models of the Aurora, alien/Degasi bases, wrecks, lifepods and static props. Enabling this reveals **Map layer → Object Renders**. Import the matching models and textures in Game data first. The same options are available for PNG exports.
- **Alien Arches:** show arches and their links under **Map layer → Overlays**, after importing the relevant world data.

Rendering, textures and cave cutaways may be incomplete or incorrect, and these features can use substantial memory. The regular filled Aurora overlay does not require them. All models and textures must still come from your own game installation.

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

The executable is `target/release/subnautica-atlas-distribution`.

### Windows

Install Visual Studio Build Tools with **Desktop development with C++** and the Windows SDK. Use Rust's MSVC toolchain. Run from Developer PowerShell for Visual Studio:

```powershell
cargo build --release --locked
```

The executable is `target\release\subnautica-atlas-distribution.exe`.

### Linux

On Ubuntu or Debian, install the build dependencies and compile:

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libx11-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev libasound2-dev
cargo build --release --locked
```

The executable is `target/release/subnautica-atlas-distribution`.

For complete downloadable packages and automated releases, see the [release guide](docs/RELEASING.md). Source builds still need a local data import before displaying game content.

## Credits and third-party software

Subnautica belongs to Unknown Worlds Entertainment. Atlas is an unofficial companion. It does not include game files, extracted maps, models, textures, dialogue, music or saves.

Atlas uses third-party software. Release packages include license texts and dependency information in **THIRD-PARTY**; setup retains notices for separately downloaded tools. See the [third-party notices](distribution/THIRD_PARTY_NOTICES.md) for credits, licenses and source availability.
