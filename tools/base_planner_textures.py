"""Retain material bindings while assembling planner parts, then import albedo.

The planner's model geometry remains the shared ATLAS3D1 format. UV coordinates
are authored per index corner, so merging parts never changes material seams or
requires duplicating model vertices. Game textures stay in the local dataset;
none are embedded in the application or its source.
"""

from __future__ import annotations
import copy
import hashlib
import json
import shutil
import struct
from pathlib import Path


def planner_material(material):
    """Approximate native reflective glass with ordinary alpha compositing.

    UWE glass uses additive reflection passes; copying ONE/ONE into our simple
    lit-albedo shader adds full white even when the authored tint alpha is .1.
    Some newer glass also keeps a cutout flag while enabling alpha blend. This
    preview does not execute reflection/refraction or mask-shader code, so retain
    the original policy and use tint opacity for actual glass panes only. Decals,
    gratings, holograms and other non-glass material policies remain unchanged.
    """
    result = copy.deepcopy(material)
    name = str(result.get("material_name", "")).lower()
    glass = (
        (
            "glass" in name
            and not any(excluded in name for excluded in ("waterfix", "frame", "decal"))
        )
        or name.endswith("hatch_cover_02_alpha")
    ) and not result.get("hidden", False)
    if glass:
        fields = (
            "alpha_mode",
            "cutoff",
            "blend_src",
            "blend_dst",
            "depth_write",
            "premultiply",
        )
        result["source_policy"] = {
            field: result[field] for field in fields if field in result
        }
        result.update(
            alpha_mode=2,
            blend_src=5,
            blend_dst=10,
            depth_write=False,
            premultiply=False,
            preview_policy="Tint-opacity glass; native reflection/refraction shader not executed",
        )
    return result


def write_bindings(model: Path, appearance: dict, bundles=(), source_folder=None):
    """Store a private/intermediate companion with source-qualified texture IDs."""
    if not model.is_file() or not appearance:
        return
    doc = copy.deepcopy(appearance)
    if source_folder is not None:
        # Culling belongs to each authored material, rather than a global
        # double-sided override. Unity's 0/1/2 mean Off/Front/Back.
        from extract_encyclopedia_prefabs import index

        sources = {
            (source, str(ident)): path
            for ident, _, kind, source, path in index(source_folder)
            if kind == "Material" and path
        }
        for material in doc.get("materials", []):
            source = sources.get(
                (material.get("material_source"), str(material.get("material_id")))
            )
            if source:
                original = json.loads(source.read_text(encoding="utf-8-sig"))
                floats = {
                    row["Key"]: row["Value"]
                    for row in original.get("m_SavedProperties", {}).get("m_Floats", [])
                }
                value = int(floats.get("_MyCullVariable", floats.get("_Cull", 2)))
                if value not in (0, 1, 2):
                    raise ValueError("Unsupported planner material culling mode")
                material["cull_mode"] = value
    doc["bundles"] = sorted(set(bundles) | set(doc.get("bundles", [])))
    doc["mesh_sha256"] = hashlib.sha256(model.read_bytes()).hexdigest()
    model.with_suffix(".materials.json").write_text(
        json.dumps(doc, separators=(",", ":")) + "\n", encoding="utf-8"
    )


def combine_materials(parts, model: Path):
    """Merge the same ordered parts as geometry; transforms do not change UVs.

    Missing older bindings are retained explicitly as a neutral untextured
    material, rather than borrowing another object's texture or corrupting
    subsequent index ranges. A new import rebuilds the source bindings.
    """
    if not model.is_file():
        return
    uv = []
    materials = []
    batches = []
    bundles = set()
    offset = 0
    unresolved = False
    for source, _position, _yaw in parts:
        if not source or not source.is_file():
            continue
        raw = source.read_bytes()
        if raw[:8] != b"ATLAS3D1" or len(raw) < 40:
            raise ValueError("Invalid planner part geometry")
        count = struct.unpack_from("<II", raw, 8)[1]
        binding = source.with_suffix(".materials.json")
        doc = (
            json.loads(binding.read_text(encoding="utf-8-sig"))
            if binding.is_file()
            else None
        )
        if doc and doc.get("mesh_sha256") != hashlib.sha256(raw).hexdigest():
            raise ValueError(
                "Planner material binding does not match its model: " + str(source)
            )
        if doc:
            coords = doc.get("uv", [])
            if len(coords) != count:
                raise ValueError("Planner part UV count does not match geometry")
            base = len(materials)
            materials.extend(doc.get("materials", []))
            uv.extend(coords)
            for batch in doc.get("batches", []):
                start = int(batch["start"])
                size = int(batch["count"])
                material = int(batch["material"])
                if (
                    start < 0
                    or size <= 0
                    or start + size > count
                    or start % 3
                    or size % 3
                    or not 0 <= material < len(doc.get("materials", []))
                ):
                    raise ValueError("Invalid planner material range")
                batches.append(
                    dict(start=offset + start, count=size, material=base + material)
                )
            bundles.update(doc.get("bundles", []))
            unresolved |= bool(doc.get("unresolved"))
        else:
            material = len(materials)
            materials.append(dict(color=[1.0, 1.0, 1.0, 1.0], alpha_mode=0))
            batches.append(dict(start=offset, count=count, material=material))
            uv.extend([[0.0, 0.0]] * count)
            unresolved = True
        offset += count
    expected = struct.unpack_from("<II", model.read_bytes(), 8)[1]
    if offset != expected:
        raise ValueError("Combined planner material ranges do not match geometry")
    write_bindings(
        model,
        dict(
            schema_version=1,
            uv=uv,
            materials=materials,
            batches=batches,
            unresolved=unresolved,
        ),
        bundles,
    )


def export_textures(args, output: Path, work: Path):
    """Decode each requested local texture once and publish renderer descriptors.

    The map renderer already consumes this material schema. Planner descriptors
    live beside their textures under base-planner-models/textures/<mesh stem>.json.
    A missing referenced texture is an import failure, not a silently white
    replacement, because that would hide alpha-mask and glass errors.
    """
    from game_layout import bundle_dir
    from model_bundle_cache import TextureCache

    model_root = output / "base-planner-models"
    texture_root = model_root / "textures"
    texture_root.mkdir(parents=True, exist_ok=True)
    docs = []
    bundles = set()
    ids = set()
    for path in sorted(model_root.rglob("*.materials.json")):
        model = path.with_name(path.name.removesuffix(".materials.json") + ".bin")
        if not model.is_file():
            continue
        doc = json.loads(path.read_text(encoding="utf-8-sig"))
        if doc.get("unresolved"):
            raise ValueError(
                "Unresolved planner material references; rebuild source bindings: "
                + str(model)
            )
        if doc.get("mesh_sha256") != hashlib.sha256(model.read_bytes()).hexdigest():
            raise ValueError(
                "Planner material binding does not match model: " + str(model)
            )
        docs.append((model, doc))
        bundles.update(doc.get("bundles", []))
        ids.update(
            str(m["texture_id"])
            for m in doc.get("materials", [])
            if m.get("texture_id")
        )
    cache = TextureCache(
        work / "texture-batches",
        bundle_dir(args.game),
        args.assetstudio,
        args.dotnet,
        args.game / "Managed",
    )
    cache.prepare(bundles, ids)
    # Recover descriptive culling metadata from existing cached material dumps
    # too, so texture-only refreshes do not require another geometry import.
    source_materials = {}
    from extract_encyclopedia_prefabs import index

    for folder in [
        *(work / "views").glob("*"),
        *(work / "constructable-views").glob("*/*"),
    ]:
        if not (folder / "asset-index.json").is_file():
            continue
        for ident, _, kind, source, path in index(folder):
            if kind == "Material" and path:
                source_materials[(source, str(ident))] = path
    copied = {}
    texture_count = 0
    for completed, (model, doc) in enumerate(docs, 1):
        for material in doc.get("materials", []):
            original = source_materials.get(
                (material.get("material_source"), str(material.get("material_id")))
            )
            if original:
                floats = {
                    row["Key"]: row["Value"]
                    for row in json.loads(original.read_text(encoding="utf-8-sig"))
                    .get("m_SavedProperties", {})
                    .get("m_Floats", [])
                }
                value = int(floats.get("_MyCullVariable", floats.get("_Cull", 2)))
                if value not in (0, 1, 2):
                    raise ValueError("Unsupported planner material culling mode")
                material["cull_mode"] = value
            ident = material.get("texture_id")
            if not ident:
                continue
            image = cache.find(str(ident), material.get("texture_source"))
            if image is None:
                raise ValueError(
                    "Cannot resolve planner texture "
                    + str(ident)
                    + " from "
                    + str(material.get("texture_source"))
                )
            key = str(image.resolve())
            if key not in copied:
                name = hashlib.sha256(image.read_bytes()).hexdigest() + ".png"
                target = texture_root / name
                if not target.is_file():
                    shutil.copy2(image, target)
                copied[key] = name
                texture_count += 1
            material["texture"] = copied[key]
        doc["materials"] = [
            planner_material(material) for material in doc.get("materials", [])
        ]
        # Bundle names/native asset IDs are useful in private import work, but
        # only the visual material state belongs in the renderer descriptor.
        doc.pop("bundles", None)
        for material in doc.get("materials", []):
            for field in (
                "texture_source",
                "texture_id",
                "material_source",
                "material_id",
            ):
                material.pop(field, None)
        (texture_root / (model.stem + ".json")).write_text(
            json.dumps(doc, separators=(",", ":")) + "\n", encoding="utf-8"
        )
        print(
            json.dumps(
                dict(event="base-planner-texture", completed=completed, total=len(docs))
            ),
            flush=True,
        )
    print(
        json.dumps(
            dict(
                event="base-planner-textures", models=len(docs), textures=texture_count
            )
        ),
        flush=True,
    )
    return dict(models=len(docs), textures=texture_count)
