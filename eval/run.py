#!/usr/bin/env python3
"""Haecceity eval runner: runs `hae run --format json --auto` on each task in a temp dir.

Usage: eval/run.sh [options] [TASK ...]      (TASK = directory name under eval/tasks, e.g. py-fix)

Each task dir has task.json (language, kind, title, requires, protected, prompt, check, and
optionally tier, steps, timeout: per-task overrides of --steps/--timeout; config: hae settings the task needs), a
starter/ project, a solution/ overlay, and optionally hidden/: tests the agent never sees, copied in
just before the check. For every task the runner copies starter/ to a fresh
temp dir, runs hae there with a step cap and a wall-clock timeout, restores the `protected`
files (so editing the tests cannot make a task pass), adds hidden/, runs `check`, and records the result.
Results go to eval/results/<run-id>/ (gitignored): <task>/events.jsonl, stderr.txt, check.txt,
diff.txt, trace.jsonl (a copy of the session's evidence trace, when hae wrote one), plus results.json and results.md
for the whole run.

Tasks with "tier": "hard" (the hard-* tasks) run only when named or with --tier hard|all, so a
plain run is the same 12-task base suite as earlier reports. Tasks with "tier": "explore" (the explore-* tasks: searches
with the built-in `explore` subagent offered by their `config`) run only when named or with --tier explore|all.

--config FILE (JSON) is deep-merged into the HAE_CONFIG_CONTENT the runner builds (hooks, LSP, permissions), over the
task's own `config`: eval/fixtures/subagents/off.json runs the explore tasks without the subagent;
--overlay DIR is copied into each work dir before the run (project skills and agents, e.g.
eval/fixtures/extensions/irrelevant-skills or a task's extensions/) and left out of diff.txt. Each run gets its own
XDG_CONFIG_HOME, XDG_STATE_HOME and XDG_DATA_HOME under the results dir, so the user's config, failure ledger, sessions
and traces are untouched.
Besides steps, tool calls and tokens, results count `skill` and `task` calls, tool calls of subagents (inside
`subagent` events), `hook` reminders and LSP diagnostic blocks in tool results. Of subagents they also count `children`
(child sessions that ran), `child_tokens` (prompt + completion of their requests), `needs_input` (children that came back
with a question), `cap_refusals` (`task` calls refused by a limit of the turn) and list `child_runs` (one row per child).
`cached_tokens` and `child_cached_tokens` are the prompt tokens the provider reported as read from its cache; 0 also when
it reports nothing.

--check-visible passes each task's visible check (task.json `visible_check`, else `check`; never hidden/) to hae as
`verify.command`, so the harness runs it at turn end and the verdict is `verified` or `failing` (v0.2 M2), and the
task's `protected` list as `verify.protected`, so a turn that edits one is flagged `protected_written` (T41).

--provider P sends `P/<model>` as the model reference (hae's `provider/model`; the key settings stay the
top-level `provider` block, i.e. NVIDIA's). --max-calls N starts a task only while the API calls used so far (steps plus
retries of the finished runs) plus that task's step cap stay within N, so a run never exceeds a call budget.

--verify runs no model: it checks that each starter fails its check and starter+solution passes
(both with hidden/ added).
"""

import argparse
import datetime as dt
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

EVAL = Path(__file__).resolve().parent
REPO = EVAL.parent
TASKS = EVAL / "tasks"
DEFAULT_ENV_FILE = REPO.parent / ".env"
# Build outputs left by checks; excluded from diffs.
BUILD_JUNK = ["target", "bin", "obj", "__pycache__", "*.o", "test_stats", "test_strutil", "test_ring", "test_matrix",
              "run_tests", "run_hidden", "test_config", "Cargo.lock"]
# A `task` call, or one item of a batch, that a limit of the turn refused (crates/hae-core/src/task.rs).
CAP_REFUSAL = re.compile(r"^task: .*\(the limit\)\. Do the rest yourself\.$", re.M)


def load_tasks(names, tier="base"):
    tasks = []
    for d in sorted(TASKS.iterdir()):
        if (d / "task.json").exists() and (not names or d.name in names):
            t = json.loads((d / "task.json").read_text())
            t["id"], t["dir"] = d.name, d
            if names or tier == "all" or t.get("tier", "base") == tier:
                tasks.append(t)
    missing = set(names) - {t["id"] for t in tasks}
    if missing:
        sys.exit(f"unknown task(s): {', '.join(sorted(missing))}")
    return tasks


def env_with_path():
    env = dict(os.environ)
    env["PATH"] = f"{Path.home() / '.cargo/bin'}:{env.get('PATH', '')}"
    return env


def missing_tools(task):
    path = env_with_path()["PATH"]
    return [t for t in task["requires"] if shutil.which(t, path=path) is None]


def run_check(task, workdir, timeout=300):
    try:
        p = subprocess.run(task["check"], shell=True, cwd=workdir, env=env_with_path(),
                           capture_output=True, text=True, timeout=timeout)
        return p.returncode == 0, p.stdout + p.stderr
    except subprocess.TimeoutExpired as e:
        return False, f"check timed out after {timeout}s\n{e.stdout or ''}{e.stderr or ''}"


def restore_protected(task, workdir):
    # shutil.copy (not copy2) gives a fresh mtime so cargo/make rebuild against the restored file.
    for rel in task.get("protected", []):
        shutil.copy(task["dir"] / "starter" / rel, Path(workdir) / rel)


def add_hidden(task, workdir):
    if (task["dir"] / "hidden").is_dir():
        shutil.copytree(task["dir"] / "hidden", workdir, dirs_exist_ok=True, copy_function=shutil.copy)


def hidden_names(task):
    return [p.name for p in (task["dir"] / "hidden").rglob("*") if p.is_file()]


def summarize_events(lines):
    s = {"steps": 0, "tool_calls": 0, "tool_errors": 0, "prompt_tokens": 0, "completion_tokens": 0,
         "reasoning_tokens": 0, "retries": 0, "errors": [], "end": None, "tools": {},
         "skill_calls": 0, "task_calls": 0, "subagent_tool_calls": 0, "hook_reminders": 0, "diagnostic_blocks": 0,
         "verdict": None, "session": None, "reminders": {}, "trust_pending": 0,
         "children": 0, "child_tokens": 0, "cached_tokens": 0, "child_cached_tokens": 0, "needs_input": 0,
         "cap_refusals": 0, "child_runs": []}
    child_sessions, task_calls = set(), set()
    for line in lines:
        try:
            ev = json.loads(line)
        except json.JSONDecodeError:
            continue
        kind = ev.get("type")
        if kind == "subagent":
            # A child session's events: its tool calls, tokens, diagnostics and hook reminders are counted apart.
            child_sessions.add(ev.get("session_id"))
            ev = ev.get("event", {})
            if ev.get("type") == "tool_call_started":
                s["subagent_tool_calls"] += 1
            elif ev.get("type") == "tool_call_finished":
                s["diagnostic_blocks"] += ev.get("output", "").count("</diagnostics>")
            elif ev.get("type") == "reminder" and ev.get("kind") == "hook":
                s["hook_reminders"] += 1
            elif ev.get("type") == "usage_updated":
                s["child_tokens"] += ev["usage"].get("prompt_tokens", 0) + ev["usage"].get("completion_tokens", 0)
                s["child_cached_tokens"] += ev["usage"].get("cached_tokens", 0)
            continue
        if kind == "session_started":
            s["session"] = ev.get("session_id")
        elif kind == "reminder":
            s["reminders"][ev.get("kind")] = s["reminders"].get(ev.get("kind"), 0) + 1
        if kind == "step_started":
            s["steps"] = max(s["steps"], ev.get("step", 0))
        elif kind == "tool_call_started":
            s["tool_calls"] += 1
            name = ev["call"].get("name", "?")
            s["tools"][name] = s["tools"].get(name, 0) + 1
            if name in ("skill", "task"):
                s[f"{name}_calls"] += 1
            if name == "task":
                task_calls.add(ev["call"].get("id"))
        elif kind == "tool_call_finished":
            s["tool_errors"] += bool(ev.get("is_error"))
            s["diagnostic_blocks"] += ev.get("output", "").count("</diagnostics>")
            if ev.get("call_id") in task_calls:
                s["cap_refusals"] += len(CAP_REFUSAL.findall(ev.get("output", "")))
                s["child_runs"] += [child_run(c) for c in (ev.get("metadata") or {}).get("children", [])]
        elif kind == "reminder" and ev.get("kind") == "hook":
            s["hook_reminders"] += 1
        elif kind == "usage_updated":
            for k in ("prompt_tokens", "completion_tokens", "reasoning_tokens", "cached_tokens"):
                s[k] += ev["usage"].get(k, 0)
        elif kind == "retrying":
            s["retries"] += 1
        elif kind == "error":
            s["errors"].append(ev.get("message", ""))
        elif kind == "trust_pending":       # protocol 5: a project item that did not run
            s["trust_pending"] += 1
        elif kind == "turn_verdict":        # protocol 4: the evidence class of the turn
            s["verdict"] = (ev.get("verdict") or {}).get("evidence")
        elif kind == "turn_finished":
            r = ev.get("reason", {})
            s["end"] = r.get("type") + (f": {r['message']}" if r.get("message") else "")
    s["children"] = len(child_sessions)
    s["needs_input"] = sum(c["status"] == "needs_input" for c in s["child_runs"])
    return s


def child_run(c):
    """One row of `child_runs`, from a `task` call's `metadata.children` record."""
    usage = c.get("usage") or {}
    return {"agent": c.get("agent"), "status": c.get("status"), "by": c.get("by"), "steps": c.get("steps", 0),
            "calls": len(c.get("calls", [])) + c.get("more_calls", 0), "seconds": c.get("seconds", 0),
            "tokens": usage.get("prompt_tokens", 0) + usage.get("completion_tokens", 0),
            "cached": usage.get("cached_tokens", 0)}


def deep_merge(base, extra):
    """`extra` over `base`: objects merge key by key, anything else replaces."""
    out = dict(base)
    for k, v in extra.items():
        out[k] = deep_merge(out[k], v) if isinstance(v, dict) and isinstance(out.get(k), dict) else v
    return out


def model_ref(args):
    provider = getattr(args, "provider", None)
    return f"{provider}/{args.model}" if provider else args.model


def hae_config(args, steps, task=None):
    config = {
        "model": model_ref(args),
        "provider": {"api_key_env": ["NVIDIA_API_KEY", "key"], "env_file": str(args.env_file)},
        "agent": {"build": {"steps": steps}},
    }
    config = deep_merge(config, (task or {}).get("config", {}))
    if args.config:
        config = deep_merge(config, json.loads(args.config.read_text()))
    if getattr(args, "check_visible", False) and task:
        verify = {"command": task.get("visible_check", task["check"])}
        if task.get("protected"):
            verify["protected"] = task["protected"]
        config = deep_merge(config, {"verify": verify})
    return json.dumps(config)


def trace_file(env, session):
    """Where hae wrote the session's trace: `<data_dir>/traces/<session>.jsonl` (hae_config::data_dir)."""
    xdg = env.get("XDG_DATA_HOME")
    base = Path(xdg) if xdg and Path(xdg).is_absolute() else Path.home() / ".local/share"
    return base / "hae" / "traces" / f"{session}.jsonl"


def run_task(task, args, outdir):
    res = {"id": task["id"], "language": task["language"], "kind": task["kind"], "title": task["title"]}
    missing = missing_tools(task)
    if missing:
        return {**res, "status": "SKIPPED", "note": f"missing toolchain: {', '.join(missing)}"}
    tdir = outdir / task["id"]
    tdir.mkdir(parents=True)
    work = Path(tempfile.mkdtemp(prefix=f"hae-eval-{task['id']}-"))
    shutil.copytree(task["dir"] / "starter", work, dirs_exist_ok=True)
    if args.overlay:
        shutil.copytree(args.overlay, work, dirs_exist_ok=True)
    env = env_with_path()
    steps, timeout = task.get("steps", args.steps), task.get("timeout", args.timeout)
    env["HAE_CONFIG_CONTENT"] = hae_config(args, steps, task)
    # Isolate from the user's global config, failure ledger, sessions and traces.
    env["XDG_CONFIG_HOME"] = str(outdir / "xdg-config")
    env["XDG_STATE_HOME"] = str(outdir / "xdg-state")
    env["XDG_DATA_HOME"] = str(outdir / "xdg-data")
    cmd = [str(args.hae), "run", "--format", "json", "--auto", task["prompt"]]
    start = time.monotonic()
    timed_out = False
    with open(tdir / "events.jsonl", "w") as out, open(tdir / "stderr.txt", "w") as err:
        p = subprocess.Popen(cmd, cwd=work, env=env, stdout=out, stderr=err, stdin=subprocess.DEVNULL)
        try:
            exit_code = p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            p.kill()
            exit_code = p.wait()
            timed_out = True
    wall = time.monotonic() - start
    restore_protected(task, work)
    add_hidden(task, work)
    passed, check_out = run_check(task, work)
    (tdir / "check.txt").write_text(check_out)
    overlay = [p.name for p in args.overlay.iterdir()] if args.overlay else []
    excludes = [x for j in BUILD_JUNK + hidden_names(task) + overlay for x in ("-x", j)]
    diff = subprocess.run(["diff", "-ruN", *excludes, str(task["dir"] / "starter"), str(work)],
                          capture_output=True, text=True).stdout
    (tdir / "diff.txt").write_text(diff)
    ev = summarize_events((tdir / "events.jsonl").read_text().splitlines())
    if ev["session"] and trace_file(env, ev["session"]).exists():
        shutil.copy(trace_file(env, ev["session"]), tdir / "trace.jsonl")
    if timed_out:
        ev["end"] = f"timeout ({timeout}s)"
    shutil.rmtree(work, ignore_errors=True)
    return {**res, "status": "PASS" if passed else "FAIL", "exit_code": exit_code,
            "wall_s": round(wall, 1), "step_cap": steps, **ev}


def table(results, model):
    rows = [f"Model: `{model}`", "",
            "| Task | Lang | Kind | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s | Verdict "
            "| End |",
            "|---|---|---|---|---|---|---|---|---|---|---|"]
    for r in results:
        if r["status"] == "SKIPPED":
            rows.append(f"| {r['id']} | {r['language']} | {r['kind']} | SKIPPED | - | - | - | - | - | - | {r['note']} |")
            continue
        rows.append(f"| {r['id']} | {r['language']} | {r['kind']} | {r['status']} | {r['steps']} | "
                    f"{r['tool_calls']} ({r['tool_errors']}) | {r['prompt_tokens']} | "
                    f"{r['completion_tokens']} ({r['reasoning_tokens']}) | {r['wall_s']} | {r.get('verdict') or '-'} | "
                    f"{r['end']} |")
    langs = {}
    for r in results:
        langs.setdefault(r["language"], []).append(r["status"])
    rows += ["", "| Language | Pass rate |", "|---|---|"]
    for lang, st in langs.items():
        rate = "SKIPPED" if all(s == "SKIPPED" for s in st) else f"{st.count('PASS')}/{len(st)}"
        rows.append(f"| {lang} | {rate} |")
    return "\n".join(rows)


def verify(tasks):
    ok = True
    for t in tasks:
        missing = missing_tools(t)
        if missing:
            print(f"{t['id']:14} SKIPPED (missing {', '.join(missing)})")
            continue
        with tempfile.TemporaryDirectory(prefix="hae-eval-verify-") as work:
            shutil.copytree(t["dir"] / "starter", work, dirs_exist_ok=True)
            add_hidden(t, work)
            starter_passes, _ = run_check(t, work)
            shutil.copytree(t["dir"] / "solution", work, dirs_exist_ok=True, copy_function=shutil.copy)
            solution_passes, out = run_check(t, work)
        good = not starter_passes and solution_passes
        ok &= good
        print(f"{t['id']:14} {'ok' if good else 'BROKEN'} (starter passes={starter_passes}, solution passes={solution_passes})")
        if not solution_passes:
            print(out)
    return ok


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("tasks", nargs="*", help="task ids to run (default: all)")
    ap.add_argument("--model", default="nvidia/nemotron-3-ultra-550b-a55b", help="model id (default: %(default)s)")
    ap.add_argument("--provider", help="provider id prefixed to --model (default: none, i.e. nvidia)")
    ap.add_argument("--max-calls", type=int, help="API call budget for the whole run (default: none)")
    ap.add_argument("--steps", type=int, default=25, help="agent step cap (default: %(default)s)")
    ap.add_argument("--timeout", type=int, default=300, help="wall-clock seconds per task (default: %(default)s)")
    ap.add_argument("--env-file", type=Path, default=Path(os.environ.get("HAE_EVAL_ENV_FILE", DEFAULT_ENV_FILE)),
                    help="dotenv file holding the API key as NVIDIA_API_KEY or key "
                         "(default: $HAE_EVAL_ENV_FILE or ../.env next to the repo)")
    ap.add_argument("--hae", type=Path, default=REPO / "target/release/hae", help="hae binary (default: %(default)s)")
    ap.add_argument("--run-id", default=None, help="results subdirectory (default: <timestamp>-<model>)")
    ap.add_argument("--tier", choices=["base", "hard", "explore", "all"], default="base",
                    help="task tier to run when no task ids are given (default: %(default)s)")
    ap.add_argument("--config", type=Path, help="JSON file deep-merged into the hae config of every run")
    ap.add_argument("--overlay", type=Path, help="directory copied into each work dir before the run")
    ap.add_argument("--check-visible", action="store_true",
                    help="pass each task's visible check to hae as verify.command (the harness runs it at turn end)")
    ap.add_argument("--verify", action="store_true", help="check task definitions only (no API calls)")
    args = ap.parse_args()
    tasks = load_tasks(args.tasks, args.tier)
    if args.verify:
        sys.exit(0 if verify(tasks) else 1)
    if args.overlay and not args.overlay.is_dir():
        sys.exit(f"{args.overlay}: no such directory")
    if args.config:
        json.loads(args.config.read_text())  # a bad file fails here, before any run
    if not args.hae.exists():
        sys.exit(f"{args.hae} not found; run `cargo build --release` first")
    if not args.env_file.exists() and not os.environ.get("NVIDIA_API_KEY"):
        sys.exit(f"no API key: {args.env_file} missing and NVIDIA_API_KEY unset")
    args.env_file = args.env_file.resolve()
    run_id = args.run_id or f"{dt.datetime.now():%Y%m%d-%H%M%S}-{args.model.split('/')[-1]}"
    used = 0
    outdir = EVAL / "results" / run_id
    outdir.mkdir(parents=True)
    results = []
    for t in tasks:
        if args.max_calls is not None and used + t.get("steps", args.steps) > args.max_calls:
            print(f"[{t['id']}] not started: {used} calls used, its step cap would pass --max-calls {args.max_calls}")
            break
        print(f"[{t['id']}] ...", end="", flush=True)
        r = run_task(t, args, outdir)
        used += r.get("steps", 0) + r.get("retries", 0)
        print(f" {r['status']}" + (f" ({r['steps']} steps, {r['wall_s']}s, {r['end']})" if "steps" in r else ""))
        results.append(r)
        (outdir / "results.json").write_text(json.dumps({"model": model_ref(args), "calls": used, "steps": args.steps,
                                                         "timeout": args.timeout, "results": results}, indent=2))
    md = table(results, model_ref(args))
    (outdir / "results.md").write_text(md + "\n")
    print("\n" + md + f"\n\nresults: {outdir}")


if __name__ == "__main__":
    main()
