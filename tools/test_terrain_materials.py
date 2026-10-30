"""Opt-in selected-game sampler integration tests; game bytes stay external."""

import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest


@unittest.skipUnless(
    os.environ.get("ATLAS_TERRAIN_PROBE")
    and os.environ.get("ATLAS_GAME_DATA")
    and os.environ.get("ATLAS_METADATA"),
    "set selected-game helper, data and metadata paths",
)
class MaterialSamplerTests(unittest.TestCase):
    def run_sample(self, folder, raw):
        mesh = folder / "terrain.bin"
        mesh.write_bytes(raw)
        return subprocess.run(
            [
                "dotnet",
                os.environ["ATLAS_TERRAIN_PROBE"],
                os.environ["ATLAS_GAME_DATA"],
                str(folder / "out"),
                os.environ["ATLAS_METADATA"],
                "--materials",
                str(mesh),
            ],
            capture_output=True,
            text=True,
        )

    def mesh(self, x=0.0, index=0):
        return (
            b"ATLAS3D1"
            + struct.pack("<II6f", 1, 3, 0, 0, 0, 0, 0, 0)
            + struct.pack("<6f", x, 0, 0, 0, 1, 0)
            + struct.pack("<3I", 0, 0, index)
        )

    def test_one_byte_per_vertex_and_geometry_identity(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            raw = self.mesh()
            result = self.run_sample(folder, raw)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(len((folder / "out/vertex-types.bin").read_bytes()), 1)
            report = json.loads((folder / "out/material-sampling.json").read_text())
            self.assertEqual(report["vertex_count"], 1)
            self.assertEqual(
                report["source_mesh_sha256"], hashlib.sha256(raw).hexdigest()
            )
            h = 14695981039346656037
            for value in raw:
                h = ((h ^ value) * 1099511628211) & ((1 << 64) - 1)
            self.assertEqual(report["geometry_signature"], f"{h:016x}")
            self.assertEqual((folder / "terrain.bin").read_bytes(), raw)

    def test_invalid_input_does_not_replace_output(self):
        for raw in (self.mesh()[:-1], self.mesh(float("nan")), self.mesh(index=1)):
            with self.subTest(raw=raw), tempfile.TemporaryDirectory() as temporary:
                folder = Path(temporary)
                (folder / "out").mkdir()
                output = folder / "out/vertex-types.bin"
                output.write_bytes(b"previous")
                self.assertNotEqual(self.run_sample(folder, raw).returncode, 0)
                self.assertEqual(output.read_bytes(), b"previous")
                self.assertFalse(list((folder / "out").glob("*.tmp")))


if __name__ == "__main__":
    unittest.main()
