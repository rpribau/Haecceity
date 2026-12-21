"""Unit tests of eval/verdict_replay.py that need no hae binary:
`python3 -m unittest discover -s eval/tests`."""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import verdict_replay as vr  # noqa: E402


def row(dataset, outcome, evidence, flags=(), end="completed", tool_calls=3):
    return {"dataset": dataset, "outcome": outcome, "end": end, "evidence": evidence,
            "flags": list(flags), "tool_calls": tool_calls}


class ParsingTest(unittest.TestCase):
    def test_result_txt_words_with_quoted_values(self):
        r = vr.parse_result_txt("task=x result=FAIL cause=- end='completed' model=m\n")
        self.assertEqual((r["result"], r["end"], r["cause"]), ("FAIL", "completed", "-"))

    def test_eval_root_is_the_work_dir_named_after_the_task(self):
        text = '{"metadata":{"filepath":"/private/var/T/hae-eval-py-fix-ab_9x/text.py"}}'
        self.assertEqual(vr.eval_root(text, "py-fix"), "/private/var/T/hae-eval-py-fix-ab_9x")
        self.assertIsNone(vr.eval_root(text, "py-feature"))


class FindStreamsTest(unittest.TestCase):
    def test_bench_retry_wins_harbor_copies_are_skipped_and_eval_joins_results_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            for run, result in [("seq", "result=ERROR end='-'"), ("retry", "result=FAIL end='completed'")]:
                task = tmp / run / "t1"
                task.mkdir(parents=True)
                (task / "events.jsonl").write_text("")
                (task / "result.txt").write_text(result)
                copy = tmp / run / "harbor" / "t1" / "trial" / "agent"
                copy.mkdir(parents=True)
                (copy / "events.jsonl").write_text("")
            ev = tmp / "eval" / "r1" / "py-fix"
            ev.mkdir(parents=True)
            (ev / "events.jsonl").write_text("")
            (ev.parent / "results.json").write_text(json.dumps(
                {"results": [{"id": "py-fix", "status": "PASS", "end": "completed", "tool_calls": 4}]}))
            streams = vr.find_streams([tmp / "seq", tmp / "retry", tmp / "eval"])
        self.assertEqual([(s[0], s[2], s[4]["outcome"], s[4]["end"]) for s in streams],
                         [("bench", "t1", "FAIL", "completed"), ("eval", "py-fix", "PASS", "completed")])
        self.assertEqual(streams[1][4]["tool_calls"], 4)


class MetricsTest(unittest.TestCase):
    def test_thresholds_count_only_completed_turns(self):
        rows = ([row("bench", "FAIL", "unchecked")] * 5 + [row("bench", "FAIL", "checked", ["protected_written"])]
                + [row("bench", "FAIL", "unchecked", end="-")] + [row("bench", "PASS", "unchecked")]
                + [row("eval", "FAIL", "failing")] * 20 + [row("eval", "FAIL", "no_change", tool_calls=0)]
                + [row("eval", "PASS", "failing")] * 2 + [row("eval", "PASS", "checked")])
        got = [(value, total, met) for _, _, value, total, met in vr.metrics(rows)]
        self.assertEqual(got, [(6, 6, True), (0, 1, True), (20, 20, True), (2, 3, True)])

    def test_one_failing_benchmark_pass_breaks_the_gate(self):
        rows = [row("bench", "PASS", "failing")]
        self.assertFalse(vr.metrics(rows)[1][4])


if __name__ == "__main__":
    unittest.main()
