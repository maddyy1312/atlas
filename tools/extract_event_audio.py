#!/usr/bin/env python3
"""Resolve serialized game sound references and render local FMOD banks offline.

Uses the selected game's native FMOD library; the library and media are never
bundled with Atlas. No sound is sent to the audio device during extraction.
"""
import argparse, array, ctypes as c, hashlib, json, os, re, struct, sys, time, wave
from pathlib import Path


def raw_event(data):
    # FMODAsset serializes a Unity length-prefixed UTF-8 path. Validate its length
    # rather than treating arbitrary bytes containing an event name as an asset.
    for match in re.finditer(rb'event:/', data):
        start = match.start()
        if start < 4:
            continue
        length = struct.unpack_from('<I', data, start - 4)[0]
        if 7 < length <= 512 and start + length <= len(data):
            value = data[start:start+length]
            if re.fullmatch(rb'event:/[A-Za-z0-9_ /().-]+',value):
                return value.decode('utf-8')
    return None


def pointers(text, field=None):
    name = re.escape(field) if field else r'(\w+)'
    return re.findall(r'PPtr<[^>]+> ' + name + r'\n\s*int m_FileID = (-?\d+)\n\s*SInt64 m_PathID = (-?\d+)', text)


def discover(folder, document):
    paths = {}
    texts = {}
    raw = {}
    def group(file): return str(file.parent.parent) if file.parent.name in ('raw', 'dump') else ''
    for file in sorted(folder.rglob('*.dat')):
        match = re.search(r' @(-?\d+)\.dat$', file.name)
        data=file.read_bytes()
        event = raw_event(data)
        if match: raw[(group(file), int(match[1]))]=data
        if match and event:
            paths.setdefault((group(file), int(match[1])), set()).add(event)
    def resolve(pid, scope):
        values = paths.get((scope, int(pid)), set())
        return next(iter(values)) if len(values) == 1 else None
    for file in sorted(folder.rglob('*.txt')):
        match = re.search(r' @(-?\d+)\.txt$', file.name)
        if match:
            texts.setdefault((group(file), int(match[1])), []).append((file, file.read_text()))
    records = {e['id']: e for e in document['events']}
    references = {}
    def add(record, event, source):
        if not event:
            return
        kind = 'music' if '/music/' in event or re.search(r'music',source.rsplit(':',1)[-1],re.I) else 'voice' if record.get('message') or record.get('category') in ('Radio','Contacts') else 'sound'
        track = dict(label=event.rsplit('/', 1)[-1].replace('_', ' '), kind=kind, source_event=event, source=source)
        tracks = references.setdefault(record['id'], [])
        if not any(t['source_event'] == event for t in tracks):
            tracks.append(track)
    for candidates in texts.values():
        for file, text in candidates:
            if file.name.startswith('PDAData @'):
                for block in re.split(r'\n\t{3}\[\d+\]\n', text):
                    key = re.search(r'\bstring key = ("(?:\\.|[^"\\])*")', block)
                    refs = pointers(block, 'sound')
                    if key and refs:
                        record = records.get(json.loads(key[1]))
                        if record:
                            add(record, resolve(refs[0][-1], group(file)), file.name + ': sound')
    # Follow actual serialized component -> emitter -> FMODAsset pointers.
    def sound(pid, scope):
        direct = resolve(pid, scope)
        if direct:
            return direct
        values = set()
        for _, text in texts.get((scope, int(pid)), []):
            for _, target in pointers(text, 'asset'):
                value = resolve(target, scope)
                if value:
                    values.add(value)
        # Missing scene MonoScript type trees still retain the emitter's asset
        # PPtr after the standard MonoBehaviour header and aligned Unity name.
        data=raw.get((scope,int(pid)),b'')
        if not values and len(data)>=44:
            length=struct.unpack_from('<I',data,28)[0]
            offset=(32+length+3)&~3
            if offset+12<=len(data):
                _,target=struct.unpack_from('<iq',data,offset)
                value=resolve(target,scope)
                if value:values.add(value)
        return next(iter(values)) if len(values) == 1 else None
    types = {'Incubator': 'Incubator', 'IntroLifepodDirector': 'IntroLifepodDirector',
             'LaunchRocket': 'LaunchRocket', 'SubFire': 'SubFire', 'CrashedShipExploder': 'CrashedShipExploder'}
    for candidates in texts.values():
        for file, text in candidates:
            typename = file.name.split(' @')[0]
            if typename == 'FMODGameParams':
                for _, pid in pointers(text, 'loopingEmitter'):
                    event = sound(pid, group(file))
                    if event and '/music/' in event:
                        key = 'music:' + event
                        record = records.setdefault(key, dict(id=key,title=event.rsplit('/',1)[-1].replace('_',' '),category='Music',message='',trigger='',conditions=[],effects=[],source=file.name,code=text))
                        for name, value in re.findall(r'^\s*(?:string|bool|SInt32) (onlyInBiome|interiorState|alwaysActive) = (.+)$',text,re.M):
                            fact=name+' = '+value
                            if fact not in record['conditions']:record['conditions'].append(fact)
                        add(record,event,file.name+': loopingEmitter')
                continue
            if typename not in types:
                continue
            tracks = [(field, sound(pid, group(file))) for field, _, pid in pointers(text)
                      if re.search(r'music|sound|audio', field, re.I)]
            tracks = [(field, event) for field, event in tracks if event]
            if not tracks:
                continue
            key = 'world:aurora-explosion' if typename == 'CrashedShipExploder' else 'runtime:' + typename
            record = records.setdefault(key, dict(id=key, title=typename, category='World', message='',
                conditions=[], effects=[], source=file.name, trigger='', code=''))
            # These labels and facts are serialized field names, not invented explanations.
            for field, event in tracks:
                add(record, event, file.name + ': ' + field)
            for goal in re.findall(r'StoryGoal \w+\n(.*?)(?=\n\t[^\t]|\Z)', text, re.S):
                match = re.search(r'string key = ("(?:\\.|[^"\\])*")', goal)
                if match:
                    goal_key=json.loads(match[1])
                    target=records.setdefault(goal_key,dict(id=goal_key,title=goal_key,category='Story',message='',trigger='',conditions=[file.name+': '+goal_key],effects=[],source=file.name,code=''))
                    if target:
                        for field, event in tracks:
                            add(target, event, file.name + ': ' + field)
    document['events'] = list(records.values())
    return references


# Use native FMOD from the selected local installation; platform-specific library names vary.
def library(game):
    game = game.resolve()
    if sys.platform == 'darwin':
        # Normal app Data roots, flattened Data copies and portable layouts.
        roots = [game/'Plugins', game.parent/'Plugins', game.parent.parent/'Plugins']
        def candidates(root):
            return sorted(p for p in root.glob('fmodstudio*.bundle/Contents/MacOS/fmodstudio*') if p.is_file())
        for root in roots:
            found = candidates(root)
            if len(found) == 1:
                return found[0]
        # A copied Data folder lacks the app's Plugins directory. Reuse a local
        # installation only when its managed FMOD binding is byte-identical.
        binding = game/'Managed/FMODUnity.dll'
        steam = Path.home()/'Library/Application Support/Steam/steamapps'
        libraries = [steam]
        config = steam/'libraryfolders.vdf'
        if config.is_file():
            for value in re.findall(r'"path"\s+"([^"\n]+)"', config.read_text()):
                libraries.append(Path(value.replace('\\\\','\\'))/'steamapps')
        if binding.is_file():
            digest = hashlib.sha256(binding.read_bytes()).digest()
            for directory in dict.fromkeys(libraries):
                for app in sorted((directory/'common/Subnautica').glob('*.app')):
                    other = app/'Contents/Resources/Data/Managed/FMODUnity.dll'
                    if other.is_file() and hashlib.sha256(other.read_bytes()).digest() == digest:
                        found = candidates(app/'Contents/Plugins')
                        if len(found) == 1:
                            return found[0]
    else:
        name = 'fmodstudio.dll' if sys.platform == 'win32' else 'libfmodstudio.so'
        candidates = sorted(p for p in (game/'Plugins').rglob(name) if p.is_file())
        if len(candidates) == 1:
            return candidates[0]
    raise ValueError('The selected game folder has no native FMOD audio library. '
                     'Select the complete installed Subnautica app/game folder, rather than a copy of its Data folder. '
                     'On macOS the original app must contain Contents/Plugins/fmodstudio.bundle. '
                     'Restore or verify the complete game installation, or import event entries '
                     'without Audio and import audio separately later.')


class Renderer:
    def __init__(self, game, version):
        path = library(game)
        self.dll_dir = os.add_dll_directory(str(path.parent)) if sys.platform == 'win32' else None
        self.lib = c.CDLL(str(path))
        self.game = game
        self.version = version
    def api(self, name, types):
        fn = getattr(self.lib, name)
        fn.argtypes, fn.restype = types, c.c_int
        def call(*args):
            result = fn(*args)
            if result:
                raise ValueError(f'{name} failed ({result})')
        return call
    def render(self, event, destination, depth=None):
        P, I, U, S = c.c_void_p, c.c_int, c.c_uint, c.c_char_p
        api = self.api
        system = P()
        # Use the ABI version read from the selected game’s managed binding.
        api('FMOD_Studio_System_Create', [c.POINTER(P), U])(c.byref(system), self.version)
        try:
            core = P()
            api('FMOD_Studio_System_GetCoreSystem', [P, c.POINTER(P)])(system, c.byref(core))
            prefix = 'FMOD5_' if hasattr(self.lib, 'FMOD5_System_SetOutput') else 'FMOD_'
            api(prefix+'System_SetOutput', [P, I])(core, 5)  # WAVWRITER_NRT
            api(prefix+'System_SetSoftwareFormat', [P, I, I, I])(core, 24000, 3, 0)
            api(prefix+'System_SetDSPBufferSize', [P, U, I])(core, 1024, 4)
            name = c.create_string_buffer(os.fsencode(destination))
            api('FMOD_Studio_System_Initialize', [P, I, U, U, P])(system, 64, 20, 3, c.cast(name, P))
            load = api('FMOD_Studio_System_LoadBankFile', [P, S, U, c.POINTER(P)])
            for file in sorted((self.game/'StreamingAssets').glob('*.bank')):
                bank = P()
                load(system, os.fsencode(file), 0, c.byref(bank))
            desc = P()
            api('FMOD_Studio_System_GetEvent', [P, S, c.POINTER(P)])(system, event.encode(), c.byref(desc))
            length = I()
            api('FMOD_Studio_EventDescription_GetLength', [P, c.POINTER(I)])(desc, c.byref(length))
            api('FMOD_Studio_EventDescription_LoadSampleData', [P])(desc)
            api('FMOD_Studio_System_FlushSampleLoading', [P])(system)
            inst = P()
            api('FMOD_Studio_EventDescription_CreateInstance', [P, c.POINTER(P)])(desc, c.byref(inst))
            if depth is not None:
                # Game FMODGameParams supplies the player's Y coordinate. Use an
                # explicit preview depth for depth-gated cues instead of leaving
                # the bank's silent initialization value in effect.
                result=self.lib.FMOD_Studio_EventInstance_SetParameterByName
                result.argtypes=[P,S,c.c_float,I];result.restype=I
                result(inst,b'depth',depth,True)
            # Hold the event timeline while FMOD primes its streaming voices.
            # NRT mixing must not race the asynchronous file/codec workers.
            api('FMOD_Studio_EventInstance_SetPaused', [P, I])(inst, True)
            api('FMOD_Studio_EventInstance_Start', [P])(inst)
            api('FMOD_Studio_System_FlushCommands', [P])(system)
            time.sleep(0.2)
            master = P()
            api(prefix+'System_GetMasterChannelGroup', [P, c.POINTER(P)])(core, c.byref(master))
            clock, parent_clock = c.c_ulonglong(), c.c_ulonglong()
            api(prefix+'ChannelGroup_GetDSPClock', [P, c.POINTER(c.c_ulonglong), c.POINTER(c.c_ulonglong)])(master,c.byref(clock),c.byref(parent_clock))
            startup_frames = clock.value
            api('FMOD_Studio_EventInstance_SetPaused', [P, I])(inst, False)
            update = api('FMOD_Studio_System_Update', [P])
            state = api('FMOD_Studio_EventInstance_GetPlaybackState', [P, c.POINTER(I)])
            # Looping cues get one timeline pass, capped at ten minutes.
            seconds = min(600, max(10, length.value/1000 + 2))
            for count in range(int(seconds*24000/1024)+1):
                update(system)
                time.sleep(0)  # Let streaming/codec workers refill between mixer blocks.
                value = I()
                state(inst, c.byref(value))
                if count > 5 and value.value == 2:
                    break
        finally:
            api('FMOD_Studio_System_Release', [P])(system)
        remove_startup_frames(destination, startup_frames)
        with wave.open(str(destination)) as audio:
            if audio.getnframes() == 0:
                raise ValueError('Empty rendered audio: '+event)
            return audio.getnframes()/audio.getframerate()


# Trim renderer startup frames from the output, not the beginning of the game cue itself.
def remove_startup_frames(file, frames):
    """Remove only mixer frames recorded before the event was allowed to start.

    Do not detect/trim silence: pauses authored into the actual cue must remain.
    """
    temporary=file.with_suffix('.trim.wav')
    try:
        with wave.open(str(file),'rb') as source:
            if frames >= source.getnframes():
                raise ValueError('No audio frames after renderer initialization')
            source.setpos(frames)
            with wave.open(str(temporary),'wb') as target:
                target.setparams(source.getparams())
                while block:=source.readframes(24000):
                    target.writeframesraw(block)
        temporary.replace(file)
    finally:
        if temporary.exists():temporary.unlink()


def audible(file):
    with wave.open(str(file)) as audio:
        while block:=audio.readframes(24000):
            if any(abs(value)>10 for value in array.array('h',block)):
                return True
    return False


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--game',type=Path,required=True)
    p.add_argument('--check-library',action='store_true')
    for name in ['dump','events','output','work','binding','code']:
        p.add_argument('--'+name,type=Path)
    a=p.parse_args()
    if a.check_library:
        print(json.dumps(dict(audio_library=str(library(a.game)))))
        return
    if any(getattr(a,name) is None for name in ['dump','events','output','work','binding','code']):
        p.error('Audio extraction requires --dump, --events, --output, --work, --binding and --code')
    document=json.loads(a.events.read_text())
    refs=discover(a.dump,document)
    for record in document['events']:
        if record['id'].startswith('runtime:'):
            file=a.code/(record['id'].split(':',1)[1]+'.cs')
            if file.is_file(): record['code']=file.read_text()
    events=sorted({t['source_event'] for tracks in refs.values() for t in tracks})
    destination=a.output/'event-audio'
    destination.mkdir(parents=True,exist_ok=True)
    renderer=Renderer(a.game,json.loads(a.binding.read_text())['header_version'])
    exported={}
    unavailable=set()
    for index,event in enumerate(events):
        name=hashlib.sha256(event.encode()).hexdigest()+'.wav'
        file=destination/name
        duration=renderer.render(event,file)
        parameters={}
        if not audible(file):
            for depth in [0.0,-30.0,-100.0,-500.0]:
                duration=renderer.render(event,file,depth)
                if audible(file):
                    parameters={'depth':depth};break
        if audible(file):
            exported[event]=dict(path='event-audio/'+name,duration_seconds=duration,render_parameters=parameters)
        else:
            unavailable.add(event)
            file.unlink()
        print(json.dumps(dict(event='audio',completed=index+1,total=len(events),source_event=event)),flush=True)
    for record in document['events']:
        record['audio']=[dict(track,**exported[track['source_event']]) for track in refs.get(record['id'],[]) if track['source_event'] in exported]
        record['unavailable_audio']=[track['source_event'] for track in refs.get(record['id'],[]) if track['source_event'] in unavailable]
    document['media_version']=2
    a.events.write_text(json.dumps(document,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps(dict(audio_files=len(exported),entries_with_audio=sum(bool(e.get('audio')) for e in document['events']),silent_cues=len(unavailable))))
if __name__=='__main__':main()
