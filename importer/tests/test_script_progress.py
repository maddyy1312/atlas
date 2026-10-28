import sys,unittest,argparse
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from script_progress import ScriptProgress,plan
class ScriptProgressTests(unittest.TestCase):
 def test_cached_and_live_scripts_share_overall_progress(self):
  events=[];tracker=ScriptProgress(['cached.py','live.py'],lambda **v:events.append(v))
  tracker.finish('cached.py');tracker.start('live.py');tracker.update(.5)
  self.assertEqual(events[-1]['script_total'],2)
  self.assertEqual(events[-1]['script_index'],2)
  self.assertEqual(events[-1]['script_progress'],.75)
  tracker.finish();tracker.complete();self.assertEqual(events[-1]['script_progress'],1.)
 def test_encyclopedia_plan_contains_statistics_without_models(self):
  scripts=plan(argparse.Namespace(section='encyclopedia'))
  self.assertIn('extract_encyclopedia.py',scripts)
  self.assertNotIn('extract_model_textures.py',scripts)
 def test_model_imports_are_not_available_in_catalog(self):
  from data_sections import CATALOG
  self.assertFalse(any(part['key'] in ('encyclopedia-models','encyclopedia-textures') for part in CATALOG))
