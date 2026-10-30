"""Independent terrain media cannot silently bind to another imported mesh."""

import hashlib
import json
from pathlib import Path
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from import_game import validate_terrain_colours
from manage_data import delete


class TerrainColourTests(unittest.TestCase):
    def fixture(self, root):
        (root / "mesh3d").mkdir()
        (root / "terrain-colours").mkdir()
        mesh = b"ATLAS3D1" + struct.pack("<II6f6f3I", 1, 3, *([0.0] * 12), 0, 0, 0)
        (root / "mesh3d/terrain.bin").write_bytes(mesh)
        (root / "terrain-colours/vertex-types.bin").write_bytes(b"\0")
        index = dict(
            version=1,
            vertex_count=1,
            index_count=3,
            source_mesh_sha256=hashlib.sha256(mesh).hexdigest(),
            materials=[dict(type=0)],
        )
        (root / "terrain-colours/index.json").write_text(json.dumps(index))
        return index

    def test_rejects_geometry_replacement_even_with_identical_counts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.fixture(root)
            validate_terrain_colours(root)
            mesh = bytearray((root / "mesh3d/terrain.bin").read_bytes())
            struct.pack_into("<f", mesh, 40, 1.0)
            (root / "mesh3d/terrain.bin").write_bytes(mesh)
            with self.assertRaisesRegex(ValueError, "another mesh"):
                validate_terrain_colours(root)

    def test_texture_path_must_stay_inside_media_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            doc = self.fixture(root)
            doc["materials"][0]["main"] = "../outside.png"
            (root / "terrain-colours/index.json").write_text(json.dumps(doc))
            with self.assertRaisesRegex(ValueError, "texture path"):
                validate_terrain_colours(root)

    def test_delete_colours_keeps_mesh_and_map(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "data"
            root.mkdir()
            self.fixture(root)
            (root / "depth-surface.bin").write_bytes(b"map fixture")
            before = (root / "mesh3d/terrain.bin").read_bytes()
            delete(root, "terrain-colours")
            self.assertFalse((root / "terrain-colours").exists())
            self.assertEqual((root / "mesh3d/terrain.bin").read_bytes(), before)
            self.assertEqual((root / "depth-surface.bin").read_bytes(), b"map fixture")
