"""Read-only full prefab export for authored ion-cube placeholder recovery."""

from pathlib import Path
from game_layout import game_root, bundle_dir, find_bundle, dotnet
import subprocess, os, concurrent.futures, argparse

parser = argparse.ArgumentParser()
parser.add_argument("game", type=Path)
parser.add_argument("--assetstudio", type=Path, required=True)
args = parser.parse_args()
base = args.game
bundles = bundle_dir(base)
cli = str(args.assetstudio)
ROOT = Path(__file__).resolve().parents[1]
selected = [
    p
    for p in bundles.glob("*.bundle")
    if p.name.startswith(
        (
            "ioncrystalpedestal.",
            "ioncrystalpedestal_small.",
            "ioncrystalpedestal_cache1.",
            "precursor_lavacastlebase_ioncrystalpedestal.",
            "precursor_lavacastlebase_drillable_ioncrystalpedestal.",
            "precursorioncrystalmatrix.",
            "drillableprecursorioncrystal.",
        )
    )
]


# Export dependencies with each prefab so nested placeholder references can be resolved offline.
def dump(p):
    stem = p.name.split(".prefab_")[0]
    dst = ROOT / "work/ion-prefabs" / stem
    dst.parent.mkdir(parents=True, exist_ok=True)
    if (dst / "assets.xml").exists():
        return
    with (dst.parent / (stem + ".log")).open("w", encoding="utf-8") as log:
        subprocess.run(
            [
                dotnet(),
                cli,
                str(p),
                "-m",
                "dump",
                "--load-all",
                "-g",
                "none",
                "-f",
                "pathID",
                "--assembly-folder",
                str(base / "Managed"),
                "--export-asset-list",
                "xml",
                "-o",
                str(dst),
            ],
            env=dict(os.environ, DOTNET_ROLL_FORWARD="Major"),
            stdout=log,
            stderr=log,
            check=True,
        )


with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
    list(pool.map(dump, selected))
print("Dumped", len(selected))
