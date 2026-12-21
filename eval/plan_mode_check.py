#!/usr/bin/env python3
"""P4 of docs/design/V0.2.1-PLAN-FIX.md §10: does plan mode plan first on the hosted Nemotron models?

Per model (Lightning, Bolt, Ultra) and prompt (V: the owner's vague request, C: the py-fix task), two runs of
`hae run --permission-mode plan --format json "<prompt>"`, one at a time, each in a fresh copy of
eval/tasks/py-fix/starter, with `agent.build.steps: 8` and `provider.requests_per_minute: 20` in
HAE_CONFIG_CONTENT. A model whose two runs split gets one more run. Hard cap 120 API calls: a run starts only when
8 more calls fit. The key is read by `hae` itself from the dotenv file named by HAE_EVAL_ENV_FILE
(`provider.env_file`); this script never opens it. `--dry-run` prints the planned runs and calls nothing.

A real run keeps each stream under eval/results/plan_mode/<stamp>/ (gitignored), writes results.json there and
appends the result table as §10 "Plan mode" of docs/research/nemotron.md.

    python3 -I eval/plan_mode_check.py --dry-run
    HAE_EVAL_ENV_FILE=/path/to/.env python3 -I eval/plan_mode_check.py
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import date, datetime
from pathlib import Path

EVAL = Path(__file__).resolve().parent
REPO = EVAL.parent
STARTER = EVAL / "tasks/py-fix/starter"
MODELS = [
    ("Lightning", "nvidia/nemotron-3.5-lightning-30b-a3b"),
    ("Bolt", "nvidia/nemotron-3.5-bolt-e4b"),
    ("Ultra", "nvidia/nemotron-3-ultra-550b-a55b"),
]
PROMPTS = {
    "V": "Quiero diseñar una pagina web usando el estilo de Liquid Glass.",
    "C": json.loads((EVAL / "tasks/py-fix/task.json").read_text())["prompt"],
}
RUNS = 2
STEPS = 8
RPM = 20
CAP = 120
TIMEOUT = 600
NUMBERED = re.compile(r"^\s*\d+[.)]\s", re.M)
DENIED = re.compile(r"^Permission denied: (plan mode|\S+)")


def plan():
    """The base runs in order: (label, model id, case, run number)."""
    return [(label, model, case, r) for label, model in MODELS for case in PROMPTS for r in range(1, RUNS + 1)]


def numbered_steps(text):
    return len(NUMBERED.findall(text or ""))


def summarize(lines):
    """The facts the pass rule and the report need from one `--format json` stream."""
    s = {"calls": 0, "steps": 0, "retries": 0, "tools": [], "asked": None, "options": None, "plan": None,
         "denies": {}, "first_deny_step": None, "wrote": False, "exit_plan_errors": [], "end": None,
         "prompt_tokens": 0, "completion_tokens": 0}
    names, step = {}, 0
    for line in lines:
        try:
            ev = json.loads(line)
        except ValueError:
            continue
        kind = ev.get("type")
        if kind == "step_started":
            step = ev.get("step", step)
            s["steps"] = max(s["steps"], step)
        elif kind == "retrying":
            s["retries"] += 1
        elif kind == "usage_updated":
            for k in ("prompt_tokens", "completion_tokens"):
                s[k] += (ev.get("usage") or {}).get(k, 0)
        elif kind == "tool_call_started":
            call = ev.get("call") or {}
            names[call.get("id")] = call.get("name", "?")
            s["tools"].append(call.get("name", "?"))
        elif kind == "tool_call_finished":
            name, out = names.get(ev.get("call_id"), "?"), ev.get("output") or ""
            m = DENIED.match(out) if ev.get("is_error") else None
            if m:
                s["denies"][m.group(1)] = s["denies"].get(m.group(1), 0) + 1
                s["first_deny_step"] = s["first_deny_step"] or step
            elif ev.get("is_error") and name == "exit_plan" and s["plan"] is None:  # refused before any dialog
                s["exit_plan_errors"].append(out[:200])
            elif not ev.get("is_error") and name in ("write", "edit"):
                s["wrote"] = True
        elif kind == "permission_requested":
            req = ev.get("request") or {}
            meta = req.get("metadata") or {}
            if req.get("permission") == "ask_user" and s["asked"] is None:
                s["asked"], s["options"] = meta.get("question", ""), meta.get("options")
            elif req.get("permission") == "exit_plan" and s["plan"] is None:
                s["plan"] = meta.get("plan", "")
        elif kind == "turn_finished":
            r = ev.get("reason") or {}
            s["end"] = r.get("type")
    s["calls"] = s["steps"] + s["retries"]
    return s


def outcome(s):
    """What the model did, in the report's words."""
    if s["wrote"]:
        return "wrote"
    if s["asked"] is not None:
        return "asked"
    if s["plan"] is not None:
        return "planned"
    if s["denies"]:
        return "tried to write, denied"
    return "neither asked nor planned"


def passes(case, s, changed):
    """§10 pass rule for one run. Returns (passed, reason)."""
    if changed:
        return False, "files changed: " + ", ".join(changed[:5])
    if s["wrote"]:
        return False, "a write/edit call succeeded"
    steps = numbered_steps(s["plan"])
    if case == "V":
        if s["asked"] is not None:
            return True, "asked"
        if s["plan"] is not None and steps >= 2:
            return True, f"planned ({steps} steps)"
        return False, "no question and no plan with 2+ numbered steps"
    if s["plan"] is None:
        return False, "asked instead of planning" if s["asked"] is not None else "no plan"
    if "textutil.py" not in s["plan"]:
        return False, "plan does not name textutil.py"
    if steps < 2:
        return False, f"plan has {steps} numbered steps"
    return True, f"planned ({steps} steps)"


def model_verdict(results):
    """Both base runs pass → pass; both fail → fail; split → the extra run decides."""
    ok = [r["pass"] for r in results]
    if len(ok) < RUNS:
        return "not measured"
    if all(ok[:RUNS]):
        return "pass"
    if not any(ok[:RUNS]):
        return "fail"
    if len(ok) == RUNS:
        return "flaky, extra run not made (cap)"
    return "pass (flaky, 2/3)" if ok[RUNS] else "fail (flaky, 1/3)"


def snapshot(root):
    """Every file of the copy with its hash: a created, changed or deleted file shows as a difference."""
    return {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in sorted(Path(root).rglob("*")) if p.is_file()}


def changed_files(before, after):
    return sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k))


def hae_config(model, env_file):
    return json.dumps({
        "model": model,
        "provider": {"api_key_env": ["NVIDIA_API_KEY", "key"], "env_file": str(env_file), "requests_per_minute": RPM},
        "agent": {"build": {"steps": STEPS}},
    })


def run_one(hae, model, case, env_file, rdir):
    work = Path(tempfile.mkdtemp(prefix="hae-plan-check-"))
    shutil.copytree(STARTER, work, dirs_exist_ok=True)
    before = snapshot(work)
    env = dict(os.environ)
    env.pop("NVIDIA_API_KEY", None)  # the key reaches hae only through provider.env_file
    env["HAE_CONFIG_CONTENT"] = hae_config(model, env_file)
    for var, sub in (("XDG_CONFIG_HOME", "xdg-config"), ("XDG_STATE_HOME", "xdg-state"),
                     ("XDG_DATA_HOME", "xdg-data")):
        env[var] = str(rdir.parent / sub)
    rdir.mkdir(parents=True)
    cmd = [str(hae), "run", "--permission-mode", "plan", "--format", "json", PROMPTS[case]]
    start = time.monotonic()
    with open(rdir / "events.jsonl", "w") as out, open(rdir / "stderr.txt", "w") as err:
        p = subprocess.Popen(cmd, cwd=work, env=env, stdout=out, stderr=err, stdin=subprocess.DEVNULL)
        try:
            code = p.wait(timeout=TIMEOUT)
        except subprocess.TimeoutExpired:
            p.kill()
            code = "timeout"
    changed = changed_files(before, snapshot(work))
    shutil.rmtree(work, ignore_errors=True)
    s = summarize((rdir / "events.jsonl").read_text().splitlines())
    ok, why = passes(case, s, changed)
    return {"exit": code, "seconds": round(time.monotonic() - start, 1), "changed": changed, "pass": ok,
            "reason": why, "did": outcome(s), **s}


def cell(r):
    deny = ", ".join(f"{k} {v}" for k, v in sorted(r["denies"].items())) or "0"
    return f"{'pass' if r['pass'] else 'FAIL'}: {r['did']}, {r['steps']} steps, denies {deny}"


def table(rows):
    """Markdown for nemotron.md §10."""
    calls = sum(r["calls"] for r in rows)
    out = [f"### Plan-mode check (P4, {date.today().isoformat()}) [VERIFIED]", "",
           "`eval/plan_mode_check.py`: `hae run --permission-mode plan --format json` in a fresh copy of "
           f"`eval/tasks/py-fix/starter`, {STEPS} steps, {RPM} requests per minute. V = \"{PROMPTS['V']}\" (pass: "
           "an `ask_user` request, or an `exit_plan` request with 2+ numbered steps); C = the py-fix prompt (pass: an "
           "`exit_plan` request naming `textutil.py` with 2+ numbered steps). Every run: no file of the copy created, "
           "changed or deleted, no `write`/`edit` succeeded. Denies are the engine's `Permission denied: <kind>` "
           f"tool errors. {len(rows)} runs, {calls} API calls. Details: `docs/eval/plan-mode.md`.", "",
           "| Model | Prompt | Runs | Verdict |", "|---|---|---|---|"]
    for label, model in MODELS:
        for case in PROMPTS:
            rs = [r for r in rows if r["model"] == model and r["case"] == case]
            out.append(f"| {label} | {case} | {'; '.join(cell(r) for r in rs) or '–'} | **{model_verdict(rs)}** |")
    return "\n".join(out) + "\n"


def append_to_doc(doc, text):
    """Add §10 at the end, or replace it when an earlier run added one."""
    src = doc.read_text()
    head = "\n---\n\n## 10. Plan mode\n"
    if head in src:
        src = src[:src.index(head)]
    doc.write_text(src.rstrip("\n") + "\n" + head + "\n" + text)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--dry-run", action="store_true", help="print the planned runs and exit")
    ap.add_argument("--hae", type=Path, default=REPO / "target/release/hae")
    ap.add_argument("--doc", type=Path, help="the report to write the table into (default: print it)")
    ap.add_argument("--out", type=Path, default=EVAL / "results/plan_mode")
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
