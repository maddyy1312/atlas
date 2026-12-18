"""Resolve the authored Voxeland transform from SchemaProbe scene records."""

import argparse
import json
from pathlib import Path
from fs_utils import ensure_dir


def extract(scene):
    matches = []
    for file_name, file in scene.items():
        objects = file["objects"]
        for uid, obj in objects.items():
            if obj.get("kind") != "GameObject" or obj.get("name") != "Voxeland":
                continue
            transforms = [
                o
                for o in objects.values()
                if o.get("kind") == "Transform"
                and o["game_object"] == {"file": 0, "path": uid}
            ]
            if len(transforms) != 1:
                raise ValueError("Voxeland must have exactly one authored transform")
            point = [0.0, 0.0, 0.0]
            current, seen = transforms[0], set()
            while True:
                # Native terrain batch readers assume a translation-only world grid.
                if current["rotation"] != [0, 0, 0, 1] or current["scale"] != [1, 1, 1]:
                    raise ValueError("Rotated or scaled terrain is unsupported")
                point = [a + b for a, b in zip(point, current["position"])]
                parent = current["parent"]
                if parent["path"] == "0":
                    break
                if parent["file"] != 0 or parent["path"] in seen:
                    raise ValueError("Unresolved or cyclic terrain parent")
                seen.add(parent["path"])
                current = objects[parent["path"]]
            matches.append(
                {"origin": point, "source_file": file_name, "game_object": uid}
            )
    if len(matches) != 1:
        raise ValueError("Expected exactly one selected-world Voxeland")
    # The current raster processors have an explicit supported world-coordinate ABI.
    # Fail before producing misleading rasters if a future installation changes it.
    if matches[0]["origin"] != [-2048, -3040, -2048]:
        raise ValueError("Selected terrain origin requires updated raster processors")
    return matches[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scene", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    ensure_dir(args.output.parent, parents=True, exist_ok=True)
    args.output.write_text(
        json.dumps(
            extract(json.loads(args.scene.read_text(encoding="utf-8-sig"))), indent=2
        )
        + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
