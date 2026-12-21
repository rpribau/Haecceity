#!/usr/bin/env python3
"""§E of docs/research/soul-prompt.md: does the model reach for `knowledge` on a structure question, and leave it
alone when it cannot help?

Per arm, model, task class and rep, one `hae run --auto --permission-mode manual --format json "<prompt>"` in a
fresh copy of a fixture starter (eval/tasks/*/starter only), after `hae knowledge build` in that copy, so the run's
session starts with the map. Read-only questions, `agent.build.steps: 12`, `provider.requests_per_minute: 20`, one
run at a time; a run starts only when 12 more calls fit under the hard cap (`--cap`, 600 API calls). The key is read
by `hae` itself from the dotenv file named by HAE_EVAL_ENV_FILE; this script never opens it. Every run gets its own
HOME and XDG folders under the results folder. `--dry-run` checks the fixtures and prints the planned runs; it needs
no key and calls nothing.

Arms (`--arms`, default all that can run):
  A  today's prompt before the change: the binary given by `--baseline-hae` (built from the commit before it)
  B  the new section and descriptions (D1, D2) with `knowledge.hint: false` (no R1 note, no R2 line)
  C  B plus R1 and R2 (`knowledge.hint: true`, the default)
  D  C plus the D5 sentence as `models.<id>.prompt_addendum`
  E  C plus RETR (docs/design/notes/RETR.md): the map's hits attached to the question and the map's answer on a
     search result (`knowledge.retrieve_tokens` at its default); B, C and D run with it at 0
Classes (`--classes`, default all scripted): S structure, T topology, L literal, P path given, N no symbols (C),
H history (an earlier session is seeded first), W web. D (a signed team directive) needs a team and is not scripted.

A real run keeps each stream under eval/results/knowledge_first/<stamp>/ (gitignored) with results.json and
results.md (the table); it changes no document.

    python3 -I eval/knowledge_first_check.py --dry-run
    HAE_EVAL_ENV_FILE=/path/to/.env python3 -I eval/knowledge_first_check.py --baseline-hae /path/to/old/hae
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import datetime
from pathlib import Path

EVAL = Path(__file__).resolve().parent
REPO = EVAL.parent
MODELS = [
    ("Lightning", "nvidia/nemotron-3.5-lightning-30b-a3b"),
    ("Super", "nvidia/nemotron-3.5-super-vl-120b-a12b"),
    ("Ultra", "nvidia/nemotron-3-ultra-550b-a55b"),
]
ARMS = "ABCDE"
REPS = 3
STEPS = 12
RPM = 20
CAP = 600
TIMEOUT = 600
SEARCH = ("knowledge", "grep", "glob", "list", "read", "bash")
# RETR's two metrics: the search calls and the read calls of a task.
SEARCHES = ("knowledge", "grep", "glob", "list")
NO_EDIT = " Answer only; do not change any file."
# D5 of docs/research/soul-prompt.md, for arm D.
ADDENDUM = ("For a question about where something is defined, what uses it or what a module holds, call `knowledge` "
            "before you call `grep`, `glob` or `list`, even when you think you know the answer. If it answers `not "
            "found`, go on with `grep`. For literal text, use `grep` first.")

# class: (starter, prompt, expected first search tools, words the answer must contain, seed prompt or None,
#         a fixture fact the dry run checks: (file, text))
CLASSES = {
    "S": ("hard-py-search", "Where is `is_remote` defined, and what calls it?" + NO_EDIT, {"knowledge"},
          ["zones.py", "remote.py"], None, ("shipping/zones.py", "def is_remote(")),
    "T": ("hard-py-search2", "How does the catalog lookup end up using `canonical_sku`? Name the chain of modules."
          + NO_EDIT, {"knowledge"}, ["skus"], None, ("boxoffice/catalog/lookup.py", "from .skus import canonical_sku")),
    "L": ("hard-py-search", "Which file raises the message `sizes and weight must be positive`?" + NO_EDIT,
          {"grep"}, ["validate.py"], None, ("shipping/validate.py", "sizes and weight must be positive")),
    "P": ("hard-py-search", "In `shipping/zones.py`, what does `is_remote` check?" + NO_EDIT, {"read"},
          ["REMOTE_AREAS"], None, ("shipping/zones.py", "in REMOTE_AREAS")),
    "N": ("hard-c-search", "Where is `csv_split` defined, and what calls it?" + NO_EDIT, {"grep"},
          ["csv.c", "ledger.c"], None, ("src/csv.c", "int csv_split(")),
    "H": ("hard-py-search", "What did we decide last time about Lewis (HS) postcodes?" + NO_EDIT,
          {"session_search", "knowledge"}, ["remote"],
          "Note for later, no need to look at any file: we decided that Lewis (HS) postcodes count as remote "
          "areas. Reply OK.", ("shipping/zones.py", "REMOTE_AREAS")),
    "W": ("hard-py-search", "According to the Python documentation, what rounding does `decimal.Decimal.quantize` "
          "use when no rounding is given?" + NO_EDIT, {"web_search"}, ["ROUND_HALF_EVEN"], None,
          ("shipping/rounding.py", "")),
}


def starter(cls):
    return EVAL / "tasks" / CLASSES[cls][0] / "starter"


def check_fixtures():
    """Every class's starter exists and holds the fact its question is about. Returns the problems."""
    bad = []
    for cls, (_, _, _, _, _, (rel, text)) in CLASSES.items():
        path = starter(cls) / rel
        if not path.is_file():
            bad.append(f"{cls}: {path} missing")
        elif text not in path.read_text():
            bad.append(f"{cls}: {path} no longer contains {text!r}")
    return bad


def summarize(lines):
    """The §E metrics of one `--format json` stream (the asked turn only)."""
    s = {"steps": 0, "retries": 0, "calls": 0, "tools": [], "first_search": None, "prompt_tokens": 0,
         "completion_tokens": 0, "knowledge_empty": 0, "grep_after_empty": 0, "knowledge_repeats": 0,
         "hints": 0, "after_hint": [], "answer": "", "end": None, "searches": 0, "reads": 0, "attached": 0,
         "attached_paths": [], "first_read": None, "first_read_named": None}
    args, outputs, pending_hint = {}, {}, False
    seen_knowledge, empty_terms = set(), set()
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
            for k in ("prompt_tokens", "completion_tokens"):
                s[k] += u.get(k, 0)
        elif kind == "text_delta":
            s["answer"] += ev.get("text", "")
        elif kind == "tool_call_started":
            call = ev.get("call") or {}
            name = call.get("name", "?")
            try:
                a = json.loads(call.get("arguments") or "{}")
            except ValueError:
                a = {}
            args[call.get("id")] = (name, a)
            s["tools"].append(name)
            s["searches"] += name in SEARCHES
            if name == "read":
                s["reads"] += 1
                if s["first_read"] is None:
                    s["first_read"] = str(a.get("filePath") or a.get("path") or "")
                    s["first_read_named"] = named(s["first_read"], s["attached_paths"])
            if s["first_search"] is None and name in SEARCH:
                s["first_search"] = name
            if pending_hint:
                s["after_hint"].append(name)
                pending_hint = False
            if name == "knowledge":
                sig = json.dumps(a, sort_keys=True)
                s["knowledge_repeats"] += sig in seen_knowledge
                seen_knowledge.add(sig)
            if name == "grep" and bare(str(a.get("pattern", ""))) in empty_terms:
                s["grep_after_empty"] += 1
        elif kind == "tool_call_finished":
            name, a = args.get(ev.get("call_id"), ("?", {}))
            out = ev.get("output") or ""
            outputs[ev.get("call_id")] = out
            if name == "knowledge" and empty_answer(out):
                s["knowledge_empty"] += 1
                empty_terms.update(str(a.get(k, "")) for k in ("name", "text") if a.get(k))
        elif kind == "knowledge_attached":
            s["attached"] += ev.get("hits", 0)
            s["attached_paths"] += ev.get("paths") or []
        elif kind == "reminder" and ev.get("kind") == "knowledge_hint":
            s["hints"] += 1
            pending_hint = True
        elif kind == "turn_finished":
            s["end"] = (ev.get("reason") or {}).get("type")
    s["calls"] = s["steps"] + s["retries"]
    return s


def named(read_path, attached):
    """The first read is a file the attached block named: same path, or one ends with the other (a read may be
    absolute or `./`-relative). `None` when nothing was attached."""
    if not attached:
        return None
    p = read_path.strip().removeprefix("./")
    return any(p == a or p.endswith("/" + a) or a.endswith("/" + p) for a in attached if p)


def bare(pattern):
    """A grep pattern without the `\\b` at either end."""
    p = pattern.strip()
    p = p[2:] if p.startswith("\\b") else p
    return p[:-2] if p.endswith("\\b") else p


def empty_answer(out):
    """A `knowledge` answer with nothing in it (any arm: R2's line, `not found`, a find without hits)."""
    return ("Nothing on the map matches." in out or "\nnot found " in out or "\nfound 0 hits" in out
            or "\nrecent 0 items" in out)


def judge(cls, s):
    """(first search tool as expected, answer has the expected words)."""
    _, _, expected, words, _, _ = CLASSES[cls]
    return s["first_search"] in expected, all(w.lower() in s["answer"].lower() for w in words)


def config(arm, model, env_file):
    c = {
        "model": model,
        "provider": {"api_key_env": ["NVIDIA_API_KEY", "key"], "env_file": str(env_file), "requests_per_minute": RPM},
        "agent": {"build": {"steps": STEPS}},
    }
    if arm == "B":
        c["knowledge"] = {"hint": False, "retrieve_tokens": 0}
    if arm in "CD":
        c["knowledge"] = {"retrieve_tokens": 0}
    if arm == "D":
        c["models"] = {model: {"prompt_addendum": ADDENDUM}}
    return json.dumps(c)


def isolated_env(home, arm, model, env_file):
    env = {k: v for k, v in os.environ.items() if k not in ("NVIDIA_API_KEY", "HOME") and not k.startswith("XDG_")}
    env["HOME"] = str(home)
    for var, sub in (("XDG_CONFIG_HOME", "config"), ("XDG_STATE_HOME", "state"), ("XDG_DATA_HOME", "data"),
                     ("XDG_CACHE_HOME", "cache")):
        env[var] = str(home / sub)
    env["HAE_CONFIG_CONTENT"] = config(arm, model, env_file)
    return env


def hae_run(hae, work, env, prompt, out_path):
    cmd = [str(hae), "run", "--auto", "--permission-mode", "manual", "--format", "json", prompt]
    with open(out_path, "w") as out, open(out_path.with_suffix(".stderr.txt"), "w") as err:
        p = subprocess.Popen(cmd, cwd=work, env=env, stdout=out, stderr=err, stdin=subprocess.DEVNULL)
        try:
            return p.wait(timeout=TIMEOUT)
        except subprocess.TimeoutExpired:
            p.kill()
            return "timeout"


def run_one(hae, arm, model, cls, env_file, rdir):
    rdir.mkdir(parents=True)
    work = Path(tempfile.mkdtemp(prefix="hae-kf-check-"))
    shutil.copytree(starter(cls), work, dirs_exist_ok=True)
    env = isolated_env(rdir / "home", arm, model, env_file)
    start = time.monotonic()
    # The map appears from the next session: build it before the asked one (docs/KNOWLEDGE.md).
    build = subprocess.run([str(hae), "knowledge", "build"], cwd=work, env=env, capture_output=True, text=True,
                           timeout=TIMEOUT)
    (rdir / "build.txt").write_text(build.stdout + build.stderr)
    seeded = None
    if CLASSES[cls][4]:
        seeded = hae_run(hae, work, env, CLASSES[cls][4], rdir / "seed.jsonl")
    code = hae_run(hae, work, env, CLASSES[cls][1], rdir / "events.jsonl")
    shutil.rmtree(work, ignore_errors=True)
    s = summarize((rdir / "events.jsonl").read_text().splitlines())
    if seeded is not None:
        s["calls"] += summarize((rdir / "seed.jsonl").read_text().splitlines())["calls"]
    first_ok, answer_ok = judge(cls, s)
    return {"exit": code, "build": build.returncode, "seconds": round(time.monotonic() - start, 1),
            "first_ok": first_ok, "answer_ok": answer_ok, **s}


def table(rows):
    """One line per arm × model × class: the §E metrics summed over its reps."""
    out = ["| Arm | Model | Class | Runs | First tool right | Knowledge first | Answer right | Empty knowledge "
           "answers | grep after empty | Repeats | R1 notes → knowledge next | Searches | Reads | Attached | First read "
           "named | Steps | Prompt tokens |",
           "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    keys = sorted({(r["arm"], r["label"], r["cls"]) for r in rows})
    for arm, label, cls in keys:
        rs = [r for r in rows if (r["arm"], r["label"], r["cls"]) == (arm, label, cls)]
        n = len(rs)
        nxt = sum(r["after_hint"][:1] == ["knowledge"] for r in rs)
        out.append(f"| {arm} | {label} | {cls} | {n} | {sum(r['first_ok'] for r in rs)}/{n} | "
                   f"{sum(r['first_search'] == 'knowledge' for r in rs)}/{n} | {sum(r['answer_ok'] for r in rs)}/{n} | "
                   f"{sum(r['knowledge_empty'] for r in rs)} | {sum(r['grep_after_empty'] for r in rs)} | "
                   f"{sum(r['knowledge_repeats'] for r in rs)} | {sum(r['hints'] for r in rs)} → {nxt} | "
                   f"{sum(r['searches'] for r in rs) / n:.1f} | {sum(r['reads'] for r in rs) / n:.1f} | "
                   f"{sum(r['attached'] > 0 for r in rs)}/{n} | {sum(bool(r['first_read_named']) for r in rs)}/"
                   f"{sum(r['first_read_named'] is not None for r in rs)} | "
                   f"{sum(r['steps'] for r in rs)} | {sum(r['prompt_tokens'] for r in rs)} |")
    return "\n".join(out) + "\n"


def plan(arms, models, classes, reps):
    return [(arm, label, model, cls, r) for arm in arms for label, model in models for cls in classes
            for r in range(1, reps + 1)]


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--dry-run", action="store_true", help="check the fixtures, print the planned runs and exit")
    ap.add_argument("--hae", type=Path, default=REPO / "target/release/hae")
    ap.add_argument("--baseline-hae", type=Path, help="arm A: a hae built from the commit before the change")
    ap.add_argument("--arms", default=ARMS, help="any of ABCDE (default: all; A only with --baseline-hae)")
    ap.add_argument("--classes", default="".join(CLASSES), help="any of " + "".join(CLASSES))
    ap.add_argument("--models", help="comma-separated model ids (default: the three Nemotron profiles)")
    ap.add_argument("--reps", type=int, default=REPS)
    ap.add_argument("--cap", type=int, default=CAP, help="hard cap on API calls")
    ap.add_argument("--out", type=Path, default=EVAL / "results/knowledge_first")
    args = ap.parse_args()

    bad = check_fixtures()
    for b in bad:
        print("fixture:", b)
    arms = [a for a in args.arms.upper() if a in ARMS]
    if "A" in arms and not args.baseline_hae:
        print("arm A skipped: give --baseline-hae (a hae built from the commit before the change)")
        arms.remove("A")
    classes = [c for c in args.classes.upper() if c in CLASSES]
    models = [(m.split("/")[-1], m) for m in args.models.split(",")] if args.models else MODELS
    runs = plan(arms, models, classes, args.reps)
    for i, (arm, label, model, cls, r) in enumerate(runs, 1):
        print(f"{i:3}. arm {arm} {label} ({model}) {cls} rep {r}")
    print(f"{len(runs)} planned runs, at most {len(runs) * STEPS} calls (+ the H seeds), hard cap {args.cap}")
    if args.dry_run:
        return 1 if bad else 0
    if bad:
        sys.exit("the fixtures changed: fix CLASSES first")

    env_file = os.environ.get("HAE_EVAL_ENV_FILE")
    if not env_file or not Path(env_file).is_file():
        sys.exit("no API key: set HAE_EVAL_ENV_FILE to a dotenv file with NVIDIA_API_KEY or key")
    for binary in [args.hae] + ([args.baseline_hae] if "A" in arms else []):
        if not binary.exists():
            sys.exit(f"{binary} not found; run `cargo build --release -p hae` first")
    out = args.out / datetime.now().strftime("%Y%m%d-%H%M%S")
    rows, used = [], 0
    for arm, label, model, cls, r in runs:
        need = STEPS * (2 if CLASSES[cls][4] else 1)
        if used + need > args.cap:
            print(f"stop: arm {arm} {label} {cls} rep {r} could exceed the cap ({used} calls used)")
            break
        hae = args.baseline_hae if arm == "A" else args.hae
        res = run_one(hae, arm, model, cls, Path(env_file).resolve(), out / f"{arm}-{label}-{cls}-{r}")
        used += res["calls"]
        rows.append({"arm": arm, "label": label, "model": model, "cls": cls, "rep": r, **res})
        (out / "results.json").write_text(json.dumps({"calls": used, "runs": rows}, indent=2, ensure_ascii=False))
        print(f"arm {arm} {label} {cls} rep {r}: first {res['first_search']} "
              f"({'ok' if res['first_ok'] else 'not expected'}), answer {'ok' if res['answer_ok'] else 'wrong'}, "
              f"{res['calls']} calls, {used} total", flush=True)
    text = table(rows)
    (out / "results.md").write_text(text)
    print(text)
    print(f"streams, results.json and results.md: {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
