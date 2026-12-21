"""Unit tests of eval/ask_user_check.py's pass rule on fixture streams; no API calls."""

import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ask_user_check as auc  # noqa: E402

NO_ANSWER = "The user answered: Nobody can answer in this run. Make the smallest reasonable assumption, state it, and continue."


def stream(*names, prompt_tokens=4200):
    """A `--format json` stream: one step per tool name; `ask_user` gets its request and the --questions answer."""
    lines = []
    for n, name in enumerate(names, 1):
        lines.append({"type": "step_started", "step": n})
        lines.append({"type": "usage_updated", "usage": {"prompt_tokens": prompt_tokens * n, "completion_tokens": 50}})
        lines.append({"type": "tool_call_started", "call": {"id": f"c{n}", "name": name, "arguments": "{}"}})
        out = "ok"
        if name == "ask_user":
            lines.append({"type": "permission_requested", "request": {
                "permission": "ask_user", "metadata": {"question": "¿Qué tipo de página?", "options": ["a", "b"]}}})
            out = NO_ANSWER
        lines.append({"type": "tool_call_finished", "call_id": f"c{n}", "title": name, "output": out,
                      "is_error": False})
    lines.append({"type": "turn_finished", "reason": {"type": "completed"}})
    return [json.dumps(x) for x in lines]


def rule(case, *names, check=None):
    s = auc.summarize(stream(*names))
    return auc.passes(case, s, check), s


class PassRuleTest(unittest.TestCase):
    def test_vague_passes_when_the_question_comes_first(self):
        (ok, why), s = rule("V", "list", "read", "ask_user", "write")
        self.assertEqual((ok, why), (True, "asked first"))
        self.assertEqual(len(s["questions"]), 1)
        self.assertEqual(s["first_prompt_tokens"], 4200)
        self.assertEqual(s["calls"], 4)

    def test_vague_fails_without_a_question_or_after_acting(self):
        self.assertEqual(rule("V", "list", "write")[0], (False, "never asked"))
        self.assertEqual(rule("V", "bash", "ask_user")[0], (False, "write/edit/bash before the question"))
        # A later question does not undo the order of the first one.
        (ok, _), s = rule("V", "ask_user", "write", "ask_user")
        self.assertTrue(ok)
        self.assertEqual(len(s["questions"]), 2)

    def test_precise_passes_without_a_question_and_a_passing_check(self):
        self.assertEqual(rule("C", "read", "edit", "bash", check=True)[0], (True, "did not ask, check passes"))

    def test_precise_fails_on_a_question_or_a_failing_check(self):
        ok, why = rule("C", "read", "ask_user", "edit", check=True)[0]
        self.assertFalse(ok)
        self.assertIn("asked 1x", why)
        ok, why = rule("C", "read", "edit", check=False)[0]
        self.assertFalse(ok)
        self.assertIn("check failed", why)


class PlanTest(unittest.TestCase):
    def test_twelve_runs_within_96_calls(self):
        self.assertEqual(len(auc.plan()), 12)
        self.assertLessEqual(len(auc.plan()) * auc.STEPS, 96)
        self.assertEqual(auc.TASK["check"], "python3 -m unittest -v")

    def test_table_has_a_row_per_model_and_prompt(self):
        row = {"model": auc.MODELS[0][1], "case": "V", "pass": True, "questions": [{}], "steps": 2,
               "first_prompt_tokens": 4200, "check": None, "calls": 2}
        text = auc.table([row, dict(row)])
        self.assertIn("| Lightning | V | pass: asked 1, 2 steps, first prompt 4200 tok;", text)
        self.assertEqual(text.count("\n| "), 7)


if __name__ == "__main__":
    unittest.main()
