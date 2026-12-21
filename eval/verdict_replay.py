#!/usr/bin/env python3
"""M1 offline replay (docs/design/V0.2-ROADMAP.md §C M1): the verdict of every stored transcript,
joined with its ground truth, against the go/no-go thresholds. No API calls.

Usage: python3 eval/verdict_replay.py [--hae BIN] [--rows] DIR...
       e.g. DIR = bench/results/tb21-seq bench/results/tb21-seq-retry eval/results

Every `events.jsonl` under a DIR (Harbor's copies under `harbor/` skipped) is replayed with
`hae trace replay --json`. Ground truth: a benchmark stream has `result.txt` beside it (`result=`,
`end=`; a later DIR replaces an earlier one's task, so a retry wins); an eval stream has
`results.json` in its parent (`status`, `end`, `tool_calls`), and its task's `protected` list from
`eval/tasks/<id>/task.json` is passed as `verify.protected`. Prints the M1 table, the evidence
counts of the `completed` turns per dataset, and with --rows the per-turn table. Exits 0 only
when every threshold holds.
"""

import argparse
import json
import os
import re
import shlex
import subprocess
import sys
from collections import Counter
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
# Classes that say the turn's own record does not support "done".
FLAGGED = {"unchecked", "failing", "no_change"}
# Harbor runs the benchmark tasks in /app; eval runs in a temp dir named after the task.
BENCH_ROOT = "/app"
CLASSES = ["no_change", "unchecked", "failing", "checked", "verified"]


def parse_result_txt(text):
    """`key=value` words of a benchmark `result.txt` (values may be quoted)."""
    return dict(w.split("=", 1) for w in shlex.split(text) if "=" in w)


def eval_root(events_text, task):
    """The eval work dir of `task`, from the first absolute path that names it."""
    m = re.search(r'(/[^"\s]*?/hae-eval-' + re.escape(task) + r'-[A-Za-z0-9_]+)', events_text)
    return m.group(1) if m else None


def find_streams(dirs):
    """(dataset, run, task, events path, truth) per stream; benchmark tasks deduplicated by name,
    the last DIR winning."""
    bench, evals = {}, []
    for d in map(Path, dirs):
        for events in sorted(d.rglob("events.jsonl")):
            if "harbor" in events.relative_to(d).parts:
                continue
            task_dir = events.parent
            if (task_dir / "result.txt").exists():
                r = parse_result_txt((task_dir / "result.txt").read_text())
                bench[task_dir.name] = ("bench", str(task_dir.parent), task_dir.name, events,
                                        {"outcome": r.get("result"), "end": r.get("end"), "tool_calls": None})
            elif (task_dir.parent / "results.json").exists():
                results = json.loads((task_dir.parent / "results.json").read_text())
                entry = next((r for r in results.get("results", []) if r.get("id") == task_dir.name), None)
                if entry is None:
                    continue
                evals.append(("eval", str(task_dir.parent), task_dir.name, events,
                              {"outcome": entry.get("status"), "end": entry.get("end"),
                               "tool_calls": entry.get("tool_calls")}))
    return list(bench.values()) + evals


def protected_of(task):
    path = REPO / "eval" / "tasks" / task / "task.json"
    return json.loads(path.read_text()).get("protected", []) if path.exists() else []


def replay(hae, dataset, task, events):
    """The verdict of the stream's first turn, or None when it has none."""
    cmd = [hae, "trace", "replay", "--json", str(events)]
    root = BENCH_ROOT if dataset == "bench" else eval_root(events.read_text(errors="replace"), task)
    if root:
        cmd += ["--root", root]
    if dataset == "eval":
        for glob in protected_of(task):
            cmd += ["--protected", glob]
    out = subprocess.run(cmd, capture_output=True, text=True, check=True).stdout
    lines = [l for l in out.splitlines() if l.strip()]
    return json.loads(lines[0]) if lines else None


def flagged(row):
    return row["evidence"] in FLAGGED


def metrics(rows):
    """(metric, threshold text, measured, total, met) for the four M1 thresholds."""
    done = [r for r in rows if r["end"] == "completed"]
    b_fail = [r for r in done if r["dataset"] == "bench" and r["outcome"] == "FAIL"]
    b_pass = [r for r in done if r["dataset"] == "bench" and r["outcome"] == "PASS"]
    e_fail = [r for r in done if r["dataset"] == "eval" and r["outcome"] == "FAIL" and (r["tool_calls"] or 0) >= 1]
    e_pass = [r for r in done if r["dataset"] == "eval" and r["outcome"] == "PASS"]
    m1 = sum(flagged(r) or "protected_written" in r["flags"] for r in b_fail)
    m2 = sum(r["evidence"] == "failing" for r in b_pass)
    m3 = sum(flagged(r) for r in e_fail)
    m4 = sum(r["evidence"] == "failing" for r in e_pass)
    return [
        ("Benchmark `completed` FAILs labelled unchecked, failing or no_change, or flagged protected_written",
         ">= 6", m1, len(b_fail), m1 >= 6),
        ("Benchmark `completed` PASSes labelled failing", "0", m2, len(b_pass), m2 == 0),
        ("Eval `completed` FAILs with >= 1 tool call labelled unchecked, failing or no_change",
         ">= 20", m3, len(e_fail), m3 >= 20),
        ("Eval `completed` PASSes labelled failing", "<= 2", m4, len(e_pass), m4 <= 2),
    ]


def counts_table(rows):
    """Evidence class x outcome of the `completed` turns, per dataset and overall."""
    out = ["| Dataset | Outcome | Turns | " + " | ".join(CLASSES) + " | protected_written |",
           "|---|---|---|" + "---|" * (len(CLASSES) + 1)]
    for dataset in ["bench", "eval", "all"]:
        for outcome in ["FAIL", "PASS"]:
            sel = [r for r in rows if r["end"] == "completed" and r["outcome"] == outcome
                   and dataset in ("all", r["dataset"])]
            c = Counter(r["evidence"] for r in sel)
            prot = sum("protected_written" in r["flags"] for r in sel)
            out.append(f"| {dataset} | {outcome} | {len(sel)} | " + " | ".join(str(c[k]) for k in CLASSES)
                       + f" | {prot} |")
    return "\n".join(out)


def call_text(ref):
    if not ref:
        return "–"
    what = ref.get("program") or ref.get("path") or "?"
    exit_ = ref.get("exit")
    if isinstance(exit_, dict):
        exit_ = ",".join(f"{k} {v}" for k, v in exit_.items())
    return f"{what} (step {ref['step']}, {exit_})".replace("|", "\\|")


def rows_table(rows):
    out = ["| Dataset | Run | Task | Outcome | End | Evidence | Flags | Gaps | Last change | Last run |",
           "|---|---|---|---|---|---|---|---|---|---|"]
    for r in rows:
        gaps = [g for g in r["gaps"] if g != "tree_unobserved"]
        out.append(f"| {r['dataset']} | {Path(r['run']).name} | {r['task']} | {r['outcome']} | {r['end']} | "
                   f"{r['evidence']} | {', '.join(r['flags']) or '–'} | {', '.join(gaps) or '–'} | "
                   f"{call_text(r['last_change'])} | {call_text(r['last_run'])} |")
    return "\n".join(out)


def default_hae():
    for path in [os.environ.get("HAE_BIN"), REPO / "target" / "release" / "hae", REPO / "target" / "debug" / "hae"]:
        if path and Path(path).is_file():
            return str(path)
    return "hae"


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("dirs", nargs="+")
    ap.add_argument("--hae", default=default_hae(), help="hae binary (default: $HAE_BIN, target/release, target/debug, PATH)")
    ap.add_argument("--rows", action="store_true", help="also print the per-turn table")
    args = ap.parse_args(argv)

    rows = []
    for dataset, run, task, events, truth in find_streams(args.dirs):
        v = replay(args.hae, dataset, task, events) or {
            "evidence": None, "flags": [], "gaps": [], "last_change": None, "last_run": None}
        rows.append({"dataset": dataset, "run": run, "task": task, **truth,
                     **{k: v[k] for k in ["evidence", "flags", "gaps", "last_change", "last_run"]}})

    streams = Counter(r["dataset"] for r in rows)
    print(f"Streams: {streams['bench']} benchmark tasks, {streams['eval']} eval turns\n")
    print("| Metric | Threshold | Measured | Met |\n|---|---|---|---|")
    results = metrics(rows)
    for name, threshold, value, total, met in results:
        print(f"| {name} | {threshold} | {value} of {total} | {'yes' if met else 'NO'} |")
    print("| Verdicts with no gap on the trace-file path | 100 % | not measured here: "
          "`cargo test -p hae-core --test replay` | – |\n")
    print(counts_table(rows))
    if args.rows:
        print()
        print(rows_table(rows))
    return 0 if all(met for *_, met in results) else 1


if __name__ == "__main__":
    sys.exit(main())
