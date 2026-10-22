import hashlib
import importlib.util
import io
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
import zipfile
BASE=Path(__file__).resolve().parents[1]
spec=importlib.util.spec_from_file_location('bootstrap',BASE/'bootstrap_tools.py');b=importlib.util.module_from_spec(spec);spec.loader.exec_module(b)
class BootstrapTests(unittest.TestCase):
 def test_corrupt_cached_archive_is_detected(self):
  with tempfile.TemporaryDirectory() as t:
   p=Path(t)/'tool.zip';p.write_bytes(b'wrong')
   entry={'sha256':hashlib.sha256(b'right').hexdigest()}
   self.assertFalse(b.hash_matches(p,entry));p.write_bytes(b'right');self.assertTrue(b.hash_matches(p,entry))
 def test_archive_paths_and_links_cannot_escape(self):
  with tempfile.TemporaryDirectory() as t:
   root=Path(t);archive=root/'unsafe.zip'
   with zipfile.ZipFile(archive,'w') as z:z.writestr('../outside','bad')
   with self.assertRaises(b.SetupError):b.unpack(archive,root/'output',b.Reporter())
   with tarfile.open(root/'unsafe.tar','w') as z:
    m=tarfile.TarInfo('escape');m.type=tarfile.SYMTYPE;m.linkname='../../outside';z.addfile(m)
   with self.assertRaises(b.SetupError):b.unpack(root/'unsafe.tar',root/'output2',b.Reporter())
   self.assertFalse((root/'outside').exists())
 def test_cancellation_prevents_tool_work(self):
  with tempfile.TemporaryDirectory() as t:
   flag=Path(t)/'cancel';flag.touch()
   with self.assertRaises(b.Cancelled):b.Reporter(cancel_file=flag).check()
 def test_download_host_allowlist(self):
  b.check_url('https://github.com/aelurum/AssetStudioMod/releases/download/v0.19.0/file.zip')
  for url in ['http://github.com/tool','https://github.com.evil.example/tool','file:///etc/passwd']:
   with self.assertRaises(b.SetupError):b.check_url(url)
 def test_official_catalog_is_version_and_hash_pinned(self):
  self.assertEqual(b.CATALOG['assetstudio']['version'],'0.19.0')
  self.assertEqual(len(b.CATALOG['assetstudio']['sha256']),64)
  for entry in b.CATALOG['dotnet']['runtimes'].values():self.assertEqual(len(entry['sha512']),128)
  for entry in b.CATALOG['python']['runtimes'].values():self.assertEqual(len(entry['sha256']),64)
if __name__=='__main__':unittest.main()
