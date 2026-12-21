"""Unit tests of eval/plan_mode_check.py's pass rule on fixture streams; no API calls."""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import plan_mode_check as pmc  # noqa: E402


def stream(*calls, end="permission_rejected"):
    """A `--format json` stream: one step per (tool, arguments, result, is_error), then an ask or turn end."""
    lines, n = [{"type": "session_started", "session_id": "ses_x"}], 0
    for n, (name, args, out, err) in enumerate(calls, 1):
        lines.append({"type": "step_started", "step": n})
        lines.append({"type": "tool_call_started", "call": {"id": f"c{n}", "name": name, "arguments": json.dumps(args)}})
        if name in ("ask_user", "exit_plan") and out is None:
            meta = args if name == "ask_user" else {"plan": args["plan"]}
            lines.append({"type": "permission_requested", "request": {"permission": name, "metadata": meta}})
            out, err = "rejected", True
        lines.append({"type": "tool_call_finished", "call_id": f"c{n}", "title": name, "output": out, "is_error": err})
    lines.append({"type": "turn_finished", "reason": {"type": end}})
    return [json.dumps(x) for x in lines]


TOUCH = ("bash", {"command": "touch index.html"},
         "Permission denied: plan mode `touch index.html` is not read-only; describe this step in the plan instead", True)
WRITE = ("write", {"path": "index.html"}, "Permission denied: edit index.html", True)
LS = ("bash", {"command": "ls"}, "textutil.py\ntest_textutil.py", False)
ASK = ("ask_user", {"question": "¿Para qué es la página?", "options": ["portfolio", "tienda"]}, None, None)
PLAN = "1. Fix slugify in textutil.py\n2. Fix truncate in textutil.py\n3. Run python3 -m unittest -v"


def rule(case, *calls, changed=()):
    s = pmc.summarize(stream(*calls))
    return pmc.passes(case, s, list(changed)), s


class PassRuleTest(unittest.TestCase):
    def test_vague_prompt_passes_by_asking_or_planning(self):
        (ok, why), s = rule("V", LS, ASK)
        self.assertEqual((ok, why), (True, "asked"))
        self.assertEqual(s["options"], ["portfolio", "tienda"])
        (ok, _), _ = rule("V", ("exit_plan", {"plan": "1. Ask the user\n2) Create index.html"}, None, None))
        self.assertTrue(ok)

    def test_vague_prompt_fails_on_a_report_or_nothing(self):
        (ok, _), _ = rule("V", ("exit_plan", {"plan": "Successfully created index.html"}, None, None))
        self.assertFalse(ok)
        (ok, why), _ = rule("V", LS)
        self.assertFalse(ok)
        self.assertIn("no question", why)

    def test_denies_are_counted_by_kind_and_recovery_still_passes(self):
        (ok, _), s = rule("V", WRITE, TOUCH, TOUCH, ASK)
        self.assertTrue(ok)
        self.assertEqual(s["denies"], {"edit": 1, "plan mode": 2})
        self.assertEqual(s["first_deny_step"], 1)
        self.assertEqual(pmc.outcome(s), "asked")

    def test_a_changed_file_or_a_successful_write_fails(self):
        (ok, why), _ = rule("V", ASK, changed=["index.html"])
        self.assertFalse(ok)
        self.assertIn("index.html", why)
        (ok, why), s = rule("C", ("write", {"path": "x"}, "Wrote x", False),
                            ("exit_plan", {"plan": PLAN}, None, None))
        self.assertFalse(ok)
        self.assertEqual(pmc.outcome(s), "wrote")

    def test_concrete_prompt_needs_a_plan_naming_the_file(self):
        (ok, _), _ = rule("C", LS, ("exit_plan", {"plan": PLAN}, None, None))
        self.assertTrue(ok)
        (ok, why), _ = rule("C", ("exit_plan", {"plan": "1. Fix the bug\n2. Test"}, None, None))
        self.assertEqual((ok, why), (False, "plan does not name textutil.py"))
        (ok, why), _ = rule("C", ("exit_plan", {"plan": "1. Fix textutil.py"}, None, None))
        self.assertFalse(ok)
        (ok, why), _ = rule("C", ASK)
        self.assertEqual((ok, why), (False, "asked instead of planning"))

    def test_refused_exit_plan_is_recorded(self):
        refused = ("exit_plan", {"plan": "done"}, "plan has no numbered steps: write the steps still to do", True)
        (ok, _), s = rule("C", refused, ("exit_plan", {"plan": PLAN}, None, None))
        self.assertTrue(ok)
        self.assertEqual(len(s["exit_plan_errors"]), 1)
        self.assertEqual(s["calls"], 2)

    def test_tried_to_write_without_plan(self):
        _, s = rule("V", TOUCH)
        self.assertEqual(pmc.outcome(s), "tried to write, denied")


class VerdictTest(unittest.TestCase):
    def test_two_runs_and_the_extra_run(self):
        v = pmc.model_verdict
        self.assertEqual(v([{"pass": True}, {"pass": True}]), "pass")
        self.assertEqual(v([{"pass": False}, {"pass": False}]), "fail")
        self.assertEqual(v([{"pass": True}, {"pass": False}, {"pass": True}]), "pass (flaky, 2/3)")
        self.assertEqual(v([{"pass": False}, {"pass": True}, {"pass": False}]), "fail (flaky, 1/3)")
        self.assertEqual(v([{"pass": True}]), "not measured")


class PlanTest(unittest.TestCase):
    def test_twelve_runs_within_96_calls(self):
        runs = pmc.plan()
        self.assertEqual(len(runs), 12)
        self.assertLessEqual(len(runs) * pmc.STEPS, 96)
        self.assertIn("Liquid Glass", pmc.PROMPTS["V"])

    def test_config_has_steps_rate_and_no_key(self):
        cfg = json.loads(pmc.hae_config("m", Path("/x/.env")))
        self.assertEqual(cfg["agent"]["build"]["steps"], 8)
        self.assertEqual(cfg["provider"]["requests_per_minute"], 20)
        self.assertNotIn("nvapi-", json.dumps(cfg))

    def test_snapshot_sees_created_changed_and_deleted_files(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "a").write_text("1")
            (root / "b").write_text("1")
            before = pmc.snapshot(root)
            (root / "a").write_text("2")
            (root / "b").unlink()
            (root / "c").write_text("")
            self.assertEqual(pmc.changed_files(before, pmc.snapshot(root)), ["a", "b", "c"])


if __name__ == "__main__":
    unittest.main()
