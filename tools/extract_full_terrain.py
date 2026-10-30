#!/usr/bin/env python3
"""Stream the selected game's LOD0 terrain through both map rasterizers.

A bounded set of isolated mesh workers overlaps generation with consumption.
Each worker retains at most one batch until every consumer acknowledges it. No game assemblies are copied.
The caller owns staging/activation; failures never touch the active data cache.
"""

from __future__ import annotations
import argparse
import json
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import time
import zlib


def line_reader(process, messages):
    """Drain child output without blocking the other child or the UI's cancellation."""
    try:
        for line in process.stdout:
            messages.put(line)
    finally:
        messages.put(None)


def receive(process, messages):
    line = messages.get()
    if line is None:
        if process.wait():
            raise RuntimeError(
                f"Terrain helper failed (exit {process.returncode}); see the import log above."
            )
        return None
    try:
        return json.loads(line)
    except json.JSONDecodeError as error:
        raise RuntimeError(
            "Unexpected terrain helper output: " + line.strip()
        ) from error


def extract(args):
    args.work.mkdir(parents=True, exist_ok=True)
    args.output.mkdir(parents=True, exist_ok=True)
    children = []
    started = time.perf_counter()
    env = dict(os.environ, DOTNET_ROLL_FORWARD="Major")

    def start(command):
        process = subprocess.Popen(
            [str(v) for v in command],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=None,
            text=True,
            encoding="utf-8",
            env=env,
            bufsize=1,
        )
        children.append(process)
        messages = queue.Queue()
        threading.Thread(
            target=line_reader, args=(process, messages), daemon=True
        ).start()
        return process, messages

    temporary_context = tempfile.TemporaryDirectory(
        prefix="full-terrain-", dir=args.work
    )
    try:
        temporary = Path(temporary_context.name).resolve()
        consumers = [
            start([binary, "-", args.tags, args.output, args.resolution])
            for binary in (args.depth_rasterizer, args.cave_rasterizer)
            if binary
        ]
        if getattr(args, "view_builder", None):
            command = [args.view_builder, "-", args.output / "mesh3d", "8"]
            if getattr(args, "mesh_detail", None) is not None:
                command += [
                    "--tiles",
                    args.output / "mesh3d" / "tiles",
                    "--detail",
                    args.mesh_detail,
                ]
            consumers.append(start(command))
        workers = (
            min(getattr(args, "workers", 1), len(args.batch.split(";")))
            if args.batch
            else getattr(args, "workers", 1)
        )
        generators = []
        for worker in range(workers):
            folder = temporary if workers == 1 else temporary / f"worker-{worker}"
            folder.mkdir(exist_ok=True)
            command = [
                args.dotnet,
                args.helper,
                args.game,
                folder,
                args.metadata,
                "--stream",
            ]
            if workers > 1:
                command.append(f"--shard={worker}/{workers}")
            if args.batch:
                command.append(args.batch)
            generator, messages = start(command)
            generators.append(
                dict(
                    process=generator,
                    messages=messages,
                    folder=folder,
                    record=False,
                    triangles=0,
                )
            )
        for g in generators:
            g["record"] = receive(g["process"], g["messages"])
        total_batches = sum(g["record"]["batches"] for g in generators if g["record"])
        count = triangles = 0
        while any(g["record"] is not None for g in generators):
            # Round-robin consumption restores the original sorted source order. This
            # preserves floating-point sums, vertex IDs and triangle ordering exactly.
            for g in generators:
                if g["record"] is False:
                    g["record"] = receive(g["process"], g["messages"])
                record = g["record"]
                if record is None:
                    continue
                mesh = Path(record["file"]).resolve()
                if (
                    mesh.parent != g["folder"]
                    or mesh.suffix != ".atlasmesh"
                    or not mesh.is_file()
                ):
                    raise RuntimeError(
                        "Terrain mesher returned a file outside its temporary batch folder."
                    )
                for consumer, _ in consumers:
                    consumer.stdin.write(str(mesh) + "\n")
                    consumer.stdin.flush()
                for consumer, replies in consumers:
                    reply = receive(consumer, replies)
                    if reply != {"consumed": str(mesh)}:
                        raise RuntimeError(
                            "Terrain rasterizer did not acknowledge the current batch."
                        )
                if getattr(args, "mesh_detail", None) is not None:
                    # Compress before releasing the batch: disk use is bounded by one
                    # uncompressed detail tile plus the retained source worker batches.
                    tile = args.output / "mesh3d" / "tiles" / (mesh.stem + ".bin")
                    if tile.exists():
                        target = tile.with_suffix(".bin.z")
                        compressor = zlib.compressobj(1)
                        with tile.open("rb") as source, target.open("wb") as compressed:
                            for block in iter(lambda: source.read(1024 * 1024), b""):
                                compressed.write(compressor.compress(block))
                            compressed.write(compressor.flush())
                        tile.unlink()
                mesh.unlink()
                count += 1
                triangles += record["triangles"] - g["triangles"]
                g["triangles"] = record["triangles"]
                print(
                    json.dumps(
                        dict(
                            stage="full-terrain",
                            batch=count,
                            batches=total_batches,
                            triangles=triangles,
                            workers=workers,
                        )
                    ),
                    flush=True,
                )
                g["process"].stdin.write("next\n")
                g["process"].stdin.flush()
                # Receiving now would block overlap. Read this worker's next result
                # only when the deterministic cursor returns on the next pass.
                g["record"] = False
        for g in generators:
            g["process"].stdin.close()
        for consumer, replies in consumers:
            consumer.stdin.close()
            # EOF asks each consumer to finalize its map arrays.
            if receive(consumer, replies) is not None:
                raise RuntimeError("Unexpected terrain rasterizer completion output.")
        if count == 0:
            raise RuntimeError("No full-resolution terrain batches were extracted.")
        if getattr(args, "mesh_detail", None) is not None:
            index_path = args.output / "mesh3d" / "index.json"
            index = json.loads(index_path.read_text(encoding="utf-8-sig"))
            for tile in index.get("tiles", []):
                tile["file"] += ".z"
                tile["compression"] = "zlib"
            index_path.write_text(
                json.dumps(index, separators=(",", ":")) + "\n", encoding="utf-8"
            )
        report = dict(
            source="CompiledOctreesCache",
            mesher="selected-game VoxelandChunk.BuildMesh",
            lod=0,
            voxel_metres=1,
            batches=count,
            triangles=triangles,
            resolution=args.resolution,
            temporary_batches_retained=0,
            workers=workers,
            processing_seconds=time.perf_counter() - started,
        )
        (args.output / "full-terrain-report.json").write_text(
            json.dumps(report, indent=2) + "\n", encoding="utf-8"
        )
        return report
    finally:
        # These children inherit the import worker's process group. UI cancellation
        # terminates the entire group; ordinary exceptions are also cleaned up here.
        for child in children:
            if child.poll() is None:
                child.kill()
        for child in children:
            child.wait()
            for stream in (child.stdin, child.stdout):
                if stream and not stream.closed:
                    stream.close()
        # Windows cannot remove a batch while either native reader still has it open.
        temporary_context.cleanup()


def parser():
    result = argparse.ArgumentParser(description=__doc__)
    for name in (
        "game",
        "helper",
        "metadata",
        "tags",
        "output",
        "work",
        "depth-rasterizer",
        "cave-rasterizer",
    ):
        result.add_argument(
            "--" + name,
            type=Path,
            required=name not in ("depth-rasterizer", "cave-rasterizer"),
        )
    result.add_argument("--view-builder", type=Path)
    result.add_argument(
        "--mesh-detail",
        type=float,
        choices=(4, 2, 1, 0.5, 1 / 3, 0.25),
        help="Retain bounded source tiles at this clustering interval, alongside the 8m overview",
    )
    result.add_argument("--dotnet", required=True)
    result.add_argument(
        "--resolution", type=int, choices=(1024, 2048, 4096), default=2048
    )
    result.add_argument(
        "--workers",
        type=int,
        choices=range(1, 9),
        default=min(4, max(1, (os.cpu_count() or 2) // 2)),
        help="Isolated mesh workers; each retains at most one temporary batch (default up to 4)",
    )
    result.add_argument(
        "--batch",
        help="Validate x,y,z batches separated by semicolons instead of the complete world",
    )
    return result


if __name__ == "__main__":
    extract(parser().parse_args())
