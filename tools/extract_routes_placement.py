"""Extract authored Sea Treader routes and MVB craft-position mask from game dumps.

Run from repo root after AssetStudio commands in evidence/routes-placement-method.md.
No web, terrain inference or live save state is used. Requires Pillow.
"""
from pathlib import Path
from game_layout import game_root,bundle_dir,find_bundle,dotnet
import json,re,hashlib,shutil,argparse,xml.etree.ElementTree as ET
from PIL import Image
parser=argparse.ArgumentParser();parser.add_argument('--game',type=Path,default=game_root());args=parser.parse_args()
BASE=Path(__file__).resolve().parents[1];ROOT=BASE;GAME=args.game
ROUTES=ROOT/'work/routes-source';MVB=ROOT/'work/mvb-source';DUMP=ROOT/'work/mvb-dump'
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def values(p):
 s=p.read_text();points=re.findall(r'Vector3 position\s+float x = ([^\n]+)\s+float y = ([^\n]+)\s+float z = ([^\n]+)\s+float grazingRange = ([^\n]+)\s+float grazingTime = ([^\n]+)',s)
 return [[float(v) for v in row] for row in points]
paths=[];source=[]
for name in ['TreaderPath1','TreaderPath2']:
 p=next(ROUTES.rglob(name+'.txt'));v=values(p);assert v
 paths.append(dict(name=name,closed=False,points_xyz=[p[:3] for p in v],grazing_ranges=[p[3] for p in v],grazing_times=[p[4] for p in v]))
 target=BASE/f'evidence/overlay-{name}.txt';shutil.copy2(p,target);source.append(p)
creature=next(ROUTES.rglob('SeaTreader.txt'));min_leash=float(re.search(r'float minLeashDistance = ([^\n]+)',creature.read_text())[1]);source.append(creature)
shutil.copy2(creature,BASE/'evidence/overlay-SeaTreader-component.txt')
route_data=dict(paths=paths,min_leash_distance=min_leash,provenance=dict(source='SeaTreader prefab TreaderPath ScriptableObjects',coordinate_system='Authored world XYZ metres, directly used by SeaTreader.SetPathPoint; not prefab-relative',motion='Chooses closest authored point, follows successive points, reverses at endpoints. Grazing and steering/physics can move creatures away from the polyline.',grazing='Waypoint leash radius is max(grazingRange,minLeashDistance); timer is grazingTime seconds. These are waypoint target/leash regions, not guaranteed occupied areas.'))
(BASE/'data/sea-treader-paths.json').write_text(json.dumps(route_data,indent=2)+'\n')
texture=next(MVB.rglob('ValidConstructorPlacementMask.png'));image=Image.open(texture).convert('RGBA');w,h=image.size;assert (w,h)==(512,512)
mask=bytes(1 if p[1]>127 else 0 for p in image.getdata());(BASE/'data/mvb-placement-mask.bin').write_bytes(mask)
shutil.copy2(texture,BASE/'evidence/ValidConstructorPlacementMask.png')
ci=next(MVB.rglob('ConstructorInput.json'));constructor=next(MVB.rglob('Constructor.json'));c=json.loads(ci.read_text());root=json.loads(constructor.read_text())
assert c['validCraftPositionMap']=={'m_FileID':0,'m_PathID':-7928963401875633215}
xml=ET.parse(MVB/'assets.xml').getroot();tx=next(x for x in xml if x.findtext('PathID')=='-7928963401875633215');assert tx.findtext('Name')=='ValidConstructorPlacementMask'
trans={}
for p in DUMP.rglob('Transform*.txt'):
 try:d=json.loads(p.read_text())
 except (ValueError,KeyError):continue
 if 'm_PathID'in d:trans[d['m_PathID']]=(d,p)
# Read constructor spawn offsets and verify that their exported parent transforms are identity.
def point(id):
 d,p=trans[id];source.append(p)
 vec=lambda key:[d[key][n] for n in 'XYZ']
 # Exported spawnpoint and constructor parents are identity; retain/check full chain.
 chain=[];parent=d['m_Father']['m_PathID']
 while parent in trans:
  q,path=trans[parent];source.append(path);chain.append(q['m_GameObject']['Name'])
  assert all(q['m_LocalPosition'][k]==0 for k in 'XYZ')
  assert all(q['m_LocalScale'][k]==1 for k in 'XYZ')
  assert [q['m_LocalRotation'][k] for k in 'XYZW']==[0,0,0,1]
  parent=q['m_Father']['m_PathID']
 return dict(offset_xyz=vec('m_LocalPosition'),rotation_xyzw=[d['m_LocalRotation'][k] for k in 'XYZW'],parent_chain=chain)
spawn=dict(default=point(root['defaultSpawnPoint']['m_PathID']))
for p in root['spawnPoints']:spawn[{2000:'Seamoth',5900:'RocketBase'}[p['techType']]]=point(p['transform']['m_PathID'])
meta=dict(width=w,height=h,world_size=4096,origin_xz=[-2048,-2048],pixel_metres=8,mask_orientation='row0-maxZ',valid_pixels=sum(mask),mask_file='mvb-placement-mask.bin',mask_sha256=hashlib.sha256(mask).hexdigest(),label='Vehicle Bay crafting area',applies_to=['Cyclops','RocketBase'],mask_bypass=['Seamoth','Exosuit'],query_position='World position of Constructor.GetItemSpawnPoint(techType), including bay rotation and these local offsets; not bay-root position',spawn_points=spawn,rule='Clamp X/Z to world bounds, sample pixel green >0.5; mask does not use craft Y',deployment_rules=['Player must be swimming underwater, outside a submarine, and not precursorOutOfWater','Cannot deploy in PrecursorMoonPoolTrigger.inMoonpool or PrisonManager.IsInsideAquarium','Dropped 0.7m camera-forward and 0.3m down with forward launch velocity 6.5; deployed bay floats upward'],limits=['This is exact static craft spawn-position eligibility for the gated recipes, not a universal deployment or collision-clearance map.','ConstructorInput.Craft checks this mask for Cyclops/RocketBase; Seamoth and Exosuit bypass it. No depth/raycast clearance check occurs in that method.','Runtime deployment, menu, recipes/resources, physics, surface access and obstacles remain separate constraints.','The queried spawn point is offset from the bay and rotates with it. A colored world pixel does not directly say where to place the bay root.'],provenance=dict(texture='ValidConstructorPlacementMask',texture_path_id=-7928963401875633215,pointer_file_id=0,export_orientation='AssetStudio ConvertToImage(true) flips Unity pixels vertically; binary preserves exported PNG orientation'))
(BASE/'data/mvb-placement.json').write_text(json.dumps(meta,indent=2)+'\n')
for p in [ci,constructor]:shutil.copy2(p,BASE/('evidence/overlay-'+p.name));source.append(p)
shutil.copy2(ROUTES/'assets.xml',BASE/'evidence/overlay-route-assets.xml')
shutil.copy2(MVB/'assets.xml',BASE/'evidence/overlay-mvb-assets.xml')
for p in set(source):
 if p.name.startswith('Transform'):shutil.copy2(p,BASE/('evidence/overlay-mvb-'+p.name))
source.extend([texture,ROUTES/'assets.xml',MVB/'assets.xml',DUMP/'assets.xml',GAME/'Managed/Assembly-CSharp.dll'])
source.extend([next((bundle_dir(GAME)).glob('constructor.prefab_*.bundle')),next((bundle_dir(GAME)).glob('seatreader.prefab_*.bundle'))])
report={'sources':{str(p):sha(p) for p in set(source)},'routes':[{k:v for k,v in p.items() if k=='name'}|{'points':len(p['points_xyz'])} for p in paths],'min_leash_distance':min_leash,'mvb_valid_pixels':sum(mask),'mvb_dimensions':[w,h]}
(BASE/'evidence/routes-placement-extraction.json').write_text(json.dumps(report,indent=2)+'\n')
print('Paths',[(p['name'],len(p['points_xyz']))for p in paths],'MVB valid pixels',sum(mask))
