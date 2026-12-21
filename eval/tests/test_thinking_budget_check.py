"""Unit tests of eval/thinking_budget_check.py's pass rule on fixture responses; no API calls."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import thinking_budget_check as tbc  # noqa: E402

ANSWER = f"... so the count is {tbc.EXPECTED}.\nANSWER: {tbc.EXPECTED}"


def resp(rtok, content=ANSWER, finish="stop", tool_args=None):
    """A chat-completions response shaped as the hosted API returns it."""
    msg = {"role": "assistant", "content": content, "reasoning_content": "thinking..."}
    if tool_args is not None:
        msg["tool_calls"] = [{"id": "c1", "type": "function",
                              "function": {"name": "read_file", "arguments": tool_args}}]
    return {"choices": [{"index": 0, "message": msg, "finish_reason": finish}],
            "usage": {"prompt_tokens": 80, "completion_tokens": rtok + 40,
                      "completion_tokens_details": {"reasoning_tokens": rtok}}}


def rule(capped, no_budget=(9000, 8000), tool=None, budget=1024):
    s = tbc.summarize
    tool = tool or resp(900, content=None, finish="tool_calls", tool_args='{"path": "notes/1.txt"}')
    return tbc.verdict([s(resp(n)) for n in no_budget], [s(r) for r in capped], s(tool), budget)


class PassRuleTest(unittest.TestCase):
    def test_pass(self):
        self.assertEqual(rule([resp(1000), resp(1500)]), (True, "pass"))

    def test_over_budget(self):
        ok, why = rule([resp(1000), resp(1024 + tbc.SLACK + 1)])
        self.assertFalse(ok)
        self.assertIn("over budget", why)

    def test_empty_content(self):
        ok, why = rule([resp(1000), resp(1000, content="  ")])
        self.assertFalse(ok)
        self.assertEqual(why, "empty content")

    def test_length_cut_fails(self):
        ok, why = rule([resp(1000, finish="length"), resp(1000)])
        self.assertFalse(ok)
        self.assertIn("length", why)

    def test_wrong_answer(self):
        ok, why = rule([resp(1000), resp(1000, content="ANSWER: 7")])
        self.assertFalse(ok)
        self.assertEqual(why, "wrong answer")

    def test_no_budget_run_too_short_is_inconclusive(self):
        ok, why = rule([resp(500), resp(600)], no_budget=(900, 1024))
        self.assertFalse(ok)
        self.assertIn("inconclusive", why)

    def test_tool_run_without_parsed_call(self):
        for tool in (resp(900, content="I will read it.", finish="stop"),
                     resp(900, content=None, finish="tool_calls", tool_args='{"path": "no')):
            ok, why = rule([resp(1000), resp(1000)], tool=tool)
            self.assertFalse(ok)
            self.assertIn("tool run", why)

    def test_missing_run_is_not_measured(self):
        s = tbc.summarize
        self.assertEqual(tbc.verdict([s(resp(9000))], [s(resp(1000)), None], s(resp(9, tool_args="{}")), 1024),
                         (False, "not measured"))


class PlanTest(unittest.TestCase):
    def test_28_calls_and_known_answer(self):
        self.assertEqual(len(tbc.plan()), 28)
        self.assertEqual(tbc.unordered_triples(12), 4)  # 1·1·12, 1·2·6, 1·3·4, 2·2·3

    def test_budget_only_when_capped(self):
        self.assertNotIn("reasoning_budget", tbc.request_body(tbc.MODELS[0][0], "plain", None))
        body = tbc.request_body(tbc.MODELS[0][0], "tool", 1024)
        self.assertEqual(body["reasoning_budget"], 1024)
        self.assertEqual(body["tools"][0]["function"]["name"], "read_file")


if __name__ == "__main__":
    unittest.main()
