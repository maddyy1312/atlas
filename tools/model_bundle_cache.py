"""Bounded, source-qualified AssetStudio batches shared across encyclopedia objects.

Each source bundle is loaded once per batch rather than once per consumer. Dump
only hierarchy/material/gameplay objects; mesh/texture binary dumps are wasteful.
Cache keys describe source bytes/mtime and export format, not Python file edits.
"""

import concurrent.futures, hashlib, json, os, subprocess, xml.etree.ElementTree as ET
from pathlib import Path

DUMP_TYPES = {
    "GameObject",
    "Transform",
    "MeshFilter",
    "MeshRenderer",
    "SkinnedMeshRenderer",
    "Material",
    "MonoBehaviour",
}
VERSION = 1


def batches(paths, max_bytes=32 * 1024 * 1024, max_files=24):
    group = []
    size = 0
    for path in sorted(set(paths)):
        n = path.stat().st_size
        if group and (size + n > max_bytes or len(group) >= max_files):
            yield group
            group = []
            size = 0
        group.append(path)
        size += n
    if group:
        yield group


def key(paths):
    return hashlib.sha256(
        json.dumps(
            [VERSION, [(p.name, p.stat().st_size, p.stat().st_mtime_ns) for p in paths]]
        ).encode()
    ).hexdigest()[:24]


def rows(folder):
    result = []
    for asset in ET.parse(folder / "assets.xml").getroot():
        ident = int(asset.findtext("PathID"))
        source = Path(asset.findtext("Source")).name
        name = asset.findtext("Name") or ""
        kind = asset.findtext("Type")
        path = folder / source / (str(ident) + ".txt")
        result.append((ident, name, kind, source, path if path.is_file() else None))
    return result


class BundleCache:
    def __init__(
        self,
        root,
        bundles,
        assetstudio,
        dotnet,
        managed,
        schema_probe,
        extra_dump_types=None,
    ):
        self.root = root
        self.bundles = bundles
        self.assetstudio = assetstudio
        self.dotnet = dotnet
        self.managed = managed
        self.schema_probe = schema_probe
        self.entries = {}
        self.groups = []
        self.render_states = {}
        self.dump_types = DUMP_TYPES | set(extra_dump_types or [])

    def run(self, source, destination, options, log):
        from extract_encyclopedia_prefabs import stage_bundle

        stage = destination.parent / "bundles"
        stage.mkdir(parents=True, exist_ok=True)
        for path in source:
            stage_bundle(path, stage / path.name)
        command = [
            str(self.dotnet),
            str(self.assetstudio),
            str(stage),
            *options,
            "-g",
            "fileName",
            "-f",
            "pathID",
            "--assembly-folder",
            str(self.managed),
            "--export-asset-list",
            "xml",
            "--max-export-tasks",
            "2",
            "-o",
            str(destination),
            "-r",
        ]
        with log.open("a", encoding="utf-8") as stream:
            subprocess.run(
                command,
                env=dict(os.environ, DOTNET_ROLL_FORWARD="Major"),
                stdout=stream,
                stderr=stream,
                check=True,
            )

    def prepare(self, names, universe=None):
        needed = set(names)
        paths = [self.bundles / n for n in sorted(set(universe or names))]
        groups = [g for g in batches(paths) if any(p.name in needed for p in g)]
        self.root.mkdir(parents=True, exist_ok=True)

        def export(group):
            folder = self.root / key(group)
            folder.mkdir(parents=True, exist_ok=True)
            marker = folder / "complete.json"
            if not marker.is_file():
                log = folder / "export.log"
                self.run(group, folder / "info", ["-m", "info", "--load-all"], log)
                items = rows(folder / "info")
                ids = sorted({str(r[0]) for r in items if r[2] in DUMP_TYPES})
                # Leave headroom below Windows' command-line limit.
                for i in range(0, len(ids), 700):
                    self.run(
                        group,
                        folder / "dump",
                        [
                            "-m",
                            "dump",
                            "--load-all",
                            "--filter-by-pathid",
                            ",".join(ids[i : i + 700]),
                        ],
                        log,
                    )
                if any(r[2] == "Mesh" for r in items):
                    self.run(group, folder / "meshes", ["-t", "mesh"], log)
                stage = folder / "bundles"
                mapping = folder / "sources.json"
                with log.open("a", encoding="utf-8") as stream:
                    subprocess.run(
                        [
                            str(self.dotnet),
                            str(self.schema_probe),
                            "--asset-references",
                            str(self.assetstudio.parent / "AssetStudio.dll"),
                            str(mapping),
                            str(stage),
                        ],
                        env=dict(os.environ, DOTNET_ROLL_FORWARD="Major"),
                        stdout=stream,
                        stderr=stream,
                        check=True,
                    )
                marker.write_text(
                    json.dumps(
                        {
                            "bundles": [p.name for p in group],
                            "dump_types": sorted(DUMP_TYPES),
                        }
                    )
                    + "\n",
                    encoding="utf-8",
                )
            # Physics callers request native colliders in addition to the shared
            # model export. Extend an existing batch in place: do not re-export
            # meshes/textures or invalidate unrelated model caches.
            manifest = json.loads(marker.read_text(encoding="utf-8-sig"))
            missing = self.dump_types - set(manifest.get("dump_types", DUMP_TYPES))
            if missing:
                items = rows(folder / "info")
                ids = sorted({str(r[0]) for r in items if r[2] in missing})
                for i in range(0, len(ids), 700):
                    self.run(
                        group,
                        folder / "dump",
                        [
                            "-m",
                            "dump",
                            "--load-all",
                            "--filter-by-pathid",
                            ",".join(ids[i : i + 700]),
                        ],
                        folder / "export.log",
                    )
                manifest["dump_types"] = sorted(self.dump_types)
                marker.write_text(json.dumps(manifest) + "\n", encoding="utf-8")
            state_file = folder / (
                "physics-state-v2.json"
                if self.dump_types - DUMP_TYPES
                else "render-state-v1.json"
            )
            if self.schema_probe and not state_file.is_file():
                with (folder / "export.log").open("a", encoding="utf-8") as stream:
                    subprocess.run(
                        [
                            str(self.dotnet),
                            str(self.schema_probe),
                            "--model-physics-state"
                            if self.dump_types - DUMP_TYPES
                            else "--model-render-state",
                            str(self.assetstudio.parent / "AssetStudio.dll"),
                            str(state_file),
                            str(folder / "bundles"),
                        ],
                        env=dict(os.environ, DOTNET_ROLL_FORWARD="Major"),
                        stdout=stream,
                        stderr=stream,
                        check=True,
                    )
            items = rows(folder / "info")
            dump = folder / "dump"
            assets = []
            meshes = {}
            dumps = {(p.parent.name, p.stem): p for p in dump.rglob("*.txt")}
            geometry = {
                (p.parent.name, p.stem): p for p in (folder / "meshes").rglob("*.obj")
            }
            for ident, name, kind, source, _ in items:
                path = dumps.get((source, str(ident)))
                assets.append((ident, name, kind, source, str(path) if path else None))
                mesh = geometry.get((source, str(ident)))
                if kind == "Mesh" and mesh:
                    meshes[source + "|" + str(ident)] = str(mesh)
            containers = {
                a.findtext("Container", "").lower(): Path(a.findtext("Source")).name
                for a in ET.parse(folder / "info/assets.xml").getroot()
                if a.findtext("Container")
            }
            return (
                group,
                folder,
                assets,
                meshes,
                containers,
                json.loads((folder / "sources.json").read_text(encoding="utf-8-sig")),
            )

        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            # Report finished batches immediately; a slow first submission
            # must not hide completed work from the progress display.
            futures = [pool.submit(export, group) for group in groups]
            for n, future in enumerate(concurrent.futures.as_completed(futures), 1):
                group, folder, assets, meshes, containers, links = future.result()
                state_file = folder / (
                    "physics-state-v2.json"
                    if self.dump_types - DUMP_TYPES
                    else "render-state-v1.json"
                )
                if state_file.is_file():
                    self.render_states.update(
                        json.loads(state_file.read_text(encoding="utf-8-sig"))
                    )
                data = (assets, meshes, links, containers)
                for path in group:
                    self.entries[path.name] = data
                self.groups.append(folder)
                print(
                    json.dumps(
                        {"event": "model-batch", "batch": n, "batches": len(groups)}
                    ),
                    flush=True,
                )

    def view(self, names, folder, prefab=None):
        """A cheap virtual index joins sources, never numeric PathIDs alone."""
        assets = {}
        meshes = {}
        links = {}
        containers = {}
        seen = set()
        for name in names:
            data = self.entries.get(name)
            if data is None:
                continue
            if id(data) in seen:
                continue
            seen.add(id(data))
            items, geometry, refs, paths = data
            containers.update(paths)
            for row in items:
                assets[(row[3], row[0])] = row
            meshes.update(geometry)
            links.update(refs)
        folder.mkdir(parents=True, exist_ok=True)
        primary = next(
            (
                src
                for path, src in containers.items()
                if prefab and path.endswith("/" + prefab.lower())
            ),
            None,
        )
        if primary:
            (folder / "primary-source").write_text(primary, encoding="utf-8")
        (folder / "render-state.json").write_text(
            json.dumps({primary: self.render_states.get(primary, {})}), encoding="utf-8"
        )
        ordered = sorted(assets.values(), key=lambda row: row[3] != primary)
        (folder / "asset-index.json").write_text(json.dumps(ordered), encoding="utf-8")
        (folder / "mesh-index.json").write_text(json.dumps(meshes), encoding="utf-8")
        return links


class TextureCache:
    """Decode only requested Texture2D IDs, sharing work across dependency sets."""

    def __init__(self, root, bundles, assetstudio, dotnet, managed):
        self.cache = BundleCache(root, bundles, assetstudio, dotnet, managed, None)
        self.files = {}

    def prepare(self, names, identifiers):
        paths = [self.cache.bundles / n for n in sorted(set(names))]
        self.cache.root.mkdir(parents=True, exist_ok=True)
        ids = sorted(set(identifiers))
        if not ids:
            return

        def export(group):
            folder = self.cache.root / key(group)
            folder.mkdir(parents=True, exist_ok=True)
            marker = folder / "texture-ids.json"
            done = (
                set(json.loads(marker.read_text(encoding="utf-8-sig")))
                if marker.is_file()
                else set()
            )
            missing = sorted(set(ids) - done)
            for i in range(0, len(missing), 700):
                self.cache.run(
                    group,
                    folder / "textures",
                    [
                        "-t",
                        "tex2d",
                        "--filter-by-pathid",
                        ",".join(missing[i : i + 700]),
                    ],
                    folder / "export.log",
                )
            marker.write_text(
                json.dumps(sorted(done | set(ids))) + "\n", encoding="utf-8"
            )
            return list((folder / "textures").rglob("*.png"))

        groups = list(batches(paths))
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            futures = [pool.submit(export, group) for group in groups]
            for n, future in enumerate(concurrent.futures.as_completed(futures), 1):
                files = future.result()
                for path in files:
                    self.files.setdefault(path.stem, []).append(path)
                print(
                    json.dumps(
                        {"event": "texture-batch", "batch": n, "batches": len(groups)}
                    ),
                    flush=True,
                )

    def find(self, ident, source=None):
        paths = self.files.get(ident, [])
        if source:
            paths = [p for p in paths if p.parent.name == Path(source).name]
        unique = {p.resolve(): p for p in paths}
        return next(iter(unique.values())) if len(unique) == 1 else None
