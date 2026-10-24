#!/usr/bin/env python3
"""Stream the selected game's LOD0 terrain through both map rasterizers.

At most one generated batch is retained. The mesher waits for an acknowledgment
until both consumers finish reading that batch. No game assemblies are copied.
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
            raise RuntimeError(f'Terrain helper failed (exit {process.returncode}); see the import log above.')
        return None
    try:
        return json.loads(line)
    except json.JSONDecodeError as error:
        raise RuntimeError('Unexpected terrain helper output: ' + line.strip()) from error


def extract(args):
    args.work.mkdir(parents=True, exist_ok=True)
    args.output.mkdir(parents=True, exist_ok=True)
    children = []
    env = dict(os.environ, DOTNET_ROLL_FORWARD='Major')

    def start(command):
        process = subprocess.Popen([str(v) for v in command], stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE, stderr=None, text=True,
                                   encoding='utf-8', env=env, bufsize=1)
        children.append(process)
        messages = queue.Queue()
        threading.Thread(target=line_reader, args=(process, messages), daemon=True).start()
        return process, messages

    temporary_context = tempfile.TemporaryDirectory(prefix='full-terrain-', dir=args.work)
    try:
        temporary = Path(temporary_context.name).resolve()
        consumers = [start([binary, '-', args.tags, args.output, args.resolution])
                     for binary in (args.depth_rasterizer, args.cave_rasterizer) if binary]
        if getattr(args, 'view_builder', None):
            consumers.append(start([args.view_builder, '-', args.output/'mesh3d', '8']))
        command = [args.dotnet, args.helper, args.game, temporary, args.metadata, '--stream']
        if args.batch:
            command.append(args.batch)
        generator, messages = start(command)
        count = triangles = 0
        while (record := receive(generator, messages)) is not None:
            mesh = Path(record['file']).resolve()
            if mesh.parent != temporary or mesh.suffix != '.atlasmesh' or not mesh.is_file():
                raise RuntimeError('Terrain mesher returned a file outside its temporary batch folder.')
            for consumer, _ in consumers:
                consumer.stdin.write(str(mesh) + '\n')
                consumer.stdin.flush()
            for consumer, replies in consumers:
                reply = receive(consumer, replies)
                if reply != {'consumed': str(mesh)}:
                    raise RuntimeError('Terrain rasterizer did not acknowledge the current batch.')
            mesh.unlink()
            count, triangles = record['batch'], record['triangles']
            print(json.dumps(dict(stage='full-terrain', batch=count,
                                  batches=record['batches'], triangles=triangles)), flush=True)
            generator.stdin.write('next\n')
            generator.stdin.flush()
        generator.stdin.close()
        for consumer, replies in consumers:
            consumer.stdin.close()
            # EOF asks each consumer to finalize its map arrays.
            if receive(consumer, replies) is not None:
                raise RuntimeError('Unexpected terrain rasterizer completion output.')
        if count == 0:
            raise RuntimeError('No full-resolution terrain batches were extracted.')
        report = dict(source='CompiledOctreesCache', mesher='selected-game VoxelandChunk.BuildMesh',
                      lod=0, voxel_metres=1, batches=count, triangles=triangles,
                      resolution=args.resolution, temporary_batches_retained=0)
        (args.output / 'full-terrain-report.json').write_text(json.dumps(report, indent=2) + '\n')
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
    for name in ('game', 'helper', 'metadata', 'tags', 'output', 'work', 'depth-rasterizer', 'cave-rasterizer'):
        result.add_argument('--' + name, type=Path, required=name not in ('depth-rasterizer','cave-rasterizer'))
    result.add_argument('--view-builder', type=Path)
    result.add_argument('--dotnet', required=True)
    result.add_argument('--resolution', type=int, choices=(1024, 2048, 4096), default=2048)
    result.add_argument('--batch', help='Extract one x,y,z batch for validation instead of the complete world')
    return result


if __name__ == '__main__':
    extract(parser().parse_args())
