#!/usr/bin/env python3
"""EV3 of docs/design/HAE-SCOPE.md §6.2: wire-level probes of the non-Nemotron chat models on the NVIDIA API.

Strictly one call at a time, 3 s between call starts, every call counted (retries are not made: a 429 or 503 is a
result). The key comes from the dotenv file named by HAE_EVAL_ENV_FILE through thinking_budget_check.read_key;
it is never printed or stored, and no request or response body is written: only the summary of each call goes to
eval/results/provider_check/<stamp>.jsonl. `--dry-run` prints the plan and calls nothing. The request shape copies
hae's `wire.rs` (stream, include_usage, tool_choice auto, parallel_tool_calls) and its 9 built-in tool schemas
(eval/fixtures/builtin_tools.json, taken from a request the binary sent to a mock server).

Checks per model (ids: the profiles of crates/hae-provider/src/profile.rs plus what /models lists today):
  catalog   GET /models once; a model that answers 404/410 to the first call is recorded and skipped
  round     two files asked at once -> tool calls (parallel count) -> tool results -> text (2 calls)
  serial    the same first call with parallel_tool_calls:false (1 call): honoured when 1 call comes back
  tools20   the 9 built-ins + 11 decoys, a prompt only `zz_weather` answers (1 call)
  effort    the triples prompt at reasoning_effort low and high, and the profile's toggle off/on (2-4 calls)
  long      a ~100k-token prompt (1 call) and one at 1.5x the models.dev window by hae's 4-characters
            estimate (this filler tokenizes at about 0.86 tokens per estimated token, so 1.1x stayed under) (1 call): status, body, and whether
            hae's overflow detection (error.rs is_context_overflow, run.rs overflow_limit, copied here) reads it

    python3 -I eval/provider_check.py --dry-run
    HAE_EVAL_ENV_FILE=/path/to/.env python3 -I eval/provider_check.py [--only id ...] [--checks round long]
"""

import argparse
import json
import re
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from thinking_budget_check import EXPECTED, PLAIN_PROMPT, read_key  # noqa: E402

EVAL = Path(__file__).resolve().parent
BASE = "https://integrate.api.nvidia.com/v1"
TOOLS = json.loads((EVAL / "fixtures/builtin_tools.json").read_text())
SNAPSHOT = json.loads((EVAL.parent / "data/models-dev.json").read_text())["providers"]["nvidia"]
PROFILES = ["minimaxai/minimax-m3.1-flash", "mistralai/mistral-large-4-1t-a52b", "moonshotai/kimi-k3.1-pro",
            "poolside/laguna-xs-2.1", "stepfun-ai/step-5-preview", "thinkingmachines/inkling-2-small",
            "z-ai/glm-5.3-flash"]
TOGGLE = {"minimaxai/minimax-m3.1-flash"}            # profile kind Toggle; the others are kind None
SLOW = {"z-ai/glm-5.3-flash": 360}                    # profile first_byte_timeout_ms, in seconds
TIMEOUT = 240
DEADLINE = 900                                        # a stream still running after this many seconds is cut
MIN_INTERVAL = 3.0
CHECKS = ["round", "serial", "tools20", "effort", "long"]
SYSTEM = "You are a coding agent. Call independent tools in parallel, in one step."
ASK2 = "Read the files a.txt and b.txt, both at once."
DECOYS = [{"type": "function", "function": {"name": f"zz_{n}", "description": d, "parameters": {
    "type": "object", "properties": {"q": {"type": "string", "description": "query"}}, "required": ["q"]}}}
    for n, d in [("weather", "Current weather for a city."), ("stock", "Stock price for a ticker."),
                 ("translate", "Translate text to French."), ("calendar", "List calendar events for a day."),
                 ("email", "Search the user's email."), ("maps", "Driving distance between two places."),
                 ("news", "Latest headlines on a topic."), ("dict", "Dictionary definition of a word."),
                 ("units", "Convert units."), ("time", "Current time in a time zone."),
                 ("flights", "Flight status by number.")]]


# --- hae's overflow rules, copied (crates/hae-provider/src/error.rs, crates/hae-core/src/run.rs) ---
def is_context_overflow(message):
    m = message.lower()
    return any(p in m for p in ("context length", "context_length", "maximum context", "context window"))


def overflow_limit(message):
    lower = message.lower()

    def number_after(at):
        m = re.match(r"\D*([\d,]+)", lower[at:])
        n = int(m.group(1).replace(",", "")) if m and m.group(1).replace(",", "") else None
        return n if n and n >= 1024 else None
    for phrase in ("context length is", "context length of", "context window of", "context window is"):
        at = lower.find(phrase)
        if at >= 0:
            return number_after(at + len(phrase))
    at = lower.find(" maximum")
    if at < 0:
        return None
    m = re.search(r"([\d,]+)$", lower[:at])
    n = int(m.group(1).replace(",", "")) if m and m.group(1).replace(",", "") else None
    return n if n and n >= 1024 else None


def body(model, messages, tools=TOOLS, **extra):
    b = {"model": model, "messages": messages, "stream": True, "stream_options": {"include_usage": True},
         "max_tokens": 4096, **extra}
    if tools:
        b.update(tools=tools, tool_choice="auto")
        b.setdefault("parallel_tool_calls", True)
    return b


def stream(key, b, timeout):
    """One streamed call. Returns a summary: status, first-byte and total seconds, text, reasoning, tool calls,
    usage, finish reason, in-stream error, or the error body (first 600 characters, account ids removed)."""
    req = urllib.request.Request(BASE + "/chat/completions", data=json.dumps(b).encode(), method="POST", headers={
        "Authorization": "Bearer " + key, "Content-Type": "application/json", "Accept": "text/event-stream"})
    s = {"status": None, "ttfb_s": None, "total_s": None, "text": "", "reasoning_chars": 0, "calls": {},
         "usage": None, "finish": None, "stream_error": None, "error": None, "chunks": 0}
    start = time.monotonic()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            s["status"] = r.status
            for raw in r:
                if time.monotonic() - start > DEADLINE:
                    s["error"] = f"cut after {DEADLINE} s (still streaming)"
                    break
                if s["ttfb_s"] is None:
                    s["ttfb_s"] = round(time.monotonic() - start, 1)
                line = raw.decode(errors="replace").strip()
                if not line.startswith("data:") or line == "data: [DONE]":
                    continue
                ev = json.loads(line[5:])
                s["chunks"] += 1
                if "error" in ev:
                    s["stream_error"] = scrub(json.dumps(ev["error"]))[:600]
                if ev.get("usage"):
                    s["usage"] = ev["usage"]
                for ch in ev.get("choices") or []:
                    d = ch.get("delta") or {}
                    s["text"] += d.get("content") or ""
                    s["reasoning_chars"] += len(d.get("reasoning_content") or d.get("reasoning") or "")
                    for tc in d.get("tool_calls") or []:
                        c = s["calls"].setdefault(tc.get("index", 0), {"id": None, "name": "", "arguments": ""})
                        c["id"] = c["id"] or tc.get("id")
                        f = tc.get("function") or {}
                        c["name"] += f.get("name") or ""
                        c["arguments"] += f.get("arguments") or ""
                    s["finish"] = ch.get("finish_reason") or s["finish"]
    except urllib.error.HTTPError as e:
        s["status"], s["error"] = e.code, scrub(e.read()[:2000].decode(errors="replace"))[:600]
    except (urllib.error.URLError, TimeoutError, ConnectionError, ValueError, OSError) as e:
        s["error"] = f"{type(e).__name__}: {e}"[:300]
    s["total_s"] = round(time.monotonic() - start, 1)
    s["calls"] = list(s["calls"].values())
    return s


def scrub(text):
    """Remove anything that looks like an account or request id, and never keep the key prefix or header word."""
    text = re.sub(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", "<id>", text)
    return text.replace("nvapi-", "<key>").replace("Bearer", "<auth>")


def models(key):
    req = urllib.request.Request(BASE + "/models", headers={"Authorization": "Bearer " + key})
    with urllib.request.urlopen(req, timeout=60) as r:
        return sorted(m["id"] for m in json.loads(r.read())["data"])


def filler(tokens):
    """About `tokens` tokens of plain prose (4 characters a token, hae's estimate)."""
    unit = "The quick brown fox jumps over the lazy dog near the river bank. "
    return unit * (tokens * 4 // len(unit) + 1)


def plan(model, checks):
    """(check, label, body-maker) in order; a body-maker takes the previous summaries of this model."""
    msgs = [{"role": "system", "content": SYSTEM}, {"role": "user", "content": ASK2}]
    steps = []
    if "round" in checks:
        steps.append(("round", "A", lambda prev: body(model, msgs)))

        def second(prev):
            a = prev.get("round:A")
            if not a or not a["calls"]:
                return None
            calls = [{"id": c["id"] or f"call_{i}", "type": "function",
                      "function": {"name": c["name"], "arguments": c["arguments"]}} for i, c in enumerate(a["calls"])]
            results = [{"role": "tool", "tool_call_id": c["id"], "content": f"contents of file {i + 1}: hello"}
                       for i, c in enumerate(calls)]
            return body(model, msgs + [{"role": "assistant", "content": None, "tool_calls": calls}] + results)
        steps.append(("round", "D", second))
    if "serial" in checks:
        steps.append(("serial", "parallel_false", lambda prev: body(model, msgs, parallel_tool_calls=False)))
    if "tools20" in checks:
        steps.append(("tools20", "20 tools", lambda prev: body(
            model, [{"role": "system", "content": SYSTEM},
                    {"role": "user", "content": "What is the weather in Lyon right now? Use a tool."}],
            tools=TOOLS + DECOYS)))
    if "effort" in checks:
        q = [{"role": "user", "content": PLAIN_PROMPT}]
        for level in ("low", "high"):
            steps.append(("effort", level, lambda prev, level=level: body(model, q, tools=None, max_tokens=16384,
                                                                          reasoning_effort=level)))
        if model in TOGGLE:
            for on in (False, True):
                steps.append(("effort", f"enable_thinking={on}", lambda prev, on=on: body(
                    model, q, tools=None, max_tokens=16384, chat_template_kwargs={"enable_thinking": on})))
    if "long" in checks:
        window = (SNAPSHOT.get(model) or {}).get("context") or 128000
        for label, toks in (("100k", 100_000), ("over window", int(window * 1.5))):
            steps.append(("long", label, lambda prev, toks=toks: body(
                model, [{"role": "user", "content": filler(toks) + "\nReply with the single word OK."}],
                tools=None, max_tokens=16)))
    return steps


def summary_line(model, check, label, s):
    usage = s["usage"] or {}
    det = usage.get("completion_tokens_details") or {}
    out = {"model": model, "check": check, "label": label, "status": s["status"], "ttfb_s": s["ttfb_s"],
           "total_s": s["total_s"], "chunks": s["chunks"], "finish": s["finish"],
           "tool_calls": [c["name"] for c in s["calls"]], "args_ok": all(valid_json(c["arguments"]) for c in s["calls"]),
           "text_head": s["text"][:160], "reasoning_chars": s["reasoning_chars"],
           "prompt_tokens": usage.get("prompt_tokens"), "completion_tokens": usage.get("completion_tokens"),
           "reasoning_tokens": det.get("reasoning_tokens"), "stream_error": s["stream_error"], "error": s["error"]}
    if check == "effort":
        out["answer_ok"] = bool(re.search(rf"ANSWER:\s*\**{EXPECTED}\b", s["text"]))
    if check == "long":
        msg = s["error"] or s["stream_error"] or ""
        out["overflow_detected"], out["limit_read"] = is_context_overflow(msg), overflow_limit(msg)
    return out


def valid_json(text):
    try:
        json.loads(text or "{}")
        return True
    except ValueError:
        return False


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--only", nargs="*", help="model ids (default: the profiles plus new catalog chat models)")
    ap.add_argument("--checks", nargs="*", default=CHECKS, choices=CHECKS)
    ap.add_argument("--max-calls", type=int, default=300)
    ap.add_argument("--out", type=Path, default=EVAL / "results/provider_check")
    args = ap.parse_args()
    ids = args.only or PROFILES
    total = sum(len(plan(m, args.checks)) for m in ids)
    print(f"{len(ids)} models, at most {total} calls (+1 /models), cap {args.max_calls}")
    if args.dry_run:
        for m in ids:
            print(m, [f"{c}:{l}" for c, l, _ in plan(m, args.checks)])
        return 0
    key = read_key()
    if not key:
        sys.exit("no API key: set HAE_EVAL_ENV_FILE to a dotenv file with NVIDIA_API_KEY or key")
    args.out.mkdir(parents=True, exist_ok=True)
    log = args.out / f"{datetime.now():%Y%m%d-%H%M%S}.jsonl"

    def write(row):
        with log.open("a") as f:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
        print(json.dumps(row, ensure_ascii=False)[:400], flush=True)

    used, last = 1, 0.0
    write({"check": "catalog", "models": models(key)})
    for m in ids:
        prev, gone = {}, False
        for check, label, make in plan(m, args.checks):
            if gone:
                break
            if used >= args.max_calls:
                write({"model": m, "check": "stop", "label": f"call cap {args.max_calls} reached"})
                return 0
            b = make(prev)
            if b is None:
                write({"model": m, "check": check, "label": label, "skipped": "no tool call in A"})
                continue
            time.sleep(max(0.0, last + MIN_INTERVAL - time.monotonic()))
            last = time.monotonic()
            s = stream(key, b, SLOW.get(m, TIMEOUT))
            used += 1
            prev[f"{check}:{label}"] = s
            write({**summary_line(m, check, label, s), "call": used})
            gone = s["status"] in (404, 410)
    print(f"{used} calls; summaries: {log}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
