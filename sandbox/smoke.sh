#!/usr/bin/env bash
# Smoke checks inside the sandbox (needs sandbox/up.sh first and the NVIDIA API reachable):
#   1 `hae models` lists Nemotron models   2 one eval task (py-fix) completes with Ultra via `hae run --auto`
#   3 Go and C# hello worlds build and run   4 egress to a host the policy does not allow is blocked
#   5 hae's own webfetch tool, left enabled, cannot reach such a host
#   6-10 the documentation allowlist: Context7 MCP tools and a real query, webfetch of a docs page, and blocked code hosting
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
set +e   # a failing check must be reported by check(), not abort the script
RUN=$SB_DIR/run.sh; fail=0
LIGHT=nvidia/nemotron-3.5-lightning-30b-a3b
# One hae turn with the benchmark-target model; prints the non-delta events (one JSON object per line).
turn() { "$RUN" --workdir /sandbox --timeout 300 -- hae run --format json --auto --model "$LIGHT" "$1" 2>&1 </dev/null | grep -v _delta; }
# True when some tool call whose title contains $1 finished with is_error == $2 (false|true); reads events on stdin.
finished() { python3 -c '
import sys, json
want, err = sys.argv[1], sys.argv[2] == "true"
ok = False
for l in sys.stdin:
    try: d = json.loads(l)
    except ValueError: continue
    if d.get("type") == "tool_call_finished" and want in d.get("title", "") and bool(d.get("is_error")) == err: ok = True
sys.exit(0 if ok else 1)' "$1" "$2"; }
# webfetch one URL through hae; prints one line and succeeds only when the fetch worked.
wf() { local ev; ev=$(turn "Use the webfetch tool exactly once on $1 and then stop. Do not retry and do not call any other tool.")
  python3 -c '
import sys, json
for l in sys.stdin:
    try: d = json.loads(l)
    except ValueError: continue
    if d.get("type") == "tool_call_finished":
        print(("OK  " if not d.get("is_error") else "ERR ") + sys.argv[1] + "  -> " + d["output"][:80].replace("\n", " ")); sys.exit(1 if d.get("is_error") else 0)
print("??  " + sys.argv[1] + "  -> no tool call"); sys.exit(2)' "$1" <<<"$ev"; }
check() { if [[ $1 == 0 ]]; then say "PASS: $2"; else say "FAIL: $2"; fail=1; fi; }

say "1/10 hae models"
out=$("$RUN" hae models 2>&1); echo "$out"
grep -q 'nvidia/nemotron-3-ultra-550b-a55b' <<<"$out"; check $? "hae models lists the Nemotron models (incl. Ultra)"

say "2/10 eval task py-fix through hae run --auto, with Lightning (benchmark target) and Ultra"
task=$REPO/eval/tasks/py-fix
prompt=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["prompt"])' "$task/task.json")
want=$(sha256sum "$task/starter/test_textutil.py" | cut -d' ' -f1)
for model in nvidia/nemotron-3.5-lightning-30b-a3b nvidia/nemotron-3-ultra-550b-a55b; do
  say "py-fix with $model"
  # `upload DIR DEST` creates DEST/<basename of DIR>, so upload into a scratch dir and move it into place.
  "$RUN" bash -c 'rm -rf /sandbox/tasks && mkdir -p /sandbox/tasks/up'
  openshell sandbox upload "$SANDBOX" "$task/starter" /sandbox/tasks/up >/dev/null
  "$RUN" bash -c 'mv /sandbox/tasks/up/starter /sandbox/tasks/py-fix'
  "$RUN" bash -c 'cd /sandbox/tasks/py-fix && python3 -m unittest 2>&1 | tail -1' | sed 's/^/    before: /'
  start=$(date +%s)
  "$RUN" --workdir /sandbox/tasks/py-fix --timeout 600 -- hae run --auto --model "$model" "$prompt" 2>&1 | tail -8
  echo "    hae run took $(( $(date +%s) - start )) s"
  out=$("$RUN" --workdir /sandbox/tasks/py-fix -- bash -c 'python3 -m unittest -v 2>&1 | tail -4; sha256sum test_textutil.py')
  echo "$out"
  grep -q '^OK' <<<"$out" && grep -q "$want" <<<"$out"; check $? "py-fix passes its tests with $model and test_textutil.py is unchanged"
done

say "3/10 Go and C# hello world"
"$RUN" bash -c '
  rm -rf /sandbox/hello-go /sandbox/hello-cs; mkdir -p /sandbox/hello-go /sandbox/hello-cs
  cd /sandbox/hello-go && go mod init hello 2>/dev/null && printf "package main\nimport \"fmt\"\nfunc main() { fmt.Println(\"hello from go\") }\n" >main.go && go run .
  cd /sandbox/hello-cs && dotnet new console --force >/dev/null && dotnet run 2>&1 | tail -3'
out=$("$RUN" bash -c 'cd /sandbox/hello-go && go run . && cd /sandbox/hello-cs && dotnet run 2>&1 | tail -1' 2>&1)
grep -q 'hello from go' <<<"$out" && grep -q 'Hello, World!' <<<"$out"; check $? "Go and C# hello world build and run"

say "4/10 egress to a host that is not allowed"
"$RUN" bash -c 'curl -sS -m 15 -o /dev/null -w "%{http_code}\n" https://example.com; echo "curl exit: $?"' 2>&1 | tee /tmp/ns-smoke-eg.$$
grep -q 'CONNECT tunnel failed, response 403' /tmp/ns-smoke-eg.$$; ok=$?; rm -f /tmp/ns-smoke-eg.$$
"$RUN" bash -c 'curl -sS -m 15 --noproxy "*" -o /dev/null https://example.com; echo "curl exit: $?"' 2>&1 | tail -2
check $ok "https://example.com is blocked (proxy answers 403; direct connection has no DNS/route)"
say "5/10 webfetch inside hae cannot reach a host that is not on the allowlist (harness unchanged, the sandbox is the boundary)"
wf https://example.com; [[ $? == 1 ]]; check $? "hae's webfetch tool was called and failed: https://example.com is unreachable"

say "6/10 hae lists the Context7 MCP tools (baked config registers the server)"
out=$("$RUN" --workdir /sandbox --timeout 300 -- hae run --format json --auto --model "$LIGHT" "List the exact names of all your tools whose name starts with context7_. Reply with just the names, one per line. Do not call any tool." 2>&1 </dev/null \
  | python3 -c '
import sys, json
print("".join(json.loads(l)["text"] for l in sys.stdin if l.startswith("{\"type\":\"text_delta\"")))')
echo "$out"
grep -q 'context7_resolve-library-id' <<<"$out" && grep -q 'context7_query-docs' <<<"$out"; check $? "context7_resolve-library-id and context7_query-docs are available inside the sandbox"

say "7/10 one real Context7 documentation query through hae"
ev=$(turn "Use context7_resolve-library-id for the library name 'requests', then context7_query-docs with the library id it returns and the query 'send a POST request with a JSON body'. Then answer in one sentence.")
echo "$ev" | grep -E 'tool_call_(started|finished)' | cut -c1-300   # display only; the checks below parse the full lines
finished context7_resolve-library-id false <<<"$ev" && finished context7_query-docs false <<<"$ev"; check $? "Context7 resolve-library-id and query-docs returned results"

say "8/10 webfetch of an allowlisted documentation page"
wf https://docs.python.org/3/library/textwrap.html; check $? "docs.python.org is reachable through hae's webfetch"

say "9/10 code hosting is blocked (webfetch through hae, and curl)"
ok=0
for u in https://github.com/psf/requests https://raw.githubusercontent.com/psf/requests/main/README.md; do wf "$u"; [[ $? == 1 ]] || ok=1; done
for u in https://github.com/psf/requests https://raw.githubusercontent.com/psf/requests/main/README.md; do
  "$RUN" bash -c "curl -sS -m 15 -o /dev/null -w '%{http_code}\n' $u 2>&1 | tr '\n' ' '; echo" | tee /tmp/ns-smoke-gh.$$; grep -q 'response 403' /tmp/ns-smoke-gh.$$ || ok=1; rm -f /tmp/ns-smoke-gh.$$
done
check $ok "github.com and raw.githubusercontent.com are blocked for hae's webfetch and for curl"

say "10/10 deny rules inside allowed hosts (package source views, Go playground)"
ok=0
for u in https://docs.rs/crate/serde/latest/source/src/lib.rs https://docs.rs/serde/latest/src/serde/lib.rs.html https://go.dev/play/; do wf "$u"; [[ $? == 1 ]] || ok=1; done
check $ok "docs.rs source views and go.dev/play are refused (403) although the hosts are allowed"
exit $fail
