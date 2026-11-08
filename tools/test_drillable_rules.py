import tempfile
import unittest
from pathlib import Path
from drillable_rules import drillable_fields


class DrillableRulesTests(unittest.TestCase):
    def test_serialized_chance_and_upper_exclusive_rolls(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "assets.xml").write_text(
                "<Assets>"
                + "<Asset><Type>MeshRenderer</Type></Asset>" * 6
                + "<Asset><Type>MonoScript</Type></Asset></Assets>"
            )
            text = "SInt32 techType = 7\n\tfloat chance = 1\nSInt32 minResourcesToSpawn = 1\nSInt32 maxResourcesToSpawn = 3\n"
            fields, raw = drillable_fields(text, root, lambda t: "TestCrystal")
            self.assertEqual(fields["Whole deposit yield"], "6–12")
            self.assertEqual(fields["Acquisition method"], "Drilling")
            self.assertEqual(raw["resources"], [("7", "1")])
            fields, _ = drillable_fields(
                text.replace("chance = 1", "chance = 0.35"),
                root,
                lambda t: "TestCrystal",
            )
            self.assertNotIn("Whole deposit yield", fields)
            self.assertEqual(fields["Deposit chance parameters"], "TestCrystal: 0.35")


if __name__ == "__main__":
    unittest.main()
