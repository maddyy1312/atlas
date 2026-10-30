from test_support import data_file, evidence_file

"""Validate the retained local game route and crafting mask evidence."""
from pathlib import Path
import unittest, json, math, hashlib
from PIL import Image

BASE = Path(__file__).resolve().parents[1]


class RoutePlacementTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.routes = json.loads((data_file("sea-treader-paths.json")).read_text())
        cls.meta = json.loads((data_file("mvb-placement.json")).read_text())
        cls.mask = (data_file("mvb-placement-mask.bin")).read_bytes()

    def test_authored_routes(self):
        paths = self.routes["paths"]
        self.assertEqual([len(p["points_xyz"]) for p in paths], [41, 53])
        self.assertEqual(self.routes["min_leash_distance"], 20)
        self.assertEqual(paths[0]["points_xyz"][0], [-1554.9, -348.81, -186])
        self.assertEqual(paths[1]["points_xyz"][0], [-872.91, -346.58, -1153.94])
        for p in paths:
            self.assertFalse(p["closed"])
            self.assertNotEqual(p["points_xyz"][0], p["points_xyz"][-1])
            self.assertEqual(len(p["points_xyz"]), len(p["grazing_ranges"]))
            self.assertEqual(len(p["points_xyz"]), len(p["grazing_times"]))
            self.assertTrue(
                all(math.isfinite(v) for xyz in p["points_xyz"] for v in xyz)
            )
            self.assertTrue(
                all(v >= 0 for v in p["grazing_ranges"] + p["grazing_times"])
            )

    def test_mask_matches_exact_source_green_pixels(self):
        image = Image.open(evidence_file("ValidConstructorPlacementMask.png")).convert(
            "RGBA"
        )
        self.assertEqual(image.size, (512, 512))
        self.assertEqual(len(self.mask), 512 * 512)
        self.assertEqual(set(self.mask), {0, 1})
        self.assertEqual(
            self.mask, bytes(1 if p[1] > 127 else 0 for p in image.getdata())
        )
        self.assertEqual(sum(self.mask), 240412)
        self.assertEqual(self.meta["mask_orientation"], "row0-maxZ")
        self.assertEqual(
            hashlib.sha256(self.mask).hexdigest(), self.meta["mask_sha256"]
        )

    def test_scope_and_spawn_offsets(self):
        self.assertEqual(self.meta["applies_to"], ["Cyclops", "RocketBase"])
        self.assertEqual(self.meta["mask_bypass"], ["Seamoth", "Exosuit"])
        self.assertAlmostEqual(
            self.meta["spawn_points"]["default"]["offset_xyz"][0], 22.82832
        )
        self.assertAlmostEqual(
            self.meta["spawn_points"]["RocketBase"]["offset_xyz"][0], 45.9
        )
        self.assertEqual(self.meta["world_size"], 4096)
        self.assertEqual(self.meta["origin_xz"], [-2048, -2048])

    def test_runtime_sampling_and_endpoint_rules(self):
        c = (evidence_file("overlay-ConstructorInput.cs")).read_text()
        t = (evidence_file("overlay-SeaTreader.cs")).read_text()
        self.assertIn("validCraftPositionMap.GetPixel(x, y).g > 0.5f", c)
        self.assertNotIn("GetPixelBilinear", c)
        self.assertIn("reverseDirection = !reverseDirection", t)
        self.assertEqual(
            self.meta["provenance"]["texture_path_id"], -7928963401875633215
        )


if __name__ == "__main__":
    unittest.main()
