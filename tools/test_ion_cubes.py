from test_support import data_file, evidence_file

"""Integrity/regression checks for recovered authored ion pedestal contents."""
from pathlib import Path
import json, struct, unittest

BASE = Path(__file__).resolve().parents[1]
CUBE = "38ebd2e5-9dcc-4d7a-ada4-86a22e01191a"
DEPOSIT = "41406e76-4b4c-4072-86f8-f5b8e6523b73"


class IonCubeTests(unittest.TestCase):
    def test_all_pedestal_contents_recovered_without_duplicate_fixed_cubes(self):
        meta = json.loads((data_file("metadata.json")).read_text())
        report = json.loads((evidence_file("ion-cubes-extraction.json")).read_text())
        records = list(
            struct.iter_unpack("<fffII", (data_file("objects.bin")).read_bytes())
        )
        ids = {e["id"]: i for i, e in enumerate(meta["types"])}
        self.assertEqual(ids[CUBE], 802)
        cubes = [r for r in records if r[3] == ids[CUBE]]
        self.assertEqual(len(cubes), 26)
        self.assertEqual(len({tuple(round(v, 1) for v in r[:3]) for r in cubes}), 26)
        expected = {
            "ioncrystalpedestal": 13,
            "ioncrystalpedestal_small": 2,
            "ioncrystalpedestal_cache1": 9,
            "precursor_lavacastlebase_ioncrystalpedestal": 1,
            "precursor_lavacastlebase_drillable_ioncrystalpedestal": 1,
        }
        self.assertEqual(report["root_families"], expected)
        for addition in report["placements"]:
            self.assertTrue(
                any(
                    r[3] == ids[addition["entity_id"]]
                    and all(
                        abs(a - b) < 0.001
                        for a, b in zip(r[:3], addition["position_xyz"])
                    )
                    for r in records
                )
            )

    def test_drillable_is_not_a_pickupable_cube(self):
        capabilities = json.loads((data_file("object-capabilities.json")).read_text())
        meta = json.loads((data_file("metadata.json")).read_text())
        catalog = json.loads((data_file("catalog.json")).read_text())
        self.assertIs(capabilities[CUBE]["Pickupable"], True)
        self.assertIs(capabilities[DEPOSIT]["Pickupable"], False)
        self.assertIs(capabilities[DEPOSIT]["Item"], False)
        self.assertEqual(
            next(e for e in meta["types"] if e["id"] == DEPOSIT)["tech"], ""
        )
        self.assertEqual(catalog[DEPOSIT]["kind"], "Precursor")


if __name__ == "__main__":
    unittest.main()
