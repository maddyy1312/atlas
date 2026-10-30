"""Bounded import batches, source-qualified assets and exact texture filtering."""

import json, sys, tempfile, unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from model_bundle_cache import batches, key, BundleCache, TextureCache


class BundleTests(unittest.TestCase):
    def test_batches_are_bounded_deterministic_and_unique(self):
        with tempfile.TemporaryDirectory() as t:
            paths = []
            for i, size in enumerate([3, 3, 7, 1, 1]):
                p = Path(t) / str(i)
                p.write_bytes(b"x" * size)
                paths.append(p)
            groups = list(batches(paths + paths, max_bytes=6, max_files=2))
            self.assertEqual(
                [[p.name for p in g] for g in groups], [["0", "1"], ["2"], ["3", "4"]]
            )
            self.assertEqual(sum(map(len, groups)), 5)
            self.assertNotEqual(key(groups[0]), key(groups[1]))

    def test_view_prioritizes_authored_prefab_and_preserves_source_mesh_keys(self):
        with tempfile.TemporaryDirectory() as t:
            root = Path(t)
            cache = BundleCache(root, root, root / "tool", "dotnet", root, None)
            cache.entries = {
                "one": (
                    [
                        (1, "Other", "GameObject", "CAB-b", None),
                        (1, "Target", "GameObject", "CAB-a", None),
                    ],
                    {"CAB-a|1": "one.obj", "CAB-b|1": "two.obj"},
                    {"CAB-a": ["CAB-b"]},
                    {"assets/world/target.prefab": "CAB-a"},
                )
            }
            refs = cache.view(["one", "one"], root / "view", "world/target.prefab")
            rows = json.loads((root / "view/asset-index.json").read_text())
            self.assertEqual(rows[0][3], "CAB-a")
            self.assertEqual(len(rows), 2)
            self.assertEqual(
                len(json.loads((root / "view/mesh-index.json").read_text())), 2
            )
            self.assertEqual(refs, {"CAB-a": ["CAB-b"]})

    def test_texture_exports_are_filtered_and_resume_without_tool_launch(self):
        with tempfile.TemporaryDirectory() as t:
            root = Path(t)
            bundles = root / "bundles"
            bundles.mkdir()
            (bundles / "a.bundle").write_bytes(b"a")
            cache = TextureCache(root / "cache", bundles, root / "tool", "dotnet", root)
            calls = []

            def export(group, destination, options, log):
                calls.append(options)
                p = destination / "a.bundle_export/CAB-owned"
                p.mkdir(parents=True, exist_ok=True)
                (p / "123.png").write_bytes(b"png")

            cache.cache.run = export
            cache.prepare(["a.bundle", "a.bundle"], {"123"})
            self.assertEqual(calls, [["-t", "tex2d", "--filter-by-pathid", "123"]])
            self.assertIsNotNone(cache.find("123", "CAB-owned"))
            self.assertIsNone(cache.find("123", "CAB-other"))
            cache.prepare(["a.bundle"], {"123"})
            self.assertEqual(len(calls), 1)

    def test_texture_pathid_collision_requires_source_identity(self):
        cache = TextureCache(
            Path("/tmp/cache"), Path("/tmp"), Path("/tmp/tool"), "dotnet", Path("/tmp")
        )
        cache.files = {"123": [Path("/tmp/CAB-a/123.png"), Path("/tmp/CAB-b/123.png")]}
        self.assertIsNone(cache.find("123"))
        self.assertEqual(cache.find("123", "CAB-b"), Path("/tmp/CAB-b/123.png"))


if __name__ == "__main__":
    unittest.main()
