#!/usr/bin/env python3
"""U0 of docs/design/V0.2-UX.md: does `reasoning_budget` cap reasoning on each hosted Nemotron reasoning model?

28 real calls, one at a time: per model, a reasoning-heavy prompt with a known answer at no budget, 1024 and 4096
(twice each), and one prompt with a `read_file` tool at 1024. The key comes from the dotenv file named by
HAE_EVAL_ENV_FILE (`NVIDIA_API_KEY` or `key`), else from the NVIDIA_API_KEY environment variable; it is never
printed or stored. `--dry-run` prints the plan and calls nothing. A real run writes one summary line per call to
eval/results/thinking-budget/<stamp>.jsonl and inserts the result table at the end of docs/research/nemotron.md §4.

    python3 -I eval/thinking_budget_check.py --dry-run
    HAE_EVAL_ENV_FILE=/path/to/.env python3 -I eval/thinking_budget_check.py
"""

import argparse
import json
import os
import re
import sys
import time
import urllib.error
import urllib.request
from datetime import date, datetime
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
URL = "https://integrate.api.nvidia.com/v1/chat/completions"

# (id, max_tokens, temperature) as in crates/hae-provider/src/models.rs; Bolt has no reasoning and is left out.
MODELS = [
    ("nvidia/nemotron-3-ultra-550b-a55b", 16384, 1.0),
    ("nvidia/nemotron-3.5-super-vl-120b-a12b", 16384, 1.0),
    ("nvidia/nemotron-3-nano-omni-30b-a3b-reasoning", 20480, 0.6),
    ("nvidia/nemotron-3.5-lightning-30b-a3b", 16384, 1.0),
]
BUDGETS = [1024, 4096]
TOOL_BUDGET = 1024
REPEATS = 2
SLACK = 600  # the API closes the trace at the next newline, at worst budget + 500
MIN_INTERVAL = 3.0  # seconds between request starts: 20 RPM, under the 30 RPM the account allows
RETRIES = 4  # on 429, 5xx and dropped connections
TIMEOUT = 600

N = 2**4 * 3**3 * 5**2 * 7  # 75600
QUESTION = (f"How many unordered triples {{a, b, c}} of positive integers with a <= b <= c satisfy a*b*c = {N}? "
            "Work it out carefully.")
PLAIN_PROMPT = QUESTION + " End your reply with a line of the form `ANSWER: <number>`."
TOOL_PROMPT = ("First answer this privately: " + QUESTION + " Then call read_file on the file `notes/<number>.txt`, "
               "where <number> is your answer. Do not reply with text before the call.")
READ_FILE = {"type": "function", "function": {
    "name": "read_file", "description": "Read a text file of the project.",
    "parameters": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}}}


def unordered_triples(n):
    """The known answer, counted directly."""
    count, a = 0, 1
    while a ** 3 <= n:
        if n % a == 0:
            m, b = n // a, a
            while b * b <= m:
                if m % b == 0:
                    count += 1
                b += 1
        a += 1
    return count


EXPECTED = unordered_triples(N)


def plan():
    """The calls in order: (model, kind, budget, repeat); budget None = no budget; kind 'plain' or 'tool'."""
    calls = []
    for model, _, _ in MODELS:
        for budget in [None] + BUDGETS:
            calls += [(model, "plain", budget, r) for r in range(REPEATS)]
        calls.append((model, "tool", TOOL_BUDGET, 0))
    return calls


def request_body(model, kind, budget):
    max_tokens, temperature = next((m, t) for i, m, t in MODELS if i == model)
    body = {"model": model, "messages": [{"role": "user", "content": PLAIN_PROMPT if kind == "plain" else TOOL_PROMPT}],
            "max_tokens": max_tokens, "temperature": temperature, "top_p": 0.95, "stream": False,
            "chat_template_kwargs": {"enable_thinking": True}}
    if budget is not None:
        body["reasoning_budget"] = budget
    if kind == "tool":
        body["tools"] = [READ_FILE]
    return body


def summarize(resp, expected=EXPECTED):
    """The facts the pass rule needs from one chat-completions response."""
    choice = (resp.get("choices") or [{}])[0]
    msg = choice.get("message") or {}
    usage = resp.get("usage") or {}
    content = msg.get("content") or ""
    calls = msg.get("tool_calls") or []
    parsed = False
    if calls:
        fn = calls[0].get("function") or {}
        try:
            parsed = fn.get("name") == "read_file" and isinstance(json.loads(fn.get("arguments") or ""), dict)
        except ValueError:
            parsed = False
    m = re.findall(r"ANSWER:\s*\**\s*([\d,]+)", content)
    return {
        "finish_reason": choice.get("finish_reason"),
        "reasoning_tokens": (usage.get("completion_tokens_details") or {}).get("reasoning_tokens"),
        "completion_tokens": usage.get("completion_tokens"),
        "content_chars": len(content.strip()),
        "answer_ok": bool(m) and m[-1].replace(",", "") == str(expected),
        "tool_call_parsed": parsed,
    }


def verdict(no_budget, capped, tool, budget):
    """Pass rule of V0.2-UX.md §C for one model and budget, on summaries. Returns (passed, reason)."""
    if not capped or any(s is None for s in capped) or tool is None or not no_budget:
        return False, "not measured"
    for s in capped:
        rt = s["reasoning_tokens"]
        if rt is None:
            return False, "no reasoning_tokens in usage"
        if rt > budget + SLACK:
            return False, f"over budget ({rt} > {budget + SLACK})"
        if s["finish_reason"] != "stop":
            return False, f"finish_reason {s['finish_reason']}"
        if not s["content_chars"]:
            return False, "empty content"
        if not s["answer_ok"]:
            return False, "wrong answer"
    # shortcut: one uncapped run above the budget is enough to show the cap binds; ask for both if results look noisy.
    if not any((s["reasoning_tokens"] or 0) > budget for s in no_budget if s):
        return False, "inconclusive: no-budget run used no more than the budget"
    if tool["finish_reason"] != "tool_calls" or not tool["tool_call_parsed"]:
        return False, f"tool run: finish_reason {tool['finish_reason']}, parsed call {tool['tool_call_parsed']}"
    return True, "pass"


def read_key():
    env_file = os.environ.get("HAE_EVAL_ENV_FILE")
    if env_file and Path(env_file).is_file():
        found = {}
        for line in Path(env_file).read_text().splitlines():
            line = line.strip()
            if line.startswith("export "):
                line = line[7:].lstrip()
            if "=" in line and not line.startswith("#"):
                k, v = line.split("=", 1)
                found[k.strip()] = v.strip().strip("'\"")
        for name in ("NVIDIA_API_KEY", "key"):
            if found.get(name):
                return found[name]
    return os.environ.get("NVIDIA_API_KEY")


def call(key, body):
    """One request with bounded retries. Returns (response JSON or None, error text or None, seconds)."""
    data = json.dumps(body).encode()
    start = time.monotonic()
    for attempt in range(RETRIES + 1):
        req = urllib.request.Request(URL, data=data, method="POST", headers={
            "Authorization": "Bearer " + key, "Content-Type": "application/json", "Accept": "application/json"})
        try:
            with urllib.request.urlopen(req, timeout=TIMEOUT) as r:
                return json.loads(r.read()), None, time.monotonic() - start
        except urllib.error.HTTPError as e:
            err = f"HTTP {e.code}: {e.read()[:300].decode(errors='replace')}"
            if e.code != 429 and e.code < 500:
                return None, err, time.monotonic() - start
        except (urllib.error.URLError, TimeoutError, ConnectionError, ValueError) as e:
            err = f"{type(e).__name__}: {e}"
        if attempt < RETRIES:
            wait = min(60, 10 * 2 ** attempt)
            print(f"  retry {attempt + 1}/{RETRIES} in {wait}s ({err[:80]})", flush=True)
            time.sleep(wait)
    return None, err, time.monotonic() - start


def table(rows):
    """Markdown for nemotron.md §4 from the per-call summary lines."""
    def pick(model, kind, budget):
        return [r["summary"] for r in rows if r["model"] == model and r["kind"] == kind and r["budget"] == budget]

    def rtoks(xs):
        return ", ".join("–" if s is None or s["reasoning_tokens"] is None else str(s["reasoning_tokens"]) for s in xs)

    out = [f"### `reasoning_budget` check (U0, {date.today().isoformat()}) [VERIFIED]", "",
           f"`eval/thinking_budget_check.py`: per model, \"{QUESTION}\" (answer {EXPECTED}) with "
           f"`enable_thinking: true`, at no budget, {BUDGETS[0]} and {BUDGETS[1]} ({REPEATS} runs each), plus one "
           f"call with a `read_file` tool at {TOOL_BUDGET}. A budget passes when both capped runs stay at or under "
           f"budget + {SLACK} reasoning tokens, stop with the right answer, a no-budget run used more than the budget, "
           "and the tool run returns a parsed `tool_calls`. Reasoning tokens per run; `–` = not measured.", "",
           "| Model | No budget | 1024 | 4096 | Tool run at 1024 | 1024 | 4096 |", "|---|---|---|---|---|---|---|"]
    for model, _, _ in MODELS:
        nb = pick(model, "plain", None)
        tool = (pick(model, "tool", TOOL_BUDGET) or [None])[0]
        cells = []
        for b in BUDGETS:
            ok, why = verdict(nb, pick(model, "plain", b), tool, b)
            cells.append("**pass**" if ok else f"**fail**: {why}")
        tool_cell = "–" if tool is None else f"{tool['finish_reason']}, parsed call: {'yes' if tool['tool_call_parsed'] else 'no'}"
        out.append(f"| `{model.removeprefix('nvidia/')}` | {rtoks(nb)} | {rtoks(pick(model, 'plain', 1024))} | "
                   f"{rtoks(pick(model, 'plain', 4096))} | {tool_cell} | {cells[0]} | {cells[1]} |")
    errors = [r for r in rows if r["summary"] is None]
    if errors:
        out += ["", "Not measured (error after retries): " + "; ".join(
            f"`{r['model'].removeprefix('nvidia/')}` {r['kind']} budget {r['budget']}: {r['error'][:120]}"
            for r in errors) + "."]
    return "\n".join(out) + "\n"


def insert_into_doc(doc, text):
    """Put `text` at the end of §4 (before the `---` that precedes `## 5.`)."""
    src = doc.read_text()
    marker = "\n---\n\n## 5."
    i = src.index(marker)
    doc.write_text(src[:i].rstrip("\n") + "\n\n" + text + src[i:])


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--dry-run", action="store_true", help="print the planned calls and exit")
    ap.add_argument("--doc", type=Path, help="the report to write the table into (default: print it)")
    ap.add_argument("--out", type=Path, default=REPO / "eval/results/thinking-budget")
    args = ap.parse_args()

    calls = plan()
    for i, (model, kind, budget, r) in enumerate(calls, 1):
        print(f"{i:2}. {model} {kind} budget={budget or 'none'} run={r + 1}")
    print(f"{len(calls)} planned calls, expected answer {EXPECTED}")
    if args.dry_run:
        return 0

    key = read_key()
    if not key:
        sys.exit("no API key: set HAE_EVAL_ENV_FILE to a dotenv file with NVIDIA_API_KEY or key")
    args.out.mkdir(parents=True, exist_ok=True)
    log = args.out / f"{datetime.now().strftime('%Y%m%d-%H%M%S')}.jsonl"
    rows, last = [], 0.0
    for i, (model, kind, budget, r) in enumerate(calls, 1):
        time.sleep(max(0.0, last + MIN_INTERVAL - time.monotonic()))
        last = time.monotonic()
        resp, err, secs = call(key, request_body(model, kind, budget))
        s = summarize(resp) if resp else None
        row = {"model": model, "kind": kind, "budget": budget, "run": r, "seconds": round(secs, 1),
               "summary": s, "error": err}
        rows.append(row)
        with log.open("a") as f:
            f.write(json.dumps(row) + "\n")
        print(f"{i:2}/{len(calls)} {secs:5.0f}s " + (json.dumps(s) if s else f"error: {err[:120]}"), flush=True)
    text = table(rows)
    print(text)
    if args.doc:
        insert_into_doc(args.doc, text)
    print(f"summaries: {log}; table " + (f"inserted into {args.doc}" if args.doc else "printed above"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
