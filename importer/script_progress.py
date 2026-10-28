"""Overall progress across top-level extraction scripts, separate from asset work.

A script may run its own workers; their fine-grained progress stays in the lower
bar. Reused terrain scripts count as completed cached stages. Native asset reads
and final activation remain visible in the existing operation bar.
"""
import time

WORLD=['extract_world.py','extract_cave_batches.py','prepare_overlay_sites.py','prepare_ion_cubes.py','extract_overlay_sites.py','augment_object_catalog.py','prepare_object_capabilities.py','extract_tech_info.py','augment_ion_cubes.py','extract_object_capabilities.py','build_entity_identifiers.py','build_catalog.py']
def terrain(source,mesh_only=False):return (['extract_full_terrain.py'] if source=='full' else [])+([] if mesh_only else ['build_small_caves.py'])
def plan(args):
 from data_sections import selected
 def addon(key,source=None,skip_textures=False):
  source=source or getattr(args,'terrain_source','mini2');ids={p['key'] for p in selected(key)};result=[]
  if key=='map':ids-={'aurora-models','base-models','object-models'}
  if skip_textures:ids.discard('terrain-colours')
  if any(p['group']=='Map' for p in selected(key)) and key!='terrain-colours':
   if key in ('terrain','mesh3d'):result+=terrain(source,key=='mesh3d')
   elif key=='world_features':result+=['extract_world_features.py']
   elif key=='lifepod':result+=['extract_startmask.py']
   elif key=='aurora':result+=['extract_aurora_shape.py','extract_aurora_hazards.py']
   elif key in ('sea-treader','vehicle-bay'):result+=['extract_routes_placement.py']
   elif key in ('world','sites','item-data'):result+=WORLD
   elif key not in ('aurora-models','base-models','object-models'):result+=WORLD+terrain(source)+['extract_startmask.py','extract_aurora_shape.py','extract_aurora_hazards.py','extract_routes_placement.py','extract_world_features.py']
  if 'base-planner' in ids:result+=['extract_base_planner.py']
  if 'aurora-models' in ids:result+=['extract_aurora_models.py']
  for media in ('base-models','object-models'):
   if media in ids:result+=['extract_structure_models.py']
  if 'terrain-colours' in ids:result+=['extract_terrain_colours.py']
  if ids&{'encyclopedia-entries','encyclopedia-images'}:result+=['extract_encyclopedia.py']
  if 'recipes' in ids:result+=['extract_recipes.py']
  if 'icons' in ids:result+=['extract_crafting_icons.py']
  if 'event-entries' in ids:result+=['extract_events.py']
  if 'audio' in ids:result+=['extract_event_audio.py']
  if 'encyclopedia-details' in ids:result+=['extract_encyclopedia_prefabs.py','extract_encyclopedia_details.py']
  return result
 if getattr(args,'setup_maps',None) is not None:
  from map_profiles import OPTIONS
  wanted=set(args.setup_maps.split(','));maps=[o for o in OPTIONS if o['id'] in wanted]
  textured=set((args.setup_textures if args.setup_textures is not None else args.setup_maps).split(','))
  result=addon('map',maps[0]['source'],maps[0]['id'] not in textured) if maps else []
  for option in maps[1:]:result+=terrain(option['source'])+(['extract_terrain_colours.py'] if option['id'] in textured else [])
  extra=set(args.setup_sections.split(','))
  for key in ('encyclopedia','crafting','aurora-models','base-models','object-models'):
   if key in extra:result+=addon(key)
  if 'events' in extra or {'event-entries','audio'}<=extra:result+=addon('events')
  elif 'event-entries' in extra:result+=addon('event-entries')
  elif 'audio' in extra:result+=addon('audio')
  return result
 if getattr(args,'map_profile',None):
  from map_profiles import BY_ID
  options=list(BY_ID.values()) if args.map_profile=='all' else [BY_ID[args.map_profile]]
  return [script for option in options for script in ((terrain(option['source']) if args.profile_part!='textures' else [])+(['extract_terrain_colours.py'] if args.profile_part!='mesh' else []))]
 key=getattr(args,'section',None) or ('encyclopedia' if getattr(args,'encyclopedia_only',False) else 'crafting' if getattr(args,'crafting_only',False) else 'events' if getattr(args,'events_only',False) else None)
 if key:return addon(key)
 return addon('map')+addon('encyclopedia')+addon('crafting')+addon('events')

class ScriptProgress:
 def __init__(self,names,emit):
  self.names=list(names);self.finished=[False]*len(self.names);self.current=None;self.fraction=0.;self.started=time.monotonic();self.emit=emit;self.report()
 def report(self):
  done=sum(self.finished);total=len(self.names);fraction=(done+self.fraction)/max(1,total)
  remaining=(time.monotonic()-self.started)*(1-fraction)/fraction if fraction>0 else None
  self.emit(event='script-progress',script_index=min(done+1,total),script_completed=done,script_total=total,script_progress=min(.99,fraction),script_name=self.names[self.current] if self.current is not None else 'Preparing next script',remaining_seconds=remaining)
 def start(self,name):
  self.current=next((i for i,n in enumerate(self.names) if n==name and not self.finished[i]),None)
  if self.current is None:self.names.append(name);self.finished.append(False);self.current=len(self.names)-1
  self.fraction=0.;self.report()
 def update(self,fraction):
  if self.current is not None and fraction is not None:self.fraction=max(self.fraction,min(.99,fraction));self.report()
 def finish(self,name=None):
  index=self.current if name is None else next((i for i,n in enumerate(self.names) if n==name and not self.finished[i]),None)
  if index is not None:self.finished[index]=True
  self.current=None;self.fraction=0.;self.report()
 def complete(self):
  self.emit(event='script-progress',script_index=len(self.names),script_completed=len(self.names),script_total=len(self.names),script_progress=1.,script_name='Import complete',remaining_seconds=0)
