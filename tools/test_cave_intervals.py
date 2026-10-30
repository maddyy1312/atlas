"""Check real mesh rasterizer against overlapping caves and open sky."""

from pathlib import Path
import tempfile, subprocess, struct, unittest

BASE = Path(__file__).resolve().parents[1]


class CaveIntervalsTests(unittest.TestCase):
    def test_overlapping_spaces_above_and_below_sea_level(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / "raster"
            subprocess.run(
                [
                    "clang++",
                    "-O2",
                    "-std=c++17",
                    str(BASE / "tools/raster_cave_intervals.cpp"),
                    "-o",
                    str(binary),
                ],
                check=True,
            )
            mesh = root / "Chunk-0-23-0.obj"
            lines = []
            for height in [10, 20, 30, 40, 50]:
                lines += [f"v 0 {height} 0", f"v -8 {height} 0", f"v 0 {height} 8"]
            lines += ["vn 0 1 0", "vn 0 -1 0"]
            for i in range(5):
                normal = 1 if i % 2 == 0 else 2
                lines.append(
                    "f " + " ".join(f"{i * 3 + j}//{normal}" for j in [1, 2, 3])
                )
            mesh.write_text("\n".join(lines) + "\n")
            (root / "list").write_text(str(mesh) + "\n")
            (root / "tags").write_text("")
            subprocess.run(
                [
                    str(binary),
                    str(root / "list"),
                    str(root / "tags"),
                    str(root / "out"),
                ],
                check=True,
            )
            offsets = struct.unpack(
                "<1048577I", (root / "out/cave-interval-offsets.bin").read_bytes()
            )
            pairs = list(
                struct.iter_unpack(
                    "<ff", (root / "out/cave-intervals.bin").read_bytes()
                )
            )
            self.assertEqual(
                pairs[offsets[1025] : offsets[1026]], [(-56.0, -16.0), (24.0, 64.0)]
            )
            self.assertEqual(offsets[9 * 1024 + 9], offsets[9 * 1024 + 10])
            self.assertTrue(all(b - a >= 2 for a, b in pairs))
            # The same world-space floors must remain aligned on a finer pixel grid.
            subprocess.run(
                [
                    str(binary),
                    str(root / "list"),
                    str(root / "tags"),
                    str(root / "high"),
                    "2048",
                ],
                check=True,
            )
            self.assertEqual(
                (root / "high/cave-interval-offsets.bin").stat().st_size,
                (2048 * 2048 + 1) * 4,
            )
            with (root / "high/cave-interval-offsets.bin").open("rb") as stream:
                stream.seek((2 * 2048 + 2) * 4)
                start, end = struct.unpack("<II", stream.read(8))
            with (root / "high/cave-intervals.bin").open("rb") as stream:
                stream.seek(start * 8)
                actual = list(struct.iter_unpack("<ff", stream.read((end - start) * 8)))
            self.assertEqual(actual, [(-56.0, -16.0), (24.0, 64.0)])


if __name__ == "__main__":
    unittest.main()
