#!/usr/bin/env python3
"""Resolve serialized game sound references and render local FMOD banks offline.

Uses the selected game's native FMOD library; the library and media are never
bundled with Atlas. No sound is sent to the audio device during extraction.
"""

from import_status import status
import argparse, array, ctypes as c, hashlib, json, os, re, struct, sys, time, wave
from pathlib import Path


def raw_event(data):
    # FMODAsset serializes a Unity length-prefixed UTF-8 path. Validate its length
    # rather than treating arbitrary bytes containing an event name as an asset.
    for match in re.finditer(rb"event:/", data):
        start = match.start()
        if start < 4:
            continue
        length = struct.unpack_from("<I", data, start - 4)[0]
        if 7 < length <= 512 and start + length <= len(data):
            value = data[start : start + length]
            if re.fullmatch(rb"event:/[A-Za-z0-9_ /().-]+", value):
                return value.decode("utf-8")
    return None


def pointers(text, field=None):
    name = re.escape(field) if field else r"(\w+)"
    return re.findall(
        r"PPtr<[^>]+> "
        + name
        + r"\n\s*int m_FileID = (-?\d+)\n\s*SInt64 m_PathID = (-?\d+)",
        text,
    )


def discover(folder, document, bank_events=()):
    paths = {}
    texts = {}
    raw = {}

    def group(file):
        return str(file.parent.parent) if file.parent.name in ("raw", "dump") else ""

    for file in sorted(folder.rglob("*.dat")):
        match = re.search(r"(?: @|^)(-?\d+)\.dat$", file.name)
        data = file.read_bytes()
        event = raw_event(data)
        if match:
            raw[(group(file), int(match[1]))] = data
        if match and event:
            paths.setdefault((group(file), int(match[1])), set()).add(event)

    def resolve(pid, scope):
        values = paths.get((scope, int(pid)), set())
        if not values:
            values = {
                event
                for (_, path_id), events in paths.items()
                if path_id == int(pid)
                for event in events
            }
        return next(iter(values)) if len(values) == 1 else None

    for file in sorted(folder.rglob("*.txt")):
        match = re.search(r"(?: @|^)(-?\d+)\.txt$", file.name)
        if match:
            texts.setdefault((group(file), int(match[1])), []).append(
                (file, file.read_text(encoding="utf-8-sig"))
            )
    records = {e["id"]: e for e in document["events"]}
    references = {}

    def add(record, event, source):
        if not event:
            return
        kind = (
            "music"
            if "/music/" in event
            or re.search(r"music", source.rsplit(":", 1)[-1], re.I)
            else "voice"
            if record.get("message") or record.get("category") in ("Radio", "Contacts")
            else "sound"
        )
        track = dict(
            label=event.rsplit("/", 1)[-1].replace("_", " "),
            kind=kind,
            source_event=event,
            source=source,
        )
        tracks = references.setdefault(record["id"], [])
        if not any(t["source_event"] == event for t in tracks):
            tracks.append(track)

    pda_prefix = (
        "PDADataV2 @" if document.get("game_id") == "below-zero" else "PDAData @"
    )
    for candidates in texts.values():
        for file, text in candidates:
            if file.name.startswith(pda_prefix):
                for block in re.split(r"\n\t{3}\[\d+\]\n", text):
                    key = re.search(r'\bstring key = ("(?:\\.|[^"\\])*")', block)
                    refs = pointers(block, "sound")
                    if key and refs:
                        record = records.get(json.loads(key[1]))
                        if record:
                            add(
                                record,
                                resolve(refs[0][-1], group(file)),
                                file.name + ": sound",
                            )

    # Follow actual serialized component -> emitter -> FMODAsset pointers.
    def sound(pid, scope):
        direct = resolve(pid, scope)
        if direct:
            return direct
        values = set()
        for _, text in texts.get((scope, int(pid)), []):
            for _, target in pointers(text, "asset"):
                value = resolve(target, scope)
                if value:
                    values.add(value)
        # Missing scene MonoScript type trees still retain the emitter's asset
        # PPtr after the standard MonoBehaviour header and aligned Unity name.
        data = raw.get((scope, int(pid)), b"")
        if not values and len(data) >= 44:
            length = struct.unpack_from("<I", data, 28)[0]
            offset = (32 + length + 3) & ~3
            if offset + 12 <= len(data):
                _, target = struct.unpack_from("<iq", data, offset)
                value = resolve(target, scope)
                if value:
                    values.add(value)
        return next(iter(values)) if len(values) == 1 else None

    types = {
        "Incubator": "Incubator",
        "IntroLifepodDirector": "IntroLifepodDirector",
        "LaunchRocket": "LaunchRocket",
        "SubFire": "SubFire",
        "CrashedShipExploder": "CrashedShipExploder",
    }
    for candidates in texts.values():
        for file, text in candidates:
            typename = file.name.split(" @")[0]
            if typename == "FMODGameParams":
                for _, pid in pointers(text, "loopingEmitter"):
                    event = sound(pid, group(file))
                    if event and "/music/" in event:
                        key = "music:" + event
                        record = records.setdefault(
                            key,
                            dict(
                                id=key,
                                title=event.rsplit("/", 1)[-1].replace("_", " "),
                                category="Music",
                                message="",
                                trigger="",
                                conditions=[],
                                effects=[],
                                source=file.name,
                                code=text,
                            ),
                        )
                        for name, value in re.findall(
                            r"^\s*(?:string|bool|SInt32) (onlyInBiome|interiorState|alwaysActive) = (.+)$",
                            text,
                            re.M,
                        ):
                            fact = name + " = " + value
                            if fact not in record["conditions"]:
                                record["conditions"].append(fact)
                        add(record, event, file.name + ": loopingEmitter")
                continue
            if typename not in types or document.get("game_id") == "below-zero":
                continue
            tracks = [
                (field, sound(pid, group(file)))
                for field, _, pid in pointers(text)
                if re.search(r"music|sound|audio", field, re.I)
            ]
            tracks = [(field, event) for field, event in tracks if event]
            if not tracks:
                continue
            key = (
                "world:aurora-explosion"
                if typename == "CrashedShipExploder"
                else "runtime:" + typename
            )
            record = records.setdefault(
                key,
                dict(
                    id=key,
                    title=typename,
                    category="World",
                    message="",
                    conditions=[],
                    effects=[],
                    source=file.name,
                    trigger="",
                    code="",
                ),
            )
            # These labels and facts are serialized field names, not invented explanations.
            for field, event in tracks:
                add(record, event, file.name + ": " + field)
            for goal in re.findall(r"StoryGoal \w+\n(.*?)(?=\n\t[^\t]|\Z)", text, re.S):
                match = re.search(r'string key = ("(?:\\.|[^"\\])*")', goal)
                if match:
                    goal_key = json.loads(match[1])
                    target = records.setdefault(
                        goal_key,
                        dict(
                            id=goal_key,
                            title=goal_key,
                            category="Story",
                            message="",
                            trigger="",
                            conditions=[file.name + ": " + goal_key],
                            effects=[],
                            source=file.name,
                            code="",
                        ),
                    )
                    if target:
                        for field, event in tracks:
                            add(target, event, file.name + ": " + field)

    def sounds(pid, scope, seen=None):
        """Follow audio assets through emitters and prefab GameObject children.

        Parent Transform links are intentionally excluded: following them would
        associate a component with every sound in its scene.
        """
        seen = set() if seen is None else seen
        key = (scope, int(pid))
        if key in seen or len(seen) > 512:
            return set()
        seen.add(key)
        direct = resolve(pid, scope)
        if direct:
            return {direct}
        values = set()
        candidates = texts.get(key, [])
        if not candidates:
            alternatives = [
                v for (group_id, path_id), v in texts.items() if path_id == int(pid)
            ]
            if len(alternatives) == 1:
                candidates = alternatives[0]
        for file, text in candidates:
            native_type = text.splitlines()[0] if text else ""
            for field, _, target in pointers(text):
                follow = field in ("asset", "assetStart", "assetStop") or bool(
                    re.search(r"music|sound|audio|emitter|sfx", field, re.I)
                )
                if native_type.startswith("GameObject "):
                    follow = field == "component"
                elif native_type.startswith(("Transform ", "RectTransform ")):
                    follow = field in ("m_GameObject", "data")
                if follow and int(target):
                    values.update(sounds(target, group(file), seen))
        if not values:
            event = sound(pid, scope)
            if event:
                values.add(event)
        return values

    # Sunbeam's in-range voice is embedded in the instantiated shoot-down
    # effect, not the PDA entry's sound field. These associations mirror
    # StoryGoalCustomEventHandler -> VFXSunbeam.PlaySFX(bool).
    for candidates in texts.values():
        for file, text in candidates:
            typename = file.name.split(" @")[0]
            if typename == "VFXSunbeam":
                for field, record_id in [
                    ("shootDownSFX", "PDASunbeamDestroyEventInRange"),
                    ("shootDownSFXNoVoice", "PDASunbeamDestroyEventOutOfRange"),
                ]:
                    record = records.get(record_id)
                    if not record:
                        continue
                    for _, pid in pointers(text, field):
                        for event in sounds(pid, group(file)):
                            add(record, event, file.name + ": " + field)
                check = records.get("SunbeamCheckPlayerRange")
                if check:
                    for record_id in (
                        "PDASunbeamDestroyEventInRange",
                        "PDASunbeamDestroyEventOutOfRange",
                    ):
                        for track in references.get(record_id, []):
                            add(check, track["source_event"], track["source"])

    # Bank metadata is an authoritative inventory, including cues not exposed
    # through the small subset of scene components the old importer recognised.
    attached = {
        track["source_event"] for tracks in references.values() for track in tracks
    }
    normalize = lambda value: re.sub("[^a-z0-9]", "", value.casefold())
    for event in bank_events:
        if event in attached or not event.startswith("event:/"):
            continue
        if not any(
            part in event.lower()
            for part in ("/music/", "_music", "/story/", "/radio/", "sunbeam")
        ):
            continue
        matches = [
            record
            for record in records.values()
            if normalize(record["id"]) == normalize(event.rsplit("/", 1)[-1])
        ]
        if len(matches) == 1:
            record = matches[0]
        else:
            key = (
                "music:" if "/music/" in event or "_music" in event else "bank-audio:"
            ) + event
            category = (
                "Music"
                if key.startswith("music:")
                else "Radio"
                if "/radio/" in event
                else "Story audio"
            )
            title = re.sub(
                r"(?<=[a-z])(?=[A-Z])", " ", event.rsplit("/", 1)[-1].replace("_", " ")
            )
            record = records.setdefault(
                key,
                dict(
                    id=key,
                    title=title,
                    category=category,
                    message="",
                    trigger="",
                    conditions=[],
                    effects=[],
                    source="Local FMOD bank: " + event,
                    code="",
                ),
            )
        add(record, event, "Local FMOD bank: " + event)

    # OnPlay records represent the same playback, not a second independent cue.
    for record in list(records.values()):
        for effect in record.get("effects", []):
            match = re.search(r"Playback goal: ([A-Za-z0-9_]+)", effect)
            if match and match[1] in records:
                for track in list(references.get(record["id"], [])):
                    add(
                        records[match[1]],
                        track["source_event"],
                        "Playback of " + record["id"],
                    )

    document["events"] = list(records.values())
    return references


# Use native FMOD from the selected local installation; platform-specific library names vary.
def library(game):
    game = game.resolve()
    if sys.platform == "darwin":
        # Normal app Data roots, flattened Data copies and portable layouts.
        roots = [
            game / "Plugins",
            game.parent / "Plugins",
            game.parent.parent / "Plugins",
        ]

        def candidates(root):
            return sorted(
                p
                for p in root.glob("fmodstudio*.bundle/Contents/MacOS/fmodstudio*")
                if p.is_file()
            )

        for root in roots:
            found = candidates(root)
            if len(found) == 1:
                return found[0]
        # A copied Data folder lacks the app's Plugins directory. Reuse a local
        # installation only when its managed FMOD binding is byte-identical.
        binding = game / "Managed/FMODUnity.dll"
        steam = Path.home() / "Library/Application Support/Steam/steamapps"
        libraries = [steam]
        config = steam / "libraryfolders.vdf"
        if config.is_file():
            for value in re.findall(
                r'"path"\s+"([^"\n]+)"', config.read_text(encoding="utf-8-sig")
            ):
                libraries.append(Path(value.replace("\\\\", "\\")) / "steamapps")
        if binding.is_file():
            digest = hashlib.sha256(binding.read_bytes()).digest()
            for directory in dict.fromkeys(libraries):
                for app in sorted((directory / "common/Subnautica").glob("*.app")):
                    other = app / "Contents/Resources/Data/Managed/FMODUnity.dll"
                    if (
                        other.is_file()
                        and hashlib.sha256(other.read_bytes()).digest() == digest
                    ):
                        found = candidates(app / "Contents/Plugins")
                        if len(found) == 1:
                            return found[0]
    else:
        name = "fmodstudio.dll" if sys.platform == "win32" else "libfmodstudio.so"
        candidates = sorted(p for p in (game / "Plugins").rglob(name) if p.is_file())
        if len(candidates) == 1:
            return candidates[0]
    raise ValueError(
        "The selected game folder has no native FMOD audio library. "
        "Select the complete installed Subnautica app/game folder, rather than a copy of its Data folder. "
        "On macOS the original app must contain Contents/Plugins/fmodstudio.bundle. "
        "Restore or verify the complete game installation, or import event entries "
        "without Audio and import audio separately later."
    )


class ParameterId(c.Structure):
    _fields_ = [("data1", c.c_uint), ("data2", c.c_uint)]


class ParameterDescription(c.Structure):
    # FMOD.Studio.PARAMETER_DESCRIPTION from the selected game's binding.
    _fields_ = [
        ("name", c.c_char_p),
        ("id", ParameterId),
        ("minimum", c.c_float),
        ("maximum", c.c_float),
        ("defaultvalue", c.c_float),
        ("type", c.c_int),
        ("flags", c.c_uint),
    ]


class Renderer:
    def __init__(self, game, version):
        path = library(game)
        self.dll_dir = (
            os.add_dll_directory(str(path.parent)) if sys.platform == "win32" else None
        )
        self.lib = c.CDLL(str(path))
        self.game = game
        self.version = version

    def api(self, name, types):
        fn = getattr(self.lib, name)
        fn.argtypes, fn.restype = types, c.c_int

        def call(*args):
            result = fn(*args)
            if result:
                raise ValueError(f"{name} failed ({result})")

        return call

    def render(
        self, event, destination, depth=None, parameters=None, inspect_only=False
    ):
        P, I, U, S = c.c_void_p, c.c_int, c.c_uint, c.c_char_p
        api = self.api
        system = P()
        # Use the ABI version read from the selected game’s managed binding.
        api("FMOD_Studio_System_Create", [c.POINTER(P), U])(
            c.byref(system), self.version
        )
        try:
            core = P()
            api("FMOD_Studio_System_GetCoreSystem", [P, c.POINTER(P)])(
                system, c.byref(core)
            )
            prefix = (
                "FMOD5_" if hasattr(self.lib, "FMOD5_System_SetOutput") else "FMOD_"
            )
            api(prefix + "System_SetOutput", [P, I])(core, 5)  # WAVWRITER_NRT
            api(prefix + "System_SetSoftwareFormat", [P, I, I, I])(core, 24000, 3, 0)
            api(prefix + "System_SetDSPBufferSize", [P, U, I])(core, 1024, 4)
            name = c.create_string_buffer(os.fsencode(destination))
            api("FMOD_Studio_System_Initialize", [P, I, U, U, P])(
                system, 64, 20, 3, c.cast(name, P)
            )
            load = api("FMOD_Studio_System_LoadBankFile", [P, S, U, c.POINTER(P)])
            banks = []
            for file in sorted((self.game / "StreamingAssets").rglob("*.bank")):
                bank = P()
                load(system, os.fsencode(file), 0, c.byref(bank))
                banks.append(bank)
            if event is None:
                events = set()
                for bank in banks:
                    count = I()
                    api("FMOD_Studio_Bank_GetEventCount", [P, c.POINTER(I)])(
                        bank, c.byref(count)
                    )
                    if not count.value:
                        continue
                    entries = (P * count.value)()
                    written = I()
                    api(
                        "FMOD_Studio_Bank_GetEventList",
                        [P, c.POINTER(P), I, c.POINTER(I)],
                    )(bank, entries, count, c.byref(written))
                    for entry in entries[: written.value]:
                        name = c.create_string_buffer(2048)
                        size = I()
                        api(
                            "FMOD_Studio_EventDescription_GetPath",
                            [P, S, I, c.POINTER(I)],
                        )(entry, name, len(name), c.byref(size))
                        events.add(name.value.decode("utf-8"))
                return sorted(events)
            desc = P()
            api("FMOD_Studio_System_GetEvent", [P, S, c.POINTER(P)])(
                system, event.encode(), c.byref(desc)
            )
            length = I()
            api("FMOD_Studio_EventDescription_GetLength", [P, c.POINTER(I)])(
                desc, c.byref(length)
            )
            count = I()
            parameter_info = []
            api(
                "FMOD_Studio_EventDescription_GetParameterDescriptionCount",
                [P, c.POINTER(I)],
            )(desc, c.byref(count))
            get_parameter = api(
                "FMOD_Studio_EventDescription_GetParameterDescriptionByIndex",
                [P, I, c.POINTER(ParameterDescription)],
            )
            for index in range(count.value):
                info = ParameterDescription()
                get_parameter(desc, index, c.byref(info))
                parameter_info.append(
                    dict(
                        name=info.name.decode("utf-8"),
                        minimum=info.minimum,
                        maximum=info.maximum,
                        default=info.defaultvalue,
                        flags=info.flags,
                    )
                )
            if inspect_only:
                return parameter_info
            api("FMOD_Studio_EventDescription_LoadSampleData", [P])(desc)
            api("FMOD_Studio_System_FlushSampleLoading", [P])(system)
            inst = P()
            api("FMOD_Studio_EventDescription_CreateInstance", [P, c.POINTER(P)])(
                desc, c.byref(inst)
            )
            # These are the same live values FMODGameParams.UpdateParams sets.
            # Do not leave health/oxygen at their silent initialization defaults.
            values = {
                "depth": -100.0,
                "playerDamage": 1.0,
                "oxygenLeft": 225.0,
                "time": 12.0,
            }
            values.update(parameters or {})
            if depth is not None:
                values["depth"] = depth
            values = {key.casefold(): value for key, value in values.items()}
            self.last_parameters = {}
            for info in parameter_info:
                if info["flags"] & 3 or info["name"].casefold() not in values:
                    continue
                value = max(
                    info["minimum"],
                    min(info["maximum"], values[info["name"].casefold()]),
                )
                owner = system if info["flags"] & 4 else inst
                method = (
                    "FMOD_Studio_System_SetParameterByName"
                    if info["flags"] & 4
                    else "FMOD_Studio_EventInstance_SetParameterByName"
                )
                api(method, [P, S, c.c_float, I])(
                    owner, info["name"].encode(), value, True
                )
                self.last_parameters[info["name"]] = value
            # Hold the event timeline while FMOD primes its streaming voices.
            # NRT mixing must not race the asynchronous file/codec workers.
            api("FMOD_Studio_EventInstance_SetPaused", [P, I])(inst, True)
            api("FMOD_Studio_EventInstance_Start", [P])(inst)
            api("FMOD_Studio_System_FlushCommands", [P])(system)
            time.sleep(0.2)
            master = P()
            api(prefix + "System_GetMasterChannelGroup", [P, c.POINTER(P)])(
                core, c.byref(master)
            )
            clock, parent_clock = c.c_ulonglong(), c.c_ulonglong()
            api(
                prefix + "ChannelGroup_GetDSPClock",
                [P, c.POINTER(c.c_ulonglong), c.POINTER(c.c_ulonglong)],
            )(master, c.byref(clock), c.byref(parent_clock))
            startup_frames = clock.value
            api("FMOD_Studio_EventInstance_SetPaused", [P, I])(inst, False)
            update = api("FMOD_Studio_System_Update", [P])
            state = api("FMOD_Studio_EventInstance_GetPlaybackState", [P, c.POINTER(I)])
            # Looping cues get one timeline pass, capped at ten minutes.
            seconds = min(
                600, max(600 if "/music/" in event else 10, length.value / 1000 + 2)
            )
            music = "/music/" in event
            cursor = 4096
            last_sound = None
            for count in range(int(seconds * 24000 / 1024) + 1):
                update(system)
                time.sleep(
                    0
                )  # Let streaming/codec workers refill between mixer blocks.
                value = I()
                state(inst, c.byref(value))
                if music and count % 24 == 0 and destination.exists():
                    with destination.open("rb") as recorded:
                        recorded.seek(cursor)
                        block = recorded.read()
                        cursor = recorded.tell()
                    if block and any(array.array("h", block[: len(block) // 2 * 2])):
                        last_sound = count
                    # Loop controllers can wait minutes between songs. Stop only
                    # after a complete audible pass and a sustained silent gap.
                    if (
                        last_sound is not None
                        and (count - last_sound) * 1024 / 24000 > 10
                    ):
                        break
                if count > 5 and value.value == 2:
                    break
        finally:
            api("FMOD_Studio_System_Release", [P])(system)
        remove_startup_frames(destination, startup_frames)
        with wave.open(str(destination)) as audio:
            if audio.getnframes() == 0:
                raise ValueError("Empty rendered audio: " + event)
            return audio.getnframes() / audio.getframerate()


# Trim renderer startup frames from the output, not the beginning of the game cue itself.
def remove_startup_frames(file, frames):
    """Remove only mixer frames recorded before the event was allowed to start.

    Do not detect/trim silence: pauses authored into the actual cue must remain.
    """
    temporary = file.with_suffix(".trim.wav")
    try:
        with wave.open(str(file), "rb") as source:
            if frames >= source.getnframes():
                raise ValueError("No audio frames after renderer initialization")
            source.setpos(frames)
            with wave.open(str(temporary), "wb") as target:
                target.setparams(source.getparams())
                while block := source.readframes(24000):
                    target.writeframesraw(block)
        temporary.replace(file)
    finally:
        if temporary.exists():
            temporary.unlink()


def trim_music_wait(file, padding_seconds=1.0):
    """Remove silent scheduling waits from music previews, never voice clips.

    Exact zero samples identify waiting, preserving quiet fades and an extra
    second around the actual audio. Radio and cinematic timing is untouched.
    """
    with wave.open(str(file), "rb") as source:
        total = source.getnframes()
        channels = source.getnchannels()
        rate = source.getframerate()
        params = source.getparams()
        first = None
        last = None
        offset = 0
        while block := source.readframes(rate):
            samples = array.array("h", block)
            if any(samples):
                first = offset + next(i for i, v in enumerate(samples) if v) / channels
                break
            offset += len(samples) // channels
        if first is None:
            return 0.0
        end = total
        while end > 0:
            start = max(0, end - rate)
            source.setpos(start)
            samples = array.array("h", source.readframes(end - start))
            if any(samples):
                last = (
                    start
                    + (
                        len(samples)
                        - 1
                        - next(i for i, v in enumerate(reversed(samples)) if v)
                    )
                    // channels
                )
                break
            end = start
        start = max(0, int(first) - int(rate * padding_seconds))
        end = min(total, int(last) + 1 + int(rate * padding_seconds))
        temporary = file.with_suffix(".music-preview.wav")
        try:
            source.setpos(start)
            with wave.open(str(temporary), "wb") as target:
                target.setparams(params)
                remaining = end - start
                while remaining:
                    n = min(rate, remaining)
                    target.writeframesraw(source.readframes(n))
                    remaining -= n
        except BaseException:
            temporary.unlink(missing_ok=True)
            raise
    temporary.replace(file)
    return start / rate


def audible(file):
    with wave.open(str(file)) as audio:
        while block := audio.readframes(24000):
            if any(abs(value) > 10 for value in array.array("h", block)):
                return True
    return False


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--game", type=Path, required=True)
    p.add_argument("--check-library", action="store_true")
    for name in ["dump", "events", "output", "work", "binding", "code"]:
        p.add_argument("--" + name, type=Path)
    a = p.parse_args()
    if a.check_library:
        print(json.dumps(dict(audio_library=str(library(a.game)))))
        return
    if any(
        getattr(a, name) is None
        for name in ["dump", "events", "output", "work", "binding", "code"]
    ):
        p.error(
            "Audio extraction requires --dump, --events, --output, --work, --binding and --code"
        )
    document = json.loads(a.events.read_text(encoding="utf-8-sig"))
    a.work.mkdir(parents=True, exist_ok=True)
    renderer = Renderer(
        a.game, json.loads(a.binding.read_text(encoding="utf-8-sig"))["header_version"]
    )
    status("Reading the game audio bank index", 0.01)
    bank_events = renderer.render(None, a.work / "inventory.wav", inspect_only=True)
    refs = discover(a.dump, document, bank_events)
    for record in document["events"]:
        if record["id"].startswith("runtime:"):
            file = a.code / (record["id"].split(":", 1)[1] + ".cs")
            if file.is_file():
                record["code"] = file.read_text(encoding="utf-8-sig")
    events = sorted({t["source_event"] for tracks in refs.values() for t in tracks})
    destination = a.output / "event-audio"
    destination.mkdir(parents=True, exist_ok=True)
    a.work.mkdir(parents=True, exist_ok=True)
    exported = {}
    unavailable = set()
    for index, event in enumerate(events):
        name = hashlib.sha256(event.encode()).hexdigest() + ".wav"
        file = destination / name
        parameters = {}
        try:
            duration = renderer.render(event, file)
            parameters = dict(renderer.last_parameters)
            if not audible(file):
                # Probe authored ranges, not guessed positive/negative depth only.
                info = renderer.render(
                    event, a.work / "parameter-probe.wav", inspect_only=True
                )
                trials = [
                    {"depth": d, "time": hour}
                    for d in (0.0, -30.0, -500.0, -1200.0)
                    for hour in (0.0, 12.0)
                ]
                trials += [
                    {p["name"]: v}
                    for p in info
                    if not p["flags"] & 3
                    for v in (
                        p["minimum"],
                        (p["minimum"] + p["maximum"]) / 2,
                        p["maximum"],
                    )
                ]
                for trial in trials:
                    duration = renderer.render(event, file, parameters=trial)
                    if audible(file):
                        parameters = dict(renderer.last_parameters)
                        break
            if audible(file):
                removed = trim_music_wait(file) if "/music/" in event else 0.0
                with wave.open(str(file)) as track:
                    duration = track.getnframes() / track.getframerate()
                exported[event] = dict(
                    path="event-audio/" + name,
                    duration_seconds=duration,
                    render_parameters=parameters,
                    removed_music_wait_seconds=removed,
                )
            else:
                unavailable.add(event)
                file.unlink(missing_ok=True)
        except (ValueError, OSError) as error:
            unavailable.add(event)
            file.unlink(missing_ok=True)
            print(
                json.dumps(
                    dict(event="audio-warning", message=str(error), source_event=event)
                ),
                flush=True,
            )
        print(
            json.dumps(
                dict(
                    event="audio",
                    completed=index + 1,
                    total=len(events),
                    source_event=event,
                    script_fraction=0.05 + 0.88 * (index + 1) / max(1, len(events)),
                )
            ),
            flush=True,
        )
    status("Linking audio to event entries", 0.94)
    for record in document["events"]:
        record["audio"] = [
            dict(track, **exported[track["source_event"]])
            for track in refs.get(record["id"], [])
            if track["source_event"] in exported
        ]
        record["unavailable_audio"] = [
            track["source_event"]
            for track in refs.get(record["id"], [])
            if track["source_event"] in unavailable
        ]
    if events and not exported:
        raise ValueError(
            "No event audio could be rendered; previous audio was retained. See audio warnings in the import log."
        )
    document["media_version"] = 3
    status("Writing Events audio index", 0.98)
    a.events.write_text(
        json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(
        json.dumps(
            dict(
                audio_files=len(exported),
                entries_with_audio=sum(
                    bool(e.get("audio")) for e in document["events"]
                ),
                silent_cues=len(unavailable),
            )
        )
    )


if __name__ == "__main__":
    main()
