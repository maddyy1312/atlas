"""Check real mesh rasterizer against overlapping caves and open sky."""

from pathlib import Path
import os, shutil, tempfile, subprocess, struct, unittest

BASE = Path(__file__).resolve().parents[1]

COMPILER = next(
    (shutil.which(c) for c in ("clang++", "g++", "c++") if shutil.which(c)), None
)


def compile_raster(binary):
    if COMPILER is None:
        raise unittest.SkipTest("C++17 compiler unavailable")
    subprocess.run(
        [COMPILER, "-O2", "-std=c++17", str(BASE / "tools/raster_cave_intervals.cpp"), "-o", str(binary)],
        check=True,
    )


class CaveIntervalsTests(unittest.TestCase):
    def test_overlapping_spaces_above_and_below_sea_level(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / ("raster.exe" if os.name == "nt" else "raster")
            compile_raster(binary)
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

    def test_equal_height_tie_keeps_first_inserted_surface(self):
        # A floor and ceiling at exactly the same height dedup to one surface:
        # the first-inserted one wins, so face order decides which of the two
        # adjoining intervals survives. The third case repeats the shared
        # height enough times to take the large-column sort path.
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / ("raster.exe" if os.name == "nt" else "raster")
            compile_raster(binary)
            (root / "tags").write_text("")
            # (mini Y, normal index): world Y = miniY * 4 - 96, 1 = up, 2 = down.
            cases = [
                ([(10, 1), (20, 2), (20, 1), (30, 2)], [(-56.0, -16.0)]),
                ([(10, 1), (20, 1), (20, 2), (30, 2)], [(-16.0, 24.0)]),
                (
                    [(10, 1)] + [(20, 2), (20, 1)] * 15 + [(30, 2)],
                    [(-56.0, -16.0)],
                ),
            ]
            for number, (faces, expected) in enumerate(cases):
                mesh = root / "Chunk-0-23-0.obj"
                lines = []
                for mini_y, _ in faces:
                    lines += [f"v 0 {mini_y} 0", f"v -8 {mini_y} 0", f"v 0 {mini_y} 8"]
                lines += ["vn 0 1 0", "vn 0 -1 0"]
                for i, (_, normal) in enumerate(faces):
                    lines.append(
                        "f " + " ".join(f"{i * 3 + j}//{normal}" for j in [1, 2, 3])
                    )
                mesh.write_text("\n".join(lines) + "\n")
                (root / "list").write_text(str(mesh) + "\n")
                out = root / f"out{number}"
                subprocess.run(
                    [str(binary), str(root / "list"), str(root / "tags"), str(out)],
                    check=True,
                )
                offsets = struct.unpack(
                    "<1048577I", (out / "cave-interval-offsets.bin").read_bytes()
                )
                pairs = list(
                    struct.iter_unpack("<ff", (out / "cave-intervals.bin").read_bytes())
                )
                self.assertEqual(pairs[offsets[1025] : offsets[1026]], expected)


if __name__ == "__main__":
    unittest.main()
