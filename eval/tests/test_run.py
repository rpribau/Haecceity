"""Unit tests of eval/run.py that need no model: `python3 -m unittest discover -s eval/tests`."""

import argparse
import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run  # noqa: E402

FIXTURES = Path(__file__).resolve().parent / "fixtures"


class SummarizeEventsTest(unittest.TestCase):
    def test_extension_counters_on_a_captured_stream(self):
        s = run.summarize_events((FIXTURES / "extensions_events.jsonl").read_text().splitlines())
        self.assertEqual(s["skill_calls"], 1)
        self.assertEqual(s["task_calls"], 1)
        self.assertEqual(s["subagent_tool_calls"], 2)
        self.assertEqual(s["hook_reminders"], 2)
        self.assertEqual(s["diagnostic_blocks"], 1)
        # Child events do not count as the caller's: its steps, tool calls, tokens and end.
        self.assertEqual(s["tool_calls"], 3)
        self.assertEqual(s["tools"], {"skill": 1, "task": 1, "edit": 1})
        self.assertEqual(s["steps"], 4)
        self.assertEqual(s["prompt_tokens"], 600)
        self.assertEqual(s["end"], "completed")
        self.assertIsNone(s["verdict"], "a stream before protocol 4 has no verdict")

    def test_the_verdict_is_recorded_and_tabled(self):
        lines = ['{"type": "subagent", "event": {"type": "turn_verdict", "verdict": {"evidence": "failing"}}}',
                 '{"type": "turn_verdict", "verdict": {"evidence": "checked"}}',
                 '{"type": "turn_finished", "reason": {"type": "completed"}}']
        s = run.summarize_events(lines)
        self.assertEqual(s["verdict"], "checked")
        r = {"id": "t", "language": "py", "kind": "fix", "status": "PASS", "wall_s": 3, **s}
        self.assertIn("| 3 | checked | completed |", run.table([r], "m"))


class CheckVisibleTest(unittest.TestCase):
    def test_the_visible_check_becomes_verify_command(self):
        args = argparse.Namespace(model="m", env_file="/x/.env", config=None, check_visible=True)
        task = {"check": "make test && ./hidden", "visible_check": "make test"}
        self.assertEqual(json.loads(run.hae_config(args, 40, task))["verify"], {"command": "make test"})
        self.assertEqual(json.loads(run.hae_config(args, 40, {"check": "pytest"}))["verify"], {"command": "pytest"})
        args.check_visible = False
        self.assertNotIn("verify", json.loads(run.hae_config(args, 40, task)))

    def test_the_protected_list_becomes_verify_protected(self):
        args = argparse.Namespace(model="m", env_file="/x/.env", config=None, check_visible=True)
        task = {"check": "cargo test", "protected": ["crates/geo/src/lib.rs", "tests/*.rs"]}
        self.assertEqual(json.loads(run.hae_config(args, 40, task))["verify"],
                         {"command": "cargo test", "protected": ["crates/geo/src/lib.rs", "tests/*.rs"]})
        args.check_visible = False
        self.assertNotIn("verify", json.loads(run.hae_config(args, 40, task)))

    def test_reminders_and_session_are_recorded(self):
        lines = ['{"type": "session_started", "session_id": "s1"}',
                 '{"type": "reminder", "kind": "verdict"}', '{"type": "reminder", "kind": "markup"}',
                 '{"type": "reminder", "kind": "verdict"}']
        s = run.summarize_events(lines)
        self.assertEqual(s["session"], "s1")
        self.assertEqual(s["reminders"], {"verdict": 2, "markup": 1})
        self.assertEqual(run.trace_file({"XDG_DATA_HOME": "/d"}, "s1"), Path("/d/hae/traces/s1.jsonl"))

    def test_a_protocol_5_stream_of_the_renamed_binary(self):
        # Captured from `hae run --format json --auto` (protocol 5) against a local mock server (EV4).
        s = run.summarize_events((FIXTURES / "protocol5_events.jsonl").read_text().splitlines())
        self.assertTrue(s["session"].startswith("ses_"))
        self.assertEqual((s["steps"], s["tool_calls"], s["tools"]), (2, 1, {"read": 1}))
        self.assertEqual((s["prompt_tokens"], s["verdict"], s["end"]), (200, "no_change", "completed"))
        self.assertEqual(s["trust_pending"], 0)
        s = run.summarize_events(['{"type": "trust_pending", "item": {}}'] * 2)
        self.assertEqual(s["trust_pending"], 2)

    def test_provider_prefixes_the_model_reference(self):
        args = argparse.Namespace(model="moonshotai/kimi-k3.1-pro", provider=None, env_file="/x/.env", config=None)
        self.assertEqual(json.loads(run.hae_config(args, 25))["model"], "moonshotai/kimi-k3.1-pro")
        args.provider = "nvidia"
        self.assertEqual(json.loads(run.hae_config(args, 25))["model"], "nvidia/moonshotai/kimi-k3.1-pro")


class DeepMergeTest(unittest.TestCase):
    def test_objects_merge_and_other_values_replace(self):
        base = {"model": "m", "agent": {"build": {"steps": 25}}, "x": [1]}
        extra = {"agent": {"build": {"temperature": 0.1}, "explore": {"mode": "subagent"}}, "x": [2]}
        self.assertEqual(run.deep_merge(base, extra), {
            "model": "m", "agent": {"build": {"steps": 25, "temperature": 0.1}, "explore": {"mode": "subagent"}},
            "x": [2]})
        self.assertEqual(base["agent"], {"build": {"steps": 25}}, "base is not modified")


if __name__ == "__main__":
    unittest.main()
