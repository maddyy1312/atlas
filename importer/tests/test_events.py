"""Authored parser fixtures contain no game content."""
import importlib.util,sys,unittest
from pathlib import Path
TOOLS=Path(__file__).resolve().parents[2]/'tools'
sys.path.insert(0,str(TOOLS))
spec=importlib.util.spec_from_file_location('extract_events',TOOLS/'extract_events.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)

class EventsTests(unittest.TestCase):
 def test_array_keeps_nested_preconditions_in_their_record(self):
  text='\tCompoundGoal[] goals\n\t\tArray Array\n\t\tint size = 2\n\t\t\t[0]\n\t\t\tCompoundGoal data\n\t\t\t\tstring key = "First"\n\t\t\t\tString[] preconditions\n\t\t\t\t\tArray Array\n\t\t\t\t\tint size = 1\n\t\t\t\t\t\t[0]\n\t\t\t\t\t\tstring data = "Before"\n\t\t\t[1]\n\t\t\tCompoundGoal data\n\t\t\t\tstring key = "Second"\n'
  records=m.blocks(text,'CompoundGoal');self.assertEqual(len(records),2);self.assertIn('Before',records[0]);self.assertNotIn('Before',records[1]);self.assertEqual(m.field(records[1],'key'),'Second')
 def test_array_rejects_truncated_export(self):
  with self.assertRaisesRegex(ValueError,'Incomplete'):m.blocks('\tItemGoal[] goals\n\t\tint size = 2\n\t\t\t[0]\n\t\t\tItemGoal data\n\t\t\t\tstring key = "One"','ItemGoal')
 def test_missing_required_array_is_error(self):
  with self.assertRaisesRegex(ValueError,'Missing'):m.blocks('MonoScript descriptor','BiomeGoal')
 def test_timing_tags_removed_without_losing_transcript_lines(self):
  self.assertEqual(m.clean('Alpha<delay=42>\nBeta<duration=300>'),'Alpha\nBeta')
 def test_field_decodes_escaped_quotes(self):self.assertEqual(m.field('\tstring key = "A\\"B"','key'),'A"B')
 def test_numeric_field_requires_correct_kind(self):
  self.assertEqual(m.field(' float delay = 2.5','delay','float'),2.5)
  with self.assertRaises(ValueError):m.field('string delay = "2"','delay','float')
 def test_runtime_facts_follow_game_constants(self):
  before='private const float delayBeforeSwap = 27f;\n timeToStartCountdown = timeToStartWarning + num * 1200f;\n DamageSystem.RadiusDamage(2000f, position, 500f, type, obj);'
  after=before.replace('27f','31f').replace('500f','650f')
  self.assertIn('private const float delayBeforeSwap = 31f;',m.runtime_facts(after))
  self.assertTrue(any('650f' in v for v in m.runtime_facts(after)))
  self.assertNotEqual(m.runtime_facts(before),m.runtime_facts(after))
 def test_runtime_facts_exclude_debug_narrative_and_deduplicate(self):
  text='Debug.Log("Explosion happens soon");\nshipExplodeSound.StartEvent();\nshipExplodeSound.StartEvent();'
  self.assertEqual(m.runtime_facts(text),['shipExplodeSound.StartEvent();'])
 def test_runtime_facts_keep_actual_radio_completion_expression(self):
  self.assertEqual(m.runtime_facts(' OnGoalComplete("OnPlay" + entryData.key);'),['OnGoalComplete("OnPlay" + entryData.key);'])
if __name__=='__main__':unittest.main()
