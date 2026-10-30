from test_support import data_file, evidence_file
from pathlib import Path
import json, re, unittest

BASE = Path(__file__).resolve().parents[1]


class IdentifierTests(unittest.TestCase):
    def test_all_tech_names_and_ids_match_the_local_enum(self):
        meta = json.loads((data_file("metadata.json")).read_text())
        names = json.loads((data_file("entity-identifiers.json")).read_text())
        enum = {
            name: int(value)
            for name, value in re.findall(
                r"^\s*(\w+)\s*=\s*(\d+)",
                (evidence_file("TechType.cs")).read_text(),
                re.M,
            )
        }
        self.assertEqual(set(names), {e["id"] for e in meta["types"]})
        for e in meta["types"]:
            identity = names[e["id"]]
            self.assertEqual(identity["prefab_id"], e["id"])
            if identity["tech_name"] is None:
                self.assertIsNone(identity["tech_id"])
            else:
                self.assertEqual(enum[identity["tech_name"]], identity["tech_id"])
        ion = next(e for e in meta["types"] if e["tech"] == "PrecursorIonCrystal")
        self.assertEqual(names[ion["id"]]["tech_id"], enum["PrecursorIonCrystal"])


if __name__ == "__main__":
    unittest.main()
