"""Recover drilling rules from serialized components, never wiki overrides."""

import math
import re
import xml.etree.ElementTree as ET


def drillable_fields(text, geometry, name):
    def integer(field):
        match = re.search(r"^\s*SInt32 " + field + r" = (-?\d+)\s*$", text, re.M)
        return int(match[1]) if match else None

    resources = re.findall(
        r"SInt32 techType = (\d+)\s+float chance = ([\d.eE+-]+)", text
    )
    low, high = integer("minResourcesToSpawn"), integer("maxResourcesToSpawn")
    count = None
    xml = geometry / "assets.xml"
    if xml.is_file():
        # Count renderer assets, not filename matches or MonoScript metadata.
        count = sum(
            a.findtext("Type") == "MeshRenderer" for a in ET.parse(xml).getroot()
        )
    fields = {"Acquisition method": "Drilling"}
    if resources:
        fields["Deposit resources"] = ", ".join(
            dict.fromkeys(name(t) for t, _ in resources)
        )
        fields["Deposit chance parameters"] = "; ".join(
            f"{name(t)}: {c}" for t, c in resources
        )
    if low is not None and high is not None and 0 <= low < high:
        fields["Deposit minimum rolls"] = str(low)
        fields["Deposit maximum rolls exclusive"] = str(high)
        fields["Yield per broken piece"] = f"{low}–{high - 1}"
        if count:
            fields["Deposit mesh pieces"] = str(count)
            # The game stops at the first successful resource; only a single
            # guaranteed resource establishes a uniform whole-deposit mean.
            if (
                len(resources) == 1
                and math.isfinite(float(resources[0][1]))
                and float(resources[0][1]) >= 1
            ):
                fields["Whole deposit yield"] = f"{low * count}–{(high - 1) * count}"
                fields["Deposit yield basis"] = (
                    "Single guaranteed resource; integer Random.Range upper bound exclusive; per-piece rolls × renderer count"
                )
    return fields, {
        "resources": resources,
        "min": low,
        "max_exclusive": high,
        "mesh_pieces": count,
    }
