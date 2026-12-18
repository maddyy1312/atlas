"""Setup selection behavior without running extraction tools or touching a game."""

import json
from pathlib import Path
import sys
import tempfile
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import import_game


class SetupSelection(unittest.TestCase):
    def worker(self, root):
        worker = import_game.Importer.__new__(import_game.Importer)
        worker.args = SimpleNamespace(keep_work=True)
        worker.output = root / "data"
        worker.output.mkdir()
        worker.scratch = root / "work"
        worker.scratch.mkdir()
        (worker.scratch / "source-fingerprint.json").write_text("{}")
        worker.build = worker.scratch / "build"
        worker.game = root / "game"
        worker.check_cancel = lambda: None
        calls = []

        def addon(key, skip_textures=False):
            calls.append((key, skip_textures))
            if key == "map":
                (worker.output / "metadata.json").write_text("{}")
                (worker.output / "biomes.bin").write_bytes(b"grid")
                (worker.output / "mesh3d").mkdir()
                (worker.output / "mesh3d/index.json").write_text("{}")
                if not skip_textures:
                    (worker.output / "terrain-colours").mkdir()
                    (worker.output / "terrain-colours/index.json").write_text("{}")

        worker.execute_addon = addon
        worker.tool = lambda *args: calls.append(args)
        worker.schema = lambda **kwargs: calls.append(("schema", kwargs))
        return worker, calls

    def test_mesh_only_base_and_textured_additional_map_are_independent(self):
        with tempfile.TemporaryDirectory() as temp:
            worker, calls = self.worker(Path(temp))
            with patch("map_profiles.execute") as profiles, patch("import_game.emit"):
                worker.execute_setup(
                    "mini2-2m,full-quarter", "event-entries", "full-quarter"
                )
            self.assertEqual(
                calls,
                [
                    (
                        "schema",
                        {"events": True, "reference": False, "types": None},
                    ),
                    ("map", True),
                    ("event-entries", False),
                ],
            )
            profiles.assert_called_once_with(worker, "full-quarter", "all", "import")
            saved = json.loads(
                (worker.output / "map-imports/mini2-2m/profile.json").read_text()
            )
            self.assertTrue(saved["mesh_ready"])
            self.assertFalse(saved["textures_ready"])

    def test_base_textures_and_other_mesh_only_do_not_force_other_textures(self):
        with tempfile.TemporaryDirectory() as temp:
            worker, calls = self.worker(Path(temp))
            with patch("map_profiles.execute") as profiles, patch("import_game.emit"):
                worker.execute_setup("mini2-2m,full-quarter", "", "mini2-2m")
            self.assertEqual(
                calls,
                [
                    (
                        "schema",
                        {"events": False, "reference": False, "types": None},
                    ),
                    ("map", False),
                ],
            )
            profiles.assert_called_once_with(worker, "full-quarter", "mesh", "import")
            saved = json.loads(
                (worker.output / "map-imports/mini2-2m/profile.json").read_text()
            )
            self.assertTrue(saved["textures_ready"])

    def test_missing_audio_runtime_fails_before_map_extraction(self):
        with tempfile.TemporaryDirectory() as temp:
            worker, calls = self.worker(Path(temp))

            def missing(*args):
                raise ValueError("native FMOD is missing")

            worker.tool = missing
            with self.assertRaisesRegex(ValueError, "FMOD"):
                worker.execute_setup("mini2-2m", "event-entries,audio", "")
            self.assertEqual(calls, [])

    def test_texture_without_its_mesh_is_rejected_before_extraction(self):
        with tempfile.TemporaryDirectory() as temp:
            worker, calls = self.worker(Path(temp))
            with self.assertRaisesRegex(ValueError, "matching mesh"):
                worker.execute_setup("mini2-2m", "", "full-quarter")
            self.assertEqual(calls, [])


class SetupSchemaUnion(unittest.TestCase):
    def test_full_setup_requests_one_union_schema_pass(self):
        with tempfile.TemporaryDirectory() as temp:
            worker, calls = SetupSelection().worker(Path(temp))
            with patch("map_profiles.execute"), patch("import_game.emit"):
                worker.execute_setup(
                    "mini2-2m",
                    "encyclopedia,crafting,event-entries,audio,planning,field-guide,base-planner",
                    "mini2-2m",
                )
            schema_calls = [c for c in calls if c[0] == "schema"]
            self.assertEqual(len(schema_calls), 1)
            kwargs = schema_calls[0][1]
            self.assertTrue(kwargs["events"])
            self.assertTrue(kwargs["reference"])
            self.assertIn(import_game.PLANNING_TYPES, kwargs["types"])
            self.assertIn(import_game.FIELD_GUIDE_TYPES, kwargs["types"])
            # Schema union happens before any addon extraction.
            self.assertLess(calls.index(schema_calls[0]), calls.index(("map", False)))


class SetupAddonParallelism(unittest.TestCase):
    def test_independent_addons_overlap_in_isolated_builds(self):
        with tempfile.TemporaryDirectory() as temp:
            worker, calls = SetupSelection().worker(Path(temp))
            barrier = threading.Barrier(3, timeout=10)
            builds = {}
            real_addon = worker.execute_addon

            def addon(key, skip_textures=False):
                if key == "map":
                    return real_addon(key, skip_textures)
                builds[key] = worker.build
                if key in ("encyclopedia", "crafting", "events"):
                    barrier.wait()  # only passes if all three run at once
                calls.append((key, skip_textures))

            worker.execute_addon = addon
            with patch("map_profiles.execute"), patch("import_game.emit"):
                worker.execute_setup(
                    "mini2-2m",
                    "encyclopedia,crafting,event-entries,audio,base-planner",
                    "mini2-2m",
                )
            isolated = [builds[k] for k in ("encyclopedia", "crafting", "events")]
            self.assertEqual(len({str(b) for b in isolated}), 3)
            self.assertNotIn(worker.build, isolated)
            # base-planner waits for the first group and runs in main build.
            self.assertEqual(builds["base-planner"], worker.build)
            # Isolated trees are cleaned up afterwards.
            for build in isolated:
                self.assertFalse(build.exists())
