"""Selected-world layout and semantic map layers, shared by map import stages.

Raster filenames are a stable six-slot storage ABI; their user-visible labels
and biome meaning come from each imported world's metadata.
"""

from pathlib import Path
import json
import os

STORAGE_LAYERS = [
    "islands",
    "surface",
    "jellyshroom",
    "lost-river",
    "ilz",
    "lava-lakes",
]
SN_LAYERS = [
    "Land",
    "Surface",
    "Jellyshroom caves",
    "Lost River",
    "Inactive Lava Zone",
    "Lava Lakes",
]
BZ_LAYERS = [
    "Land and ice",
    "Surface",
    "Deep biomes",
    "Deep Lilypads",
    "Crystal Caves",
    "Fabricator Caverns",
]
BZ_SMALL_CAVES = [
    "Arctic Kelp Caves",
    "Twisty Bridges Deep",
    "Purple Vents Deep",
    "Deep Lilypads",
    "Crystal Caves",
    "Fabricator Caverns",
    "Glacial Basin Caves",
    "Arctic Spires Caves",
    "Iceberg Caves",
    "Methane Ice Caves",
]


def world_dir(game):
    base = Path(game) / "StreamingAssets/SNUnmanagedData"
    roots = [
        base / name
        for name in ("Build18", "Expansion")
        if (base / name / "biomeMap.bin").is_file()
    ]
    if len(roots) != 1:
        raise ValueError("Expected one authored terrain world (Build18 or Expansion)")
    return roots[0]


def is_below_zero(game):
    return world_dir(game).name == "Expansion"


def origin(game):
    selected = os.environ.get("ATLAS_WORLD_PROFILE")
    if selected:
        doc = json.loads(Path(selected).read_text(encoding="utf-8-sig"))
        value = doc["origin"]
        if len(value) != 3 or any(not isinstance(v, (int, float)) for v in value):
            raise ValueError("Invalid selected terrain origin")
        return list(value)
    if is_below_zero(game):
        raise ValueError(
            "Below Zero map import requires the selected scene's terrain transform (ATLAS_WORLD_PROFILE)"
        )
    return [-2048, -3040, -2048]


def major_layer(name, below_zero=False):
    n = name.lower().replace("-", "")
    if below_zero:
        if n.startswith("fabricatorcav"):
            return 5
        if n.startswith("crystalcave"):
            return 4
        if n.startswith("lilypads_deep") or n.startswith("deeplilypads"):
            return 3
        if n.startswith(("twistybridges_deep", "purplevents_deep", "methaneicecave")):
            return 2
        return None
    if "jellyshroom" in n:
        return 2
    if "lostriver" in n:
        return 3
    if n.startswith("ilz") or "inactivelava" in n:
        return 4
    if n.startswith(("lava", "alz", "emperor", "prison")) or "activelava" in n:
        return 5
    return None


def bz_small_group(name):
    n = name.lower().replace("_", "")
    if n.startswith("arctickelp") and ("cave" in n or "seamonkeynest" in n):
        return 1
    if n.startswith("twistybridgesdeep"):
        return 2
    if n.startswith("purpleventsdeep"):
        return 3
    if n.startswith(("lilypadsdeep", "deeplilypads")):
        return 4
    if n.startswith("crystalcave"):
        return 5
    if n.startswith("fabricatorcav"):
        return 6
    if n.startswith("glacialbasin") and ("cave" in n or "spypenguin" in n):
        return 7
    if n.startswith("arcticspires") and "cave" in n:
        return 8
    if n.startswith(("eastarctic", "westarctic")) and "cave" in n:
        return 9
    if n.startswith("methaneicecave"):
        return 10
    return 0
