# Local game importer

The distribution contains authored extraction tools, not Subnautica maps, meshes,
textures, assemblies, exported object tables, or decompiled game source. Import
reads a user's installed game and generates a private local runtime cache. The
Atlas setup screen selects the installation and starts this importer.

Supported inputs are the managed Build18/Addressables Subnautica layout. Select
an installation folder, its `Subnautica_Data` folder, or the macOS application.
The platform-specific populated `Standalone*` bundle directory is discovered.
Unsupported layouts fail with a diagnostic rather than importing another cache.

## Dependencies

Use `distribution/bootstrap_tools.py` to prepare the private Python environment,
AssetStudioModCLI and .NET runtime configuration. Python dependencies are numpy,
Pillow and shapely. Releases contain three native terrain processors and the
published SchemaProbe helper; end users do not need a C++ compiler, .NET SDK,
ILSpy application or ILSpy MCP server. SchemaProbe uses the ILSpy decompiler
library and Mono.Cecil to read metadata without executing game code.

For a developer checkout, build the helper with the .NET 8 SDK:

```sh
dotnet publish importer/SchemaProbe -c Release \
  -p:MonoCecilPath="/path/to/AssetStudio/Mono.Cecil.dll" \
  -o importer/SchemaProbe/published
```

Without packaged processors, import can compile the C++17 tools using clang++,
g++ or c++. Windows releases should provide the prebuilt processors.

## Command line

```sh
/path/to/private/python importer/import_game.py \
  --game "/path/to/Subnautica" \
  --output "/path/to/private/atlas/data" \
  --tool-config "/path/to/tools/tool-config.json"
```

Explicit overrides are `--assetstudio DLL`, `--dotnet EXECUTABLE`,
`--schema-probe DLL`, and `--rasterizers DIRECTORY`. Configuration keys are
`assetstudio`, `dotnet`, `schema_probe`, and `rasterizers`; `python` identifies the
interpreter used by the caller. `--ilspycmd` is accepted for compatibility but
is unnecessary. Paths containing spaces must be quoted by a shell caller.

Each stdout line is a JSON progress event. `event` is `progress`, `complete`,
`cancelled`, or `error`; `stage` and `message` describe the current operation.
Success exits 0, cancellation exits 2, and failures exit 1. Create the file passed
with `--cancel-file PATH` to stop active child processes safely. Detailed tool
output is retained in the output sibling `<name>.import-work/import.log`.

An incomplete cache is never activated. Import validates all 27 runtime files,
references, binary lengths and cave intervals, writes SHA-256 hashes into
`manifest.json`, then replaces the final cache. Failure or cancellation preserves
the previous complete cache. Scratch exports can be reused only when the game
fingerprint matches; Reusable model/texture caches are retained after success to speed up reimports. Other temporary exports are removed; `--keep-work` retains all temporary files for diagnosis. These private caches live under `<name>.import-work/build/work/encyclopedia-*` and are invalidated when the selected game fingerprint changes.
No game file is modified. Generated evidence and decompiled snippets remain in
private scratch and must not be included in a release.

## Checks

```sh
python3 -m unittest discover -s importer/tests -v
```

The tests use synthetic layouts and check folder resolution, cancellation,
read-only game protection and rejection of incomplete caches. A real import must
also be validated against the installed game before publishing a release.

## PDA encyclopedia

Full imports also extract `PDAData.encyclopedia` from the installed game's
`main.unity` scene and its referenced Texture2D images. Category paths come from
that array; English labels, entry titles and text come from the game's
`EncyPath_`, `Ency_` and `EncyDesc_` localization keys. The viewer alphabetizes
siblings by their localized labels, as the game's encyclopedia screen does.
No save file is used: all authored entries are available, including story entries.
Online player time capsules are not authored entries and are not fetched.

To add the encyclopedia to an existing cache without rebuilding terrain, use the
same import command with `--encyclopedia-only`. The selected assembly must match
the cache's source assembly. This builds a sibling cache, retains all existing
map data, records JSON/image hashes in the manifest, and activates it only after
image decoding and entry validation succeed. Failure preserves the current cache.

`encyclopedia.json` has `schema_version: 1`, `language: "English"` and `entries`.
Each entry contains `id`, `title`, `category` (localized path segments),
`category_ids` (original path segments), `body`, `kind` and, when present,
`image` (a safe relative PNG path under `encyclopedia-images/`). Texture PPtr IDs
are resolved within PDAData's source serialized file, rather than by name alone.

## Crafting and Events

Full imports also generate `recipes.json` and `events.json`. `--crafting-only` and `--events-only` atomically add or replace one tab's data in an existing cache; these modes are mutually exclusive with `--encyclopedia-only`. The selected game assembly must match the map import, and unrelated map/encyclopedia files are preserved. SchemaProbe reads CraftData and requested story types as metadata; no game code is executed.

Recipe definitions come from TechData and CraftData. Radio transcripts come from PDAData and localization. Event conditions and effects come from the serialized goal tables and selected runtime implementations. Unresolved initiating triggers and coverage limits remain explicit in the exported event reference.

Crafting imports also export the Items SpriteAtlas to private `crafting-icons/` PNGs. Events imports resolve serialized PDA/FMOD references and associated runtime music, then use the installed game’s native FMOD library to render private `event-audio/` WAVs without opening an audio device. The managed binding supplies the ABI version. Depth-gated previews record their parameter values; silent cues are marked dynamically and are not offered as blank audio. These media folders are included in cache hashes and excluded from release/source archives.

`--section KEY` independently replaces a dataset or section. Keys and ownership are authored in `distribution/data-sections.json`. Partial caches are supported; metadata links are repaired when recipes/entries or media are replaced. `importer/manage_data.py --data PATH --delete KEY` deletes only the selected dataset paths, updates their manifest and media links, and atomically replaces the cache. Personal state is stored outside this folder.
