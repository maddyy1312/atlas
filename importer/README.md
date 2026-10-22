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
fingerprint matches; `--keep-work` preserves them after success for diagnosis.
No game file is modified. Generated evidence and decompiled snippets remain in
private scratch and must not be included in a release.

## Checks

```sh
python3 -m unittest discover -s importer/tests -v
```

The tests use synthetic layouts and check folder resolution, cancellation,
read-only game protection and rejection of incomplete caches. A real import must
also be validated against the installed game before publishing a release.
