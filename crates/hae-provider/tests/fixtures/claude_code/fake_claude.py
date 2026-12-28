"""A stand-in for the Claude Code CLI (`claude`) in stream-json mode, for the claude-subscription
tests. It never reads a credential file: its "login" is FAKE_AUTH and the CLAUDE_CODE_OAUTH_TOKEN
it was given, which it sends as a bearer to ANTHROPIC_BASE_URL like the real CLI. Knobs:

FAKE_LOG             append one JSON line per run (argv, chosen env names, frames, the body sent)
FAKE_AUTH            `auth status` answer (JSON), default logged in on Max
FAKE_MODELS          the `initialize` handshake's model rows (JSON)
FAKE_INIT_DELAY      seconds the `initialize` answer waits (a slow handshake), default 0
FAKE_USAGE           the `get_usage` answer's `response` (JSON)
FAKE_USAGE_DELAY     seconds the `get_usage` answer waits (a slow but healthy CLI), default 0
FAKE_NATIVE_ERROR    `code:text`: answer that error natively, with no request
FAKE_SECOND_REQUEST  after a tool call, try a second Messages request (native recovery)
FAKE_WINDOW          the window the `result` event reports for the model (`modelUsage`)
FAKE_HANG            stream one delta, then hang
"""
import json
import os
import sys
import time
import urllib.error
import urllib.request

argv = sys.argv[1:]
log_path = os.environ.get("FAKE_LOG")


def log(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as f:
            f.write(json.dumps(entry) + "\n")


def out(row):
    print(json.dumps(row), flush=True)


if "--version" in argv:
    print("2.1.300 (Claude Code)")
    sys.exit(0)
if argv[:2] == ["auth", "status"]:
    print(os.environ.get("FAKE_AUTH", '{"loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "max"}'))
    sys.exit(0)


def arg(name):
    return argv[argv.index(name) + 1] if name in argv else None


# Every value the original sets on its child (directsdk.py:1189-1222, directsdk_setup.py:247-265), none secret.
ENV_SHOWN = ("CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_MAX_RETRIES", "ENABLE_TOOL_SEARCH", "DISABLE_AUTO_COMPACT",
             "DISABLE_COMPACT", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "DISABLE_TELEMETRY", "DISABLE_ERROR_REPORTING",
             "DISABLE_AUTOUPDATER", "DISABLE_FEEDBACK_COMMAND", "CLAUDE_CODE_DISABLE_TERMINAL_TITLE",
             "CLAUDE_CODE_DISABLE_ARTIFACT", "CLAUDE_CONFIG_DIR", "USER", "LOGNAME", "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
             "CLAUDE_CODE_DISABLE_AUTO_MEMORY", "CLAUDE_CODE_DISABLE_CLAUDE_MDS", "CLAUDE_CODE_DISABLE_FILE_MENTIONS",
             "CLAUDE_CODE_TOTAL_TOKENS_REMINDER")
record = {"pid": os.getpid(), "argv": argv, "cwd": os.getcwd(), "env": {k: os.environ.get(k) for k in ENV_SHOWN},
          "env_names": sorted(os.environ), "frames": []}

frames = []
for line in sys.stdin:
    row = json.loads(line)
    if row.get("type") == "control_request":
        sub = row["request"]["subtype"]
        if sub == "initialize":
            time.sleep(float(os.environ.get("FAKE_INIT_DELAY", "0")))
            models = json.loads(os.environ.get("FAKE_MODELS", "[]"))
            out({"type": "control_response", "response": {"subtype": "success", "request_id": row["request_id"],
                 "response": {"models": models, "account": {"subscriptionType": "max"}}}})
        elif sub == "get_usage":
            time.sleep(float(os.environ.get("FAKE_USAGE_DELAY", "0")))
            usage = json.loads(os.environ.get("FAKE_USAGE", '{"rate_limits": null}'))
            out({"type": "control_response", "response": {"subtype": "success", "request_id": row["request_id"],
                 "response": usage}})
        continue
    frames.append(row)
    if row.get("shouldQuery") is False:
        out({"type": "result", "num_turns": 0, "is_error": False})
record["frames"] = frames

if not frames:
    log(record)
    sys.exit(0)

if os.environ.get("FAKE_NATIVE_ERROR"):
    code, text = os.environ["FAKE_NATIVE_ERROR"].split(":", 1)
    out({"type": "assistant", "error": code, "message": {"role": "assistant", "model": "<synthetic>",
         "content": [{"type": "text", "text": text}], "stop_reason": "stop_sequence"}})
    out({"type": "result", "subtype": "success", "is_error": True, "num_turns": 1, "result": text})
    log(record)
    sys.exit(1)

if os.environ.get("FAKE_HANG"):
    # Logged before the first event: the test reads the log as soon as it sees that event.
    log(record)
    out({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "started"}}})
    time.sleep(60)

settings = json.loads(open(arg("--settings"), encoding="utf-8").read())
extra = json.loads(settings["env"]["CLAUDE_CODE_EXTRA_BODY"])
system = open(arg("--system-prompt-file"), encoding="utf-8").read()
messages = [dict(f["message"]) for f in frames]
# Native marks the turn it answers for its one-hour cache.
last = messages[-1]["content"]
if last and isinstance(last, list):
    last[-1] = dict(last[-1], cache_control={"type": "ephemeral", "ttl": "1h"})
body = {"model": arg("--model").removesuffix("[1m]"), "max_tokens": 32000, "stream": True,
        "system": [{"type": "text", "text": system}], "messages": messages, **extra}
record["body"] = body
base = os.environ["ANTHROPIC_BASE_URL"]


# As Claude Code: a `-p` run with no caller name set runs as `sdk-cli`.
entrypoint = os.environ.get("CLAUDE_CODE_ENTRYPOINT", "sdk-cli")
system_billing = "x-anthropic-billing-header: cc_version=2.1.300.abc; cc_entrypoint=%s;" % entrypoint
body["system"].insert(0, {"type": "text", "text": system_billing})


def post(payload):
    # As the Anthropic SDK inside Claude Code: it always sends accept.
    headers = {"accept": "application/json", "content-type": "application/json", "anthropic-version": "2023-06-01",
               "user-agent": "claude-cli/2.1.300 (external, %s)" % entrypoint}
    token = os.environ.get("CLAUDE_CODE_OAUTH_TOKEN")
    if token:
        headers["authorization"] = "Bearer " + token
    record["headers"] = sorted(headers)
    request = urllib.request.Request(base + "/v1/messages?beta=true", data=json.dumps(payload).encode(), headers=headers)
    return urllib.request.urlopen(request, timeout=30)


try:
    response = post(body)
except urllib.error.HTTPError as e:
    text = e.read().decode()
    record["upstream_error"] = e.code
    log(record)
    out({"type": "assistant", "error": "unknown", "message": {"role": "assistant", "model": "<synthetic>",
         "content": [{"type": "text", "text": "API Error: %d %s" % (e.code, text)}]}})
    out({"type": "result", "subtype": "success", "is_error": True, "num_turns": 1})
    sys.exit(1)

message = None
buffer = b""
for chunk in iter(lambda: response.read(64), b""):
    buffer += chunk
    while b"\n\n" in buffer:
        frame, buffer = buffer.split(b"\n\n", 1)
        data = [l[5:].strip() for l in frame.decode().splitlines() if l.startswith("data:")]
        if not data:
            continue
        event = json.loads("\n".join(data))
        out({"type": "stream_event", "event": event})
        kind = event["type"]
        if kind == "message_start":
            message = event["message"]
        elif kind == "content_block_start":
            message["content"].append(event["content_block"])
        elif kind == "content_block_delta":
            block, delta = message["content"][event["index"]], event["delta"]
            for field in ("text", "thinking", "signature"):
                if delta["type"] == field + "_delta":
                    block[field] = block.get(field, "") + delta[field]
            if delta["type"] == "input_json_delta":
                block["_raw"] = block.get("_raw", "") + delta["partial_json"]
        elif kind == "content_block_stop":
            block = message["content"][event["index"]]
            if "_raw" in block:
                block["input"] = json.loads(block.pop("_raw") or "{}")
        elif kind == "message_delta":
            message.update(event.get("delta", {}))
            message.setdefault("usage", {}).update(event.get("usage", {}))

out({"type": "assistant", "message": message})
calls = [b for b in message["content"] if b["type"] == "tool_use"]
if calls and os.environ.get("FAKE_SECOND_REQUEST"):
    try:
        post(body)
        record["second"] = 200
    except urllib.error.HTTPError as e:
        record["second"] = e.code
        record["second_body"] = e.read().decode()
usage = message.get("usage", {})
model_usage = {"sonnet": {"costBasis": "list"}}
if os.environ.get("FAKE_WINDOW"):
    # As Claude Code 2.1.358 (`ModelUsage` of its Agent SDK 0.3.358).
    model_usage = {arg("--model"): {"contextWindow": int(os.environ["FAKE_WINDOW"]), "maxOutputTokens": 32000,
                                    "costBasis": "list"}}
log(record)
if calls:
    out({"type": "result", "subtype": "error_max_turns", "is_error": True, "num_turns": 2, "usage": usage,
         "modelUsage": model_usage})
    sys.exit(1)
out({"type": "result", "subtype": "success", "is_error": False, "num_turns": 1, "usage": usage,
     "total_cost_usd": 0.01, "modelUsage": model_usage})
