# Third-party components

This distribution contains no Subnautica game files, extracted datasets, textures, meshes, or decompiled game source. Subnautica is owned by Unknown Worlds Entertainment. Users supply their own installation; extracted data stays in their own application support folder.

## Bundled application dependencies

The release builder copies the actual Rust dependency license texts and a version/license inventory into `THIRD-PARTY/Rust`. Font licenses shipped by `epaint_default_fonts` are included there too. Consult those files for the exact dependencies of a particular build.

The bundled SchemaProbe helper uses ICSharpCode.Decompiler 9.1.0.7988 (ILSpy, MIT) and Mono.Cecil 0.11.6 (MIT). Their license texts are in `Extraction-tools`. SchemaProbe runs against the user's installation only; ILSpy's graphical app, CLI and MCP server are not required.

Official CPython standalone builds are provided by the python-build-standalone project. The pinned release is CPython 3.13.7, build 20250818. The runtime archive retains its upstream license files, including CPython and bundled library notices. Source/build information: https://github.com/astral-sh/python-build-standalone/releases/tag/20250818

## Separately downloaded prerequisites

AssetStudioMod CLI v0.19.0 is downloaded from its original upstream release, after verifying the pinned SHA-256. It is not redistributed inside this application archive. Its root project is MIT licensed; its portable release contains additional libraries and native components with their own terms, which are retained in the downloaded tool directory. The root MIT notice is included for reference; it does not replace those additional terms. Upstream: https://github.com/aelurum/AssetStudioMod/releases/tag/v0.19.0

If needed, first-run setup downloads Microsoft's .NET 8 runtime privately into the application's support directory. Microsoft .NET is MIT licensed with additional third-party notices; the official archive retains its LICENSE and ThirdPartyNotices files. https://github.com/dotnet/runtime

The private Python environment installs NumPy 2.2.6 (BSD-3-Clause), Shapely 2.1.2 (BSD-3-Clause, including GEOS under LGPL-2.1), and Pillow 11.3.0 (HPND and bundled library licenses). Installed wheels retain their license metadata. They are fetched from PyPI during setup, and are not included in the application archive. https://numpy.org/ https://shapely.readthedocs.io/ https://python-pillow.org/

The approved download addresses, versions and runtime archive hashes are recorded in `distribution/tool-catalog.json`. No game data is downloaded from the internet.

## Local game audio

Atlas reads audio banks using the FMOD library from the user-selected game installation. Neither that library nor any game sounds or music are redistributed. Audio playback in Atlas uses Rodio and its Rust dependencies; their versions and license texts are included in the generated Rust notices.
