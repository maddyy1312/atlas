*This is AI slop but it works pretty well*

# Atlas 1.0

An interactive Subnautica world atlas with terrain depth, biome and cave maps, searchable objects, possible spawn slots, exploration overlays, and personal markers.

Atlas creates its maps from **your installed copy of Subnautica**. The download contains no game assets or pre-extracted map data. An internet connection is needed for initial tool setup; after a successful import, the atlas works offline.

## Get started

1. Extract the complete release archive. On macOS, open **Atlas 1.0.app**; on Windows, open **Atlas 1.0.exe**; on Linux, run **Atlas 1.0**. Keep the executable and its resources folder together.
2. Choose your Subnautica installation using **Browse…**, or paste its path. You can select the installation folder, `Subnautica_Data`, or `Subnautica.app`.
3. Leave **Download missing extraction tools** enabled and choose **Import game data**.
4. Wait for the import to finish. Atlas opens automatically when its data is ready. Later launches open the saved atlas directly.

Initial import can take several minutes and needs several gigabytes of free disk space. The game files are read only. You can cancel and retry; an incomplete import does not replace a previously completed atlas.

The current release archive is for **macOS Apple Silicon**. Windows, Linux and Intel Mac releases must be built on the matching platform. Local builds are unsigned; use your operating system's normal app-opening controls. Public release maintainers can sign and notarize packages with their own certificates.

## Explore

- Use **Biomes** for the main regions, or **Small Caves** for named cave regions and height slices.
- Search and select objects or entire categories. Type filters can be combined; no filters selected means all types are shown.
- Click a biome to inspect its contents. Enable overlays for landmarks, hazards, paths and other world information.
- Place personal markers and mark locations as visited. These are saved locally between sessions.

Slot markers show possible spawn positions, rather than guaranteed occupants. Atlas reads the installed base game's world data; it does not simulate your save, modded spawns, or the current state of the Aurora.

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
- **Linux:** install the system development packages needed by eframe/winit. On Debian/Ubuntu: `build-essential pkg-config libx11-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev`.
- **macOS:** install Xcode Command Line Tools.

```sh
cargo build --release --locked
```

The binary is `target/release/subnautica-atlas-distribution` (`.exe` on Windows). Its window title is **Atlas 1.0**. The internal executable and storage names stay stable across releases.

## Package a release

The build machine also needs Python 3.11+ and a .NET SDK capable of targeting .NET 8. Obtain AssetStudioMod CLI v0.19.0 from its official release and retain its full directory. Publish the helper, replacing the Mono.Cecil path below:

```sh
dotnet publish importer/SchemaProbe/SchemaProbe.csproj -c Release -o importer/SchemaProbe/published -p:MonoCecilPath=/absolute/path/to/AssetStudio/Mono.Cecil.dll
python3 distribution/package_release.py
```

On Windows, use `python` instead of `python3` and quote the full `-p:MonoCecilPath=...` argument if it contains spaces. A previously published helper can be supplied with `--schema-probe-dir PATH`.

The packager bundles the icon and pinned Python runtime, compiles terrain helpers, gathers dependency licenses, and audits for game data. It writes `Atlas-1.0-<platform>.zip`, `Atlas-1.0-source.zip` and `release-audit.json` to `outputs/`. The macOS app is named **Atlas 1.0.app**. `--binary PATH` selects another release binary; `--no-bundle-python` creates a developer package requiring Python 3.10–3.13 on PATH.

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
