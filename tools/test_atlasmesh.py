"""World-space full terrain streams share the Mini2 rasterization pipeline."""

import json
import math
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parent


class FullMeshStreamTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.compiler = next(
            (shutil.which(c) for c in ("clang++", "g++", "c++") if shutil.which(c)),
            None,
        )
        if cls.compiler is None:
            raise unittest.SkipTest("C++17 compiler unavailable")
        cls.temp = tempfile.TemporaryDirectory()
        cls.root = Path(cls.temp.name)
        cls.binaries = {}
        for source in ("raster_mesh_depth", "raster_cave_intervals"):
            binary = cls.root / (source + (".exe" if os.name == "nt" else ""))
            subprocess.run(
                [
                    cls.compiler,
                    "-O2",
                    "-std=c++17",
                    str(TOOLS / (source + ".cpp")),
                    "-o",
                    str(binary),
                ],
                check=True,
            )
            cls.binaries[source] = binary

    @classmethod
    def tearDownClass(cls):
        if hasattr(cls, "temp"):
            cls.temp.cleanup()

    def test_world_space_floor_ceiling_and_batch_layer(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            mesh = root / "arbitrary-world-space.atlasmesh"

            def triangle(y, normal):
                # World coordinates near origin, not Mini2's translated/scaled coordinates.
                return struct.pack(
                    "<12f", 0, y, 0, 32, y, 0, 0, y, 32, normal, normal, normal
                )

            mesh.write_bytes(
                b"ATLASM01"
                + struct.pack("<Q", 2)
                + triangle(-56, 1)
                + triangle(-16, -1)
            )
            (root / "list").write_text(str(mesh) + "\n")
            (root / "tags").write_text("12 18 12 2\n")
            for source, binary in self.binaries.items():
                out = root / source
                subprocess.run(
                    [str(binary), str(root / "list"), str(root / "tags"), str(out)],
                    check=True,
                )
                index = 513 * 1024 + 513  # World (6,6), inside both triangles.
                if source == "raster_mesh_depth":
                    for layer, expected in [("surface", -16), ("jellyshroom", -56)]:
                        data = (out / ("depth-" + layer + ".bin")).read_bytes()
                        self.assertEqual(
                            struct.unpack_from("<f", data, index * 4)[0], expected
                        )
                        self.assertTrue(
                            math.isnan(struct.unpack_from("<f", data, 0)[0])
                        )
                else:
                    offsets = (out / "cave-interval-offsets.bin").read_bytes()
                    first, end = struct.unpack_from("<2I", offsets, index * 4)
                    self.assertEqual(end - first, 1)
                    self.assertEqual(
                        struct.unpack_from(
                            "<2f", (out / "cave-intervals.bin").read_bytes(), first * 8
                        ),
                        (-56, -16),
                    )

    def test_streaming_acknowledges_before_input_closes(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            # A quote also exercises exact JSON path escaping in the acknowledgment.
            mesh = root / (
                "streamed mesh.atlasmesh"
                if os.name == "nt"
                else 'streamed "mesh.atlasmesh'
            )
            triangle = struct.pack("<12f", 0, -56, 0, 32, -56, 0, 0, -56, 32, 1, 1, 1)
            mesh.write_bytes(b"ATLASM01" + struct.pack("<Q", 1) + triangle)
            (root / "tags").write_text("12 18 12 2\n")
            for source, binary in self.binaries.items():
                out = root / source
                process = subprocess.Popen(
                    [str(binary), "-", str(root / "tags"), str(out)],
                    stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                try:
                    process.stdin.write(str(mesh) + "\n")
                    process.stdin.flush()
                    acknowledgment = process.stdout.readline()
                    self.assertEqual(
                        json.loads(acknowledgment), {"consumed": str(mesh)}
                    )
                    self.assertIsNone(process.poll())
                    self.assertFalse(out.exists())
                    process.stdin.close()
                    self.assertEqual(process.wait(timeout=20), 0, process.stderr.read())
                    if source == "raster_mesh_depth":
                        data = (out / "depth-surface.bin").read_bytes()
                        self.assertEqual(
                            struct.unpack_from("<f", data, (513 * 1024 + 513) * 4)[0],
                            -56,
                        )
                    else:
                        self.assertEqual((out / "cave-intervals.bin").stat().st_size, 0)
                        self.assertEqual(
                            (out / "cave-interval-offsets.bin").stat().st_size,
                            (1024 * 1024 + 1) * 4,
                        )
                finally:
                    if process.poll() is None:
                        process.kill()
                        process.wait()
                    process.stdout.close()
                    process.stderr.close()

    def test_invalid_streams_fail_without_output(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            mesh = root / "broken.atlasmesh"
            (root / "list").write_text(str(mesh) + "\n")
            (root / "tags").write_text("")
            for payload in (
                b"ATLASM01",
                b"ATLASM01" + struct.pack("<Q", 1),
                b"WRONG001" + struct.pack("<Q", 0),
                b"ATLASM01"
                + struct.pack("<Q", 1)
                + struct.pack("<12f", *([float("nan")] + [0] * 11)),
            ):
                mesh.write_bytes(payload)
                for source, binary in self.binaries.items():
                    out = root / source
                    result = subprocess.run(
                        [str(binary), str(root / "list"), str(root / "tags"), str(out)],
                        capture_output=True,
                    )
                    self.assertNotEqual(result.returncode, 0)
                    self.assertFalse(out.exists())


if __name__ == "__main__":
    unittest.main()
