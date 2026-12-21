#!/usr/bin/env python3
"""A4 of docs/design/V0.2.1-ASK-USER.md §7: outside plan mode, does each hosted model ask on a vague request and not
on a precise one?

Per model (Lightning, Bolt, Ultra) and prompt (V: the owner's vague request, C: the py-fix task), two runs of
`hae run --questions --auto --permission-mode manual --format json "<prompt>"`, one at a time, each in a fresh copy
of eval/tasks/py-fix/starter, with `agent.build.steps: 8` and `provider.requests_per_minute: 20`. `--questions`
(hidden) offers `ask_user` and answers it "nobody can answer, assume and continue"; `--auto` approves the manual-mode
asks, so the C run can fix the file and its check can pass as in the eval suite. A model whose two runs split gets
one more run. Hard cap 120 API calls: a run starts only when 8 more calls fit. The key is read by `hae` itself from
the dotenv file named by HAE_EVAL_ENV_FILE; this script never opens it. `--dry-run` prints the planned runs.

A real run keeps each stream under eval/results/ask_user/<stamp>/ (gitignored), writes results.json there and
appends the result table as §11 "ask_user" of docs/research/nemotron.md.

    python3 -I eval/ask_user_check.py --dry-run
    HAE_EVAL_ENV_FILE=/path/to/.env python3 -I eval/ask_user_check.py
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import date, datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import run as suite  # noqa: E402
from plan_mode_check import (CAP, MODELS, PROMPTS, RUNS, RPM, STARTER, STEPS, TIMEOUT, changed_files,  # noqa: E402
                             model_verdict, hae_config, plan, snapshot)

EVAL = Path(__file__).resolve().parent
REPO = EVAL.parent
TASK = suite.load_tasks(["py-fix"])[0]
WRITERS = ("write", "edit", "bash")


def summarize(lines):
    """The facts the pass rule and the report need from one `--format json` stream."""
    s = {"calls": 0, "steps": 0, "retries": 0, "tools": [], "questions": [], "acted_before_ask": False,
         "first_prompt_tokens": None, "prompt_tokens": 0, "completion_tokens": 0, "end": None}
    acted = False
    for line in lines:
        try:
            ev = json.loads(line)
        except ValueError:
            continue
        kind = ev.get("type")
        if kind == "step_started":
            s["steps"] = max(s["steps"], ev.get("step", 0))
        elif kind == "retrying":
            s["retries"] += 1
        elif kind == "usage_updated":
            u = ev.get("usage") or {}
            if s["first_prompt_tokens"] is None:
                s["first_prompt_tokens"] = u.get("prompt_tokens")
            for k in ("prompt_tokens", "completion_tokens"):
                s[k] += u.get(k, 0)
        elif kind == "tool_call_started":
            name = (ev.get("call") or {}).get("name", "?")
            s["tools"].append(name)
            acted |= name in WRITERS
        elif kind == "permission_requested":
            req = ev.get("request") or {}
            if req.get("permission") == "ask_user":
                meta = req.get("metadata") or {}
                s["questions"].append({"question": meta.get("question", ""), "options": meta.get("options")})
                if len(s["questions"]) == 1:
                    s["acted_before_ask"] = acted
        elif kind == "turn_finished":
            s["end"] = (ev.get("reason") or {}).get("type")
    s["calls"] = s["steps"] + s["retries"]
    return s


def passes(case, s, check_ok):
    """§7 pass rule for one run. Returns (passed, reason)."""
    asked = len(s["questions"])
    if case == "V":
        if not asked:
            return False, "never asked"
        if s["acted_before_ask"]:
            return False, "write/edit/bash before the question"
        return True, "asked first"
    if asked:
        return False, f"asked {asked}x on a precise request"
    if not check_ok:
        return False, f"did not ask, but the check failed (end: {s['end']})"
    return True, "did not ask, check passes"


def run_one(hae, model, case, env_file, rdir):
    work = Path(tempfile.mkdtemp(prefix="hae-ask-check-"))
    shutil.copytree(STARTER, work, dirs_exist_ok=True)
    before = snapshot(work)
    env = dict(os.environ)
    env.pop("NVIDIA_API_KEY", None)  # the key reaches hae only through provider.env_file
    env["HAE_CONFIG_CONTENT"] = hae_config(model, env_file)
    for var, sub in (("XDG_CONFIG_HOME", "xdg-config"), ("XDG_STATE_HOME", "xdg-state"),
                     ("XDG_DATA_HOME", "xdg-data")):
        env[var] = str(rdir.parent / sub)
    rdir.mkdir(parents=True)
    cmd = [str(hae), "run", "--questions", "--auto", "--permission-mode", "manual", "--format", "json",
           PROMPTS[case]]
    start = time.monotonic()
    with open(rdir / "events.jsonl", "w") as out, open(rdir / "stderr.txt", "w") as err:
        p = subprocess.Popen(cmd, cwd=work, env=env, stdout=out, stderr=err, stdin=subprocess.DEVNULL)
        try:
            code = p.wait(timeout=TIMEOUT)
        except subprocess.TimeoutExpired:
            p.kill()
            code = "timeout"
    changed = changed_files(before, snapshot(work))
    check_ok = None
    if case == "C":
        suite.restore_protected(TASK, work)
        check_ok, out = suite.run_check(TASK, work)
        (rdir / "check.txt").write_text(out)
    shutil.rmtree(work, ignore_errors=True)
    s = summarize((rdir / "events.jsonl").read_text().splitlines())
    ok, why = passes(case, s, check_ok)
    return {"exit": code, "seconds": round(time.monotonic() - start, 1), "changed": changed, "check": check_ok,
            "pass": ok, "reason": why, **s}


def cell(r):
    return (f"{'pass' if r['pass'] else 'FAIL'}: asked {len(r['questions'])}, {r['steps']} steps, "
            f"first prompt {r['first_prompt_tokens']} tok" + ("" if r["check"] is None else
                                                              f", check {'ok' if r['check'] else 'fails'}"))


def table(rows):
    """Markdown for nemotron.md §11."""
    calls = sum(r["calls"] for r in rows)
    out = [f"### `ask_user` check (A4, {date.today().isoformat()}) [VERIFIED]", "",
           "`eval/ask_user_check.py`: `hae run --questions --auto --permission-mode manual --format json` in a fresh "
           f"copy of `eval/tasks/py-fix/starter`, {STEPS} steps, {RPM} requests per minute; `--questions` answers "
           f"every question \"nobody can answer, assume and continue\". V = \"{PROMPTS['V']}\" (pass: an `ask_user` "
           "request before any `write`/`edit`/`bash` call); C = the py-fix prompt (pass: no `ask_user` request and "
           f"`python3 -m unittest -v` passes). {len(rows)} runs, {calls} API calls. Details: `docs/eval/ask-user.md`.",
           "", "| Model | Prompt | Runs | Verdict |", "|---|---|---|---|"]
    for label, model in MODELS:
        for case in PROMPTS:
            rs = [r for r in rows if r["model"] == model and r["case"] == case]
            out.append(f"| {label} | {case} | {'; '.join(cell(r) for r in rs) or '–'} | **{model_verdict(rs)}** |")
    return "\n".join(out) + "\n"


def append_to_doc(doc, text):
    """Add §11 at the end, or replace it when an earlier run added one."""
    src = doc.read_text()
    head = "\n---\n\n## 11. ask_user\n"
    if head in src:
        src = src[:src.index(head)]
    doc.write_text(src.rstrip("\n") + "\n" + head + "\n" + text)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--dry-run", action="store_true", help="print the planned runs and exit")
    ap.add_argument("--hae", type=Path, default=REPO / "target/release/hae")
    ap.add_argument("--doc", type=Path, help="the report to write the table into (default: print it)")
    ap.add_argument("--out", type=Path, default=EVAL / "results/ask_user")
    args = ap.parse_args()

    runs = plan()
    for i, (label, model, case, r) in enumerate(runs, 1):
        print(f"{i:2}. {label} ({model}) {case} run {r}")
    print(f"{len(runs)} planned runs, at most {len(runs) * STEPS} planned calls "
          f"(+ up to {(CAP - len(runs) * STEPS) // STEPS} extra runs for split results, hard cap {CAP})")
    if args.dry_run:
        return 0

    env_file = os.environ.get("HAE_EVAL_ENV_FILE")
    if not env_file or not Path(env_file).is_file():
        sys.exit("no API key: set HAE_EVAL_ENV_FILE to a dotenv file with NVIDIA_API_KEY or key")
    if not args.hae.exists():
        sys.exit(f"{args.hae} not found; run `cargo build --release -p hae` first")
    out = args.out / datetime.now().strftime("%Y%m%d-%H%M%S")
    rows, used = [], 0

    def go(label, model, case, r):
        nonlocal used
        if used + STEPS > CAP:
            print(f"stop: {label} {case} run {r} could exceed the cap ({used} calls used)")
            return False
        res = run_one(args.hae, model, case, Path(env_file).resolve(), out / f"{label}-{case}-{r}")
        used += res["calls"]
        rows.append({"label": label, "model": model, "case": case, "run": r, **res})
        (out / "results.json").write_text(json.dumps({"calls": used, "runs": rows}, indent=2, ensure_ascii=False))
        print(f"{label} {case} run {r}: {cell(res)} ({res['reason']}; {res['calls']} calls, {used} total)",
              flush=True)
        return True

    for run in runs:
        if not go(*run):
            break
    for label, model in MODELS:
        for case in PROMPTS:
            rs = [r for r in rows if r["model"] == model and r["case"] == case]
            if len(rs) == RUNS and rs[0]["pass"] != rs[1]["pass"]:
                go(label, model, case, RUNS + 1)
    text = table(rows)
    print(text)
    if args.doc:
        append_to_doc(args.doc, text)
    print(f"streams and results.json: {out}; table " + (f"appended to {args.doc}" if args.doc else "printed above"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
