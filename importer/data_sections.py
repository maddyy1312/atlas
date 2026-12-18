"""Authored dataset ownership and metadata links for independent cache updates."""

import json
from pathlib import Path

# This catalog mirrors distribution/data-sections.json, which the Rust manager embeds.
# Keep keys, groups, prerequisites, and owned files aligned across both consumers.
CATALOG = json.loads(
    (Path(__file__).resolve().parents[1] / "distribution/data-sections.json").read_text(
        encoding="utf-8-sig"
    )
)
GROUPS = {
    "map": "Map",
    "crafting": "Crafting",
    "encyclopedia": "Encyclopedia",
    "events": "Events",
    "base planning": "Base Planning",
}


# Use the authored ownership catalog as the single source of truth for import and deletion boundaries.
def selected(key, game="subnautica"):
    available = [
        part
        for part in CATALOG
        if game in part.get("games", ["subnautica", "below-zero"])
    ]
    if key == "all":
        return available
    if key in GROUPS:
        return [p for p in available if p["group"] == GROUPS[key]]
    parts = [p for p in available if p["key"] == key]
    if not parts:
        raise ValueError("Dataset is unavailable for " + game + ": " + key)
    return parts


def files(key, game="subnautica"):
    return [name for part in selected(key, game) for name in part["files"]]


def same_file(source, destination):
    """True when both paths name one inode (hardlink finalisation shares
    files between the build tree and the published dataset)."""
    import os

    try:
        return os.path.samefile(source, destination)
    except OSError:
        return False


def copy_file(source, destination):
    """Copy a file, skipping the copy when source and destination are the
    same inode. Seeding build/data from the published dataset after a
    hardlinked publication would otherwise raise SameFileError (and a
    truncating copy would destroy the shared file)."""
    import shutil

    if same_file(source, destination):
        return destination
    return shutil.copy2(source, destination)


def read(root, name, default=None):
    file = root / name
    return (
        json.loads(file.read_text(encoding="utf-8-sig")) if file.is_file() else default
    )


def icon_index(root):
    index = read(root, "crafting-icons.json")
    if index is not None:
        return index
    return {
        i["tech_type"]: i["icon"]
        for i in read(root, "recipes.json", [])
        if i.get("icon")
    }


def apply_icons(items, index, root):
    for item in items:
        value = index.get(item.get("tech_type"))
        item.pop("icon", None)
        if value and (root / value).is_file():
            item["icon"] = value
    return items


def audio_index(doc):
    return dict(
        tracks={
            e["id"]: {k: e[k] for k in ["audio", "unavailable_audio"] if k in e}
            for e in doc["events"]
        },
        extra_events=[
            {k: v for k, v in e.items() if k not in ["audio", "unavailable_audio"]}
            for e in doc["events"]
            if e["id"].startswith(("runtime:", "music:", "bank-audio:"))
            or " @" in e.get("source", "")
        ],
        media_version=doc.get("media_version", 0),
    )


# Reconnect optional media to event records without requiring the event text to be extracted again.
def apply_audio(doc, index, root):
    ids = {e["id"] for e in doc["events"]}
    for extra in index.get("extra_events", []):
        if extra["id"] not in ids:
            doc["events"].append(extra.copy())
            ids.add(extra["id"])
    for event in doc["events"]:
        value = index.get("tracks", {}).get(event["id"], {})
        event["audio"] = [
            t for t in value.get("audio", []) if (root / t["path"]).is_file()
        ]
        event["unavailable_audio"] = value.get("unavailable_audio", [])
    doc["media_version"] = (
        index.get("media_version", 0) if (root / "event-audio").is_dir() else 0
    )
    return doc


def clone_unchanged(source, destination, progress=None):
    """Link immutable datasets into staging; replacements must unlink before writing.

    The manifest is copied because the staging manifest is edited in place. No
    unchanged dataset is opened for writing by the import activation path.
    """
    import os, shutil, time

    last = 0.0
    count = 0

    def link(src, dst):
        nonlocal last, count
        count += 1
        if progress and time.monotonic() - last >= 0.5:
            progress(count, Path(src).name)
            last = time.monotonic()
        if Path(src).name == "manifest.json":
            return copy_file(src, dst)
        try:
            os.link(src, dst)
        except OSError:
            copy_file(src, dst)
        return dst

    shutil.copytree(source, destination, copy_function=link)


def staged_hashes(ready, source, previous, progress=None, known=None):
    """Stream checksums; reuse unchanged inodes and report bytes checked.

    ``known`` carries hashes computed while copying (keyed by ready-relative
    path). Remaining files hash in parallel; hashlib releases the GIL on
    large blocks, and results are assembled in sorted path order.
    """
    import concurrent.futures, hashlib, threading, time

    known = known or {}
    paths = [
        p
        for p in sorted(ready.rglob("*"))
        if p.relative_to(ready).parts[0] != "map-imports"
        and p.is_file()
        and p.name != "manifest.json"
    ]
    total = sum(p.stat().st_size for p in paths)
    done = 0
    last = 0.0
    lock = threading.Lock()
    result = {}

    def report(name, force=False):
        nonlocal last
        if progress and (force or time.monotonic() - last >= 0.5):
            progress(done / max(1, total), name)
            last = time.monotonic()

    def hash_file(path):
        digest = hashlib.sha256()
        with path.open("rb") as stream:
            while block := stream.read(1024 * 1024):
                digest.update(block)
        return digest.hexdigest()

    pending = []
    for path in paths:
        name = path.relative_to(ready).as_posix()
        stat = path.stat()
        entry = previous.get(name)
        old = source / name
        same = (
            old.is_file()
            and old.stat().st_ino == stat.st_ino
            and old.stat().st_dev == stat.st_dev
        )
        if name in known and known[name].get("bytes") == stat.st_size:
            result[name] = known[name]
            done += stat.st_size
        elif same and entry and entry.get("bytes") == stat.st_size:
            result[name] = entry
            done += stat.st_size
        else:
            pending.append((name, path, stat.st_size))
        report(name)
    if pending:
        workers = min(4, len(pending))
        with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
            futures = {
                pool.submit(hash_file, path): (name, size)
                for name, path, size in pending
            }
            for future in concurrent.futures.as_completed(futures):
                name, size = futures[future]
                result[name] = {"bytes": size, "sha256": future.result()}
                with lock:
                    done += size
                    report(name)
    if progress:
        progress(1.0, "Checksums complete")
    return {name: result[name] for name in sorted(result)}


def copy_progress(source, target, progress):
    """Stage a dataset, hardlinking where possible.

    Files that cannot be linked (cross-device) are copied and hashed during
    the copy. Returns {target-relative path: {"bytes", "sha256"}} for copied
    files so finalisation does not read them again. Linked files share an
    inode with the build tree; callers that later rewrite staged data must
    unlink before writing (see Importer.cached_stage).
    """
    import hashlib, os, shutil, time

    paths = (
        [p for p in source.rglob("*") if p.is_file()] if source.is_dir() else [source]
    )
    total = sum(p.stat().st_size for p in paths)
    done = 0
    last = 0.0
    hashes = {}
    if source.is_dir():
        target.mkdir(parents=True, exist_ok=True)
        for folder in source.rglob("*"):
            if folder.is_dir():
                (target / folder.relative_to(source)).mkdir(
                    parents=True, exist_ok=True
                )
    for path in paths:
        destination = target / path.relative_to(source) if source.is_dir() else target
        destination.parent.mkdir(parents=True, exist_ok=True)
        size = path.stat().st_size
        if same_file(path, destination):
            # Already staged as a hardlink to the source; copying would
            # truncate the shared inode.
            done += size
            continue
        try:
            os.link(path, destination)
        except OSError:
            digest = hashlib.sha256()
            with path.open("rb") as reader, destination.open("wb") as writer:
                while block := reader.read(1024 * 1024):
                    writer.write(block)
                    digest.update(block)
            shutil.copystat(path, destination)
            key = (
                destination.relative_to(target).as_posix()
                if source.is_dir()
                else destination.name
            )
            hashes[key] = {"bytes": size, "sha256": digest.hexdigest()}
        done += size
        if time.monotonic() - last >= 0.5:
            progress(done / max(1, total), path.name)
            last = time.monotonic()
    progress(1.0, source.name)
    return hashes

def cleanup_import_work(scratch, build):
    """Retain reusable terrain and encyclopedia caches; discard unrelated exports."""
    import shutil

    work = build / "work"
    data = build / "data"
    reusable = any(
        (work / name).exists()
        for name in (
            "encyclopedia-prefabs",
            "encyclopedia-textures",
            "terrain-cache",
            "base-models",
            "object-models",
            "base-planner",
            "asset-export-cache",
            "event-audio-cache",
            "section-cache",
            "terrain-colours-materials",
        )
    )
    if not reusable:
        shutil.rmtree(scratch)
        return

    def prune(folder, keep):
        if not folder.is_dir():
            return
        for path in folder.iterdir():
            if path.name in keep:
                continue
            if path.is_dir():
                shutil.rmtree(path)
            else:
                path.unlink()

    prune(scratch, {"build", "source-fingerprint.json", "import.log"})
    prune(build, {"work", "data"})
    prune(
        work,
        {
            "encyclopedia-prefabs",
            "encyclopedia-textures",
            "terrain-cache",
            "base-models",
            "object-models",
            "base-planner",
            "asset-export-cache",
            "event-audio-cache",
            "section-cache",
            "terrain-colours-materials",
        },
    )
    prune(
        work / "encyclopedia-prefabs",
        {"bundle-cache", "parsed-prefabs", "parsed-models"},
    )
    prune(work / "encyclopedia-textures", {"texture-batches", "bindings"})
    # Cached parsed records point at these immutable geometry outputs on reimport.
    prune(data, {"encyclopedia-models", "encyclopedia-prefab-data.json"})
