# Nemotron eval baseline

**Date:** 2026-11-11. **Harness:** `nemo` built from `e42bbfb` (`cargo build --release`), run as
`nemo run --format json --auto <prompt>` in a fresh temp dir per task. **Caps:** 25 agent steps (`agent.build.steps`),
300 s wall clock. **Runner:** `eval/run.sh` (see `eval/run.sh --help`). Raw event logs are in `eval/results/<run-id>/`
(gitignored).

| Run id | Model | Purpose |
|---|---|---|
| `ultra` | `nvidia/nemotron-3-ultra-550b-a55b` (default) | main baseline |
| `lightning` | `nvidia/nemotron-3.5-lightning-30b-a3b` | smaller/faster model |
| `bolt` | `nvidia/nemotron-3.5-bolt-e4b` | extra: smallest, no thinking. Run because the first two saturated the suite |
| `ultra-steps3` | Ultra, `--steps 3`, `rust-fix` only | probe of the max-steps path |
| `smoke` | Ultra, `py-fix` only | runner smoke test (passed, 8 steps) |

**API budget:** 26 `nemo run` invocations (1 + 8 + 8 + 8 + 1), about 220 chat requests in total. One HTTP 502 was retried
successfully. No 429s, no permanent errors.

## Suite

12 tasks in `eval/tasks/`, 2 per language. Each language has a *fix* task (fix the bugs in existing code so a failing test
passes) and a *feature* task (implement something across 2 files that an existing test exercises). Each task has a starter
project, a prompt that names the verify command, an objective check (compile + tests), a `protected` list of test files
that the runner restores before checking (editing the tests cannot pass a task), and a `solution/` overlay.
`eval/run.sh --verify` confirms, without the API, that every starter fails and starter+solution passes. It does that for
all 8 runnable tasks.

**Toolchains:** `cc`/`clang`, `c++`, `python3`, `cargo` present. **`dotnet` and `go` are not installed**, so C# and Go are
**SKIPPED** (their task definitions and solutions exist but are unverified).

## Results

### Pass rate per language

| Language | Ultra | Lightning | Bolt |
|---|---|---|---|
| C | 2/2 | 2/2 | 1/2 |
| C++ | 2/2 | 2/2 | 0/2 |
| C# | SKIPPED | SKIPPED | SKIPPED |
| Go | SKIPPED | SKIPPED | SKIPPED |
| Python | 2/2 | 2/2 | 0/2 |
| Rust | 2/2 | 2/2 | 0/2 |
| **Total** | **8/8** | **8/8** | **1/8** |

### Totals over the 8 runnable tasks

| Model | Steps | Tool calls | Tool errors | Prompt tok | Completion tok (reasoning) | Wall s |
|---|---|---|---|---|---|---|
| Ultra | 56 | 61 | 0 | 324,394 | 11,715 (3,148) | 245 |
| Lightning | 77 | 69 | 1 | 429,667 | 31,253 (18,915) | 493 |
| Bolt | 76 | 74 | 10 | 390,610 | 14,472 (0) | 259 |

Steps = model calls (the last, tool-free answer step included). Tokens are summed over each step's `usage_updated`.
Every step resends the full history, so prompt tokens grow roughly quadratically with steps. The fixed overhead
(system prompt + 9 tool schemas) is ~4.2k tokens per step on Ultra/Lightning and ~3.6k on Bolt.

### Per task: Ultra (`nvidia/nemotron-3-ultra-550b-a55b`)

| Task | Lang | Kind | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s | End |
|---|---|---|---|---|---|---|---|---|---|
| c-feature | C | feature | PASS | 6 | 7 (0) | 31528 | 1161 (193) | 23.5 | completed |
| c-fix | C | fix | PASS | 7 | 8 (0) | 37650 | 1306 (323) | 22.9 | completed |
| cpp-feature | C++ | feature | PASS | 5 | 6 (0) | 27247 | 913 (197) | 14.6 | completed |
| cpp-fix | C++ | fix | PASS | 8 | 8 (0) | 44884 | 1387 (435) | 28.1 | completed |
| py-feature | Python | feature | PASS | 6 | 7 (0) | 32753 | 1148 (194) | 18.8 | completed |
| py-fix | Python | fix | PASS | 6 | 6 (0) | 31296 | 1322 (494) | 22.6 | completed |
| rust-feature | Rust | feature | PASS | 6 | 7 (0) | 32831 | 1370 (316) | 35.2 | completed |
| rust-fix | Rust | fix | PASS | 12 | 12 (0) | 86205 | 3108 (996) | 79.4 | completed |

### Per task: Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`)

| Task | Lang | Kind | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s | End |
|---|---|---|---|---|---|---|---|---|---|
| c-feature | C | feature | PASS | 8 | 7 (0) | 41373 | 1615 (261) | 34.9 | completed |
| c-fix | C | fix | PASS | 7 | 6 (0) | 35271 | 2005 (1035) | 28.1 | completed |
| cpp-feature | C++ | feature | PASS | 10 | 9 (0) | 55932 | 2697 (841) | 45.8 | completed |
| cpp-fix | C++ | fix | PASS | 12 | 11 (0) | 69528 | 9689 (8224) | 116.7 | completed |
| py-feature | Python | feature | PASS | 11 | 10 (0) | 63865 | 2103 (478) | 35.5 | completed |
| py-fix | Python | fix | PASS | 10 | 9 (0) | 54765 | 2678 (1261) | 51.8 | completed |
| rust-feature | Rust | feature | PASS | 10 | 9 (1) | 55395 | 2265 (522) | 37.7 | completed |
| rust-fix | Rust | fix | PASS | 9 | 8 (0) | 53538 | 8201 (6293) | 142.1 | completed |

### Per task: Bolt (`nvidia/nemotron-3.5-bolt-e4b`)

| Task | Lang | Kind | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s | End |
|---|---|---|---|---|---|---|---|---|---|
| c-feature | C | feature | FAIL | 8 | 9 (0) | 37954 | 1885 (0) | 30.8 | completed |
| c-fix | C | fix | PASS | 9 | 8 (0) | 43466 | 1157 (0) | 23.9 | completed |
| cpp-feature | C++ | feature | FAIL | 7 | 8 (0) | 33731 | 1375 (0) | 26.3 | completed |
| cpp-fix | C++ | fix | FAIL | 6 | 5 (0) | 24456 | 1198 (0) | 21.3 | completed |
| py-feature | Python | feature | FAIL | 19 | 18 (9) | 119967 | 4647 (0) | 74.2 | completed |
| py-fix | Python | fix | FAIL | 13 | 12 (1) | 66836 | 1522 (0) | 33.2 | completed |
| rust-feature | Rust | feature | FAIL | 7 | 8 (0) | 31762 | 985 (0) | 17.8 | completed |
| rust-fix | Rust | fix | FAIL | 7 | 6 (0) | 32438 | 1703 (0) | 31.6 | completed |

### Max-steps probe (Ultra, `--steps 3`, rust-fix)

FAIL, `max_steps`, 3 steps, 3 tool calls, 19.2 s. See failure mode 6 and bug T2-002.

**Caveat:** one sample per task and model, at temperature 1.0. Ultra and Lightning saturate this suite, so it shows they
drive the harness reliably on small tasks but cannot tell them apart. Harder multi-file tasks are needed for that.

## Failure-mode analysis

Counts are over all 26 runs. Quotes come from `eval/results/<run>/<task>/events.jsonl`.

1. **Malformed tool-call JSON: none.** 0 of 215 tool calls failed to parse. Bolt formats arguments with spaces
   (`{"pattern": "**/*.py"}`), Ultra/Lightning compactly. Both are fine because the harness parses with `serde_json`.

2. **Wrong parameter types/names: 1 (Lightning) + 2 semantic (Bolt).**
   - Lightning, rust-feature step 8: `"timeout":"120000"` (a string) →
     `arguments for bash do not match its schema: at /timeout: "120000" is not of types "null", "integer"`. The model
     repeated the call without `timeout` and succeeded, at the cost of 1 step. Coercing numeric strings would have
     saved it.
   - Bolt, cpp-fix steps 1-2: `{"pattern": "\"**/*.hpp\""}`, with literal quotes inside the pattern → `No files found`.
     Bolt concluded the files did not exist and later stopped.
   - No wrong tool names in normal steps. The only invented name is `exec`, which appeared as text on the tool-less
     max-steps step (mode 6).

3. **Edit misses (`oldString` not found): 10, all Bolt; Ultra and Lightning had 0.**
   - py-feature: 9 misses. 7 of them send the *original* `class Square` body, although Bolt had already rewritten
     `Square.area`/`perimeter` at steps 4-5, so it is editing from stale memory. That `oldString` also has trailing
     spaces on its blank lines (`"self.side = side\n        \n    def area"`). **No fallback could have matched
     correctly**: the code lines themselves differ (`self.side**2` vs `self.width * self.height`), and the `block_anchor`
     last-line anchor is absent. The other 2 misses use the `read` footer as an anchor:
     `"oldString": "(End of file - total 27 lines)"`. Bolt treats the line inside `<content>` as file text.
   - py-fix step 7: `{"oldString": "ello_orld", "newString": "hello-world"}`. Bolt tried to edit the *test output* into
     the source. The reply also contained the misleading hint "newString is already in the file, so this edit may
     already be applied." (bug T2-003).
   - **Fallback that matched wrongly**: Bolt py-fix step 8 sent an `oldString` that starts mid-line and has a 5-space
     indent where the file has 4. `line_trimmed` matched, and the replacement dropped the indentation
     (`+return re.sub(...)` at column 0) → `SyntaxError: 'return' outside function`. This is a harness defect (bug
     T2-001): the fallback turned a correct fix into a failure.

4. **Destructive "insert by replace" edits: Bolt in 4/8 tasks (the main cause of Bolt failures).** To add code, Bolt
   picks an existing line as `oldString` and puts *only the new code* in `newString`, which deletes the anchor:
   - c-feature step 4 replaced `void str_upper(...) {...}` with `count_words` → link error `"_str_upper", referenced from`.
   - cpp-feature step 3: `{"oldString": "bool operator==(const Matrix& other) const;", "newString": "Matrix transpose() const;"}`
     → `invalid operands to binary expression ('Matrix' and 'Matrix')`.
   - rust-feature step 3 replaced the line `pub fn mean(xs: &[f64]) -> Option<f64> {` with a whole `median` function
     → `unexpected closing delimiter`. Steps 4-5 replaced `pub mean` with `pub median` instead of adding a field.
   - py-feature steps 4-5 overwrote `Square.area`/`perimeter` with Rectangle code.

5. **Premature stop: all 7 Bolt failures end `completed` with an announced but unexecuted action.** Examples:
   rust-fix step 7: "The `to_roman` function seems to be producing incorrect results … " (todo list written, 0 edits made).
   c-feature step 8: "I need to restore the original `str_upper` implementation … " then the turn ends. cpp-fix
   step 6 diagnoses both bugs correctly ("Line 23: `bool full() const { return size_ == N - 1; }` …") and never edits.
   The harness ends a turn on any assistant message without tool calls (OpenCode parity), so "I will now …" ends the
   run. Ultra and Lightning never did this.

6. **Max-steps step yields tool-call markup (harness, bug T2-002).** With `--steps 3`, the last step's request has
   `tool_choice:"none"`. Its prompt shrank from 4,387 to **1,970** tokens: the hosted template drops the tools. Ultra
   then answered with
   `"Let me first run the tests … <tool_call>\n<function=exec>\n<parameter=command>\ncargo test --offline …"`,
   not the summary `MAX_STEPS_PROMPT` asks for.

7. **Loops / doom loops: one, Bolt py-feature.** 7 identical failing `edit` calls (steps 6-7, 9-10, 12-14, with `read`s
   between). The doom-loop check (3 *consecutive* identical calls) fired once, at step 14, and `--auto` approved it
   (`"permission":"doom_loop" … "reply":{"type":"once"}`), so in headless mode the guard has no effect. The `read`s in
   between reset the consecutive count.

8. **Over-long reasoning: Lightning.** cpp-fix step 5 produced **14,043 reasoning characters** (8,224 reasoning tokens
   for the task) before emitting a `todowrite`. rust-fix: 6,293 reasoning tokens, 142 s for a 9-step task. Ultra's
   largest step was 1,648 characters. Lightning's completion tokens are 2.7× Ultra's and its wall time 2×, mostly
   reasoning. Bolt has no thinking (`reasoning_tokens` always 0).

9. **Wasted steps (all models).** Re-reading files or re-running tests after they already passed: Ultra py-fix step 7
   and cpp-fix step 7 re-`read` the fixed file after "all tests passed". Lightning cpp-feature steps 8-9 re-read and
   re-ran the passing test. Lightning issues one tool call per step (0 parallel steps out of 69, because
   `parallel_tool_calls` is off for Lightning in `KNOWN_MODELS`). Ultra batched reads in 8 of 48 tool steps. That
   accounts for most of Lightning's +21 steps vs Ultra.

10. **Max-steps hits:** none at 25 steps (the longest run was 19 steps, Bolt py-feature). **Permission problems:** none
    (`--auto`). **API errors / rate limits:** one `server error (502): Upstream request failed.`, retried after 2.1 s
    (Lightning cpp-feature). No 429s. **Context issues:** none. The largest prompt was ~12k tokens against a reported
    262,144 (65,536 for Bolt) window, and no compaction ran.

**Model mistakes the harness handled well:** Ultra rust-fix introduced a `u32` underflow
(`total -= v` → "attempt to subtract with overflow"), read the panic and fixed it with `i32` in 3 more steps.

## Recommended harness changes for Nemotron (prioritized)

1. **Fix fuzzy-edit indentation (T2-001).** Re-indent `newString` by the matched block's leading whitespace when a
   line-based fallback wins. *Evidence:* Bolt py-fix step 8, a correct fix turned into a `SyntaxError`.

2. **Make the `edit` description explicit about inserting.** Add near the top of the `edit` description:
   "`newString` replaces `oldString` completely. To ADD code, include the anchor text in BOTH `oldString` and
   `newString` (for example `oldString: "}\n"`, `newString: "}\n\nfn new() {...}\n"`), or use `write` with the full
   file." Also fix the description's wrong error text ("oldString not found in content" vs the actual "Could not find
   oldString in the file …"). *Evidence:* mode 4, the dominant Bolt failure (4/8 tasks). Optionally add an `insert`
   mode (`insertAfter: "<anchor>"`) to the edit schema.

3. **Don't end the turn on announced intent.** If an assistant message has no tool calls, the model is small or thinking
   is off, and the text ends with an announced next action ("I will", "Let me", "I need to", "Next,"), inject one
   `<system-reminder>` user message ("You described a next step but did not call a tool. Either call the tool now or
   state that the task is complete.") and continue, at most once per turn. Also add to the base prompt:
   "Keep working until the task is verified. Do not end your turn after describing what you will do." *Evidence:* mode 5,
   all 7 Bolt failures.

4. **Fix the max-steps step (T2-002).** Keep tools with `tool_choice:"auto"`, send `MAX_STEPS_PROMPT` as a user
   message, and strip `<tool_call>` markup from the final text. *Evidence:* mode 6 (prompt 4,387 → 1,970 tokens, raw
   `<function=exec>` answer).

5. **Make the doom-loop guard work headless and across interleaved calls.** In `nemo run --auto`, answer `doom_loop`
   with `Reject{feedback: "You have sent this identical call N times and it failed each time. Re-read the file and
   change your approach."}` instead of `Once`. Count identical *failing* calls per turn rather than only consecutive
   ones. *Evidence:* mode 7, 7 identical failing edits and one auto-approved doom prompt.

6. **Lenient argument coercion.** Before schema validation, coerce `"120000"` → `120000` for integer fields and strip one
   layer of surrounding quotes from `glob`/`grep` patterns (`"\"**/*.hpp\""`). *Evidence:* mode 2 (Lightning
   rust-feature step 8, Bolt cpp-fix steps 1-2).

7. **Move the `read` footer out of `<content>`.** Emit `(End of file - total N lines)` after `</content>`, or as
   `<total_lines>N</total_lines>`, so models don't take it for file text. *Evidence:* Bolt py-feature steps 16-18.

8. **Cap reasoning for Lightning.** Set a per-model `reasoning_budget` (e.g. 2048, honoured per
   docs/research/nemotron.md §4) or enable thinking only on the first step and after tool errors. *Evidence:* mode 8
   (14k-character single-step reasoning, 2× Ultra's wall time).

9. **Tighten the stop condition in the prompt.** Add: "When the verify command passes, reply with a short summary. Do
   not re-read files or re-run passing tests." *Evidence:* mode 9 (redundant reads/runs after passing tests on every
   model, about 1 step per task).

10. **Treat Bolt as unsuitable for the `build` agent.** At 1/8 pass rate, at most offer it as a `plan`/sub-agent model,
    or warn in `nemo models`. Keep Ultra as the default: 8/8 with the fewest steps (56), zero tool errors, and the
    shortest wall time.

Sampling was not varied (all runs used the `KNOWN_MODELS` defaults: temperature 1.0, top_p 0.95, thinking on except
Bolt). A temperature/thinking sweep on a harder suite is the next experiment.

## Bugs filed

| ID | Severity | Summary | Failing test |
|---|---|---|---|
| T2-001 (`docs/bugs/T2-001.md`) | high | fuzzy `edit` fallback drops the matched lines' indentation | `crates/nemo-tools/tests/eval_bugs.rs::fuzzy_edit_keeps_indentation_of_matched_lines` |
| T2-002 (`docs/bugs/T2-002.md`) | medium | max-steps step returns raw `<tool_call>` markup instead of a summary | repro via `eval/run.sh --steps 3 rust-fix` (needs API) |
| T2-003 (`docs/bugs/T2-003.md`) | low | "newString is already in the file" hint fires on unrelated substrings | `crates/nemo-tools/tests/eval_bugs.rs::not_found_hint_ignores_unrelated_occurrence_of_new_string` |

## Reproduce

```sh
cargo build --release
eval/run.sh --verify                                         # task sanity, no API
NEMO_EVAL_ENV_FILE=/abs/path/.env eval/run.sh --run-id ultra # default model, all tasks
NEMO_EVAL_ENV_FILE=/abs/path/.env eval/run.sh --run-id lightning --model nvidia/nemotron-3.5-lightning-30b-a3b
```

The runner passes the key file to `nemo` through `NEMO_CONFIG_CONTENT` (`provider.env_file`,
`api_key_env: ["NVIDIA_API_KEY","key"]`). It points `XDG_CONFIG_HOME` at an empty dir so a global config cannot change
the run. The key itself is never read or logged by the runner.
