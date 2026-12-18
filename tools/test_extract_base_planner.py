"""Import-speed regressions: merged views, index caching, parallelism.

Synthetic fixtures only; no game assets.  The golden reference for a
merged view is BundleCache.view() itself on identical prepared-batch
data, so byte-identical output is checked against the previous code
path rather than a hand-written expectation.
"""

import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import extract_base_planner as planner
from extract_encyclopedia_prefabs import source_links
from model_bundle_cache import BundleCache


def fake_cache(root):
    cache = BundleCache(root, root, root / "tool", "dotnet", root, None)
    # Two batches sharing a source, with a duplicate (source, PathID)
    # whose later batch must win, as in BundleCache.view().
    batch_a = (
        [
            (1, "Other", "GameObject", "CAB-b", str(root / "a/1.txt")),
            (2, "Target", "GameObject", "CAB-a", str(root / "a/2.txt")),
            (3, "Mat", "Material", "CAB-a", None),
        ],
        {"CAB-a|2": "a.obj", "CAB-b|1": "b.obj"},
        {"CAB-a": ["CAB-b"], "CAB-b": ["CAB-a"]},
        {"assets/world/target.prefab": "CAB-a"},
    )
    batch_b = (
        [
            (2, "TargetCopy", "GameObject", "CAB-a", str(root / "b/2.txt")),
            (4, "Extra", "Transform", "CAB-c", None),
        ],
        {"CAB-a|2": "b.obj", "CAB-c|4": "c.obj"},
        {"CAB-c": ["CAB-a"]},
        {"assets/world/other.prefab": "CAB-c"},
    )
    cache.entries = {
        "one.bundle": batch_a,
        "two.bundle": batch_a,
        "three.bundle": batch_b,
    }
    cache.render_states = {"CAB-a": {"2": {"active": True}}, "CAB-c": {}}
    return cache


class ViewStoreTests(unittest.TestCase):
    def test_materialised_view_is_byte_identical_to_bundle_cache_view(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            cache = fake_cache(root)
            names = ["one.bundle", "three.bundle", "missing.bundle", "two.bundle"]
            refs = cache.view(names, root / "golden", "world/target.prefab")
            store = planner._ViewStore(root / "work")
            links, primary = store.materialise(
                cache, names, root / "work/views/model", "world/target.prefab"
            )
            self.assertEqual(primary, "CAB-a")
            self.assertEqual(links, source_links(root / "golden", refs))
            for name in (
                "asset-index.json",
                "mesh-index.json",
                "render-state.json",
                "primary-source",
            ):
                self.assertEqual(
                    (root / "work/views/model" / name).read_bytes(),
                    (root / "golden" / name).read_bytes(),
                    name,
                )
            # Registered rows are served without parsing the JSON again.
            with patch.object(
                planner, "_index_uncached", side_effect=AssertionError("parsed")
            ):
                rows = planner.index(root / "work/views/model")
            self.assertEqual(rows[0][3], "CAB-a")
            self.assertEqual(
                [(row[0], row[1]) for row in rows],
                [(2, "TargetCopy"), (3, "Mat"), (1, "Other"), (4, "Extra")],
            )

    def test_identical_views_share_files_and_distinct_primaries_do_not(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            cache = fake_cache(root)
            store = planner._ViewStore(root / "work")
            names = ["one.bundle", "three.bundle"]
            for folder, prefab in (
                ("a", "world/target.prefab"),
                ("b", "world/target.prefab"),
                ("c", "world/other.prefab"),
            ):
                store.materialise(
                    cache, names, root / "work/views" / folder, prefab
                )
            for name in ("asset-index.json", "mesh-index.json", "render-state.json"):
                self.assertEqual(
                    os.stat(root / "work/views/a" / name).st_ino,
                    os.stat(root / "work/views/b" / name).st_ino,
                    name,
                )
            self.assertNotEqual(
                (root / "work/views/a/asset-index.json").read_bytes(),
                (root / "work/views/c/asset-index.json").read_bytes(),
            )
            self.assertEqual(
                len(list((root / "work/view-files").glob("*-asset-index.json"))), 2
            )

    def test_missing_primary_removes_stale_primary_source(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            cache = fake_cache(root)
            store = planner._ViewStore(root / "work")
            folder = root / "work/views/a"
            store.materialise(cache, ["one.bundle"], folder, "world/target.prefab")
            self.assertTrue((folder / "primary-source").is_file())
            _links, primary = store.materialise(
                cache, ["one.bundle"], folder, "world/absent.prefab"
            )
            self.assertIsNone(primary)
            self.assertFalse((folder / "primary-source").exists())


class IndexCacheTests(unittest.TestCase):
    def test_index_parses_once_until_the_file_changes(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            rows = [[1, "A", "GameObject", "CAB-a", None]]
            (folder / "asset-index.json").write_text(json.dumps(rows))
            calls = []
            original = planner._index_uncached

            def counting(path):
                calls.append(path)
                return original(path)

            with patch.object(planner, "_index_uncached", counting):
                first = planner.index(folder)
                second = planner.index(folder)
                self.assertIs(first, second)
                self.assertEqual(len(calls), 1)
                rows.append([2, "B", "Transform", "CAB-a", None])
                (folder / "asset-index.json").write_text(json.dumps(rows))
                self.assertEqual(len(planner.index(folder)), 2)
                self.assertEqual(len(calls), 2)


if __name__ == "__main__":
    unittest.main()
