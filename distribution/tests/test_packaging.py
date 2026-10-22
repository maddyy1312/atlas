import importlib.util
from pathlib import Path
import sys
import tempfile
import unittest
BASE=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(BASE))
spec=importlib.util.spec_from_file_location('packager',BASE/'package_release.py');p=importlib.util.module_from_spec(spec);spec.loader.exec_module(p)
class PackagingTests(unittest.TestCase):
 def test_rejects_game_assets_and_generated_data(self):
  for name in ['metadata.json','objects.bin','Assembly-CSharp.dll','terrain.assets','map.png']:
   with tempfile.TemporaryDirectory() as tmp:
    (Path(tmp)/name).write_bytes(b'fixture')
    with self.assertRaises(p.SetupError):p.audit_tree(Path(tmp))
 def test_rejects_embedded_game_dataset(self):
  with tempfile.TemporaryDirectory() as tmp:
   executable=Path(tmp)/'app';executable.write_bytes(b'prefix'+p.BINARY_SENTINELS[0])
   with self.assertRaises(p.SetupError):p.audit_tree(Path(tmp),executable)
 def test_sources_exclude_private_outputs(self):
  with tempfile.TemporaryDirectory() as tmp:
   root=Path(tmp);src=root/'src';src.mkdir()
   for folder in ['data','evidence','outputs','work','target']:
    (src/folder).mkdir();(src/folder/'private.txt').write_text('private')
   (src/'authored.py').write_text('pass')
   p.copy_sources(src,root/'out')
   self.assertEqual([str(f.relative_to(root/'out')) for f in (root/'out').rglob('*')],['authored.py'])
if __name__=='__main__':unittest.main()
