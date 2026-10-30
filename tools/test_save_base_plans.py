"""Synthetic user-authored layouts; never distribute a real player's save."""

import unittest
from save_base_plans import extract_base_plans, _sb_ordered


def var(value):
    if value < 0:
        value &= (1 << 64) - 1
    result = bytearray()
    while value > 127:
        result.append((value & 127) | 128)
        value >>= 7
    return bytes(result + bytes([value]))


def field(key, value):
    return (
        var(key * 8 + 2) + var(len(value)) + value
        if isinstance(value, bytes)
        else var(key * 8) + var(value)
    )


def fixture(shape=(3, 1, 3), kind=1, offset=(0, 0, 0)):
    n = shape[0] * shape[1] * shape[2]
    cells = [3] * n
    cells[0] = kind
    links = bytes(
        (((i % shape[0]) & 7) << 5)
        | ((((i // shape[0]) % shape[1]) & 3) << 3)
        | ((i // (shape[0] * shape[1])) & 7)
        for i in range(n)
    )
    payload = {
        1: [
            b"".join(field(i + 1, v) for i, v in enumerate(shape))
            + field(4, shape[0] * shape[1])
        ],
        2: [bytes([1] * (n * 6))],
        3: [bytes(cells)],
        4: [links],
        5: [b"".join(field(i + 1, v) for i, v in enumerate(offset))],
        7: [bytes(n)],
    }
    obj = dict(
        id="base",
        parent="",
        class_id="base-class",
        components={"Base": payload},
        local={
            "position": [100.0, -42.0, 300.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0],
        },
    )
    return obj


def set_face(obj, shape, cell, direction, face):
    i = cell[0] + cell[1] * shape[0] + cell[2] * shape[0] * shape[1]
    data = bytearray(obj["components"]["Base"][2][0])
    data[i * 6 + direction] = face
    obj["components"]["Base"][2] = [bytes(data)]


class SavedBasePlansTests(unittest.TestCase):
    def test_ordered_arrays_preserve_empty_and_repeated_values(self):
        self.assertEqual(_sb_ordered([b"\x01\x01\x00", 1], 4), [1, 1, 0, 1])
        with self.assertRaises(ValueError):
            _sb_ordered([b"\x80"], 4)

    def test_room_subcells_are_not_duplicated_and_fixed_fittings_are_restored(self):
        obj = fixture(offset=(-2, 0, 3))
        set_face(obj, (3, 1, 3), (1, 0, 0), 1, 3)
        set_face(obj, (3, 1, 3), (2, 0, 0), 1, 2)
        set_face(obj, (3, 1, 3), (1, 0, 1), 5, 13)
        set_face(obj, (3, 1, 3), (0, 0, 0), 4, 18)
        result = extract_base_plans({"base": obj}, {})[0]
        plan = result["plan"]
        self.assertEqual(len(plan["placements"]), 1)
        self.assertEqual(plan["placements"][0]["position"], [-10.0, 0.0, 15.0])
        self.assertEqual(plan["depth"], 42.0)
        fittings = {a["tech"]: a["wall_slot"] for a in plan["attachments"]}
        self.assertEqual(
            fittings,
            {"BaseHatch": 2, "BaseWindow": 1, "BaseWaterPark": 0, "BaseGlassDome": 0},
        )
        self.assertEqual(result["unsupported_count"], 0)

    def test_each_corridor_shape_and_glass_uses_saved_link_orientation(self):
        links = [3, 12, 5, 6, 10, 9, 13, 7, 14, 11, 15]
        n = len(links)
        obj = fixture((n, 1, 1), 4)
        p = obj["components"]["Base"]
        p[3] = [bytes([4] * n)]
        p[4] = [bytes(links)]
        p[7] = [bytes([1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0])]
        placements = extract_base_plans([obj], {})[0]["plan"]["placements"]
        self.assertEqual(len(placements), 11)
        self.assertEqual(
            [(p["tech"], p["yaw"]) for p in placements[:3]],
            [
                ("BaseCorridorGlassI", 0),
                ("BaseCorridorGlassI", 1),
                ("BaseCorridorL", 0),
            ],
        )
        self.assertEqual(
            [p["yaw"] for p in placements], [0, 1, 0, 1, 2, 3, 0, 1, 2, 3, 0]
        )

    def test_rotated_large_room_matches_game_centered_negative_rotation(self):
        obj = fixture((3, 1, 6), 18)
        set_face(obj, (3, 1, 6), (0, 0, 1), 3, 2)
        result = extract_base_plans([obj], {})[0]
        piece = result["plan"]["placements"][0]
        self.assertEqual(
            (piece["tech"], piece["position"], piece["yaw"]),
            ("BaseLargeRoom", [10.0, 0.0, 0.0], 3),
        )
        self.assertEqual(result["plan"]["attachments"][0]["wall_slot"], 6)

    def test_rotated_moonpool_and_scanner_use_their_different_rotation_signs(self):
        moon = fixture((3, 1, 4), 19)
        set_face(moon, (3, 1, 4), (1, 0, 3), 0, 10)
        result = extract_base_plans([moon], {})[0]
        self.assertEqual(result["plan"]["placements"][0]["yaw"], 3)
        self.assertEqual(result["plan"]["attachments"][0]["wall_slot"], 4)
        scanner = fixture((3, 1, 3), 9)
        set_face(scanner, (3, 1, 3), (1, 0, 0), 1, 3)
        result = extract_base_plans([scanner], {})[0]
        self.assertEqual(result["plan"]["placements"][0]["position"], [0.0, 0.0, 10.0])
        self.assertEqual(result["plan"]["placements"][0]["yaw"], 1)
        self.assertEqual(result["plan"]["attachments"][0]["wall_slot"], 1)

    def test_unsupported_partitions_and_free_furniture_are_explicit(self):
        obj = fixture()
        set_face(obj, (3, 1, 3), (1, 0, 1), 2, 16)
        chair = dict(
            id="chair",
            parent="base",
            class_id="chair",
            components={"Constructable": {}},
            local=None,
        )
        result = extract_base_plans([obj, chair], {"chair": {"tech": "Chair"}})[0]
        self.assertEqual(result["unsupported_count"], 2)
        self.assertEqual(len(result["warnings"]), 2)
        self.assertEqual(result["plan"]["attachments"], [])

    def test_rejects_truncated_and_oversized_grid_instead_of_fabricating_rooms(self):
        obj = fixture()
        obj["components"]["Base"][3] = [b"\x01"]
        self.assertIsNone(extract_base_plans([obj], {})[0]["plan"])
        obj = fixture()
        obj["components"]["Base"][1] = [
            field(1, 10000) + field(2, 10000) + field(3, 10000)
        ]
        self.assertIsNone(extract_base_plans([obj], {})[0]["plan"])

    def test_no_player_base_is_valid_empty_result(self):
        self.assertEqual(
            extract_base_plans([{"id": "player", "components": {"Player": {}}}], {}), []
        )


if __name__ == "__main__":
    unittest.main()
