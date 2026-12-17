"""Shared, content-addressed AssetStudio export cache with batched prefab dumps.

One AssetStudio process can load many staged bundles at once.  Previously the
prefab preparation stages spawned one ``dotnet`` process per prefab stem and
the orchestrator re-exported the same large bundles (main scene,
``resources.assets``) for every consumer.  This module provides:

* ``ExportCache.export`` -- a single export served from a retained cache
  keyed by the source fingerprint (name/size/mtime), the exact AssetStudio
  options and the managed-assembly fingerprint, so identical requests are
  exported once per game version, including across reimports.
* ``ExportCache.export_many`` -- many same-option bundle exports in a few
  batched AssetStudio processes (staged hard links, ``-g fileName``), split
  back into the exact per-bundle directory layout consumers already expect.

Correctness rules: a batched result is only used when every job maps to
exactly one serialized source (identified by the prefab container recorded in
``assets.xml``) and every listed asset file is present.  Anything ambiguous
falls back to the previous one-process-per-bundle export for that chunk, and
batching is disabled for the rest of the process.  Cache entries are written
to a temporary directory, validated against a file manifest, then atomically
renamed; a corrupt or partial entry is discarded and re-exported.
Materialisation copies (never hard-links) into the destination because some
consumers write into their export directory.
"""

import concurrent.futures
import hashlib
import json
import os
import shutil
import subprocess
import threading
import uuid
import xml.etree.ElementTree as ET
from pathlib import Path

VERSION = 1
MANIFEST = "atlas-export-cache.json"
MAX_BATCH_BYTES = 32 * 1024 * 1024
MAX_BATCH_FILES = 24


def _stat_fingerprint(path):
    path = Path(path)
    if path.is_dir():
        return [
            [str(p.relative_to(path)), p.stat().st_size, p.stat().st_mtime_ns]
            for p in sorted(path.rglob("*"))
            if p.is_file()
        ]
    stat = path.stat()
    return [[path.name, stat.st_size, stat.st_mtime_ns]]


def managed_fingerprint(managed):
    """MonoBehaviour dumps depend on the game assemblies; key on them too."""
    assembly = Path(managed) / "Assembly-CSharp.dll"
    return _stat_fingerprint(assembly) if assembly.is_file() else []


def cache_key(source, options, extra=()):
    payload = [VERSION, _stat_fingerprint(source), list(options), list(extra)]
    return hashlib.sha256(json.dumps(payload).encode()).hexdigest()[:32]


def _manifest(folder):
    return {
        str(p.relative_to(folder)): [p.stat().st_size, p.stat().st_mtime_ns]
        for p in sorted(folder.rglob("*"))
        if p.is_file() and p.name != MANIFEST
    }


def _valid_entry(folder):
    marker = folder / MANIFEST
    if not marker.is_file():
        return False
    try:
        recorded = json.loads(marker.read_text(encoding="utf-8-sig"))["files"]
    except (ValueError, KeyError, OSError):
        return False
    return recorded == _manifest(folder)


def _materialise(entry, destination):
    destination = Path(destination)
    if destination.exists():
        shutil.rmtree(destination)
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(
        entry, destination, ignore=shutil.ignore_patterns(MANIFEST)
    )


def _chunks(jobs):
    group, size = [], 0
    for job in jobs:
        n = Path(job["source"]).stat().st_size
        if group and (size + n > MAX_BATCH_BYTES or len(group) >= MAX_BATCH_FILES):
            yield group
            group, size = [], 0
        group.append(job)
        size += n
    if group:
        yield group


def _batched_options(options, filter_ids=None):
    """Rewrite per-bundle options for one multi-bundle AssetStudio load."""
    result = []
    skip = False
    for index, option in enumerate(options):
        if skip:
            skip = False
            continue
        if option == "-g":
            result += ["-g", "fileName"]
            skip = True
        elif option == "--filter-by-pathid" and filter_ids is not None:
            result += [option, ",".join(filter_ids)]
            skip = True
        elif option == "--max-export-tasks":
            skip = True
        else:
            result.append(option)
    if "-g" not in result:
        result += ["-g", "fileName"]
    if "--export-asset-list" not in result:
        result += ["--export-asset-list", "xml"]
    result += ["--max-export-tasks", "2"]
    return result


class ExportCache:
    """AssetStudio exports shared across consumers and reimports.

    ``runner`` optionally replaces the subprocess call (the orchestrator
    passes its progress/cancel-aware runner); it receives the full command
    list and must raise on failure.  ``extra_fingerprint`` values (for
    example the managed assembly stat) are mixed into every cache key.
    """

    def __init__(
        self,
        root,
        dotnet,
        assetstudio,
        managed,
        runner=None,
        extra_fingerprint=(),
        workers=None,
    ):
        self.root = Path(root)
        self.dotnet = str(dotnet)
        self.assetstudio = Path(assetstudio)
        self.managed = Path(managed)
        self.runner = runner
        self.extra = list(extra_fingerprint)
        if self.assetstudio.is_file():
            # A different AssetStudio build may export differently.
            self.extra += _stat_fingerprint(self.assetstudio)
        self.workers = workers or min(4, os.cpu_count() or 2)
        self._batching = True
        self._lock = threading.Lock()

    # -- single export ----------------------------------------------------
    def _command(self, source, destination, options):
        return [
            self.dotnet,
            str(self.assetstudio),
            str(source),
            "-o",
            str(destination),
            "--assembly-folder",
            str(self.managed),
            *[str(o) for o in options],
        ]

    def _run(self, command, log=None):
        if self.runner is not None:
            self.runner(command)
            return
        env = dict(os.environ, DOTNET_ROLL_FORWARD="Major")
        if log is not None:
            Path(log).parent.mkdir(parents=True, exist_ok=True)
            with Path(log).open("a", encoding="utf-8") as stream:
                subprocess.run(
                    command, env=env, stdout=stream, stderr=stream, check=True
                )
        else:
            subprocess.run(command, env=env, check=True)

    def _store(self, key, produced):
        """Validate and atomically publish a produced export directory."""
        (produced / MANIFEST).write_text(
            json.dumps({"version": VERSION, "files": _manifest(produced)}) + "\n",
            encoding="utf-8",
        )
        entry = self.root / key
        with self._lock:
            if _valid_entry(entry):
                shutil.rmtree(produced, ignore_errors=True)
                return entry
            if entry.exists():
                shutil.rmtree(entry)
            os.replace(produced, entry)
        return entry

    def _entry_for(self, source, options):
        key = cache_key(source, options, self.extra)
        entry = self.root / key
        return key, entry if _valid_entry(entry) else None

    def cached(self, source, options):
        return self._entry_for(Path(source), [str(o) for o in options])[1] is not None

    def export(self, source, destination, options, log=None):
        """Export one source, reusing the cache when the request repeats."""
        source, destination = Path(source), Path(destination)
        options = [str(o) for o in options]
        self.root.mkdir(parents=True, exist_ok=True)
        key, entry = self._entry_for(source, options)
        if entry is None:
            produced = self.root / (".tmp-" + uuid.uuid4().hex)
            produced.mkdir(parents=True)
            try:
                self._run(self._command(source, produced, options), log)
                entry = self._store(key, produced)
            except BaseException:
                shutil.rmtree(produced, ignore_errors=True)
                raise
        _materialise(entry, destination)
        return destination

    # -- batched export ---------------------------------------------------
    def export_many(self, jobs):
        """Export many bundles; ``jobs`` are dicts with source/destination/
        options and an optional ``stem`` (prefab stem used to identify the
        serialized source in the batched asset list) and ``log``.

        Returns ``{destination: source_name}`` for jobs whose serialized
        source was identified, which lets a follow-up filtered export (for
        example raw colliders) split its batch the same way.
        """
        self.root.mkdir(parents=True, exist_ok=True)
        identified = {}
        pending = []
        for job in jobs:
            job = dict(job)
            job["source"] = Path(job["source"])
            job["destination"] = Path(job["destination"])
            job["options"] = [str(o) for o in job["options"]]
            key, entry = self._entry_for(job["source"], job["options"])
            job["key"] = key
            if entry is not None:
                _materialise(entry, job["destination"])
                source = _single_source(job["destination"])
                if source:
                    identified[job["destination"]] = source
            else:
                pending.append(job)
        groups = {}
        for job in pending:
            # Jobs differing only by --filter-by-pathid values batch together
            # with the union of ids; the split keeps each job's subset.
            normalised = []
            skip = False
            for option in job["options"]:
                if skip:
                    normalised.append("*")
                    skip = False
                else:
                    normalised.append(option)
                    skip = option == "--filter-by-pathid"
            groups.setdefault(tuple(normalised), []).append(job)
        for options, group in groups.items():
            # Deterministic chunking regardless of caller ordering.
            group.sort(key=lambda j: (j["source"].name, str(j["destination"])))
            chunks = list(_chunks(group))
            with concurrent.futures.ThreadPoolExecutor(
                max_workers=self.workers
            ) as pool:
                results = list(
                    pool.map(
                        lambda c: self._export_chunk(c, c[0]["options"]), chunks
                    )
                )
            for result in results:
                identified.update(result)
        return identified

    def _export_chunk(self, chunk, options):
        if self._batching and len(chunk) > 1:
            try:
                return self._export_batched(chunk, options)
            except _BatchSplitError:
                # Layout assumptions did not hold for this AssetStudio/game
                # combination; never pay for a wasted batch again.
                self._batching = False
        for job in chunk:
            self.export(
                job["source"],
                job["destination"],
                job["options"],
                log=job.get("log"),
            )
        return {
            job["destination"]: source
            for job in chunk
            if (source := _single_source(job["destination"]))
        }

    def _export_batched(self, chunk, options):
        staging = self.root / (".stage-" + uuid.uuid4().hex)
        produced = self.root / (".tmp-" + uuid.uuid4().hex)
        try:
            bundles = staging / "bundles"
            bundles.mkdir(parents=True)
            for job in chunk:
                target = bundles / job["source"].name
                try:
                    os.link(job["source"], target)
                except OSError:
                    shutil.copy2(job["source"], target)
            produced.mkdir(parents=True)
            filter_ids = None
            if any(job.get("filter_ids") for job in chunk):
                filter_ids = sorted(
                    {i for job in chunk for i in job.get("filter_ids", [])},
                    key=lambda v: (len(v), v),
                )
            self._run(
                self._command(
                    bundles, produced, _batched_options(options, filter_ids)
                ),
                log=chunk[0].get("log"),
            )
            splits = _split_batch(produced, chunk)
            identified = {}
            try:
                for job, source, folder in splits:
                    entry = self._store(job["key"], folder)
                    _materialise(entry, job["destination"])
                    identified[job["destination"]] = source
            finally:
                for _, _, folder in splits:
                    shutil.rmtree(folder, ignore_errors=True)
            return identified
        finally:
            shutil.rmtree(staging, ignore_errors=True)
            shutil.rmtree(produced, ignore_errors=True)


class _BatchSplitError(Exception):
    pass


def _single_source(folder):
    assets = Path(folder) / "assets.xml"
    if not assets.is_file():
        return None
    try:
        sources = {
            Path(e.findtext("Source") or "").name
            for e in ET.parse(assets).getroot()
        }
    except ET.ParseError:
        return None
    return sources.pop() if len(sources) == 1 else None


def _split_batch(produced, chunk):
    """Split one batched export into per-bundle folders.

    Raises _BatchSplitError unless every job maps to exactly one serialized
    source via its prefab container and every listed asset file exists in
    that source's export folder.
    """
    assets = produced / "assets.xml"
    if not assets.is_file():
        raise _BatchSplitError("batched export has no assets.xml")
    try:
        root = ET.parse(assets).getroot()
    except ET.ParseError as error:
        raise _BatchSplitError("unparseable batched assets.xml") from error
    by_source = {}
    for entry in root:
        source = Path(entry.findtext("Source") or "").name
        if not source:
            raise _BatchSplitError("asset without a source")
        by_source.setdefault(source, []).append(entry)
    stems = {}
    for job in chunk:
        stem = (job.get("stem") or job["source"].name.split(".prefab_")[0]).lower()
        if stem in stems:
            raise _BatchSplitError("duplicate prefab stem in batch: " + stem)
        stems[stem] = job
    claimed = {}
    known = {
        job["source_name"]: job
        for job in chunk
        if job.get("source_name") in by_source
    }
    for source, entries in by_source.items():
        if source in known:
            stem = next(s for s, j in stems.items() if j is known[source])
            if stem in claimed:
                raise _BatchSplitError("two sources claim prefab " + stem)
            claimed[stem] = source
            continue
        owners = set()
        for entry in entries:
            container = (entry.findtext("Container") or "").replace("\\", "/")
            stem = Path(container).stem.lower()
            if stem in stems:
                owners.add(stem)
        if len(owners) != 1:
            raise _BatchSplitError(
                f"source {source} maps to {len(owners)} batch jobs"
            )
        stem = owners.pop()
        if stem in claimed:
            raise _BatchSplitError("two sources claim prefab " + stem)
        claimed[stem] = source
    if set(claimed) != set(stems):
        raise _BatchSplitError("batch is missing prefab sources")
    result = []
    for stem, job in stems.items():
        source = claimed[stem]
        folder = produced.parent / (".split-" + uuid.uuid4().hex)
        folder.mkdir(parents=True)
        exported = produced / source
        if exported.is_dir():
            for path in sorted(exported.rglob("*")):
                if path.is_file():
                    target = folder / path.relative_to(exported)
                    target.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(path, target)
        # Every asset the list promises must have been exported; dump mode
        # writes <PathID>.txt.  Other modes are checked by file presence of
        # any file carrying the PathID stem.
        entries = by_source[source]
        if job.get("filter_ids"):
            wanted = set(job["filter_ids"])
            entries = [e for e in entries if e.findtext("PathID") in wanted]
            # The union filter may have exported same-PathID assets from this
            # source for another job; keep only this job's subset.
            for path in list(folder.rglob("*")):
                if path.is_file() and path.stem not in wanted:
                    path.unlink()
        present = {p.stem for p in folder.rglob("*") if p.is_file()}
        for entry in entries:
            if entry.findtext("PathID") not in present:
                shutil.rmtree(folder, ignore_errors=True)
                raise _BatchSplitError("missing exported asset file")
        document = ET.Element(root.tag, root.attrib)
        for entry in entries:
            document.append(entry)
        ET.ElementTree(document).write(
            folder / "assets.xml", encoding="utf-8", xml_declaration=True
        )
        result.append((job, source, folder))
    return result
