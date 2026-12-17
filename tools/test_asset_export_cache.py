"""Batched AssetStudio exports split back to per-bundle layout; cache reuse."""

import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from asset_export_cache import ExportCache


def fake_assetstudio(calls, ambiguous=False):
    """Simulate AssetStudio dump output for single and staged-folder loads."""

    def runner(command):
        calls.append(command)
        source = Path(command[2])
        destination = Path(command[command.index("-o") + 1])
        destination.mkdir(parents=True, exist_ok=True)
        bundles = sorted(source.glob("*.bundle")) if source.is_dir() else [source]
        root = ET.Element("Assets")
        for bundle in bundles:
            stem = bundle.name.split(".prefab_")[0]
            source_name = "CAB-" + stem
            folder = destination / source_name if source.is_dir() else destination
            folder.mkdir(parents=True, exist_ok=True)
            (folder / "1.txt").write_text("dump of " + stem, encoding="utf-8")
            entry = ET.SubElement(root, "Asset")
            for tag, value in [
                ("Name", stem),
                ("Container", "" if ambiguous else f"assets/{stem}.prefab"),
                ("Type", "MonoBehaviour"),
                ("PathID", "1"),
                ("Source", source_name),
            ]:
                ET.SubElement(entry, tag).text = value
        ET.ElementTree(root).write(destination / "assets.xml", encoding="utf-8")

    return runner


class ExportCacheTests(unittest.TestCase):
    def make(self, root, calls, ambiguous=False):
        game = root / "game"
        (game / "Managed").mkdir(parents=True)
        bundles = root / "bundles"
        bundles.mkdir()
        for stem in ["alpha", "beta", "gamma"]:
            (bundles / f"{stem}.prefab_abc.bundle").write_bytes(stem.encode())
        cache = ExportCache(
            root / "cache",
            "dotnet",
            root / "AssetStudioModCLI.dll",
            game / "Managed",
            runner=fake_assetstudio(calls, ambiguous),
        )
        return bundles, cache

    def jobs(self, root, bundles):
        return [
            dict(
                source=bundles / f"{stem}.prefab_abc.bundle",
                destination=root / "work" / stem,
                options=["-m", "dump", "--load-all", "-g", "none", "-f", "pathID"],
                stem=stem,
            )
            for stem in ["alpha", "beta", "gamma"]
        ]

    def test_many_bundles_one_process_split_to_per_bundle_layout(self):
        with tempfile.TemporaryDirectory() as t:
            root = Path(t)
            calls = []
            bundles, cache = self.make(root, calls)
            identified = cache.export_many(self.jobs(root, bundles))
            self.assertEqual(len(calls), 1)
            self.assertIn("fileName", calls[0])
            for stem in ["alpha", "beta", "gamma"]:
                folder = root / "work" / stem
                self.assertEqual(
                    (folder / "1.txt").read_text(), "dump of " + stem
                )
                entries = list(ET.parse(folder / "assets.xml").getroot())
                self.assertEqual(len(entries), 1)
                self.assertEqual(entries[0].findtext("Source"), "CAB-" + stem)
                self.assertEqual(identified[folder], "CAB-" + stem)
            # A repeat request is served entirely from the cache.
            cache.export_many(self.jobs(root, bundles))
            self.assertEqual(len(calls), 1)

    def test_ambiguous_batch_falls_back_to_per_bundle_exports(self):
        with tempfile.TemporaryDirectory() as t:
            root = Path(t)
            calls = []
            bundles, cache = self.make(root, calls, ambiguous=True)
            cache.export_many(self.jobs(root, bundles))
            # One wasted batch, then one process per bundle.
            self.assertEqual(len(calls), 4)
            for stem in ["alpha", "beta", "gamma"]:
                self.assertEqual(
                    (root / "work" / stem / "1.txt").read_text(),
                    "dump of " + stem,
                )

    def test_single_export_reused_until_source_changes(self):
        with tempfile.TemporaryDirectory() as t:
            root = Path(t)
            calls = []
            bundles, cache = self.make(root, calls)
            source = bundles / "alpha.prefab_abc.bundle"
            options = ["-m", "dump", "-t", "monoBehaviour", "-g", "none"]
            cache.export(source, root / "one", options)
            cache.export(source, root / "two", options)
            self.assertEqual(len(calls), 1)
            source.write_bytes(b"alpha changed, different size")
            cache.export(source, root / "three", options)
            self.assertEqual(len(calls), 2)

    def test_corrupt_cache_entry_is_reexported(self):
        with tempfile.TemporaryDirectory() as t:
            root = Path(t)
            calls = []
            bundles, cache = self.make(root, calls)
            source = bundles / "alpha.prefab_abc.bundle"
            options = ["-m", "dump", "-g", "none"]
            cache.export(source, root / "one", options)
            entry = next(p for p in (root / "cache").iterdir() if p.is_dir())
            (entry / "1.txt").write_text("tampered longer content")
            cache.export(source, root / "two", options)
            self.assertEqual(len(calls), 2)
            self.assertEqual((root / "two/1.txt").read_text(), "dump of alpha")


if __name__ == "__main__":
    unittest.main()
