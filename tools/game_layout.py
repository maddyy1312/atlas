"""User-selected game layout and tool configuration, shared by local import stages."""

from pathlib import Path
import os, sys


def game_root():
    value = os.environ.get("ATLAS_GAME_ROOT")
    if value:
        return Path(value)
    if len(sys.argv) > 1 and not sys.argv[1].startswith("-"):
        return Path(sys.argv[1])
    raise RuntimeError(
        "Run through the Atlas importer or set ATLAS_GAME_ROOT to the game data directory."
    )


# Hide platform-specific Addressables directory names from individual extraction stages.
def bundle_dir(game):
    explicit = os.environ.get("ATLAS_BUNDLE_DIR")
    if explicit:
        return Path(explicit)
    candidates = sorted((Path(game) / "StreamingAssets/aa").glob("Standalone*"))
    candidates = [
        p for p in candidates if p.is_dir() and next(p.glob("*.bundle"), None)
    ]
    if len(candidates) != 1:
        raise RuntimeError(
            "Expected one supported Standalone addressable bundle directory"
        )
    return candidates[0]


def find_bundle(game, prefix):
    matches = sorted(bundle_dir(game).glob(prefix + "*.bundle"))
    if len(matches) != 1:
        raise RuntimeError(
            f"Expected exactly one {prefix} bundle; found {len(matches)}"
        )
    return matches[0]


def dotnet():
    return os.environ.get("ATLAS_DOTNET", "dotnet")
