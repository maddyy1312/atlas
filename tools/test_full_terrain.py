"""Validate the bounded mesher/rasterizer protocol without redistributing game fixtures."""

import argparse
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import extract_full_terrain
from extract_full_terrain import extract


class FullTerrainTests(unittest.TestCase):
    def test_default_workers_leave_cores_for_consumers(self):
        expected = {1: 1, 2: 1, 3: 1, 4: 2, 6: 4, 8: 6, 10: 8, 12: 8, 32: 8}
        for cpu, workers in expected.items():
            self.assertEqual(extract_full_terrain.default_workers(cpu), workers)

    def options(self, root, bad=False):
        helper = root / "helper.py"
        helper.write_text("""import json,pathlib,sys
folder=pathlib.Path(sys.argv[2])
for i in range(2):
 assert len(list(folder.glob('*.atlasmesh')))<=3, 'Prefetch bound was exceeded'
 mesh=folder/f'batch-{i}.atlasmesh';mesh.write_bytes(b'test')
 print(json.dumps(dict(file=str(mesh),batch=i+1,batches=2,triangles=(i+1)*8)),flush=True)
 assert input()=='next'
""")
        consumer = root / "consumer"
        consumer.write_text(
            """import json,pathlib,sys
for line in sys.stdin:
 file=line.rstrip('\\n')
 assert pathlib.Path(file).is_file()
 print(json.dumps({'consumed':"""
            + ("'wrong-file'" if bad else "file")
            + """}),flush=True)
"""
        )
        consumer.chmod(0o755)
        return argparse.Namespace(
            work=root / "work",
            output=root / "output",
            dotnet=sys.executable,
            helper=helper,
            game=root,
            metadata=root / "metadata.json",
            tags=root / "tags.tsv",
            resolution=1024,
            batch=None,
            depth_rasterizer=consumer,
            cave_rasterizer=consumer,
        )

    def test_each_batch_is_consumed_by_both_readers_then_removed(self):
        with tempfile.TemporaryDirectory() as folder:
            args = self.options(Path(folder))
            real_popen = subprocess.Popen

            def launch(command, **options):
                if command[0] == str(args.depth_rasterizer):
                    command = [sys.executable, *command]
                return real_popen(command, **options)

            with patch("extract_full_terrain.subprocess.Popen", side_effect=launch):
                report = extract(args)
            self.assertEqual(report["batches"], 2)
            self.assertEqual(report["triangles"], 16)
            self.assertEqual(report["prefetch_batches"], 3)
            for field in (
                "startup_seconds",
                "mesher_wait_seconds",
                "mesher_production_seconds",
                "consumer_wait_seconds",
                "compression_seconds",
                "finalize_seconds",
            ):
                self.assertGreaterEqual(report[field], 0)
            self.assertEqual(set(report["consumer_service_seconds"]), {"depth", "cave"})
            self.assertEqual(list(args.work.iterdir()), [])
            self.assertEqual(
                json.loads((args.output / "full-terrain-report.json").read_text()),
                report,
            )

    def test_parallel_workers_are_bounded_and_keep_source_order(self):
        with tempfile.TemporaryDirectory() as folder:
            args = self.options(Path(folder))
            args.workers = 3
            trace = Path(folder) / "order.txt"
            text = args.depth_rasterizer.read_text().replace(
                " assert pathlib.Path(file).is_file()",
                " assert pathlib.Path(file).is_file()\n with pathlib.Path("
                + repr(str(trace))
                + ").open('a') as log:log.write(pathlib.Path(file).parent.name+'/'+pathlib.Path(file).name+'\\n')",
            )
            args.depth_rasterizer.write_text(text)
            args.cave_rasterizer = None
            real_popen = subprocess.Popen

            def launch(command, **options):
                if command[0] == str(args.depth_rasterizer):
                    command = [sys.executable, *command]
                return real_popen(command, **options)

            with patch("extract_full_terrain.subprocess.Popen", side_effect=launch):
                report = extract(args)
            self.assertEqual(report["batches"], 6)
            self.assertEqual(report["triangles"], 48)
            self.assertEqual(
                trace.read_text().splitlines(),
                [f"worker-{w}/batch-{i}.atlasmesh" for i in range(2) for w in range(3)],
            )
            self.assertEqual(list(args.work.iterdir()), [])

    def test_slow_head_batch_does_not_stop_other_workers_prefetching(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            args = self.options(root)
            args.workers = 2
            args.cave_rasterizer = None
            produced = root / "produced.txt"
            args.helper.write_text(
                "import json,pathlib,time,sys\n"
                "folder=pathlib.Path(sys.argv[2])\n"
                "for i in range(3):\n"
                " if folder.name=='worker-0' and i==1:time.sleep(0.8)\n"
                " mesh=folder/f'batch-{i}.atlasmesh';mesh.write_bytes(b'test')\n"
                f" pathlib.Path({str(produced)!r}).open('a').write(folder.name+'/'+str(i)+'\\n')\n"
                " print(json.dumps(dict(file=str(mesh),batch=i+1,batches=3,triangles=(i+1)*8)),flush=True)\n"
                " assert input()=='next'\n"
            )
            trace = root / "order.txt"
            text = args.depth_rasterizer.read_text().replace(
                " assert pathlib.Path(file).is_file()",
                " assert pathlib.Path(file).is_file()\n"
                " if file.replace(chr(92),'/').endswith('worker-1/batch-1.atlasmesh'):"
                f" assert 'worker-1/2' in pathlib.Path({str(produced)!r}).read_text(), 'Worker 1 did not prefetch past the slow head batch'\n"
                f" pathlib.Path({str(trace)!r}).open('a').write(pathlib.Path(file).parent.name+'/'+pathlib.Path(file).name+'\\n')",
            )
            args.depth_rasterizer.write_text(text)
            real_popen = subprocess.Popen

            def launch(command, **options):
                if command[0] == str(args.depth_rasterizer):
                    command = [sys.executable, *command]
                return real_popen(command, **options)

            with patch("extract_full_terrain.subprocess.Popen", side_effect=launch):
                report = extract(args)
            self.assertEqual(report["batches"], 6)
            self.assertEqual(
                trace.read_text().splitlines(),
                [f"worker-{w}/batch-{i}.atlasmesh" for i in range(3) for w in range(2)],
            )

    def detail_args(self, root, release=None):
        args = self.options(root)
        args.mesh_detail = 0.25
        args.cave_rasterizer = None
        args.depth_rasterizer = None
        builder = root / "builder"
        args.view_builder = builder
        builder.write_text(
            "import json,pathlib,sys\n"
            "out=pathlib.Path(sys.argv[2]);tiles=out/'tiles';tiles.mkdir(parents=True)\n"
            "records=[]\n"
            "for line in sys.stdin:\n"
            + (
                f" if records:pathlib.Path({str(release)!r}).touch()\n"
                if release
                else ""
            )
            + " key=pathlib.Path(line.strip()).stem\n"
            " tile=tiles/(key+'.bin');tile.write_bytes(b'canonical mesh bytes')\n"
            " records.append(dict(key=key,file='tiles/'+key+'.bin'))\n"
            " print(json.dumps({'consumed':line.strip()}),flush=True)\n"
            "(out/'index.json').write_text(json.dumps(dict(tiles=records)))\n"
        )
        return args, builder

    def launch_builder(self, builder):
        real_popen = subprocess.Popen

        def launch(command, **options):
            if command[0] == str(builder):
                command = [sys.executable, *command]
            return real_popen(command, **options)

        return launch

    def test_detail_tiles_are_compressed_with_identical_bytes(self):
        import zlib

        with tempfile.TemporaryDirectory() as folder:
            args, builder = self.detail_args(Path(folder))
            with patch(
                "extract_full_terrain.subprocess.Popen",
                side_effect=self.launch_builder(builder),
            ):
                report = extract(args)
            self.assertEqual(report["compression_tiles"], 2)
            index = json.loads((args.output / "mesh3d/index.json").read_text())
            for tile in index["tiles"]:
                self.assertEqual(tile["compression"], "zlib")
                compressed = (args.output / "mesh3d" / tile["file"]).read_bytes()
                self.assertEqual(compressed, zlib.compress(b"canonical mesh bytes", 1))
            self.assertFalse(list((args.output / "mesh3d/tiles").glob("*.bin")))

    def test_tile_compression_overlaps_next_batch_consumption(self):
        import time

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            release = root / "release-compression"
            args, builder = self.detail_args(root, release=release)
            real_compress = extract_full_terrain.compress_tile
            calls = []

            def blocking_compress(tile):
                calls.append(tile)
                if len(calls) == 1:
                    deadline = time.monotonic() + 10
                    while not release.exists():
                        if time.monotonic() > deadline:
                            raise AssertionError(
                                "Next batch was not consumed while compression ran"
                            )
                        time.sleep(0.01)
                return real_compress(tile)

            with patch(
                "extract_full_terrain.subprocess.Popen",
                side_effect=self.launch_builder(builder),
            ), patch(
                "extract_full_terrain.compress_tile", side_effect=blocking_compress
            ):
                extract(args)
            self.assertEqual(len(calls), 2)
            self.assertFalse(list((args.output / "mesh3d/tiles").glob("*.bin")))

    def test_tile_compression_failure_aborts_and_cleans_up(self):
        with tempfile.TemporaryDirectory() as folder:
            args, builder = self.detail_args(Path(folder))
            with patch(
                "extract_full_terrain.subprocess.Popen",
                side_effect=self.launch_builder(builder),
            ), patch(
                "extract_full_terrain.compress_tile",
                side_effect=OSError("disk full"),
            ):
                with self.assertRaisesRegex(RuntimeError, "compression failed"):
                    extract(args)
            self.assertEqual(list(args.work.iterdir()), [])

    def test_wrong_acknowledgment_aborts_and_cleans_temporary_geometry(self):
        with tempfile.TemporaryDirectory() as folder:
            args = self.options(Path(folder), bad=True)
            real_popen = subprocess.Popen

            def launch(command, **options):
                if command[0] == str(args.depth_rasterizer):
                    command = [sys.executable, *command]
                return real_popen(command, **options)

            with patch("extract_full_terrain.subprocess.Popen", side_effect=launch):
                with self.assertRaisesRegex(RuntimeError, "acknowledge"):
                    extract(args)
            self.assertEqual(list(args.work.iterdir()), [])
            self.assertFalse((args.output / "full-terrain-report.json").exists())

    @unittest.skipUnless(
        os.environ.get("ATLAS_TERRAIN_PROBE") and os.environ.get("ATLAS_TEST_GAME"),
        "Requires a locally published helper and installed game",
    )
    def test_original_game_mesher_produces_analytic_density_plane(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            metadata = root / "metadata.json"
            metadata.write_text('{"origin":[-2048,-3040,-2048]}')
            process = subprocess.run(
                [
                    os.environ.get("ATLAS_DOTNET", "dotnet"),
                    "--roll-forward",
                    "Major",
                    os.environ["ATLAS_TERRAIN_PROBE"],
                    os.environ["ATLAS_TEST_GAME"],
                    str(root),
                    str(metadata),
                    "--self-test",
                ],
                check=True,
                capture_output=True,
                text=True,
            )
            report = json.loads(process.stdout)
            content = (root / "flat-plane.atlasmesh").read_bytes()
            self.assertEqual(content[:8], b"ATLASM01")
            self.assertEqual(
                struct.unpack_from("<Q", content, 8)[0], report["triangles"]
            )
            self.assertGreater(report["triangles"], 0)
            self.assertEqual(len(content), 16 + 48 * report["triangles"])
            for row in struct.iter_unpack("<12f", content[16:]):
                for height in (row[1], row[4], row[7]):
                    self.assertAlmostEqual(height, report["expected_world_y"], places=4)
                self.assertTrue(all(normal > 0.99 for normal in row[9:]))


if __name__ == "__main__":
    unittest.main()
