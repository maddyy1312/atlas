"""Name local mesh cave spaces using authored game slot biome labels and batch tags."""

from pathlib import Path
from game_layout import game_root, bundle_dir, find_bundle, dotnet
import json, subprocess, collections, struct, os

BASE = Path(__file__).resolve().parents[1]
NAMES = [
    "Grand Reef Deep",
    "Sparse Reef Deep",
    "Safe Shallows Caves",
    "Kelp Forest Caves",
    "Grassy Plateaus Caves",
    "Mushroom Forest Caves",
    "Bulb Zone Caves",
    "Underwater Islands Caves",
    "Grand Reef Caves",
    "Sparse Reef Caves",
    "Blood Kelp Caves",
    "Mountains Caves",
    "Mountain Island Caves",
    "Dunes Caves",
    "Sea Treader Caves",
]


# Normalize authored biome tags into the named small-cave groups presented by the UI.
def group(name):
    n = name.lower()
    if n.startswith("deepgrandreef_"):
        return 1
    if n.startswith("sparsereef_deep"):
        return 2
    if "cave" not in n and "shelltunnel" not in n:
        return 0
    for prefix, number in [
        ("safeshallows_", 3),
        ("kelp_", 4),
        ("grassyplateaus_", 5),
        ("mushroomforest_", 6),
        ("kooshzone_", 7),
        ("underwaterislands_", 8),
        ("grandreef_", 9),
        ("sparsereef_", 10),
        ("bloodkelp_", 11),
        ("mountains_island", 13),
        ("mountains_", 12),
        ("dunes_", 14),
        ("seatreaderpath_", 15),
    ]:
        if n.startswith(prefix):
            return number
    return 0


if __name__ == "__main__":
    metadata = json.loads((BASE / "data/metadata.json").read_text(encoding="utf-8-sig"))
    temporary = BASE / "work/small-cave-slot-groups.tsv"
    temporary.write_text(
        "".join(
            f"{key} {group(name)}\n" for key, name in metadata["slot_biomes"].items()
        ),
        encoding="utf-8",
    )
    tags = BASE / "work/small-cave-batches.tsv"
    tags.write_text(
        "".join(
            f"{' '.join(map(str, b['batch']))} {1 if b['biome'].lower() == 'deepgrandreef' else 255 if b['layer'] else 0}\n"
            for b in json.loads(
                (BASE / "data/cave-batches.json").read_text(encoding="utf-8-sig")
            )
        ),
        encoding="utf-8",
    )
    binary = (
        Path(os.environ["ATLAS_SMALL_CAVES_BINARY"])
        if os.environ.get("ATLAS_SMALL_CAVES_BINARY")
        else BASE / "work/build_small_caves"
    )
    if not os.environ.get("ATLAS_SMALL_CAVES_BINARY"):
        subprocess.run(
            [
                "clang++",
                "-O3",
                "-std=c++17",
                str(BASE / "tools/build_small_caves.cpp"),
                "-o",
                str(binary),
            ],
            check=True,
        )
    subprocess.run(
        [str(binary), str(BASE / "data"), str(temporary), str(tags)], check=True
    )
    counts = collections.Counter((BASE / "data/small-cave-groups.bin").read_bytes())
    surface = collections.Counter(
        (BASE / "data/small-cave-surface-groups.bin").read_bytes()
    )
    report = {
        "names": NAMES,
        "interval_counts": {name: counts[i + 1] for i, name in enumerate(NAMES)},
        "open_floor_pixels": {name: surface[i + 1] for i, name in enumerate(NAMES)},
        "method": "Nearest authored cave/deep slot at <=48m from mesh floor; Deep Grand Reef batch override; open deep Sparse Reef floors at <=32m from authored deep slots. Boundaries are sampled estimates, not exact biome collider shapes.",
        "slot_groups": {
            key: group(name)
            for key, name in metadata["slot_biomes"].items()
            if group(name)
        },
    }
    (BASE / "data/small-caves-report.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(report["interval_counts"], indent=2))
