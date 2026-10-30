import base64
import importlib.util
from pathlib import Path
import struct
import tempfile
import unittest
from PIL import Image

SPEC = importlib.util.spec_from_file_location(
    "crafting_icons",
    Path(__file__).resolve().parents[2] / "tools/extract_crafting_icons.py",
)
m = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(m)


class Icons(unittest.TestCase):
    def test_catalog_dependency_is_read_from_tables_not_bundle_name_guess(self):
        ids = [
            "Assets/Atlases/Items.spriteatlas",
            "/StandaloneLinux64/arbitrary_hash.bundle",
        ]
        entries = struct.pack("<i14i", 2, 0, 2, 0, 0, -1, 0, 2, 1, 0, -1, 0, 0, 0, 0)
        buckets = struct.pack("<4i", 1, 0, 1, 1)
        catalog = dict(
            m_InternalIds=ids,
            m_EntryDataString=base64.b64encode(entries),
            m_BucketDataString=base64.b64encode(buckets),
        )
        self.assertEqual(m.atlas_dependencies(catalog), ["arbitrary_hash.bundle"])
        catalog["m_EntryDataString"] = base64.b64encode(entries[:-1])
        with self.assertRaises(ValueError):
            m.atlas_dependencies(catalog)

    def test_exact_atlas_and_casefold_matching_and_pixels_preserved(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "assets.xml").write_text("""<Assets>
              <Asset><Name>TiTaNiUm</Name><Container>Assets/Atlases/Items.spriteatlas</Container><Type>Sprite</Type><PathID>9</PathID></Asset>
              <Asset><Name>Fish</Name><Container>Assets/Atlases/Log.spriteatlas</Container><Type>Sprite</Type><PathID>10</PathID></Asset>
            </Assets>""")
            image = Image.new("RGBA", (3, 2), (0, 0, 0, 0))
            image.putpixel((0, 0), (250, 10, 20, 255))
            image.putpixel((2, 1), (10, 220, 30, 255))
            image.save(root / "TiTaNiUm @9.png")
            recipes = [dict(tech_type="Titanium"), dict(tech_type="Fish")]
            self.assertEqual(m.attach_icons(recipes, root, root), ["Fish"])
            result = Image.open(root / recipes[0]["icon"])
            self.assertEqual(list(image.getdata()), list(result.getdata()))
            self.assertNotIn("icon", recipes[1])

    def test_ambiguous_sprite_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            node = "<Asset><Name>Fish</Name><Container>A/Items.spriteatlas</Container><Type>Sprite</Type><PathID>1</PathID></Asset>"
            (root / "assets.xml").write_text("<Assets>" + node + node + "</Assets>")
            with self.assertRaises(ValueError):
                m.sprite_index(root)


if __name__ == "__main__":
    unittest.main()
