#!/usr/bin/env python3
"""Record the SHAPE of the request Claude Code builds, for Hermes and Haecceity alike (CS2).

Both harnesses start Claude Code through `CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND` (an environment variable the
Hermes plugin declares in its plugin.yaml, `optional_env`). Point it at this script and it stands in for `claude`:
it starts the real one (`CLAUDE_SHAPE_REAL`, default `/opt/homebrew/bin/claude`) with the same argv, stdin, stdout
and stderr, but with `ANTHROPIC_BASE_URL` pointed at a loopback recorder that forwards every request and answer
UNCHANGED to the harness's own relay (the URL the harness set). So the two harnesses' requests are captured at the
same point: what Claude Code sent, before either relay touches it.

It changes nothing on disk except appending one JSON line per Messages request, as soon as it is answered, to `CLAUDE_SHAPE_OUT` (default
`/tmp/claude-shape-native.jsonl`). It never writes a header value other than the protocol ones listed below, never
text, tokens or identifiers (each becomes `<len N>`, as `HAE_CLAUDE_SHAPE` does), never the relay's route.
Runs that do not go through a loopback relay (the harness's zero-inference probes) exec the real `claude` untouched.

  CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND=$PWD/scripts/claude-shape-shim.py CLAUDE_SHAPE_OUT=/tmp/hermes.jsonl \
    hermes -z "di hola" --provider claude-subscription-directsdk-experimental -m sonnet
"""
import http.client
import http.server
import json
import os
import re
import subprocess
import sys
import threading
import time
from urllib.parse import urlsplit

REAL = os.environ.get("CLAUDE_SHAPE_REAL", "/opt/homebrew/bin/claude")
OUT = os.environ.get("CLAUDE_SHAPE_OUT", "/tmp/claude-shape-native.jsonl")

# The same allow-lists as crates/hae-provider/src/claude_code/shape.rs.
REQUEST_VALUES = ("user-agent", "anthropic-version", "anthropic-beta", "content-type", "accept", "accept-encoding",
                  "content-encoding", "x-app", "anthropic-dangerous-direct-browser-access")
RESPONSE_PREFIXES = ("anthropic-ratelimit-unified-", "x-should-retry", "retry-after")
IDENTITY = ("You are Claude Code, Anthropic's official CLI for Claude.",
            "You are Claude Code, Anthropic's official CLI for Claude, running within the Claude Agent SDK.",
            "You are a Claude agent, built on Anthropic's Claude Agent SDK.")
BILLING_VALUES = ("cc_version", "cc_entrypoint", "cch", "cc_workload", "cc_is_subagent", "cc_gateway")
WORD_KEYS = ("type", "role", "model", "ttl", "display", "effort", "stop_reason")
# Environment values that are flags, never secrets; every other variable is listed by name only.
ENV_VALUES = ("CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_DISABLE_ARTIFACT", "ENABLE_TOOL_SEARCH", "CLAUDE_CODE_MAX_RETRIES",
              "DISABLE_AUTO_COMPACT", "DISABLE_COMPACT", "DISABLE_AUTOUPDATER", "DISABLE_FEEDBACK_COMMAND",
              "CLAUDE_CODE_DISABLE_TERMINAL_TITLE", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "DISABLE_TELEMETRY",
              "DISABLE_ERROR_REPORTING", "CLAUDE_CODE_TOTAL_TOKENS_REMINDER", "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
              "CLAUDE_CODE_DISABLE_CLAUDE_MDS", "CLAUDE_CODE_DISABLE_FILE_MENTIONS", "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
              "CLAUDE_CODE_PROMPT_CACHE_TTL", "CLAUDE_CODE_GZIP_REQUEST_BODIES")
HOP = ("host", "connection", "content-length", "transfer-encoding", "proxy-connection", "keep-alive")


def length(s):
    return f"<len {len(s)}>"


def billing(text):
    if not text.startswith("x-anthropic-billing-header:"):
        return None
    fields = []
    for f in (x.strip() for x in text[len("x-anthropic-billing-header:"):].split(";")):
        if not f:
            continue
        k, eq, v = f.partition("=")
        fields.append(f"{k}={v}" if eq and k in BILLING_VALUES else f"{k}={length(v)}" if eq else length(f))
    return "x-anthropic-billing-header: " + "; ".join(fields)


def text_value(key, s):
    if key in WORD_KEYS:
        return s
    if key == "text":
        if s in IDENTITY:
            return s
        b = billing(s)
        if b is not None:
            return b
    if key == "name" and s.startswith("mcp__") and "__" in s[5:]:
        server, tool = s[5:].split("__", 1)
        return f"mcp__{server}__{length(tool)}"
    return length(s)


def shape(value, key=""):
    if isinstance(value, str):
        return text_value(key, value)
    if isinstance(value, list):
        return [shape(v, key) for v in value]
    if isinstance(value, dict):
        return {k: shape(v, k) for k, v in value.items()}
    return value


def headers(items, keep):
    return {k.lower(): (v if keep(k.lower()) else length(v)) for k, v in items}


def append(line):
    with open(OUT, "a", encoding="utf-8") as f:
        f.write(json.dumps(line) + "\n")


def argv_shape(argv, session):
    """Paths become `<tmp>/<name>` or a length, the session id `<session-id>`, the MCP config its shape."""
    out = []
    for i, a in enumerate(argv):
        flag = argv[i - 1] if i else ""
        if flag == "--session-id":
            out.append("<session-id>")
        elif flag == "--mcp-config":
            try:
                out.append(json.dumps(shape(json.loads(a), "mcp")))
            except ValueError:
                out.append(length(a))
        elif os.path.isabs(a):
            out.append(f"<tmp>/{os.path.basename(a)}" if os.path.exists(a) and flag else length(a))
        else:
            out.append(a)
    return out


def files_shape(argv):
    """The shapes of the prompt file (its length) and the settings file (its structure), never their text."""
    out = {}
    for flag in ("--system-prompt-file", "--append-system-prompt-file", "--settings"):
        if flag in argv:
            path = argv[argv.index(flag) + 1]
            try:
                raw = open(path, encoding="utf-8").read()
            except OSError:
                continue
            if flag == "--settings":
                try:
                    settings = json.loads(raw)
                    extra = settings.get("env", {}).get("CLAUDE_CODE_EXTRA_BODY")
                    if isinstance(extra, str):
                        settings["env"]["CLAUDE_CODE_EXTRA_BODY"] = json.loads(extra)
                    out[flag] = shape(settings)
                except (ValueError, AttributeError):
                    out[flag] = length(raw)
            else:
                out[flag] = length(raw)
    return out


def main():
    argv = sys.argv[1:]
    env = dict(os.environ)
    base = env.get("ANTHROPIC_BASE_URL", "")
    target = urlsplit(base)
    if target.scheme != "http" or target.hostname not in ("127.0.0.1", "localhost"):
        os.execv(REAL, [REAL, *argv])  # a probe without the relay: untouched
    run = {"time": time.strftime("%Y-%m-%dT%H:%M:%S"), "argv": argv_shape(argv, None),
           "env_names": sorted(env), "env": {k: env[k] for k in ENV_VALUES if k in env},
           "files": files_shape(argv)}
    lock = threading.Lock()

    class Recorder(http.server.BaseHTTPRequestHandler):
        # The answer is streamed back close-delimited (HTTP/1.0), chunk by chunk, as the relay sends it.
        protocol_version = "HTTP/1.0"

        def log_message(self, *args):
            pass  # never the route

        def forward(self):
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            tail = self.path[len(target.path.rstrip("/")):] if self.path.startswith(target.path) else "<other>"
            entry = None
            if tail.split("?")[0].endswith("/v1/messages"):
                try:
                    parsed = shape(json.loads(body))
                except ValueError:
                    parsed = f"<{len(body)} bytes, not JSON>"
                entry = {"method": self.command, "path": tail,
                         "headers": headers(self.headers.items(), lambda n: n in REQUEST_VALUES), "body": parsed}
            conn = http.client.HTTPConnection(target.hostname, target.port, timeout=600)
            sent = {k: v for k, v in self.headers.items() if k.lower() not in HOP}
            conn.request(self.command, self.path, body if body else None, sent)
            response = conn.getresponse()
            self.send_response(response.status)
            for k, v in response.getheaders():
                if k.lower() not in HOP:
                    self.send_header(k, v)
            self.send_header("Connection", "close")
            self.end_headers()
            head = b""
            while True:
                chunk = response.read1(65536)
                if not chunk:
                    break
                if len(head) < 65536:
                    head += chunk
                self.wfile.write(chunk)
                self.wfile.flush()
            conn.close()
            if entry is not None:
                entry["received"] = {"status": response.status, "headers": headers(
                    response.getheaders(),
                    lambda n: n == "content-type" or n.startswith(RESPONSE_PREFIXES))}
                if response.status != 200:
                    try:
                        entry["received"]["said"] = json.loads(head)["error"]["message"][:500]
                    except (ValueError, KeyError, TypeError):
                        pass
                # Written now: the harness may kill Claude Code (and this script) right after its answer.
                with lock:
                    run["request_index"] = run.get("request_index", 0) + 1
                    append({**run, "request": entry})

        do_POST = do_GET = do_PUT = do_DELETE = forward

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Recorder)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    env["ANTHROPIC_BASE_URL"] = f"http://127.0.0.1:{server.server_port}{target.path}"
    child = subprocess.Popen([REAL, *argv], env=env)  # stdin, stdout, stderr inherited: the harness talks to it
    try:
        code = child.wait()
    except KeyboardInterrupt:
        child.terminate()
        code = child.wait()
    server.shutdown()
    sys.exit(code)


if __name__ == "__main__":
    main()
