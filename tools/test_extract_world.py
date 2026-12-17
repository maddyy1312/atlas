"""Synthetic world-decode checks (no game assets required)."""

import math
import os
import sys
import tempfile
import unittest
from pathlib import Path

# extract_world resolves the game layout at import time.
_tmp = tempfile.TemporaryDirectory()
_game = Path(_tmp.name)
(_game / "StreamingAssets/SNUnmanagedData/Build18").mkdir(parents=True)
(_game / "StreamingAssets/SNUnmanagedData/Build18/biomeMap.bin").write_bytes(b"\0\0")
os.environ.setdefault("ATLAS_GAME_ROOT", str(_game))
os.environ.setdefault("ATLAS_BUNDLE_DIR", str(_game))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import extract_world as world


def obj(id, parent="", pos=(0, 0, 0), quat=(0, 0, 0, 1), scale=(1, 1, 1)):
    return dict(
        id=id, cid="cid-" + id, parent=parent, trs=(list(pos), list(quat), list(scale)),
        slots=[], slot=None, components={},
    )


class TransformCacheTests(unittest.TestCase):
    def test_matches_recursive_point_through_rotated_scaled_chain(self):
        angle = math.radians(30)
        quat = (0, math.sin(angle / 2), 0, math.cos(angle / 2))
        objects = {
            "root": obj("root", pos=(10, 0, -5), quat=quat, scale=(2, 1, 1)),
            "mid": obj("mid", parent="root", pos=(1, 2, 3), scale=(1, 3, 1)),
            "leaf": obj("leaf", parent="mid", pos=(-2, 0, 4), quat=quat),
        }
        cache = world.TransformCache(objects)
        for name in objects:
            for v in ([0, 0, 0], [1, -2, 3]):
                expected = world.point(objects[name], list(v), objects)
                actual = cache.point(objects[name], list(v))
                for a, b in zip(actual, expected):
                    self.assertAlmostEqual(a, b, places=9)

    def test_cycle_and_missing_parent_errors_match(self):
        objects = {"a": obj("a", parent="b"), "b": obj("b", parent="a")}
        with self.assertRaisesRegex(ValueError, "parent cycle"):
            world.TransformCache(objects).point(objects["a"], [0, 0, 0])
        objects = {"a": obj("a", parent="ghost")}
        with self.assertRaisesRegex(ValueError, "missing parent"):
            world.TransformCache(objects).point(objects["a"], [0, 0, 0])
        objects = {"a": dict(obj("a"), trs=None)}
        with self.assertRaisesRegex(ValueError, "missing transform"):
            world.TransformCache(objects).point(objects["a"], [0, 0, 0])

    def test_process_file_reports_error_and_partial_results(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "0-0-0.bin"
            path.write_bytes(b"not a tree")
            result = world._process_file(("BatchObjectsCache", str(path), [0, 0, 0]))
            self.assertIsNotNone(result["error"])
            self.assertEqual(result["points"], [])


if __name__ == "__main__":
    unittest.main()
