#!/usr/bin/env python3
"""Import preview albedo textures independently of immutable model geometry.

New geometry imports retain UV/material bindings. Older geometry needs a one-time
binding recovery; the recovered mesh must match byte-for-byte before it is used.
Only base colour/alpha is previewed; game-specific animated shaders are not run.
"""

import argparse, hashlib, json, os, shutil, struct, subprocess, sys
from pathlib import Path
from fs_utils import ensure_dir


def material_bindings(assets, links, surface, model, bykey=None):
    if bykey is None:
        bykey = {(src, ident): (kind, path) for ident, _, kind, src, path in assets}

    def resolve(src, pointer, kind):
        if not pointer:
            return None, None
        target = (
            src
            if not pointer.get("m_FileID")
            else links.get((src, pointer["m_FileID"]))
        )
        value = bykey.get((target, pointer.get("m_PathID")))
        if value and value[0] == kind and value[1]:
            from extract_encyclopedia_prefabs import json_file

            return json_file(value[1]), target
        return None, None

    materials = []
    keys = {}
    uv = []
    batches = []
    unresolved = False
    for face in surface:
        # Compact entries are (material, source, flat uv rows) for a whole
        # submesh run; dict entries are one triangle (Aurora, previews).
        if isinstance(face, tuple):
            pointer, face_source, uv_rows = face
        else:
            pointer, face_source, uv_rows = face["material"], face["source"], face["uv"]
        if pointer and pointer.get("m_PathID"):
            key = (face_source, pointer.get("m_FileID", 0), pointer["m_PathID"])
        else:
            key = (face_source, json.dumps(pointer, sort_keys=True))
        if key not in keys:
            doc, source = resolve(face_source, pointer, "Material")
            material = {"color": [1.0, 1.0, 1.0, 1.0]}
            if not doc and pointer and pointer.get("m_PathID"):
                unresolved = True
            if doc:
                from model_materials import render_state

                material.update(render_state(doc))
                material.update(
                    material_source=source, material_id=str(pointer["m_PathID"])
                )
                props = doc.get("m_SavedProperties", {})
                for item in props.get("m_Colors", []):
                    if item["Key"] in ("_Color", "_BaseColor"):
                        c = item["Value"]
                        material["color"] = [
                            c.get(k, 1.0) for k in ("R", "G", "B", "A")
                        ]
                envs = {r["Key"]: r["Value"] for r in props.get("m_TexEnvs", [])}
                for name in ("_MainTex", "_BaseMap", "_DiffuseTex"):
                    env = envs.get(name, {})
                    tex = env.get("m_Texture", {})
                    if tex.get("m_PathID"):
                        material.update(
                            texture_source=Path(
                                source
                                if not tex.get("m_FileID")
                                else links.get((source, tex["m_FileID"]), "")
                            ).name,
                            texture_id=str(tex["m_PathID"]),
                            scale=[
                                env.get("m_Scale", {}).get(k, 1.0) for k in ("X", "Y")
                            ],
                            offset=[
                                env.get("m_Offset", {}).get(k, 0.0) for k in ("X", "Y")
                            ],
                        )
                        break
            keys[key] = len(materials)
            materials.append(material)
        mat = keys[key]
        start = len(uv)
        uv.extend(uv_rows)
        if batches and batches[-1]["material"] == mat:
            batches[-1]["count"] += len(uv_rows)
        else:
            batches.append({"start": start, "count": len(uv_rows), "material": mat})
    return {
        "schema_version": 1,
        "unresolved": unresolved,
        "mesh_sha256": hashlib.sha256(model.read_bytes()).hexdigest(),
        "uv": uv,
        "materials": materials,
        "batches": batches,
    }


def extract(a):
    from extract_encyclopedia_prefabs import extract as recover, stage_bundle
    from game_layout import bundle_dir

    ensure_dir(a.output, parents=True, exist_ok=True)
    ensure_dir(a.work, parents=True, exist_ok=True)
    prefabs = json.loads(
        (a.data / "encyclopedia-prefab-data.json").read_text(encoding="utf-8-sig")
    )["by_tech"]
    from model_bundle_cache import TextureCache

    models = {}
    missing = set()
    for tech, record in prefabs.items():
        name = (
            record.get("model")
            or "encyclopedia-models/"
            + hashlib.sha256(tech.encode()).hexdigest()[:24]
            + ".bin"
        )
        model = a.data / name
        if not model.is_file():
            continue
        binding = model.with_suffix(".materials.json")
        models[tech] = (model, binding)
        if not binding.is_file():
            missing.add(tech)
    recovered = {}
    scratch = a.work / "bindings"
    if missing:
        # Recover all legacy bindings together, sharing source-bundle loads.
        recovered = recover(
            a.game,
            a.enttech,
            a.enum,
            a.assetstudio,
            a.dotnet,
            scratch / "work",
            scratch / "data",
            True,
            None,
            missing,
            a.schema_probe,
        )["by_tech"]
    documents = {}
    required_bundles = set()
    required_ids = set()
    for tech, (model, binding) in models.items():
        if not binding.is_file():
            ref = recovered.get(tech, {}).get("model")
            if not ref:
                continue
            binding = (scratch / "data" / ref).with_suffix(".materials.json")
        doc = json.loads(binding.read_text(encoding="utf-8-sig"))
        if doc["mesh_sha256"] != hashlib.sha256(model.read_bytes()).hexdigest():
            print(
                json.dumps(
                    {
                        "event": "texture",
                        "techtype": tech,
                        "status": "Geometry changed; reimport this model to recover textures",
                    }
                ),
                flush=True,
            )
            continue
        documents[tech] = (model, doc)
        required_bundles.update(doc.get("bundles", []))
        required_ids.update(
            m["texture_id"] for m in doc["materials"] if m.get("texture_id")
        )
    cache = TextureCache(
        a.work / "texture-batches",
        bundle_dir(a.game),
        a.assetstudio,
        a.dotnet,
        a.game / "Managed",
    )
    cache.prepare(required_bundles, required_ids)
    results = {}
    copied = {}
    for completed, (tech, (model, doc)) in enumerate(documents.items(), 1):
        for material in doc["materials"]:
            ident = material.get("texture_id")
            source = material.get("texture_source")
            image = cache.find(ident, source) if ident else None
            if image:
                if image not in copied:
                    target = hashlib.sha256(image.read_bytes()).hexdigest() + ".png"
                    if not (a.output / target).exists():
                        shutil.copy2(image, a.output / target)
                    copied[image] = target
                material["texture"] = copied[image]
        target = model.stem + ".json"
        (a.output / target).write_text(
            json.dumps(doc, separators=(",", ":")) + "\n", encoding="utf-8"
        )
        results[model.stem] = target
        print(
            json.dumps(
                {
                    "event": "texture",
                    "techtype": tech,
                    "completed": completed,
                    "total": len(documents),
                }
            ),
            flush=True,
        )
    (a.output.parent / "encyclopedia-textures.json").write_text(
        json.dumps({"schema_version": 1, "models": results}) + "\n", encoding="utf-8"
    )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in (
        "game",
        "data",
        "output",
        "work",
        "enttech",
        "enum",
        "assetstudio",
        "schema-probe",
    ):
        p.add_argument("--" + name, type=Path, required=True)
    p.add_argument("--dotnet", default="dotnet")
    extract(p.parse_args())


if __name__ == "__main__":
    main()
