"""Authored dataset ownership and metadata links for independent cache updates."""
import json
from pathlib import Path
# This catalog mirrors distribution/data-sections.json, which the Rust manager embeds.
# Keep keys, groups, prerequisites, and owned files aligned across both consumers.
CATALOG=json.loads((Path(__file__).resolve().parents[1]/'distribution/data-sections.json').read_text(encoding='utf-8-sig'))
GROUPS={'map':'Map','crafting':'Crafting','encyclopedia':'Encyclopedia','events':'Events','base planning':'Base Planning'}
# Use the authored ownership catalog as the single source of truth for import and deletion boundaries.
def selected(key):
 if key=='all':return CATALOG
 if key in GROUPS:return [p for p in CATALOG if p['group']==GROUPS[key]]
 parts=[p for p in CATALOG if p['key']==key]
 if not parts:raise ValueError('Unknown game dataset: '+key)
 return parts
def files(key):return [name for part in selected(key) for name in part['files']]
def read(root,name,default=None):
 file=root/name
 return json.loads(file.read_text(encoding='utf-8-sig')) if file.is_file() else default
def icon_index(root):
 index=read(root,'crafting-icons.json')
 if index is not None:return index
 return {i['tech_type']:i['icon'] for i in read(root,'recipes.json',[]) if i.get('icon')}
def apply_icons(items,index,root):
 for item in items:
  value=index.get(item.get('tech_type'))
  item.pop('icon',None)
  if value and (root/value).is_file():item['icon']=value
 return items
def audio_index(doc):
 return dict(tracks={e['id']:{k:e[k] for k in ['audio','unavailable_audio'] if k in e} for e in doc['events']},extra_events=[{k:v for k,v in e.items() if k not in ['audio','unavailable_audio']} for e in doc['events'] if e['id'].startswith(('runtime:','music:','bank-audio:')) or ' @' in e.get('source','')],media_version=doc.get('media_version',0))
# Reconnect optional media to event records without requiring the event text to be extracted again.
def apply_audio(doc,index,root):
 ids={e['id'] for e in doc['events']}
 for extra in index.get('extra_events',[]):
  if extra['id'] not in ids:doc['events'].append(extra.copy());ids.add(extra['id'])
 for event in doc['events']:
  value=index.get('tracks',{}).get(event['id'],{})
  event['audio']=[t for t in value.get('audio',[]) if (root/t['path']).is_file()]
  event['unavailable_audio']=value.get('unavailable_audio',[])
 doc['media_version']=index.get('media_version',0) if (root/'event-audio').is_dir() else 0
 return doc

def clone_unchanged(source,destination):
 """Link immutable datasets into staging; replacements must unlink before writing.

The manifest is copied because the staging manifest is edited in place. No
unchanged dataset is opened for writing by the import activation path.
 """
 import os,shutil
 def link(src,dst):
  if Path(src).name=='manifest.json':return shutil.copy2(src,dst)
  try:os.link(src,dst)
  except OSError:shutil.copy2(src,dst)
  return dst
 shutil.copytree(source,destination,copy_function=link)

def staged_hashes(ready,source,previous):
 """Retain hashes only for files still sharing an unchanged source inode."""
 import hashlib
 result={}
 for path in sorted(ready.rglob('*')):
  # Saved maps own profile.json and their own mesh/material indexes. Do not
  # duplicate those entries in every unrelated core-data update.
  if path.relative_to(ready).parts[0]=='map-imports':continue
  if not path.is_file() or path.name=='manifest.json':continue
  name=path.relative_to(ready).as_posix();old=source/name;stat=path.stat();entry=previous.get(name)
  same=old.is_file() and old.stat().st_ino==stat.st_ino and old.stat().st_dev==stat.st_dev
  if same and entry and entry.get('bytes')==stat.st_size:result[name]=entry
  else:result[name]={'bytes':stat.st_size,'sha256':hashlib.sha256(path.read_bytes()).hexdigest()}
 return result

def cleanup_import_work(scratch,build):
 """Retain reusable terrain and encyclopedia caches; discard unrelated exports."""
 import shutil
 work=build/'work';data=build/'data'
 reusable=any((work/name).exists() for name in ('encyclopedia-prefabs','encyclopedia-textures','terrain-cache','base-models','object-models','base-planner'))
 if not reusable:
  shutil.rmtree(scratch);return
 def prune(folder,keep):
  if not folder.is_dir():return
  for path in folder.iterdir():
   if path.name in keep:continue
   if path.is_dir():shutil.rmtree(path)
   else:path.unlink()
 prune(scratch,{'build','source-fingerprint.json','import.log'})
 prune(build,{'work','data'})
 prune(work,{'encyclopedia-prefabs','encyclopedia-textures','terrain-cache','base-models','object-models','base-planner'})
 prune(work/'encyclopedia-prefabs',{'bundle-cache','parsed-prefabs','parsed-models'})
 prune(work/'encyclopedia-textures',{'texture-batches','bindings'})
 # Cached parsed records point at these immutable geometry outputs on reimport.
 prune(data,{'encyclopedia-models','encyclopedia-prefab-data.json'})
