#!/usr/bin/env python3
"""Build Atlas runtime data from the user's game, never from bundled game exports.

All game files are read-only. Scratch work and generated evidence remain private
under the output's sibling .import-work directory. Final datasets activate only
after validation; failed/cancelled imports retain the last complete dataset.
"""
from __future__ import annotations
import argparse,concurrent.futures,hashlib,json,math,os,shutil,signal,struct,subprocess,sys,time,uuid
from pathlib import Path

HERE=Path(__file__).resolve().parent
APP=HERE.parent
SCHEMA_VERSION=1
REQUIRED_FILES=['metadata.json','objects.bin','slots.bin','biomes.bin','catalog.json','cave-batches.json','depth-islands.bin','depth-surface.bin','depth-jellyshroom.bin','depth-lost-river.bin','depth-ilz.bin','depth-lava-lakes.bin','cave-interval-offsets.bin','cave-intervals.bin','small-cave-groups.bin','small-cave-surface-groups.bin','small-cave-surface-ceilings.bin','lifepod-start-mask.bin','aurora-shape.json','aurora-hazards.json','sea-treader-paths.json','mvb-placement.json','mvb-placement-mask.bin','overlay-sites.json','tech-info.json','object-capabilities.json','entity-identifiers.json']
class ImportCancelled(Exception):pass

def emit(event='progress',**values):
 print(json.dumps(dict(event=event,**values)),flush=True)

def normalize_game(selected:Path):
 selected=selected.expanduser().resolve()
 candidates=[selected,selected/'Subnautica_Data',selected/'Contents/Resources/Data',selected/'Subnautica.app/Contents/Resources/Data']
 if selected.is_dir():candidates+=list(selected.glob('*_Data'))+list(selected.glob('*.app/Contents/Resources/Data'))
 valid=[]
 for root in candidates:
  if root in valid:continue
  if all((root/p).exists() for p in ['Managed/Assembly-CSharp.dll','resources.assets','StreamingAssets/SNUnmanagedData/prefabs.db','StreamingAssets/SNUnmanagedData/Build18/biomeMap.bin','StreamingAssets/SNUnmanagedData/LanguageFiles/English.json']):valid.append(root)
 if len(valid)!=1:raise ValueError('Select the Subnautica game folder, its *_Data directory, or the macOS app containing Managed, resources.assets and StreamingAssets. This importer supports the Build18 managed/Addressables game layout; found '+str(len(valid))+' matching directories.')
 game=valid[0]
 bundles=[p for p in (game/'StreamingAssets/aa').glob('Standalone*') if p.is_dir() and next(p.glob('*.bundle'),None)]
 if len(bundles)!=1:raise ValueError('Expected one Standalone Addressables bundle directory in the selected game.')
 return game,bundles[0]

def validate_data(data:Path):
 missing=[name for name in REQUIRED_FILES if not (data/name).is_file()]
 if missing:raise ValueError('Import did not generate required files: '+', '.join(missing))
 meta=json.loads((data/'metadata.json').read_text());n=meta['width']*meta['height']
 if meta['width']!=1024 or meta['height']!=1024:raise ValueError('Unsupported terrain dimensions')
 if (data/'biomes.bin').stat().st_size!=n:raise ValueError('Incorrect biome-grid length')
 for name in ['depth-islands.bin','depth-surface.bin','depth-jellyshroom.bin','depth-lost-river.bin','depth-ilz.bin','depth-lava-lakes.bin','small-cave-surface-ceilings.bin']:
  if (data/name).stat().st_size!=n*4:raise ValueError('Incorrect terrain length: '+name)
 if (data/'objects.bin').stat().st_size%20 or (data/'slots.bin').stat().st_size%28:raise ValueError('Truncated object/slot records')
 types=len(meta['types']);sources=len(meta['sources'])
 for x,y,z,entity,source in struct.iter_unpack('<fffII',(data/'objects.bin').read_bytes()):
  if entity>=types or source>=sources or not all(math.isfinite(v) for v in [x,y,z]):raise ValueError('Invalid object reference/position')
 for x,y,z,biome,mask,density,source in struct.iter_unpack('<fffIIfI',(data/'slots.bin').read_bytes()):
  if source>=sources or not 0<mask<32 or not all(math.isfinite(v) for v in [x,y,z,density]):raise ValueError('Invalid slot reference/position')
 if any(v>=len(meta['biomes']) for v in (data/'biomes.bin').read_bytes()):raise ValueError('Invalid biome reference')
 for name in ['lifepod-start-mask.bin','mvb-placement-mask.bin']:
  mask=(data/name).read_bytes()
  if len(mask)!=512*512 or any(v not in (0,1) for v in mask):raise ValueError('Invalid placement mask: '+name)
 offsets=list(struct.unpack('<'+str(n+1)+'I',(data/'cave-interval-offsets.bin').read_bytes()))
 pairs=(data/'cave-intervals.bin').read_bytes()
 if len(pairs)%8 or offsets[0]!=0 or offsets[-1]!=len(pairs)//8 or any(a>b for a,b in zip(offsets,offsets[1:])):raise ValueError('Invalid cave interval offsets')
 if any(not(math.isfinite(a) and math.isfinite(b) and a<b) for a,b in struct.iter_unpack('<ff',pairs)):raise ValueError('Invalid cave floor/ceiling interval')
 if (data/'small-cave-groups.bin').stat().st_size!=len(pairs)//8 or (data/'small-cave-surface-groups.bin').stat().st_size!=n:raise ValueError('Invalid small cave groups')
 for name in ['small-cave-groups.bin','small-cave-surface-groups.bin']:
  if any(v>15 for v in (data/name).read_bytes()):raise ValueError('Unknown small cave group')
 for name in REQUIRED_FILES:
  if name.endswith('.json'):json.loads((data/name).read_text())
 for table in ['catalog.json','object-capabilities.json','entity-identifiers.json']:
  if set(json.loads((data/table).read_text()))!={e['id'] for e in meta['types']}:raise ValueError('Incomplete entity table: '+table)
 return {'types':types,'placements':(data/'objects.bin').stat().st_size//20,'slots':(data/'slots.bin').stat().st_size//28}

class Importer:
 def __init__(self,args):
  self.args=args;self.game,self.bundles=normalize_game(args.game)
  self.output=args.output.expanduser().resolve()
  if self.output==self.game or self.game in self.output.parents:raise ValueError('Generated data must be outside the game directory')
  self.output.parent.mkdir(parents=True,exist_ok=True)
  self.scratch=self.output.parent/(self.output.name+'.import-work')
  self.scratch.mkdir(parents=True,exist_ok=True)
  fingerprint={'game':str(self.game),'assembly':hashlib.sha256((self.game/'Managed/Assembly-CSharp.dll').read_bytes()).hexdigest(),'prefabs':hashlib.sha256((self.game/'StreamingAssets/SNUnmanagedData/prefabs.db').read_bytes()).hexdigest(),'bundles':[(p.name,p.stat().st_size,p.stat().st_mtime_ns) for p in sorted(self.bundles.glob('*.bundle'))]}
  token=json.dumps(fingerprint,sort_keys=True)
  marker=self.scratch/'source-fingerprint.json'
  self.build=self.scratch/'build'
  if self.build.exists() and (not marker.exists() or marker.read_text()!=token):shutil.rmtree(self.build)
  marker.write_text(token)
  self.build.mkdir(exist_ok=True)
  for name in ['data','evidence','work']:(self.build/name).mkdir(exist_ok=True)
  shutil.copytree(APP/'tools',self.build/'tools',dirs_exist_ok=True,ignore=shutil.ignore_patterns('__pycache__','test_*'))
  self.env=dict(os.environ,ATLAS_GAME_ROOT=str(self.game),ATLAS_BUNDLE_DIR=str(self.bundles),ATLAS_DOTNET=str(args.dotnet),DOTNET_ROLL_FORWARD='Major',PYTHONUNBUFFERED='1')
  self.log=self.scratch/'import.log';self.stage='initializing';self.completed=0;self.total=18
  self.rasterizers={}
 def cancelled(self):return self.args.cancel_file and self.args.cancel_file.exists()
 def check_cancel(self):
  if self.cancelled():raise ImportCancelled('Import cancelled; last complete dataset retained.')
 def run(self,command,*,label=None,cwd=None):
  self.check_cancel()
  if label:emit(stage=self.stage,message=label,progress=self.completed/self.total)
  with self.log.open('a',encoding='utf8') as log:
   log.write('\nCOMMAND '+repr([str(v) for v in command])+'\n');log.flush()
   kw={'cwd':str(cwd or self.build),'env':self.env,'stdout':log,'stderr':subprocess.STDOUT}
   if os.name=='nt':kw['creationflags']=subprocess.CREATE_NEW_PROCESS_GROUP
   else:kw['start_new_session']=True
   process=subprocess.Popen([str(v) for v in command],**kw)
   while process.poll() is None:
    if self.cancelled():
     if os.name=='nt':subprocess.run(['taskkill','/F','/T','/PID',str(process.pid)],stdout=log,stderr=log)
     else:
      try:os.killpg(process.pid,signal.SIGTERM)
      except ProcessLookupError:pass
     try:process.wait(timeout=5)
     except subprocess.TimeoutExpired:
      if os.name=='nt':process.kill()
      else:
       try:os.killpg(process.pid,signal.SIGKILL)
       except ProcessLookupError:pass
      process.wait()
     raise ImportCancelled('Import cancelled; last complete dataset retained.')
    time.sleep(.15)
   if process.returncode:
    tail=self.log.read_text(errors='replace')[-5000:]
    raise RuntimeError(f'{label or self.stage} failed (exit {process.returncode}). See {self.log}\n'+tail)
 def step(self,name):
  self.stage=name;emit(stage=name,message=name,progress=min(self.completed/self.total,.99));self.completed+=1
 def tool(self,name,*arguments):self.run([sys.executable,self.build/'tools'/name,*arguments],label=name)
 def bundle(self,prefix):
  matches=sorted(self.bundles.glob(prefix+'*.bundle'))
  if len(matches)!=1:raise ValueError(f'Expected one {prefix} bundle; found {len(matches)}')
  return matches[0]
 def asset(self,source,destination,*options):
  # Each call owns its export directory. Mixing retry outputs causes name
  # collisions and stale MonoScript/component files, even with a zero exit code.
  destination=destination.resolve()
  work=(self.build/'work').resolve()
  if destination==work or work not in destination.parents:raise ValueError('Asset exports must use a dedicated import work subdirectory')
  if destination.exists():shutil.rmtree(destination)
  destination.mkdir(parents=True,exist_ok=True)
  self.run([self.args.dotnet,self.args.assetstudio,source,'-o',destination,'--assembly-folder',self.game/'Managed',*options],label='Reading '+source.name)
 def compile(self,name):
  suffix='.exe' if os.name=='nt' else ''
  if self.args.rasterizers:
   p=self.args.rasterizers/(name+suffix)
   if p.is_file():self.rasterizers[name]=p.resolve();return p.resolve()
  compiler=shutil.which('clang++') or shutil.which('g++') or shutil.which('c++')
  if not compiler:raise RuntimeError('No packaged terrain rasterizers or C++17 compiler found. Install the platform C++ build tools or choose a rasterizer directory.')
  binary=self.build/'work'/(name+suffix)
  self.run([compiler,'-O3','-std=c++17',self.build/'tools'/(name+'.cpp'),'-o',binary],label='Preparing terrain processor '+name)
  self.rasterizers[name]=binary;return binary
 def copy_named(self,folder,name,target):
  candidates=list(folder.rglob(name))
  if len(candidates)!=1:raise ValueError(f'Expected one {name} export in {folder}; found {len(candidates)}')
  target.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(candidates[0],target)
 def schema(self):
  helper=self.args.schema_probe or HERE/'SchemaProbe/published/SchemaProbe.dll'
  if not helper.is_file():
   helper=HERE/'SchemaProbe/bin/Release/net8.0/SchemaProbe.dll'
  if not helper.is_file():raise RuntimeError('SchemaProbe.dll is missing. Use the release package or build importer/SchemaProbe with the documented release tooling.')
  self.run([self.args.dotnet,helper,self.game/'Managed/Assembly-CSharp.dll',self.build/'evidence'],label='Reading game enum and interaction schemas')
 def prepare_resources(self):
  resources=self.build/'work/resources'
  self.asset(self.game/'resources.assets',resources,'-m','dump','-t','monoBehaviour','--filter-by-name','WorldEntityData','-g','none')
  self.copy_named(resources,'WorldEntityData.txt',self.build/'evidence/WorldEntityData.txt')
  text=self.build/'work/inspection/textassets'
  self.asset(self.game/'resources.assets',text,'-t','textAsset','--filter-by-name','EntityDistributions,TechData','-g','none')
  self.copy_named(text,'EntityDistributions.txt',self.build/'evidence/textassets/EntityDistributions.txt')
 def rasterize(self):
  folder=self.build/'work/terrain-meshes'
  self.asset(self.bundle('main-discrete_assets_worldmeshes_'),folder,'-t','mesh')
  meshes=sorted(folder.rglob('Chunk-*.obj'))
  if not meshes:raise ValueError('Game did not contain expected Mini2 terrain meshes')
  manifest=self.build/'work/terrain-mesh-list.txt';manifest.write_text('\n'.join(str(p.resolve()) for p in meshes)+'\n')
  tags=self.build/'work/terrain-cave-batches.tsv'
  names=['islands','surface','jellyshroom','lost-river','ilz','lava-lakes']
  records=json.loads((self.build/'data/cave-batches.json').read_text())
  tags.write_text(''.join(' '.join(map(str,[*r['batch'],names.index(r['layer'])]))+'\n' for r in records if r.get('layer') in names))
  for name in ['raster_mesh_depth','raster_cave_intervals']:
   self.run([self.compile(name),manifest,tags,self.build/'data'],label='Generating '+name)
  # Existing small-cave script can consume the packaged native helper without requiring a compiler.
  self.compile('build_small_caves')
  self.env['ATLAS_SMALL_CAVES_BINARY']=str(self.rasterizers['build_small_caves'])
  self.tool('build_small_caves.py')
 def prepare_prefabs(self):
  self.tool('prepare_overlay_sites.py',self.game,'--assetstudio',self.args.assetstudio)
  # Dedicated orange-tablet target, ion pedestal families and drillable deposit.
  target=self.bundle('precursor_dgrabandonedbase_key.prefab_')
  self.asset(target,self.build/'work/poi-targets/precursor_dgrabandonedbase_key','-m','dump','--load-all','-g','none','-f','pathID','--export-asset-list','xml')
  self.tool('prepare_ion_cubes.py',self.game,'--assetstudio',self.args.assetstudio)
 def prepare_stats(self):
  self.tool('prepare_object_capabilities.py',self.game,'--assetstudio',self.args.assetstudio)
  # Stat parser uses the same fresh components as capability classification.
  all_roots=['capability-prefabs','poi-prefabs','poi-targets','ion-prefabs']
  for family in all_roots:
   source=self.build/'work'/family
   if not source.exists():continue
   for folder in source.iterdir():
    if folder.is_dir() and (folder/'assets.xml').exists():
     target=self.build/'work/capability-prefabs'/folder.name
     if not target.exists():shutil.copytree(folder,target)
  bundles={p.name.split('.prefab_')[0]:str(p) for p in self.bundles.glob('*.prefab_*.bundle')}
  (self.build/'work/tech-bundles.json').write_text(json.dumps(bundles))
  meta=json.loads((self.build/'data/metadata.json').read_text())
  def drill(entity):
   if not Path(entity['prefab']).stem.lower().startswith('drillable'):return
   stem=Path(entity['prefab']).stem.lower();bundle=next(self.bundles.glob(stem+'.prefab_*.bundle'),None)
   if bundle:self.asset(bundle,self.build/'work/tech-drillables'/stem,'-m','dump','--load-all','-g','none','--export-asset-list','xml')
  with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:list(pool.map(drill,meta['types']))
 def execute(self):
  self.step('Validating tools and game files');self.run([self.args.dotnet,'--info']);self.schema()
  self.step('Exporting world definitions');self.prepare_resources()
  self.step('Decoding placements and spawn slots');self.tool('extract_world.py',self.game);self.tool('extract_cave_batches.py',self.game)
  self.step('Reading terrain meshes and generating cave maps');self.rasterize()
  self.step('Reading starting-position mask');self.asset(self.bundle('essentials.unity_'),self.build/'work/start-texture','-t','tex2d','--filter-by-name','RandomStart','-g','none');self.tool('extract_startmask.py',next((self.build/'work/start-texture').rglob('RandomStart.png')))
  self.step('Reading scanner metadata');self.asset(self.bundle('main.unity_'),self.build/'work/main-scene','-m','dump','-t','monoBehaviour','--filter-by-name','PDAData','-g','none')
  self.step('Reading Aurora scene geometry');aurora=self.bundle('aurora.unity_');self.asset(aurora,self.build/'work/aurora-dump','-m','dump','--load-all','-t','all','--export-asset-list','xml','-g','none')
  self.asset(aurora,self.build/'work/aurora-all-meshes','-t','mesh','--filter-by-name','^starship_(crashed|exploded_)|^hull$','--filter-with-regex','-f','assetName_pathID','-g','none')
  self.step('Generating Aurora silhouettes and hazards');self.tool('extract_aurora_shape.py','--dump','work/aurora-dump','--meshes','work/aurora-all-meshes','--extra-meshes','work/aurora-all-meshes','--bundle',aurora);self.tool('extract_aurora_hazards.py','--dump','work/aurora-dump','--game',self.game)
  self.step('Reading Sea Treader paths');self.asset(self.bundle('seatreader.prefab_'),self.build/'work/routes-source','-m','dump','-t','monoBehaviour','--export-asset-list','xml')
  self.step('Reading Vehicle Bay placement mask');constructor=self.bundle('constructor.prefab_');self.asset(constructor,self.build/'work/mvb-source','-t','monoBehaviour,tex2d','--export-asset-list','xml');self.asset(constructor,self.build/'work/mvb-dump','-m','dump','--load-all','--export-asset-list','xml','-g','none');self.tool('extract_routes_placement.py','--game',self.game)
  self.step('Reading nested PDA, databox and tablet prefabs');self.prepare_prefabs();self.tool('extract_overlay_sites.py',self.game);self.tool('augment_object_catalog.py',self.game)
  self.step('Reading prefab pickup, interaction and item properties');self.prepare_stats()
  self.step('Generating item statistics');self.tool('extract_tech_info.py')
  self.step('Recovering nested ion cubes');self.tool('augment_ion_cubes.py',self.game)
  self.step('Generating shared capability filters');self.tool('extract_object_capabilities.py')
  self.step('Generating object names and catalog');self.tool('build_entity_identifiers.py');self.tool('build_catalog.py')
  self.step('Validating complete dataset');counts=validate_data(self.build/'data');self.check_cancel()
  self.step('Activating local data cache');self.publish(counts)
  emit(event='complete',stage='Complete',message='Atlas data is ready.',progress=1.0,output=str(self.output),counts=counts)
 def publish(self,counts):
  ready=self.output.parent/(self.output.name+'.ready-'+uuid.uuid4().hex);ready.mkdir()
  for name in REQUIRED_FILES:shutil.copy2(self.build/'data'/name,ready/name)
  files={name:{'bytes':(ready/name).stat().st_size,'sha256':hashlib.sha256((ready/name).read_bytes()).hexdigest()} for name in REQUIRED_FILES}
  manifest={'schema_version':SCHEMA_VERSION,'created_unix':int(time.time()),'source_game':str(self.game),'source_assembly_sha256':hashlib.sha256((self.game/'Managed/Assembly-CSharp.dll').read_bytes()).hexdigest(),'counts':counts,'files':files,'limitations':['Generated from the selected installed game; not a live-save simulation.','Named small-cave boundaries outside authored batch regions use documented mesh/slot sampling.','Nested authored initial objects are recovered; arbitrary runtime-generated loot is not treated as fixed locations.']}
  (ready/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
  validate_data(ready)
  backup=self.output.parent/(self.output.name+'.previous')
  if backup.exists():shutil.rmtree(backup)
  if self.output.exists():self.output.replace(backup)
  try:ready.replace(self.output)
  except BaseException:
   if backup.exists():backup.replace(self.output)
   raise
  if backup.exists():shutil.rmtree(backup)
  if not self.args.keep_work:shutil.rmtree(self.scratch)

def main(argv=None):
 p=argparse.ArgumentParser(description=__doc__);p.add_argument('--game',type=Path,required=True);p.add_argument('--output',type=Path,required=True);p.add_argument('--tool-config',type=Path);p.add_argument('--assetstudio',type=Path);p.add_argument('--dotnet');p.add_argument('--schema-probe',type=Path);p.add_argument('--ilspycmd',help='Compatibility option; not needed because SchemaProbe embeds ILSpy engine');p.add_argument('--rasterizers',type=Path);p.add_argument('--cancel-file',type=Path);p.add_argument('--keep-work',action='store_true');a=p.parse_args(argv)
 if a.tool_config:
  config=json.loads(a.tool_config.read_text())
  for key in ['assetstudio','dotnet','schema_probe','rasterizers']:
   if getattr(a,key) is None and config.get(key):setattr(a,key,config[key] if key=='dotnet' else Path(config[key]))
 a.dotnet=a.dotnet or shutil.which('dotnet')
 if not a.assetstudio or not a.assetstudio.is_file():p.error('Choose AssetStudioModCLI.dll or provide a valid --tool-config')
 if not a.dotnet:p.error('.NET runtime not found; install it or provide --dotnet')
 try:Importer(a).execute();return 0
 except ImportCancelled as error:emit(event='cancelled',stage='Cancelled',message=str(error));return 2
 except Exception as error:emit(event='error',stage='Import failed',message=str(error));return 1
if __name__=='__main__':raise SystemExit(main())
