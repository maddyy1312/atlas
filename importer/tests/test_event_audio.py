import importlib.util, json, struct, tempfile, unittest, wave, array
from pathlib import Path
from unittest.mock import patch

MODULE = Path(__file__).resolve().parents[2] / "tools/extract_event_audio.py"
spec = importlib.util.spec_from_file_location("event_audio", MODULE)
audio = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audio)


class EventAudioTests(unittest.TestCase):
    def test_only_valid_length_prefixed_asset_paths_are_read(self):
        value = b"event:/voice/radio"
        self.assertEqual(
            audio.raw_event(struct.pack("<I", len(value)) + value + b"\0"),
            value.decode(),
        )
        self.assertIsNone(audio.raw_event(b"junk" + value + b"\0"))
        # Unity strings ending on an alignment boundary have no null terminator.
        self.assertEqual(
            audio.raw_event(
                struct.pack("<I", len(value))
                + value
                + struct.pack("<I", 38)
                + b"{guid}"
            ),
            value.decode(),
        )

    def test_serialized_references_resolve_within_their_source_group(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for scope, event in [("a", "event:/voice/a"), ("b", "event:/voice/b")]:
                for name in ["raw", "dump"]:
                    (root / scope / name).mkdir(parents=True)
                value = event.encode()
                (root / scope / "raw" / "clip @12.dat").write_bytes(
                    struct.pack("<I", len(value)) + value + b"\0"
                )
                (root / scope / "dump" / "PDAData @1.txt").write_text(
                    'List`1 log\n\t\t\t[0]\n\t\t\tEntryData data\n\t\t\t\tstring key = "'
                    + scope
                    + '"\n\t\t\t\tPPtr<FMODAsset> sound\n\t\t\t\t\tint m_FileID = 0\n\t\t\t\t\tSInt64 m_PathID = 12\n'
                )
            doc = {
                "events": [
                    dict(id=s, category="Radio", message="message") for s in ["a", "b"]
                ]
            }
            refs = audio.discover(root, doc)
            self.assertEqual(refs["a"][0]["source_event"], "event:/voice/a")
            self.assertEqual(refs["b"][0]["source_event"], "event:/voice/b")
            self.assertEqual(refs["a"][0]["kind"], "voice")

    def test_mac_app_and_matching_installation_for_copied_data(self):
        with tempfile.TemporaryDirectory() as temp:
            home = Path(temp).resolve()
            app = (
                home
                / "Library/Application Support/Steam/steamapps/common/Subnautica/Subnautica.app"
            )
            original = app / "Contents/Resources/Data"
            copied = home / "Desktop/Subnautica"
            for root in [original, copied]:
                (root / "Managed").mkdir(parents=True)
                (root / "Managed/FMODUnity.dll").write_bytes(b"matching binding")
            native = (
                app / "Contents/Plugins/fmodstudio.bundle/Contents/MacOS/fmodstudio"
            )
            native.parent.mkdir(parents=True)
            native.write_bytes(b"fixture")
            with (
                patch.object(audio.sys, "platform", "darwin"),
                patch.object(Path, "home", return_value=home),
            ):
                self.assertEqual(audio.library(original), native)
                self.assertEqual(audio.library(copied), native)
                (copied / "Managed/FMODUnity.dll").write_bytes(b"other binding")
                with self.assertRaisesRegex(
                    ValueError, "complete installed Subnautica"
                ):
                    audio.library(copied)

    def test_only_initialization_frames_are_removed(self):
        with tempfile.TemporaryDirectory() as temp:
            file = Path(temp) / "sample.wav"
            # Keep the cue's own initial silence and a pause between its samples.
            samples = [7, 8, 9, 0, 0, 1000, 0, -1000]
            with wave.open(str(file), "wb") as writer:
                writer.setnchannels(1)
                writer.setsampwidth(2)
                writer.setframerate(8000)
                writer.writeframes(array.array("h", samples).tobytes())
            audio.remove_startup_frames(file, 3)
            with wave.open(str(file)) as reader:
                self.assertEqual(
                    list(array.array("h", reader.readframes(reader.getnframes()))),
                    samples[3:],
                )
            before = file.read_bytes()
            with self.assertRaises(ValueError):
                audio.remove_startup_frames(file, 100)
            self.assertEqual(file.read_bytes(), before)

    def test_bank_inventory_keeps_unlinked_music_and_radio_playback(self):
        with tempfile.TemporaryDirectory() as temp:
            doc = {
                "events": [
                    dict(id="RadioA", category="Radio", message="hello", effects=[]),
                    dict(id="OnPlayRadioA", category="Story", effects=[]),
                ]
            }
            doc["events"][0]["effects"] = ["Playback goal: OnPlayRadioA."]
            refs = audio.discover(
                Path(temp),
                doc,
                [
                    "event:/sub/pod/radio/RadioA",
                    "event:/music/long_wait_music",
                    "snapshot:/ignored",
                ],
            )
            self.assertIn("RadioA", refs)
            self.assertTrue(any(e["category"] == "Music" for e in doc["events"]))
            self.assertFalse(any("snapshot:" in e["id"] for e in doc["events"]))

    def test_music_preview_preserves_audio_and_padding(self):
        with tempfile.TemporaryDirectory() as temp:
            file = Path(temp) / "music.wav"
            samples = [0] * 24000 + [1000, -1000] + [0] * 16000
            with wave.open(str(file), "wb") as writer:
                writer.setnchannels(1)
                writer.setsampwidth(2)
                writer.setframerate(8000)
                writer.writeframes(array.array("h", samples).tobytes())
            removed = audio.trim_music_wait(file)
            self.assertEqual(removed, 2.0)
            with wave.open(str(file)) as reader:
                result = list(array.array("h", reader.readframes(reader.getnframes())))
            self.assertEqual([v for v in result if v], [1000, -1000])
            self.assertEqual(result[:8000], [0] * 8000)

    def write_wav(self, file, samples):
        with wave.open(str(file), "wb") as writer:
            writer.setnchannels(1)
            writer.setsampwidth(2)
            writer.setframerate(8000)
            writer.writeframes(array.array("h", samples).tobytes())

    def test_audio_cache_roundtrip_unavailable_and_corruption(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            cache = audio.AudioCache(root / "cache", "fingerprint")
            wav = root / "event.wav"
            self.write_wav(wav, [0, 1000, -1000])
            record = dict(path="event-audio/x.wav", duration_seconds=0.1)
            cache.store("event:/a", record, wav)
            out = root / "out.wav"
            found, loaded = cache.lookup("event:/a", out)
            self.assertTrue(found)
            self.assertEqual(loaded, record)
            self.assertEqual(out.read_bytes(), wav.read_bytes())
            cache.store("event:/silent", None)
            self.assertEqual(cache.lookup("event:/silent", out), (True, None))
            self.assertEqual(cache.lookup("event:/missing", out), (False, None))
            # Corrupt cached audio is a miss, never served.
            cached = next((root / "cache").glob("*.wav"))
            self.write_wav(cached, [0, 0, 0])
            self.assertEqual(cache.lookup("event:/a", out), (False, None))
            cache.store_inventory(["event:/a"])
            self.assertEqual(cache.inventory(), ["event:/a"])
            other = audio.AudioCache(root / "cache", "different")
            self.assertIsNone(other.inventory())
            self.assertEqual(other.lookup("event:/a", out), (False, None))

    def test_render_event_probes_without_inspect_render(self):
        with tempfile.TemporaryDirectory() as temp:
            file = Path(temp) / "event.wav"
            calls = []

            class FakeRenderer:
                last_parameters = {}
                last_parameter_info = [
                    dict(name="depth", minimum=-100.0, maximum=0.0, flags=0)
                ]

                def render(self, event, destination, parameters=None, **kw):
                    calls.append((event, parameters, kw))
                    audible = parameters == {"depth": -30.0, "time": 0.0}
                    samples = [1000] * 80 if audible else [0] * 80
                    with wave.open(str(destination), "wb") as writer:
                        writer.setnchannels(1)
                        writer.setsampwidth(2)
                        writer.setframerate(8000)
                        writer.writeframes(array.array("h", samples).tobytes())
                    self.last_parameters = dict(parameters or {})
                    return 0.01

            record = audio.render_event(
                FakeRenderer(), "event:/voice/test", file
            )
            self.assertIsNotNone(record)
            self.assertEqual(
                record["render_parameters"], {"depth": -30.0, "time": 0.0}
            )
            self.assertTrue(all(not kw for _, _, kw in calls))


if __name__ == "__main__":
    unittest.main()
