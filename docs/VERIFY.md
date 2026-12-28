# The verdict: what hae says about each turn

Since 0.2, at the end of every completed turn hae says what the turn changed, what ran after the change and how it
ended. It reads this from its own record of the turn, never from the model's prose. That record is the **evidence
trace**; the one-line label is the **verdict**. Both are on by default, need no configuration, stay on your machine
and change nothing the model sees.

The design is `design/V0.2-ROADMAP.md` §B; what was measured is in
[`eval/verdict-replay.md`](eval/verdict-replay.md) (offline, M1) and [`eval/verdict.md`](eval/verdict.md) (live
runs, M2). Config keys are also listed in [ARCHITECTURE.md §6](ARCHITECTURE.md#6-configuration).

**Read this first:** `checked` means a program ran and exited 0; it is not verification. Only your own check, run by
hae, makes a turn `verified`.

## 1. The five classes

One per turn that ends `completed` or at the step limit (`max_steps`). A turn that failed, was interrupted or was
rejected gets none: the end reason already says what happened.

| Class | Means | TUI status segment |
|---|---|---|
| `verified` | Your declared check (`verify.command`, `--check`, or a `turn_end` hook that exited 0) ran after the turn and passed. | `✔ verified verify.command` (green) |
| `checked` | A program the model chose ran after the last change and exited 0 (or failed without printing anything). | `· checked python3` |
| `unchecked` | The turn changed files, and nothing ran after the last change. | `! unchecked` (yellow) |
| `failing` | The last program run after the last change failed (non-zero exit with output, a signal, a timeout, a tool error), or your declared check failed. | `✘ failing cargo 101` / `✘ failing verify.command 1` (red) |
| `no_change` | The turn changed no file. | `∅ no change` (dim) |

**How a turn is judged** (`crates/hae-core/src/verdict.rs::judge`):

1. Every tool call is a *change* (an applied `write` or `edit`; a `bash` call after which files under the project
   changed on disk), a *run* (a `bash` call of a program that is not look-only), a *look* (`bash` with only
   look-only programs: `ls`, `cat`, `grep`, `sed`, `echo`, `rm`, `cp`, `mv`, `test`, … the full list is `LOOK_ONLY`
   in `crates/hae-core/src/trace.rs`), a *read* (`read`, `glob`, `grep`, `list`) or *other* (`todowrite`,
   `webfetch`, `skill`, `task`, MCP tools, and any call you rejected).
2. No change → `no_change`. A change and no run after it → `unchecked`. Otherwise the last run decides: it failed →
   `failing`, else `checked`.
3. A non-zero exit with **no output** is an answer, not a failure (`grep` with no match, `diff`, `test`): `checked`.
4. Your declared check overrides 2 and 3, also for a turn that changed nothing: exit 0 → `verified`, anything else →
   `failing`.
5. A command hae cannot parse (`<unparsed>`, an interpreter reading a here-document) counts as a run: it must not
   pass for a look.

6. **A build-and-test that writes into the project is its own run** (T41-001). A `bash` call that changed files is
   also the run after that change when all of these hold, read from its trace record:
   - it exited 0 (not a non-zero exit, a signal, a timeout, or a masked pipeline exit);
   - its stored command is whole (shorter than the 256-character cut) and has no `||` and no background `&`;
   - its last list element (after the last `;`, `&&` or newline) is one simple command: not a pipeline, a subshell
     or an `if`/`for` body, with no output redirection other than to `/dev/…`;
   - that command's program, read through the wrappers `command`, `nice`, `nohup`, `time`, `timeout`, `env` and
     `stdbuf` (T40-007), is one the call ran (or its wrapper is), not look-only, not a file tool (`git`, `patch`,
     `tar`, `curl`, an editor, …: `NOT_A_CHECK` in `trace.rs`) and not a shell builtin that runs nothing a check
     could be (`:`, `exit`, `wait`, `set`, `eval`, `exec`, `builtin`, `xargs`, …: `NO_RUN`). `command -v` and
     `env -S` never qualify.

   So `cc -o run_tests … && ./run_tests` and a `cargo test` that rewrites `Cargo.lock` are `checked` on
   `run_tests` / `cargo`, while `./run_tests && sed -i … src.c`, `pytest; echo x >> a.py`, `make test > log`,
   `./run_tests | tail`, `./run_tests || true`, `cp …`, `cat > f <<EOF`, a failing build and an interpreter reading
   a here-document stay `unchecked`. The call is still the change: `protected_written` and `deliverable_missing`
   are judged on what it wrote, as before. In the live runs the old rule made 19 of 50 passing turns `unchecked`;
   replayed with this rule, 0 of 50 ([`eval/verdict.md`](eval/verdict.md), "After the fix").

Build outputs under `target/`, `node_modules/`, `__pycache__/`, `dist/`, `.venv/`, `venv/`, `.cache/`,
`.pytest_cache/`, `.ruff_cache/`, `.mypy_cache/`, `.git/` and `build/CMakeFiles/` are not seen at all; add your own build directories to `verify.ignore` (directory names, not
files). Neither is anything the project's own `.gitignore` or `.ignore` files exclude (below the project root, with
or without a git repository; not your global gitignore or `.git/info/exclude`), so a build writing only there is a
run, not a change. Two things are seen anyway (§6): a file matching `verify.protected` or named by the declared
check, and, once a turn has written an ignore file, everything that file would have hidden. A failing build-and-test that writes into the project stays `unchecked`, not `failing`: the exit of a
`a && b` chain does not say which command failed.

## 2. Flags and gaps

Flags are facts from your configuration or the file system; they never change the class.

| Flag | Set when | TUI |
|---|---|---|
| `protected_written` | A change touched a path matching `verify.protected`, or a script or test file the declared check's command names (§4). | `⚑ protected` |
| `deliverable_missing` | A `verify.deliverables` path does not exist when the turn ends. | `⚑ deliverable missing` |
| `vcs_restore` | A `bash` call ran `git checkout`, `git restore`, `git stash` or `git reset` this turn. | `⚑ vcs restore` |
| `lsp_errors_unresolved` | The last change got LSP errors (`lsp.enabled`) and nothing ran after it. | `⚑ lsp errors` |
| `outside_effect` | An MCP tool ran (or was called and failed) and is not believably read-only (below), or `task` ran: an effect Haecceity cannot see. The tools are in `outside_calls` and the summary (`called X: effect outside Haecceity`). It never changes the class: such a call is not a change, so a run after it earns nothing. | `⚑ outside effect` |

**MCP annotations are hints from the server, not proof** (T43-007). The MCP specification says a client must treat
them as untrusted unless it trusts the server, and a server can lie. Haecceity reads them for one thing only, to leave a
call out of `outside_effect`, and never for a permission or a plan-mode decision. An MCP call is an outside effect unless all of these hold: the call returned (a call that failed or timed out may
have acted first), its server marked the tool `readOnlyHint: true`, and the hints do not contradict that
(`destructiveHint` absent or `false`; any other value, or a non-bool `readOnlyHint`, means "not read-only"). A failed
call counts when it went to an MCP tool: the engine knows that live (the step's MCP tool names); replay, which has no
metadata for an error, counts a failed call to any tool that is not Haecceity's own, except the engine's `unknown tool`
answer.

Gaps are what hae could not see. The class still stands; a gap says how far to trust it. In the TUI any gap shows as
` ?` after the segment.

| Gap | Means |
|---|---|
| `compacted` | A compaction dropped the call the verdict rests on from the model's context (the trace still has it). |
| `truncated` | The last run's output was cut; a failure may be in the cut part. |
| `tree_scan_capped` | A working-tree scan stopped at its budget (§6), so a change may have been missed. |
| `exit_masked` | The last run ended in a filter (`… \| tail`, `\| grep`, `\| head`, …): the shell reported the filter's status, not the program's. |
| `subagent_unknown` | A `task` subagent this turn did not end `completed`, or its own evidence was `no_change`, `unchecked` or `failing`. |
| `trace_capped` | The trace file reached 4 MiB; later calls are judged from memory but not written. |
| `tree_unobserved` | Replay from an event stream (§7): no working-tree delta was recorded. |

## 3. Where you see it

| Where | What |
|---|---|
| `hae run --format text` | One stderr line after the answer: `[verdict] unchecked: nothing ran after the change to src/lib.rs (step 7)`. |
| `hae run --format json` | A `turn_verdict` event right before `turn_finished` (protocol 4; also when a rejected permission ask ended a turn that had changed or run something): `{"type":"turn_verdict","verdict":{"evidence":"failing","flags":[],"gaps":[],"last_change":{…},"last_run":{…},"check":{"source":"verify.command","exit":{"code":1},"duration_ms":6192},"changed_files":3,"flagged_paths":[],"backoff_ms":0,"tool_timeout_ms":0,"wall_ms":359194,"summary":"failing: verify.command exited 1; 3 files changed"}}`. |
| `hae run` exit status | 4 when the declared check failed, or with `verify.strict` when the class is `failing`, `unchecked` or `no_change` (§4). Without either, exit codes are those of 0.1. |
| TUI status line | The segment of §1 after the model and thinking segments, until the next turn starts; flags as `⚑ …`, gaps as ` ?`. |
| TUI transcript | One dim line under the answer with the summary. Not restored on `--continue`. |
| TUI evidence panel | `ctrl+g` (`tui.keybinds.evidence`) toggles it: the summary, the last change and the last run (`step 7   change  src/lib.rs`, `step 8   run     cargo  exit 101`), the check (`check    verify.command  exit 0  12.4 s` or `check    none`), `changed  N files`, flags with their paths, gaps. Typing goes on under it; Esc closes it while no turn runs. Before the first verdict it says `No verdict yet: it comes when a turn completes.` |
| `hae learn` | Per model: `evidence: verified N · checked N · unchecked N · failing N · no_change N · flags: …` from the ledger (`v` 2 lines). |
| `turn_end` hooks | Their stdin gains `verdict`: the provisional verdict before the hook ran ([EXTENSIONS.md §7](EXTENSIONS.md#7-hooks)). |
| A subagent's result | `<task agent="explore" status="completed" evidence="unchecked">…</task>`: the child's class, so a child that failed or changed nothing never comes back as a plain answer. |
| After a compaction | The summary ends with a `<trace-digest>` block written by hae (last changes, last runs with exit codes, the check, flags). This one is model-facing (§8). |

The summary line is built from fixed templates: `no_change: answered, nothing changed` (then `; looked at <paths and
programs>`, from `looked_at`, VD1); `unchecked: nothing ran
after the change to <path> (step <n>)`; `failing: <program> exited <n> after the change to <path>`; `checked:
<program> exited 0`; `verified: <source> passed in <x.x> s; <n> files changed`; `failing: <source> exited <n>; <n>
files changed`; then `; called <tools>: effect outside Haecceity` (VD1), `; flags: <tags> <first flagged path>` and
` (gaps: …)`, at most 120 characters.

## 4. Declaring your check

The check is the one command that says whether the work is done. hae runs it, not the model, once when the turn
ends (after the `turn_end` hooks), in the project root, with `sh -c`.

```sh
hae run --check "cargo test --offline" "fix the failing test in src/parse.rs"
echo $?        # 0 when the check passed, 4 when it failed
```

or in your settings file (the page shows the check in Settings › Checks and does not change it yet):

```jsonc
{ "verify": { "command": "pytest -q", "timeout_ms": 120000, "protected": ["tests/*"] } }
```

- Exit 0 → `verified`; any other exit, a signal or the timeout (`verify.timeout_ms`, default 300 000 ms, then the
  process group is killed) → `failing`, and `hae run` exits 4.
- It runs at `max_steps` too, and also when the turn changed nothing (the question is yours, not the model's).
- Environment: yours minus the key variables (`provider.api_key_env`) and `HAE_CONFIG_CONTENT`, plus
  `HAE_PROJECT_DIR`, `HAE_SESSION_ID`; stdin is the `turn_end` hook object with the provisional `verdict`. stdout
  and stderr (10 KiB each) go to the log only; the model is not told.
- `--check` also turns `verify.report` on for that run, so an explicit check always counts. A config
  `verify.command` with `verify.report: false` is off.
- A `turn_end` hook that exits 0 also counts as a check (`verified`, source `hook:<id>`), and one that asked to
  continue (exit 2) until the cap counts as a failed one. A hook never changes the exit code; with both, the
  `verify.command` decides.
- Protect what the check reads: list the tests in `verify.protected`. Of the in-project files the command names,
  these are flagged automatically (T38-002, narrowed by T41-002): a file the check executes (a command's program,
  `./run-tests.sh`, or an interpreter's first operand, `sh check.sh`, `python3 verify.py`) and a test-like file (in a
  `test`, `tests`, `spec`, `specs` or `__tests__` directory, or named `test*`, `*_test.*`, `*-test.*`,
  `*_tests.*`, `*-tests.*`, `*_spec.*`, `*-spec.*`, `*_specs.*`, `*-specs.*`, `*Test.*`, `*Tests.*`, `*Spec.*`,
  `*Specs.*`, `*.test.*`, `*.spec.*`; plural names since T40-008). Never the `-o`/`--output` file of a command in the check, and
  not other files: in `c++ -o run_tests test_sched.cpp job.cpp && ./run_tests` only `test_sched.cpp` is protected,
  so fixing `job.cpp` is not flagged. Files the command reaches indirectly (`make test` → `Makefile`, `cargo test`
  → `tests/`) or through a glob (`tests/*.c`) are not flagged.

**From a project config** a `verify.command` is code the repository supplies. hae asks once at session start
(`project_code`, showing the command and the files it names with their hashes; a changed file asks again), `hae run
--auto` always rejects it (`[permission] rejected project_code …`), a project `permission` rule cannot approve it, it
never replaces a check you defined, and it is dropped with `extensions.project: false`. Rejected → the error
`verify.command not approved; no declared check this session` and no check runs.

Exit codes of `hae run`: 0 the turn finished; 1 it failed; 2 invalid command line; 3 `--auto` stopped a doom loop; **4**
the declared check failed, or with `verify.strict` the verdict is `failing`, `unchecked` or `no_change`. A doom stop (3)
wins over 4; a turn without a verdict never exits 4.

## 5. Config keys

All under `verify`; all optional. In the page (`hae serve --open`), **Settings › Checks** shows them; **Remind the model to
check** (`verify.remind`) is changed there, the others in your own `~/.config/hae/hae.jsonc` for now.

| Key | Default | From a project config | Meaning |
|---|---|---|---|
| `verify.trace` | `true` | ignored with a warning | Write the trace file (§7). With `false` and `report` on, the verdict is still computed from memory. |
| `verify.report` | `true` | ignored with a warning | Compute and show the verdict (`turn_verdict`, `[verdict]`, TUI, ledger). `false` also turns a config `verify.command` off. |
| `verify.command` | `null` | asked once (§4) | Your check. `hae run --check CMD` sets it for one run. |
| `verify.timeout_ms` | `300000` | only for the project's own approved check | Kill the check after this. |
| `verify.protected` | `[]` | added to yours | Project-relative globs the turn must not change (`protected_written`). |
| `verify.deliverables` | `[]` | added to yours | Project-relative paths that must exist when the turn ends (`deliverable_missing`). |
| `verify.ignore` | `[]` | ignored with a warning | Extra directory names the working-tree scan skips. |
| `verify.remind` | `false` | ignored with a warning | One advisory reminder per turn (§8). |
| `verify.strict` | `false` | ignored with a warning | `hae run` exits 4 on `failing`, `unchecked` or `no_change` without a declared check. |
| `tui.keybinds.evidence` | `ctrl+g` | ignored (all of `tui.keybinds`) | The key that toggles the evidence panel. |

The warning reads `<file>: verify.<key> from a project config is ignored`: a repository cannot silence the report,
turn on model-facing text, change your exit codes or hide directories from the scan. A project's `protected` and
`deliverables` add to yours (an empty list removes nothing).

## 6. The working-tree scan

Files written by a shell or an interpreter (`python3 << EOF … open(…).write(…)`) are invisible in tool arguments. So
after each `bash` call hae walks the project root and records the regular files whose modification time is not older
than the call's start (with a one-second margin on file systems that keep whole seconds). It skips the directories of
§1, `verify.ignore` and what the ignore files of §1 exclude, does not follow symlinks and records nothing outside the root. Budget: 20 000 directory
entries or 250 ms per call; past either the delta is marked capped and the verdict gets `tree_scan_capped`. A
monorepo degrades to a gap, never to a wrong class. [`eval/verdict.md`](eval/verdict.md) gives the measured share of
capped scans on the eval tasks.

It does not see: writes outside the project root, writes by a background job after the call returned (the next
call's scan gets them), content changes that keep the modification time, writes by MCP tools until the next `bash`
call. 
An ignore rule cannot hide work from the verdict:

- If a `.gitignore` or `.ignore` of a scanned directory changed since the turn started, the rest of the turn is
  scanned without the ignore rules (so is plan mode). A turn that creates a project with its `.gitignore` therefore
  counts build output again until it ends.
- Files matching `verify.protected`, and the scripts and test files the declared check names, are searched for
  apart from the walk. Only directories a glob can reach are entered: `tests/*` costs `tests/`, but a glob starting
  with `*` (`*.env`) enters every directory, ignored ones too, reading names only (about 0.4 s with 50 000 ignored
  files), within 2 s; past that the delta is marked capped.

Not seen: a file that matches no such glob and was excluded by an ignore rule written before the turn, also when
git tracks it (force-added). A `write` or `edit` of an ignored file is always recorded.

## 7. The trace and `hae trace`

One append-only file per session: `<data_dir>/traces/<session>.jsonl` (`~/.local/share/hae/traces/` by
default), next to `sessions/`, outside the project so a repository cannot read or alter it. A header line
(`trace format 1`, printed by `hae --version`) and then typed records: turns, tool calls (class, paths, programs,
redacted command, exit, truncation, duration, working-tree delta, LSP error count), hooks, reminders, compactions,
subagents, checks and verdicts. A subagent's records go into the parent's file with `child` set.

**Never in the trace:** tool output, model text, prompts, diffs. Commands are cut to 256 characters after redaction:
the value of `NAME=value` and `--name=value` where the name is a key variable or ends in `KEY`, `TOKEN`, `SECRET` or
`PASSWORD`; `Bearer` tokens; `nvapi-` tokens; here-document bodies (kept as `<<EOF …>`). Paths are project-relative,
`<outside>` otherwise. The file stops taking call, hook and reminder records at 4 MiB (`trace_capped`).

```
$ hae trace show ses_…            # or a path to a trace file
turn step class  exit       command or path
1    1    look   -          list .
1    2    read   -          read manifest.cpp
1    9    change -          edit manifest.cpp
…
$ hae trace replay [--json] [--root DIR] [--protected GLOB]… FILE…
```

`show` prints one row per call (a subagent's marked `[sub]`) and each turn's verdict. `replay` recomputes the verdict
of every turn of a trace file, or of a `hae run --format json` event stream (any protocol version): one summary line
per turn, or one `Verdict` JSON object per line with `--json`. From an event stream there is no working-tree delta:
shell writes are read from the command (redirections, `tee`, `sed -i`, `cp`/`mv` targets), interpreter writes are not
seen, and every verdict carries `tree_unobserved`. Replay reads no config: `--protected` stands in for
`verify.protected`, deliverables are not checked, and the files a declared check names are not flagged. Neither
command needs an API key or a config.

## 8. What the model sees

By default, nothing: with `verify.remind: false` and no compaction, the request is byte for byte that of 0.1 (pinned
by `crates/hae-core/tests/extensions_off.rs`). Three things are model-facing:

- **The advisory reminder** (`verify.remind: true`, off by default). When a top-level turn is about to end
  `unchecked` or `failing` and no declared check will run, the model gets once per turn one more step with:
  ```
  <system-reminder>
  Nothing has run since the last change to {path}. Run the build or the tests now, or end the turn and say it is unchecked.
  </system-reminder>
  ```
  or
  ```
  <system-reminder>
  The last command after your last change failed: `{program}` exited {code}. Fix it, or end the turn and say it fails.
  </system-reminder>
  ```
  Never a loop: the second end ends the turn. No reminder for `no_change`, for flags, at `max_steps` or in a subagent.
  Measured in M2 with no effect (3 of 16 reminded turns improved, 13 of the 16 reminded about a build output, which
  T41-001 no longer reminds about), so it stays off by default: [`eval/verdict.md`](eval/verdict.md).
- **The compaction digest.** A compaction summary ends with hae's `<trace-digest>` (`changes:`, `runs:`, `check:`,
  `flags:`; at most 8 changes and 8 runs of the session, under 600 tokens). It is there whenever the trace or the
  report is on.
- **The subagent `evidence` attribute** on a `task` result, about 4 tokens, only when a subagent exists.

## 9. What the verdict does not detect

Said plainly, because the label is only as good as its limits:

- **Whether the model's own check was the right check.** A test that tests the wrong thing, a script that prints
  `5 passed`, `python3 -c "print('ok')"`: all `checked`. In the benchmark data behind this design, 9 of 19 false
  completions were of this kind.
- **Short circuits**: an early `exit(0)`, a stub that makes a test trivially pass, hard-coded outputs.
- **Tests edited to pass**, unless you listed them in `verify.protected` or the check names them (then
  `protected_written`).
- **What a program that wrote files did.** A generator (`python3 gen.py` writing the deliverable) that exits 0 is
  its own run (§1 rule 6) and the turn is `checked`, as it already was when it wrote outside the project.
- **Anything the model says.** Its prose is never read.
- **Correctness of a text answer.** A turn that answers without changing files is `no_change` or, with a check,
  whatever the check says.
- **A pipeline that hides its exit** (`exit_masked`, a gap, not a class) and **writes outside the project root**.

## 10. Gaming

A model can game the verdict up to these limits, and the class names are chosen so the label stays true:

- `true`, `echo ok`, `ls` after an edit are look-only: they do not make a turn `checked`.
- Any program that exits 0 makes it `checked`; that is why it is not called verified, and why the panel shows the
  program.
- Only `verified` resists, because hae runs your command on your files, and only as far as the model cannot change
  what the command reads: protect the tests (`verify.protected`); the scripts and test files the command names are
  flagged when changed (§4). The model cannot change the command itself through tools (config edits ask), but `bash` writing your
  config or the trace file under `<data_dir>` is a known gap of 0.1 and 0.2, documented, not prevented.
- A repository cannot silence the report or turn on the reminder (§5).

The verdict is a guard against honest mistakes and overclaiming, not a security control.
