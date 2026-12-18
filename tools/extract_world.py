"""Offline decoder derived from the supplied game's ILSpy-decompiled serializers."""

from pathlib import Path
from game_layout import game_root, bundle_dir, find_bundle, dotnet
from game_world import (
    world_dir,
    origin,
    is_below_zero,
    SN_LAYERS,
    BZ_LAYERS,
    BZ_SMALL_CAVES,
)
import struct, json, re, math, collections, hashlib, os, sys, time
from fs_utils import ensure_dir

GAME = game_root()
BASE = Path(__file__).resolve().parents[1]
OUT = BASE / "data"
BUILD = world_dir(GAME)
ORIGIN = origin(GAME)
EVIDENCE = BASE / "evidence"


def var(b, p):
    n = 0
    s = 0
    while True:
        c = b[p]
        p += 1
        n |= (c & 127) << s
        if c < 128:
            return n, p
        s += 7
        if s > 70:
            raise ValueError("varint")


def msg(b, p):
    n, p = var(b, p)
    end = p + n
    if end > len(b):
        raise ValueError("truncated message")
    return b[p:end], end


def fields(b):
    d = collections.defaultdict(list)
    p = 0
    while p < len(b):
        tag, p = var(b, p)
        k, w = tag >> 3, tag & 7
        if w == 0:
            v, p = var(b, p)
        elif w == 2:
            v, p = msg(b, p)
        elif w == 5:
            v = struct.unpack_from("<f", b, p)[0]
            p += 4
        elif w == 1:
            v = b[p : p + 8]
            p += 8
        else:
            raise ValueError("wire " + str(w))
        d[k].append(v)
    return d


def one(d, k, default=0):
    return d.get(k, [default])[-1]


def text(d, k):
    return one(d, k, b"").decode()


def vec(b, n=3, defaults=None):
    f = fields(b)
    return [one(f, i + 1, defaults[i] if defaults else 0) for i in range(n)]


def rotate(q, v):
    x, y, z, w = q
    vx, vy, vz = v
    tx = 2 * (y * vz - z * vy)
    ty = 2 * (z * vx - x * vz)
    tz = 2 * (x * vy - y * vx)
    return [
        vx + w * tx + y * tz - z * ty,
        vy + w * ty + z * tx - x * tz,
        vz + w * tz + x * ty - y * tx,
    ]


def _rotation_matrix(q):
    x, y, z, w = q
    return (
        (1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)),
        (2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)),
        (2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)),
    )


class TransformCache:
    """Memoised world affine transform per object in one decoded tree.

    point() previously recursed the whole parent chain for every object and
    every slot (1M+ slots). Composing each object's world matrix once makes
    each lookup a single matrix-vector product. Results are rounded to
    3-5 decimals by callers; composition order differences are far below
    that. Cycle/missing-parent/missing-transform errors match point().
    """

    def __init__(self, objects):
        self.objects = objects
        self.cache = {}

    def world(self, obj):
        cached = self.cache.get(obj["id"])
        if cached is not None:
            return cached
        chain = []
        seen = set()
        current = obj
        while current["id"] not in self.cache:
            if current["id"] in seen:
                raise ValueError("parent cycle")
            seen.add(current["id"])
            if current["trs"] is None:
                raise ValueError("missing transform")
            chain.append(current)
            if not current["parent"]:
                break
            if current["parent"] not in self.objects:
                raise ValueError("missing parent")
            current = self.objects[current["parent"]]
        # Compose from the root down so parents are cached before children.
        matrix, offset = self.cache.get(
            chain[-1]["parent"], (((1, 0, 0), (0, 1, 0), (0, 0, 1)), (0, 0, 0))
        ) if chain[-1]["parent"] else (((1, 0, 0), (0, 1, 0), (0, 0, 1)), (0, 0, 0))
        for node in reversed(chain):
            position, quaternion, scale = node["trs"]
            rotation = _rotation_matrix(quaternion)
            local = tuple(
                tuple(rotation[row][col] * scale[col] for col in range(3))
                for row in range(3)
            )
            composed = tuple(
                tuple(
                    sum(matrix[row][k] * local[k][col] for k in range(3))
                    for col in range(3)
                )
                for row in range(3)
            )
            shifted = tuple(
                sum(matrix[row][k] * position[k] for k in range(3)) + offset[row]
                for row in range(3)
            )
            matrix, offset = composed, shifted
            self.cache[node["id"]] = (matrix, offset)
        return self.cache[obj["id"]]

    def point(self, obj, v):
        matrix, offset = self.world(obj)
        return [
            sum(matrix[row][k] * v[k] for k in range(3)) + offset[row]
            for row in range(3)
        ]


def point(obj, v, objects, seen=None, cache=None):
    if cache is not None:
        return cache.point(obj, v)
    seen = set() if seen is None else seen
    if obj["id"] in seen:
        raise ValueError("parent cycle")
    seen.add(obj["id"])
    if obj["trs"] is None:
        raise ValueError("missing transform")
    p, q, s = obj["trs"]
    v = rotate(q, [a * b for a, b in zip(v, s)])
    v = [a + b for a, b in zip(v, p)]
    if obj["parent"]:
        if obj["parent"] not in objects:
            raise ValueError("missing parent")
        return point(objects[obj["parent"]], v, objects, seen)
    return v


# Decode authored object trees and retain parent transforms for later world-coordinate expansion.
def decode_tree(b, source):
    p = 0
    h, p = msg(b, p)
    h = fields(h)
    assert one(h, 1) == 1369164567 and one(h, 2) == 4
    h, p = msg(b, p)
    count = one(fields(h), 1)
    objects = {}
    for _ in range(count):
        m, p = msg(b, p)
        d = fields(m)
        o = dict(
            id=text(d, 6),
            cid=text(d, 7),
            parent=text(d, 8),
            trs=None,
            slots=[],
            slot=None,
            components={},
        )
        m, p = msg(b, p)
        nc = one(fields(m), 1)
        for _ in range(nc):
            m, p = msg(b, p)
            typ = text(fields(m), 1)
            m, p = msg(b, p)
            if typ in ["LargeWorldBatchRoot", "AtmosphereVolume"]:
                o["components"][typ] = fields(m)
            if typ == "UnityEngine.Transform":
                f = fields(m)
                o["trs"] = (
                    vec(one(f, 1, b"")),
                    vec(one(f, 2, b""), 4, [0, 0, 0, 1]),
                    vec(one(f, 3, b""), 3, [1, 1, 1]),
                )
            elif typ == "EntitySlotsPlaceholder":
                o["slots"] = [fields(v) for v in fields(m).get(2, [])]
            elif typ == "EntitySlot":
                o["slot"] = fields(m)
        objects[o["id"]] = o
    assert p == len(b), (p, len(b))
    return objects


def jsonc(path):
    s = path.read_text(encoding="utf-8-sig")
    s = re.sub(
        r'"(?:\\.|[^"\\])*"|//[^\n]*|/\*[\s\S]*?\*/',
        lambda m: "" if m[0].startswith(("//", "/*")) else m[0],
        s,
    )
    return json.loads(s, strict=False)


def enum(path):
    return {
        int(n): name
        for name, n in re.findall(
            r"^\s*(\w+)\s*=\s*(\d+)", path.read_text(encoding="utf-8-sig"), re.M
        )
    }


_EXCLUDED_CIDS = {
    "55d7ab35-de97-4d95-af6c-ac8d03bb54ca",
    "a73f17b9-2607-467a-95b9-b24bd0f65e69",
}


def _ingest_tree(b, src, origin, result):
    objects = decode_tree(b, src)
    result["stats"]["objects_decoded"] += len(objects)
    # OnBatchObjectsLoaded explicitly resets the batch root's world position.
    if src.startswith("BatchObjectsCache/"):
        batch = [int(v) for v in Path(src).stem.split("-")[-3:]]
        for obj in objects.values():
            if not obj["parent"] and obj["trs"]:
                old, q, scale = obj["trs"]
                new = [v * 160 + off for v, off in zip(batch, origin)]
                if any(abs(a - b) > 0.01 for a, b in zip(old, new)):
                    result["stats"]["batch_root_positions_corrected"] += 1
                obj["trs"] = (new, q, scale)
    cache = TransformCache(objects)
    for o in objects.values():
        try:
            pos = cache.point(o, [0, 0, 0])
        except ValueError as e:
            result["stats"][str(e)] += 1
            continue
        if not all(math.isfinite(v) and abs(v) < 20000 for v in pos):
            result["stats"]["invalid_position"] += 1
            continue
        if not o["parent"]:
            result["anchors"].append([src, *pos])
        if o["cid"] and o["cid"] not in _EXCLUDED_CIDS:
            result["points"].append(
                [o["cid"], *[round(v, 3) for v in pos], src, o["id"]]
            )
        for i, f in enumerate(o["slots"]):
            loc = vec(one(f, 5, b""))
            xyz = cache.point(o, loc)
            result["slots"].append(
                [
                    *[round(v, 3) for v in xyz],
                    one(f, 2),
                    one(f, 3),
                    round(one(f, 4, 1), 5),
                    src,
                    f"{o['id']}:{i}",
                ]
            )
        if o["slot"]:
            f = o["slot"]
            allowed = sum(1 << v for v in f.get(2, []) if isinstance(v, int))
            result["slots"].append(
                [
                    *[round(v, 3) for v in pos],
                    one(f, 4),
                    allowed,
                    round(one(f, 7, 1), 5),
                    src,
                    o["id"],
                ]
            )


def _process_file(job):
    """Decode one cache file; partial results survive a mid-file error,
    matching the previous serial behaviour."""
    folder, path, origin = job
    src = folder + "/" + Path(path).name
    result = dict(
        points=[], slots=[], anchors=[], stats=collections.Counter(), error=None
    )
    try:
        b = Path(path).read_bytes()
        if folder == "BatchObjectsCache":
            _ingest_tree(b, src, origin, result)
        else:
            m, p = msg(b, 0)
            h = fields(m)
            assert one(h, 1) in (9, 10)
            for _ in range(one(h, 2)):
                m, p = msg(b, p)
                f = fields(m)
                for k in [3, 4, 5]:
                    n = one(f, k)
                    if n:
                        _ingest_tree(b[p : p + n], src, origin, result)
                    p += n
            assert p == len(b)
        result["stats"][folder + "_ok"] += 1
    except Exception as e:  # noqa: BLE001 - reported in extraction report
        result["error"] = [src, str(e)]
    result["stats"] = dict(result["stats"])
    return result



def run():
    ensure_dir(OUT, exist_ok=True)
    enumtech = enum(EVIDENCE / "TechType.cs")
    biometypes = enum(EVIDENCE / "BiomeType.cs")
    lang = jsonc(GAME / "StreamingAssets/SNUnmanagedData/LanguageFiles/English.json")
    # prefabs.db is a BinaryWriter count followed by length-prefixed classId/path pairs.
    b = (GAME / "StreamingAssets/SNUnmanagedData/prefabs.db").read_bytes()
    count = struct.unpack_from("<i", b)[0]
    p = 4
    prefabs = {}
    for _ in range(count):
        k, p = msg(b, p)
        v, p = msg(b, p)
        prefabs[k.decode()] = v.decode()
    assert p == len(b)
    world = {}
    for block in (
        (BASE / "evidence/WorldEntityData.txt")
        .read_text(encoding="utf-8-sig")
        .split("WorldEntityInfo data")[1:]
    ):
        cid = re.search(r'string classId = "([^"]+)"', block)[1]
        world[cid] = dict(
            tech=int(re.search(r"techType = (\d+)", block)[1]),
            slot=int(re.search(r"slotType = (\d+)", block)[1]),
        )
    dist = jsonc(EVIDENCE / "textassets/EntityDistributions.txt")
    candidates = collections.defaultdict(list)
    for cid, v in dist.items():
        if cid == "None" or cid not in world:
            continue
        for d in v["distribution"]:
            if d["count"] > 0 and d["probability"] > 0:
                candidates[d["biome"]].append(
                    dict(
                        cid=cid,
                        count=d["count"],
                        weight=d["probability"],
                        slot=world[cid]["slot"],
                    )
                )
    types = []
    typeidx = {}

    def entity(cid):
        if cid not in typeidx:
            tech = world.get(cid, {}).get("tech", 0)
            key = enumtech.get(tech, "") if tech else ""
            path = prefabs.get(cid, cid)
            raw = Path(path).stem
            name = lang.get(key) if key else None
            name = name or re.sub(r"[_]+", " ", raw)
            typeidx[cid] = len(types)
            types.append(dict(id=cid, name=name, prefab=path, tech=key))
        return typeidx[cid]

    points = []
    slots = []
    errors = []
    stats = collections.Counter()
    seen = set()
    anchors = []

    jobs = [
        (folder, str(path), ORIGIN)
        for folder in ["BatchObjectsCache", "CellsCache"]
        for path in sorted((BUILD / folder).glob("*.bin"))
    ]
    workers = int(os.environ.get("ATLAS_WORLD_WORKERS", "0")) or min(
        4, max(1, (os.cpu_count() or 2) // 2)
    )
    results = None
    if workers > 1 and len(jobs) > 8:
        try:
            import concurrent.futures

            with concurrent.futures.ProcessPoolExecutor(
                max_workers=workers
            ) as pool:
                # map() preserves job order, so merging below is identical
                # to the serial decode regardless of completion order.
                results = list(pool.map(_process_file, jobs, chunksize=16))
        except Exception:
            results = None
    if results is None:
        results = [_process_file(job) for job in jobs]
    for result in results:
        stats.update(result["stats"])
        anchors.extend(result["anchors"])
        slots.extend(result["slots"])
        for cid, x, y, z, src, uid in result["points"]:
            if uid in seen:
                continue
            seen.add(uid)
            points.append([entity(cid), x, y, z, src, uid])
            stats["placed_objects"] += 1
        if result["error"]:
            errors.append(result["error"])
    # Biome grid format verified in BiomeMapData.LoadIndexData.
    grid = (BUILD / "biomeMap.bin").read_bytes()
    w, h = grid[-2] * 64, grid[-1] * 64
    assert len(grid) == w * h + 2
    (OUT / "biomes.bin").write_bytes(grid[:-2])
    biomes = (BUILD / "biomes.csv").read_text(encoding="utf-8-sig").splitlines()[1:]
    data = dict(
        width=w,
        height=h,
        world_size=4096,
        origin=ORIGIN,
        game_id="below-zero" if is_below_zero(GAME) else "subnautica",
        layer_names=BZ_LAYERS if is_below_zero(GAME) else SN_LAYERS,
        small_cave_names=BZ_SMALL_CAVES if is_below_zero(GAME) else [],
        biomes=biomes,
        types=types,
        points=points,
        slots=slots,
        slot_biomes={str(k): v for k, v in biometypes.items()},
        candidates={
            str(k): [{**v, "entity": entity(v["cid"])} for v in vals]
            for k, vals in candidates.items()
        },
    )
    # entity() can add candidate-only entries; list reference is shared.
    # Compact records avoid duplicating source filenames across 1M+ slots.
    sources = sorted({p[4] for p in points} | {p[6] for p in slots})
    srcidx = {v: i for i, v in enumerate(sources)}
    with (OUT / "objects.bin").open("wb") as f:
        for t, x, y, z, src, uid in points:
            f.write(struct.pack("<fffII", x, y, z, t, srcidx[src]))
    with (OUT / "slots.bin").open("wb") as f:
        for x, y, z, biome, mask, density, src, uid in slots:
            f.write(struct.pack("<fffIIfI", x, y, z, biome, mask, density, srcidx[src]))
    data.pop("points")
    data.pop("slots")
    data["sources"] = sources
    (OUT / "metadata.json").write_text(
        json.dumps(data, separators=(",", ":")), encoding="utf-8"
    )
    report = dict(
        stats=stats,
        slots=len(slots),
        types=len(types),
        errors=errors,
        grid=[w, h],
        root_anchor_samples=anchors[:8],
    )
    (OUT / "extraction-report.json").write_text(
        json.dumps(report, indent=2), encoding="utf-8"
    )
    print(json.dumps(report, indent=2)[:2500])


if __name__ == "__main__":
    run()
