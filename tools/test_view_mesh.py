"""3D caches preserve volumetric geometry and reject malformed source streams."""
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import unittest

class ViewMeshTests(unittest.TestCase):
 @classmethod
 def setUpClass(cls):
  compiler=shutil.which('clang++') or shutil.which('g++')
  if not compiler:raise unittest.SkipTest('C++ compiler required')
  cls.tmp=tempfile.TemporaryDirectory();cls.binary=Path(cls.tmp.name)/('builder.exe' if os.name=='nt' else 'builder')
  subprocess.run([compiler,'-O2','-std=c++17',str(Path(__file__).with_name('build_view_mesh.cpp')),'-o',str(cls.binary)],check=True)
 @classmethod
 def tearDownClass(cls):cls.tmp.cleanup()
 def test_floor_and_roof_remain_separate_in_indexed_3d_mesh(self):
  with tempfile.TemporaryDirectory() as folder:
   root=Path(folder);mesh=root/'source.atlasmesh'
   triangles=[struct.pack('<12f',0,y,0,32,y,0,0,y,32,n,n,n) for y,n in [(-56,1),(-16,-1)]]
   mesh.write_bytes(b'ATLASM01'+struct.pack('<Q',2)+b''.join(triangles));(root/'list').write_text(str(mesh)+'\n')
   subprocess.run([str(self.binary),str(root/'list'),str(root/'out'),'4'],check=True)
   data=(root/'out/terrain.bin').read_bytes();nv,ni=struct.unpack_from('<II',data,8)
   self.assertEqual(data[:8],b'ATLAS3D1');self.assertEqual(ni,6);self.assertEqual(len(data),40+nv*24+ni*4)
   vertices=list(struct.iter_unpack('<6f',data[40:40+nv*24]));self.assertEqual({v[1] for v in vertices},{-56,-16})
   indices=struct.unpack('<'+'I'*ni,data[40+nv*24:]);self.assertTrue(all(i<nv for i in indices))
   self.assertEqual(json.loads((root/'out/index.json').read_text())['source_triangles'],2)
 def test_duplicate_faces_are_removed_across_source_chunks(self):
  with tempfile.TemporaryDirectory() as folder:
   root=Path(folder);payload=b'ATLASM01'+struct.pack('<Q',1)+struct.pack('<12f',0,-20,0,32,-20,0,0,-20,32,1,1,1)
   for name in ['a.atlasmesh','b.atlasmesh']:(root/name).write_bytes(payload)
   (root/'list').write_text(str(root/'a.atlasmesh')+'\n'+str(root/'b.atlasmesh')+'\n')
   subprocess.run([str(self.binary),str(root/'list'),str(root/'out'),'4'],check=True)
   data=(root/'out/terrain.bin').read_bytes();self.assertEqual(struct.unpack_from('<I',data,12)[0],3)
 def test_bad_stream_does_not_publish_a_mesh(self):
  with tempfile.TemporaryDirectory() as folder:
   root=Path(folder);mesh=root/'source.atlasmesh';mesh.write_bytes(b'ATLASM01'+struct.pack('<Q',1));(root/'list').write_text(str(mesh)+'\n')
   result=subprocess.run([str(self.binary),str(root/'list'),str(root/'out')],capture_output=True)
   self.assertNotEqual(result.returncode,0);self.assertFalse((root/'out/terrain.bin').exists())
 def test_mini2_mesh_uses_world_units(self):
  with tempfile.TemporaryDirectory() as folder:
   root=Path(folder);mesh=root/'Chunk-16-23-16.obj';mesh.write_text('v 0 0 0\nv -8 0 0\nv 0 0 8\nf 1 2 3\n');(root/'list').write_text(str(mesh)+'\n')
   subprocess.run([str(self.binary),str(root/'list'),str(root/'out'),'4'],check=True)
   data=(root/'out/terrain.bin').read_bytes();bounds=struct.unpack_from('<6f',data,16)
   self.assertEqual(bounds,(0,-96,0,32,-96,32))

if __name__=='__main__':unittest.main()
