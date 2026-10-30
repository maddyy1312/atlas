"""Categorical grids change dimensions atomically with newly rasterized terrain."""

import json, sys, tempfile, unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from import_game import resize_world_grid


class TerrainQualityTests(unittest.TestCase):
    def test_upsampling_preserves_labels_and_round_trips(self):
        with tempfile.TemporaryDirectory() as t:
            p = Path(t)
            (p / "metadata.json").write_text(
                json.dumps({"width": 1024, "height": 1024, "world_size": 4096})
            )
            original = bytes(
                (x // 256 + y // 256) % 4 for y in range(1024) for x in range(1024)
            )
            (p / "biomes.bin").write_bytes(original)
            for size in [2048, 4096, 1024]:
                resize_world_grid(p, size)
                m = json.loads((p / "metadata.json").read_text())
                data = (p / "biomes.bin").read_bytes()
                self.assertEqual(m["width"], size)
                self.assertEqual(len(data), size * size)
                for x, y in [(0, 0), (size - 1, size - 1), (size // 2, size // 4)]:
                    self.assertEqual(
                        data[y * size + x],
                        original[(y * 1024 // size) * 1024 + x * 1024 // size],
                    )
            self.assertEqual((p / "biomes.bin").read_bytes(), original)

    def test_invalid_source_and_resolution_leave_metadata_unchanged(self):
        with tempfile.TemporaryDirectory() as t:
            p = Path(t)
            meta = json.dumps({"width": 1024, "height": 1024})
            (p / "metadata.json").write_text(meta)
            (p / "biomes.bin").write_bytes(b"bad")
            for size in [2048, 8192]:
                with self.assertRaises(ValueError):
                    resize_world_grid(p, size)
                self.assertEqual((p / "metadata.json").read_text(), meta)
