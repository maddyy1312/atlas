#!/usr/bin/env python3
"""Stream the selected game's LOD0 terrain through both map rasterizers.

A bounded set of isolated mesh workers overlaps generation with consumption.
Each worker may retain a small bounded number of prefetched batches, so one
slow batch at the head of the deterministic consumption order does not idle
every other worker and consumer. Consumption itself stays in the original
sorted source order. No game assemblies are copied. The caller owns
staging/activation; failures never touch the active data cache.
"""

from __future__ import annotations
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import time
import zlib

# Unconsumed batches retained per mesher worker, including the batch being
# consumed. One batch gave no slack for the large batch-to-batch variance in
# meshing time: a slow head batch stalled the consumers while the other
# workers sat blocked after their single next batch. Three keeps temporary
# geometry bounded by three files per worker while hiding that variance.
PREFETCH_BATCHES = 3
# Detail-tile compression used to run serially in the coordinator, idling the
# consumers and delaying the mesher credit for that batch. zlib releases the
# GIL while deflating, so a small pool overlaps it with the next batches.
# Pending tiles are bounded, so uncompressed tile disk use stays bounded too.
COMPRESSION_WORKERS = 2
COMPRESSION_PENDING = 4


def compress_tile(tile):
    """Compress one detail tile in place; byte-identical to the serial form."""
    started = time.perf_counter()
    target = tile.with_suffix(".bin.z")
    compressor = zlib.compressobj(1)
    with tile.open("rb") as source, target.open("wb") as compressed:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            compressed.write(compressor.compress(block))
        compressed.write(compressor.flush())
    tile.unlink()
    return time.perf_counter() - started


def default_workers(cpu_count=None):
    """Mesher workers by default, leaving cores for the native consumers.

    The previous cap of four (and cpu//2) left most of a many-core machine
    idle: four meshers plus three single-threaded consumers cannot saturate
    more than seven cores. Keep two cores for consumers/coordinator and cap
    at the eight workers the shard protocol already accepts. Mirrored in
    importer/import_game.py; keep the two in step.
    """
    cpu = cpu_count if cpu_count is not None else (os.cpu_count() or 2)
    return min(8, max(1, cpu - 2))


def line_reader(process, messages):
    """Drain child output without blocking the other child or the UI's cancellation."""
    try:
        for line in process.stdout:
            messages.put((time.perf_counter(), line))
    finally:
        messages.put((time.perf_counter(), None))


def receive(process, messages):
    """Return (record, arrival time); record is None at clean end of stream."""
    arrived, line = messages.get()
    if line is None:
        if process.wait():
            raise RuntimeError(
                f"Terrain helper failed (exit {process.returncode}); see the import log above."
            )
        return None, arrived
    try:
        return json.loads(line), arrived
    except json.JSONDecodeError as error:
        raise RuntimeError(
            "Unexpected terrain helper output: " + line.strip()
        ) from error


def extract(args):
    args.work.mkdir(parents=True, exist_ok=True)
    args.output.mkdir(parents=True, exist_ok=True)
    children = []
    receivers = []
    generators = []
    stopping = threading.Event()
    started = time.perf_counter()
    env = dict(os.environ, DOTNET_ROLL_FORWARD="Major")
    timings = dict(
        startup_seconds=0.0,
        mesher_wait_seconds=0.0,
        consumer_wait_seconds=0.0,
        compression_seconds=0.0,
        compression_wait_seconds=0.0,
        finalize_seconds=0.0,
    )
    consumer_service = {}
    compression_pool = (
        concurrent.futures.ThreadPoolExecutor(max_workers=COMPRESSION_WORKERS)
        if getattr(args, "mesh_detail", None) is not None
        else None
    )
    compression_slots = threading.Semaphore(COMPRESSION_PENDING)
    compression_lock = threading.Lock()
    compression_errors = []
    compression_tiles = 0

    def compression_done(future):
        compression_slots.release()
        try:
            seconds = future.result()
        except Exception as error:
            with compression_lock:
                compression_errors.append(error)
        else:
            with compression_lock:
                timings["compression_seconds"] += seconds

    def check_compression():
        if compression_errors:
            raise RuntimeError(
                "Terrain detail tile compression failed."
            ) from compression_errors[0]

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

    def receive_batches(generator):
        """Grant mesher credits ahead of consumption, up to the prefetch bound.

        Records are queued per worker; the coordinator still consumes them in
        round-robin (original sorted) order, so floating-point sums, vertex
        IDs and triangle ordering are unchanged. The interval between a
        credit and the next record is that worker's production time for one
        batch, excluding time spent blocked on backpressure.
        """
        credit_at = generator["spawned_at"]
        try:
            while True:
                record, arrived = receive(generator["process"], generator["messages"])
                if record is None:
                    generator["queue"].put(None)
                    return
                produced = arrived - credit_at
                generator["production_seconds"] += produced
                generator["slowest_batch_seconds"] = max(
                    generator["slowest_batch_seconds"], produced
                )
                with generator["condition"]:
                    generator["unconsumed"] += 1
                    generator["queue"].put((record, arrived))
                    while (
                        generator["unconsumed"] >= PREFETCH_BATCHES
                        and not stopping.is_set()
                    ):
                        generator["condition"].wait()
                if stopping.is_set():
                    return
                generator["process"].stdin.write("next\n")
                generator["process"].stdin.flush()
                credit_at = time.perf_counter()
        except Exception as error:  # surfaced to the coordinator in batch order
            if not stopping.is_set():
                generator["queue"].put(error)

    temporary_context = tempfile.TemporaryDirectory(
        prefix="full-terrain-", dir=args.work
    )
    try:
        temporary = Path(temporary_context.name).resolve()
        consumers = []
        for name, binary in (
            ("depth", args.depth_rasterizer),
            ("cave", args.cave_rasterizer),
        ):
            if binary:
                process, messages = start(
                    [binary, "-", args.tags, args.output, args.resolution]
                )
                consumers.append((name, process, messages))
                consumer_service[name] = 0.0
        if getattr(args, "view_builder", None):
            command = [args.view_builder, "-", args.output / "mesh3d", "8"]
            if getattr(args, "mesh_detail", None) is not None:
                command += [
                    "--tiles",
                    args.output / "mesh3d" / "tiles",
                    "--detail",
                    args.mesh_detail,
                ]
            process, messages = start(command)
            consumers.append(("view", process, messages))
            consumer_service["view"] = 0.0
        workers = (
            min(getattr(args, "workers", 1), len(args.batch.split(";")))
            if args.batch
            else getattr(args, "workers", 1)
        )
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
            entry = dict(
                process=generator,
                messages=messages,
                folder=folder,
                queue=queue.Queue(),
                condition=threading.Condition(),
                unconsumed=0,
                triangles=0,
                spawned_at=time.perf_counter(),
                production_seconds=0.0,
                slowest_batch_seconds=0.0,
            )
            generators.append(entry)
            receiver = threading.Thread(
                target=receive_batches, args=(entry,), daemon=True
            )
            receiver.start()
            receivers.append(receiver)
        # First records carry each shard's batch count, needed for progress.
        # Workers keep producing into their prefetch queues during this wait.
        heads = []
        for g in generators:
            item = g["queue"].get()
            if isinstance(item, Exception):
                raise item
            heads.append(item)
            if item is not None:
                timings["startup_seconds"] = max(
                    timings["startup_seconds"], item[1] - started
                )
        total_batches = sum(item[0]["batches"] for item in heads if item)
        count = triangles = 0
        finished = 0
        cursor = 0
        pending = object()  # head not yet refilled from that worker's queue
        while finished < workers:
            index = cursor % workers
            cursor += 1
            g = generators[index]
            if heads[index] is False:
                continue
            if heads[index] is pending:
                # Refill only on this worker's turn: blocking here is true
                # mesher starvation, after every ready batch ahead of it in
                # the deterministic order has already been consumed.
                wait_started = time.perf_counter()
                heads[index] = g["queue"].get()
                timings["mesher_wait_seconds"] += time.perf_counter() - wait_started
            item = heads[index]
            if item is None or isinstance(item, Exception):
                heads[index] = False
                finished += 1
                if isinstance(item, Exception):
                    raise item
                continue
            heads[index] = pending
            record = item[0]
            mesh = Path(record["file"]).resolve()
            if (
                mesh.parent != g["folder"]
                or mesh.suffix != ".atlasmesh"
                or not mesh.is_file()
            ):
                raise RuntimeError(
                    "Terrain mesher returned a file outside its temporary batch folder."
                )
            dispatched = time.perf_counter()
            for _, consumer, _ in consumers:
                consumer.stdin.write(str(mesh) + "\n")
                consumer.stdin.flush()
            for name, consumer, replies in consumers:
                reply, arrived = receive(consumer, replies)
                consumer_service[name] += arrived - dispatched
                if reply != {"consumed": str(mesh)}:
                    raise RuntimeError(
                        "Terrain rasterizer did not acknowledge the current batch."
                    )
            timings["consumer_wait_seconds"] += time.perf_counter() - dispatched
            if compression_pool is not None:
                tile = args.output / "mesh3d" / "tiles" / (mesh.stem + ".bin")
                if tile.exists():
                    # Bounded pending tiles; blocking here is compression
                    # backpressure and is timed separately from deflate work.
                    wait_started = time.perf_counter()
                    compression_slots.acquire()
                    timings["compression_wait_seconds"] += (
                        time.perf_counter() - wait_started
                    )
                    check_compression()
                    compression_tiles += 1
                    future = compression_pool.submit(compress_tile, tile)
                    future.add_done_callback(compression_done)
            check_compression()
            mesh.unlink()
            with g["condition"]:
                g["unconsumed"] -= 1
                g["condition"].notify()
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
        for receiver in receivers:
            receiver.join(timeout=5)
        for g in generators:
            if g["process"].stdin and not g["process"].stdin.closed:
                g["process"].stdin.close()
        finalize_started = time.perf_counter()
        for _, consumer, replies in consumers:
            consumer.stdin.close()
            # EOF asks each consumer to finalize its map arrays.
            if receive(consumer, replies)[0] is not None:
                raise RuntimeError("Unexpected terrain rasterizer completion output.")
        timings["finalize_seconds"] = time.perf_counter() - finalize_started
        if count == 0:
            raise RuntimeError("No full-resolution terrain batches were extracted.")
        if compression_pool is not None:
            drain_started = time.perf_counter()
            compression_pool.shutdown(wait=True)
            compression_pool = None
            timings["compression_wait_seconds"] += (
                time.perf_counter() - drain_started
            )
            check_compression()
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
            cpu_count=os.cpu_count(),
            prefetch_batches=PREFETCH_BATCHES,
            mesher_production_seconds=sum(
                g["production_seconds"] for g in generators
            ),
            mesher_slowest_batch_seconds=max(
                (g["slowest_batch_seconds"] for g in generators), default=0.0
            ),
            consumer_service_seconds=consumer_service,
            compression_tiles=compression_tiles,
            processing_seconds=time.perf_counter() - started,
            **timings,
        )
        (args.output / "full-terrain-report.json").write_text(
            json.dumps(report, indent=2) + "\n", encoding="utf-8"
        )
        service = " ".join(
            f"{name}={seconds:.1f}s" for name, seconds in consumer_service.items()
        )
        print(
            json.dumps(
                dict(
                    stage="full-terrain-summary",
                    message=(
                        f"Full terrain timing: workers={workers} "
                        f"startup={timings['startup_seconds']:.1f}s "
                        f"mesher-wait={timings['mesher_wait_seconds']:.1f}s "
                        f"mesher-production={report['mesher_production_seconds']:.1f}s "
                        f"consumer-wait={timings['consumer_wait_seconds']:.1f}s "
                        f"({service}) "
                        f"compression={timings['compression_seconds']:.1f}s "
                        f"compression-wait={timings['compression_wait_seconds']:.1f}s "
                        f"finalize={timings['finalize_seconds']:.1f}s "
                        f"total={report['processing_seconds']:.1f}s"
                    ),
                    **report,
                )
            ),
            flush=True,
        )
        return report
    finally:
        # These children inherit the import worker's process group. UI cancellation
        # terminates the entire group; ordinary exceptions are also cleaned up here.
        stopping.set()
        for g in generators:
            with g["condition"]:
                g["condition"].notify_all()
        for child in children:
            if child.poll() is None:
                child.kill()
        for child in children:
            child.wait()
            for stream in (child.stdin, child.stdout):
                if stream and not stream.closed:
                    stream.close()
        for receiver in receivers:
            receiver.join(timeout=5)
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
        default=default_workers(),
        help="Isolated mesh workers; each retains a bounded prefetch queue (default: CPUs minus two, up to 8)",
    )
    result.add_argument(
        "--batch",
        help="Validate x,y,z batches separated by semicolons instead of the complete world",
    )
    return result


if __name__ == "__main__":
    extract(parser().parse_args())
