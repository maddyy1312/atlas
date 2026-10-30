"""Read-only MonoBehaviour export for offline capability classification."""

from pathlib import Path
from game_layout import game_root, bundle_dir, find_bundle, dotnet
import argparse, concurrent.futures, json, os, subprocess

BASE = Path(__file__).resolve().parents[1]
ROOT = BASE


# Prepare local component evidence for classification; no game code is executed by this stage.
def prepare(game, assetstudio):
    meta = json.loads((BASE / "data/metadata.json").read_text(encoding="utf-8-sig"))
    bundles = bundle_dir(game)
    stems = {Path(e["prefab"]).stem.lower() for e in meta["types"]}
    stems.update(["precursor_dgrabandonedbase_key", "precursorkey_orange"])
    roots = ["tech-prefabs", "poi-prefabs", "poi-targets", "capability-prefabs"]

    def dump(stem):
        if any(
            (ROOT / "work" / folder / stem / "assets.xml").exists() for folder in roots
        ):
            return "existing"
        bundle = next(bundles.glob(stem + ".prefab_*.bundle"), None)
        if not bundle:
            return "unavailable"
        dst = ROOT / "work/capability-prefabs" / stem
        dst.parent.mkdir(parents=True, exist_ok=True)
        with (dst.parent / (stem + ".log")).open("w", encoding="utf-8") as log:
            subprocess.run(
                [
                    dotnet(),
                    str(assetstudio),
                    str(bundle),
                    "-m",
                    "dump",
                    "-t",
                    "monoBehaviour",
                    "-g",
                    "none",
                    "-f",
                    "pathID",
                    "--assembly-folder",
                    str(game / "Managed"),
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
        return "exported"

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        from collections import Counter

        print(dict(Counter(pool.map(dump, sorted(stems)))))


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("game", type=Path)
    p.add_argument("--assetstudio", type=Path, required=True)
    a = p.parse_args()
    prepare(a.game, a.assetstudio)
