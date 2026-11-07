"""Read-only AssetStudio source export for extract_overlay_sites.py."""

from pathlib import Path
from game_layout import game_root, bundle_dir, find_bundle, dotnet
import argparse, json, re, struct, subprocess, concurrent.futures, os, xml.etree.ElementTree as ET
from extract_world import msg
from game_world import is_below_zero

p = argparse.ArgumentParser()
p.add_argument("game", type=Path)
p.add_argument("--assetstudio", type=Path, required=True)
a = p.parse_args()
BASE = Path(__file__).resolve().parents[1]
ROOT = BASE
BUNDLES = bundle_dir(a.game)
meta = json.loads((BASE / "data/metadata.json").read_text(encoding="utf-8-sig"))
b = (a.game / "StreamingAssets/SNUnmanagedData/prefabs.db").read_bytes()
count = struct.unpack_from("<i", b)[0]
offset = 4
prefabs = {}
for _ in range(count):
    k, offset = msg(b, offset)
    v, offset = msg(b, offset)
    prefabs[k.decode()] = v.decode()


# Keep each source export in its own directory to avoid colliding AssetStudio path IDs.
def dump(item):
    path, folder = item
    stem = Path(path).stem.lower()
    dst = ROOT / "work" / folder / stem
    dst.parent.mkdir(parents=True, exist_ok=True)
    if (dst / "assets.xml").exists():
        return
    bundle = next(BUNDLES.glob(stem + ".prefab_*.bundle"), None)
    if not bundle:
        raise FileNotFoundError(path)
    with (dst.parent / (stem + ".log")).open("w", encoding="utf-8") as log:
        subprocess.run(
            [
                dotnet(),
                str(a.assetstudio),
                str(bundle),
                "-m",
                "dump",
                "--load-all",
                "-g",
                "none",
                "-f",
                "pathID",
                "--assembly-folder",
                str(a.game / "Managed"),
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


def target(path):
    lower = path.lower()
    return (
        any(x in lower for x in ["/databoxes/", "/pdas/", "/abandonedbase pda/"])
        or "_pda" in Path(lower).stem
    )


roots = [
    e["prefab"]
    for e in meta["types"]
    if (
        not is_below_zero(a.game)
        and "/Environment/" in e["prefab"]
        and Path(e["prefab"])
        .stem.lower()
        .startswith(
            (
                "explorablewreck_",
                "escapepod_",
                "abandonedbase",
                "deepgrandreefabandonedbase",
            )
        )
    )
    or (
        is_below_zero(a.game)
        and (
            re.fullmatch(r"shipwreck[123]", Path(e["prefab"]).stem.lower())
            or Path(e["prefab"])
            .stem.lower()
            .startswith(("base_researchbase_", "precursorsanctuary"))
        )
    )
]
(ROOT / "work/poi-prefabs").mkdir(parents=True, exist_ok=True)
(ROOT / "work/poi-targets").mkdir(parents=True, exist_ok=True)
with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
    list(pool.map(dump, [(v, "poi-prefabs") for v in roots]))
targets = set()
for folder in (ROOT / "work/poi-prefabs").iterdir():
    if not folder.is_dir() or not (folder / "assets.xml").exists():
        continue
    for e in ET.parse(folder / "assets.xml").getroot():
        if (
            e.findtext("Type") == "MonoBehaviour"
            and e.findtext("Name") == "PrefabPlaceholder"
        ):
            s = (folder / (e.findtext("PathID") + ".txt")).read_text(
                encoding="utf-8-sig"
            )
            m = re.search(r'string prefabClassId = "([^"]+)"', s)
            if m and m[1] in prefabs:
                path = prefabs[m[1]]
                if target(path):
                    targets.add(path)
targets.update(e["prefab"] for e in meta["types"] if target(e["prefab"]))
with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
    list(pool.map(dump, [(v, "poi-targets") for v in sorted(targets)]))
print("Prepared", len(roots), "root prefabs and", len(targets), "target prefabs")
