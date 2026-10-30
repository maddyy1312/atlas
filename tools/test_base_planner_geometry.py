"""Synthetic regressions for visible planner surfaces and underwater variants."""

import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from extract_base_planner import planner_surface, underwater_models


class PlannerGeometryTests(unittest.TestCase):
    def test_flood_and_water_mask_volumes_are_not_base_surfaces(self):
        for name, shader in [
            ("x_BaseWaterFog_BaseRoom", "FX/WBOIT-BaseCylinderFogVolume"),
            ("WaterPlaneBaseRoomObs", "FX/WBOIT-WaterPlane"),
            ("GlassExteriorWaterFix", "UWE/GlassExteriorWaterFix"),
            ("UnderFloodSpray", ""),
        ]:
            with self.subTest(name=name):
                self.assertFalse(
                    planner_surface({"m_Name": name, "m_Shader": {"Name": shader}})
                )
        self.assertTrue(
            planner_surface(
                {"m_Name": "BaseGlass", "m_Shader": {"Name": "UWE/MarmosetUBER"}}
            )
        )

    def test_surface_model_uses_serialized_wet_branch_references(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            dump = folder / "surface.txt"
            dump.write_text(
                "PPtr<GameObject> aboveWaterModel\n\tint m_FileID = 0\n\tSInt64 m_PathID = 10\nPPtr<GameObject> underWaterModel\n\tint m_FileID = 0\n\tSInt64 m_PathID = 20\n"
            )
            with patch(
                "extract_base_planner.index",
                return_value=[(1, "BaseSurfaceModel", "MonoBehaviour", "source", dump)],
            ):
                self.assertEqual(
                    underwater_models(folder, "source"), {"10": False, "20": True}
                )
                self.assertEqual(underwater_models(folder, "other"), {})


if __name__ == "__main__":
    unittest.main()
