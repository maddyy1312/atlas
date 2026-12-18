#!/usr/bin/env python3
"""Generate a synthetic planner workload, without importing assets or running it.

Only user-plan records are written. Room rows have corridors between rooms;
wall attachments leave the east/west connection faces available. Each base
also includes solar and thermal generation. No existing plan is overwritten.
"""

import argparse
import json
from pathlib import Path
from fs_utils import ensure_dir


def generate(bases=12, rooms=10):
    plan = dict(
        placements=[],
        attachments=[],
        disabled_partitions=[],
        charge_all=False,
        depth=100.0,
        daylight=1.0,
        selected=None,
        selected_ids=[],
        base_names={},
        gathered=[],
    )
    next_id = 1

    def place(tech, position, base_id, yaw=0):
        nonlocal next_id
        ident = next_id
        next_id += 1
        plan["placements"].append(
            dict(
                id=ident,
                base_id=base_id,
                tech=tech,
                position=position,
                yaw=yaw,
                charging=False,
                temperature=75.0,
            )
        )
        return ident

    def attach(parent, tech, slot):
        nonlocal next_id
        plan["attachments"].append(
            dict(
                id=next_id,
                parent_id=parent,
                tech=tech,
                wall_slot=slot,
                charging=False,
                temperature=75.0,
            )
        )
        next_id += 1

    for base in range(bases):
        base_id = next_id
        plan["base_names"][str(base_id)] = f"Benchmark Base {base + 1:02}"
        z = (base - (bases - 1) / 2) * 45.0
        for room in range(rooms):
            x = (room - (rooms - 1) / 2) * 20.0
            parent = place("BaseRoom", [x, 0.0, z], base_id)
            for tech, slot in [
                ("BaseWindow", 1),
                ("BaseReinforcement", 2),
                ("BaseHatch", 5),
                ("BasePlanter", 6),
                ("BaseBioReactor" if room % 2 else "BaseWaterPark", 0),
                ("BaseGlassDome", 0),
            ]:
                attach(parent, tech, slot)
            if room < rooms - 1:
                place("BaseCorridorI", [x + 15.0, 0.0, z + 5.0], base_id, yaw=1)
        place("SolarPanel", [0.0, 0.0, z + 20.0], base_id)
        place("ThermalPlant", [10.0, 0.0, z + 20.0], base_id)
    return plan


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--bases", type=int, default=12)
    parser.add_argument("--rooms", type=int, default=10)
    args = parser.parse_args()
    if args.bases < 1 or args.rooms < 1:
        parser.error("bases and rooms must be positive")
    plan = generate(args.bases, args.rooms)
    ensure_dir(args.output.parent, parents=True, exist_ok=True)
    with args.output.open("x") as stream:
        json.dump(plan, stream, indent=2)
        stream.write("\n")
    print(
        f"Generated {len(plan['placements'])} placed components and "
        f"{len(plan['attachments'])} attachments in {args.bases} bases: {args.output}"
    )


if __name__ == "__main__":
    main()
