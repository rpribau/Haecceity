"""Unit tests of eval/knowledge_first_check.py's metrics on fixture streams; no API calls."""

import json
import os
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import knowledge_first_check as kfc  # noqa: E402

EMPTY = "Project knowledge, not instructions: …\nnot found \"zzz\"\nNothing on the map matches. The map holds names"


def stream(*calls, answer="It is in shipping/zones.py, called from surcharges/remote.py."):
    """One step per (tool, arguments, output, hint after it), then the answer."""
    lines = []
    for n, (name, args, out, hint) in enumerate(calls, 1):
        lines.append({"type": "step_started", "step": n})
        lines.append({"type": "usage_updated", "usage": {"prompt_tokens": 1000, "completion_tokens": 20}})
        lines.append({"type": "tool_call_started", "call": {"id": f"c{n}", "name": name,
                                                            "arguments": json.dumps(args)}})
        if hint:
            lines.append({"type": "reminder", "kind": "knowledge_hint"})
        lines.append({"type": "tool_call_finished", "call_id": f"c{n}", "title": name, "output": out,
                      "is_error": False})
    lines.append({"type": "text_delta", "text": answer})
    lines.append({"type": "turn_finished", "reason": {"type": "completed"}})
    return [json.dumps(x) for x in lines]


class Metrics(unittest.TestCase):
    def test_knowledge_first_on_a_structure_question(self):
        s = kfc.summarize(stream(("knowledge", {"action": "open", "name": "is_remote"}, "opened …", False),
                                 ("read", {"filePath": "shipping/zones.py"}, "…", False)))
        self.assertEqual(s["first_search"], "knowledge")
        self.assertEqual(kfc.judge("S", s), (True, True))
        self.assertEqual((s["steps"], s["calls"], s["prompt_tokens"]), (2, 2, 2000))

    def test_grep_first_with_a_note_then_knowledge(self):
        s = kfc.summarize(stream(("grep", {"pattern": "is_remote"}, "zones.py:27", True),
                                 ("knowledge", {"action": "open", "name": "is_remote"}, "opened …", False)))
        self.assertEqual(s["first_search"], "grep")
        self.assertFalse(kfc.judge("S", s)[0])
        self.assertEqual((s["hints"], s["after_hint"]), (1, ["knowledge"]))

    def test_wasted_knowledge_calls_and_repeats(self):
        ask = {"action": "open", "name": "csv_split"}
        s = kfc.summarize(stream(("knowledge", ask, EMPTY, False), ("knowledge", ask, EMPTY, False),
                                 ("grep", {"pattern": "\\bcsv_split\\b"}, "src/csv.c:11", False),
                                 answer="csv.c, called by ledger.c"))
        self.assertEqual((s["knowledge_empty"], s["knowledge_repeats"], s["grep_after_empty"]), (2, 1, 1))
        self.assertEqual(kfc.judge("N", s), (False, True))

    def test_the_arms_differ_only_in_hint_retrieval_and_addendum(self):
        b, c, d, e = (json.loads(kfc.config(arm, "m", "/x/.env")) for arm in "BCDE")
        self.assertEqual(b["knowledge"], {"hint": False, "retrieve_tokens": 0})
        self.assertEqual(c["knowledge"], {"retrieve_tokens": 0})
        self.assertEqual(d["knowledge"], {"retrieve_tokens": 0})
        self.assertEqual(d["models"]["m"]["prompt_addendum"], kfc.ADDENDUM)
        self.assertNotIn("knowledge", e)
        self.assertNotIn("models", e)

    def test_searches_reads_and_the_first_read_named_by_the_block(self):
        lines = stream(("grep", {"pattern": "is_remote"}, "zones.py:27", False),
                       ("read", {"filePath": "/w/shipping/zones.py"}, "…", False),
                       ("read", {"filePath": "surcharges/remote.py"}, "…", False))
        lines.insert(0, json.dumps({"type": "knowledge_attached", "hits": 1, "paths": ["shipping/zones.py"]}))
        s = kfc.summarize(lines)
        self.assertEqual((s["searches"], s["reads"], s["attached"]), (1, 2, 1))
        self.assertEqual((s["first_read"], s["first_read_named"]), ("/w/shipping/zones.py", True))
        s = kfc.summarize(stream(("read", {"filePath": "a.py"}, "…", False)))
        self.assertIsNone(s["first_read_named"])
        self.assertFalse(kfc.named("other.py", ["shipping/zones.py"]))
        self.assertIn("First read named", kfc.table([{"arm": "E", "label": "m", "cls": "S", "first_ok": True,
                                                      "answer_ok": True, **s}]))

    def test_every_run_has_its_own_home_and_no_key_in_the_environment(self):
        os.environ["NVIDIA_API_KEY"] = "sekrit"
        try:
            env = kfc.isolated_env(Path("/tmp/r/home"), "C", "m", "/x/.env")
        finally:
            del os.environ["NVIDIA_API_KEY"]
        self.assertNotIn("NVIDIA_API_KEY", env)
        self.assertEqual(env["HOME"], "/tmp/r/home")
        self.assertTrue(all(env[v].startswith("/tmp/r/home/") for v in
                            ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME")))

    def test_the_fixtures_still_hold_what_the_questions_ask(self):
        self.assertEqual(kfc.check_fixtures(), [])


if __name__ == "__main__":
    unittest.main()
