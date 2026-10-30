"""Read authored material render state without treating smoothness as opacity."""


def render_state(doc):
    props = doc.get("m_SavedProperties", {})
    floats = {p["Key"]: p["Value"] for p in props.get("m_Floats", [])}
    mode = int(floats.get("_Mode", 0))
    src = int(floats.get("_SrcBlend", 1))
    dst = int(floats.get("_DstBlend", 0))
    cutout = bool(floats.get("_EnableCutOff", 0)) or mode == 1
    blended = not cutout and (mode in (2, 3) or dst != 0 or src != 1)
    return dict(
        alpha_mode=1 if cutout else 2 if blended else 0,
        cutoff=float(floats.get("_Cutoff", 0.5)),
        blend_src=src,
        blend_dst=dst,
        depth_write=bool(floats.get("_ZWrite", not blended)),
        premultiply=bool(blended and src == 1 and dst == 10),
        material_version=3,
        material_name=doc.get("m_Name", ""),
        shader_name=doc.get("m_Shader", {}).get("Name", ""),
        hidden=technical_surface(
            doc.get("m_Name", ""), doc.get("m_Shader", {}).get("Name", "")
        ),
    )


def technical_surface(name, shader=""):
    """Colourless occlusion/shadow passes and fake light volumes are not surfaces."""
    name = name.lower()
    shader = shader.lower()
    return (
        name == "depthonly"
        or name.startswith("x_atmolight_")
        or "shadowcaster" in name
        or "depthonly" in shader
        or "fakevolumetriclight" in shader
    )
