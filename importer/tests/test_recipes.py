import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    "extract_recipes", Path(__file__).resolve().parents[2] / "tools/extract_recipes.py"
)
recipes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recipes)


class RecipesTests(unittest.TestCase):
    def extract(
        self,
        entries,
        category_source="TechCategory.Resources,\nTechType.Made,\nTechType.Cycle,",
    ):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "tech.txt").write_text(
                "// comment\n" + json.dumps(dict(entries=entries))
            )
            (root / "enum.cs").write_text("Raw = 1,\nMade = 2,\nCycle = 3,\nOld = 4,\n")
            (root / "craft.cs").write_text(category_source)
            (root / "lang.json").write_text(
                json.dumps(dict(Raw="Raw", Made="Made", Cycle="Cycle", Old="Made"))
            )
            return recipes.extract(
                root / "tech.txt",
                root / "enum.cs",
                root / "craft.cs",
                root / "lang.json",
            )

    def test_batches_raw_dependencies_linked_outputs_and_cycles(self):
        result = self.extract(
            [
                dict(
                    techType=2,
                    craftAmount=4,
                    ingredients=[dict(techType=1, amount=1)],
                    linkedItems=[1],
                ),
                dict(techType=3, ingredients=[dict(techType=3, amount=1)]),
            ]
        )
        by = {item["id"]: item for item in result}
        self.assertEqual(set(by), {"made", "raw"})
        self.assertEqual(by["made"]["output"], 4)
        self.assertEqual(by["made"]["ingredients"], [dict(item="raw", quantity=1)])
        self.assertEqual(by["made"]["linked_items"], ["Raw"])
        self.assertEqual(by["raw"]["category"], "Raw materials")
        self.assertFalse(by["made"]["legacy"])

    def test_duplicate_legacy_names_disambiguated(self):
        result = self.extract(
            [
                dict(techType=2, ingredients=[dict(techType=1, amount=1)]),
                dict(techType=4, ingredients=[dict(techType=1, amount=1)]),
            ]
        )
        visible = [item["name"] for item in result if not item["legacy"]]
        self.assertEqual(len(visible), len(set(visible)))
        self.assertEqual(
            next(item for item in result if item["id"] == "old")["name"],
            "Made (Old · legacy)",
        )

    def test_duplicate_entries_and_missing_categories_fail(self):
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            self.extract([dict(techType=1), dict(techType=1)])
        with self.assertRaisesRegex(ValueError, "category"):
            self.extract([], "// no group metadata")


if __name__ == "__main__":
    unittest.main()
