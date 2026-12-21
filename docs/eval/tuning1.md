# Nemotron eval: tuning round 1

**Date:** 2026-11-12. **Harness:** `nemo` built once from `860f6cb` (main with tuning round 1: `873ba1b` tools, `bb4e29e`
core), `cargo build --release`. The binary was copied out of the worktree, and every run used that copy through
`eval/run.sh --nemo <copy>`. It ran exactly as in [baseline.md](baseline.md), [retest.md](retest.md) and
[retest2.md](retest2.md): `nemo run --format json --auto`, one fresh temp dir per task, 25 steps, 300 s. The same 8
runnable tasks were used. C# and Go stay **SKIPPED** (`dotnet`/`go` not installed). The raw logs are in
`eval/results/tuning1-{ultra,lightning,bolt1,bolt2,bolt3}/` (gitignored).

**API budget:** 40 `nemo run` invocations: Ultra ×8, Lightning ×8, Bolt ×24 (3 runs). There were no 429s, no retries
and no `error` events, and every process exited 0. Ultra and Lightning have one sample per task at temperature 1.0, so a
few steps, a few tokens or a single-task flip is noise. Bolt was run 3 times because its earlier totals (1/8, 2/8, 4/8)
moved by sampling alone.

**What round 1 changed:**
1. The `edit` description now explains how to insert code.
2. Lenient argument coercion.
3. The `read` footer moved outside `<content>`.
4. A one-time intent reminder.
5. A doom-loop guard that counts identical failing calls and rejects them in headless `--auto`.
6. `reasoning_budget` 2048 for Lightning.
7. Two prompt lines on when to stop.
8. A `nemo models` note for Bolt.

## Pass rate per language (baseline → re-test → re-test 2 → tuning 1)

Lightning was not run in re-test 2, so its last earlier value is the re-test. Bolt's tuning-1 column lists the 3 runs.

| Language | Ultra | Lightning | Bolt (runs 1 / 2 / 3) |
|---|---|---|---|
| C | 2/2 → 2/2 → 2/2 → 2/2 | 2/2 → 2/2 → 2/2 | 1/2 → 1/2 → 2/2 → 0/2, 0/2, 1/2 |
| C++ | 2/2 → 2/2 → 2/2 → 2/2 | 2/2 → 2/2 → 2/2 | 0/2 → 0/2 → 1/2 → 1/2, 0/2, 2/2 |
| C# | SKIPPED | SKIPPED | SKIPPED |
| Go | SKIPPED | SKIPPED | SKIPPED |
| Python | 2/2 → 2/2 → 2/2 → 2/2 | 2/2 → 2/2 → 2/2 | 0/2 → 1/2 → 0/2 → 0/2, 0/2, 0/2 |
| Rust | 2/2 → 2/2 → 2/2 → 2/2 | 2/2 → 2/2 → 2/2 | 0/2 → 0/2 → 1/2 → 1/2, 0/2, 0/2 |
| **Total** | **8/8 → 8/8 → 8/8 → 8/8** | **8/8 → 8/8 → 8/8** | **1/8 → 2/8 → 4/8 → 2/8, 0/8, 3/8** (mean 1.67, range 0-3) |

## Totals over the 8 tasks

| Model | Steps | Tool calls | Tool errors | Prompt tok | Completion tok | Reasoning tok | Wall s | Ended `max_steps` |
|---|---|---|---|---|---|---|---|---|
| Ultra (base → rt → rt2 → **t1**) | 56 → 54 → 57 → **53** | 61 → 61 → 65 → **59** | 0 → 0 → 0 → **0** | 324,394 → 300,554 → 324,193 → **302,412** | 11,715 → 11,290 → 12,442 → **11,864** | 3,148 → 3,136 → 4,098 → **3,866** | 245 → 244 → 253 → **229** | 0 |
| Lightning (base → rt → **t1**) | 77 → 75 → **91** | 69 → 67 → **83** | 1 → 1 → **1** | 429,667 → 422,632 → **587,641** | 31,253 → 25,549 → **45,768** | 18,915 → 14,216 → **31,433** | 493 → 380 → **739** | 0 |
| Bolt (base → rt → rt2) | 76 → 115 → 137 | 74 → 116 → 131 | 10 → 39 → 25 | 390,610 → 690,864 → 854,090 | 14,472 → 18,381 → 24,937 | 0 → 0 → 3,561 | 259 → 342 → 428 | 0 → 3 → 3 |
| **Bolt t1, mean (range)** | **105 (93-120)** | **101 (89-114)** | **33 (17-45)**, of which doom rejections 15 (6-29) | **704,850 (606,430-845,277)** | **19,822 (18,135-20,985)** | 127 (0-382) | **337 (310-370)** | **2 (1-4)** |

Since round 1, a doom-loop rejection reaches the model as a failed tool call, so it counts in "tool errors". Without the
46 rejections, Bolt had 18 real tool failures per run on average (11, 27 and 16), against 25 in re-test 2.

## Per task

### Ultra (`nvidia/nemotron-3-ultra-550b-a55b`), re-test 2 → tuning 1

| Task | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s |
|---|---|---|---|---|---|---|
| c-feature | PASS → PASS | 6 → 6 | 7 → 8 (0) | 31673 → 32643 | 1029 (163) | 29.7 → 16.8 |
| c-fix | PASS → PASS | 7 → 7 | 9 → 8 (0) | 38136 → 39150 | 1254 (255) | 26.7 → 24.7 |
| cpp-feature | PASS → PASS | 7 → 5 | 10 → 6 (0) | 39778 → 27920 | 949 (210) | 27.2 → 16.7 |
| cpp-fix | PASS → PASS | 8 → 7 | 8 → 7 (0) | 44790 → 39028 | 1582 (737) | 41.5 → 33.1 |
| py-feature | PASS → PASS | 6 → 6 | 7 → 7 (0) | 32595 → 33140 | 1013 (166) | 18.5 → 25.9 |
| py-fix | PASS → PASS | 7 → 7 | 7 → 7 (0) | 37389 → 38382 | 1582 (727) | 30.1 → 26.9 |
| rust-feature | PASS → PASS | 6 → 6 | 7 → 7 (0) | 32716 → 33609 | 1360 (202) | 18.6 → 27.4 |
| rust-fix | PASS → PASS | 10 → 9 | 10 → 9 (0) | 67116 → 58540 | 3095 (1406) | 60.9 → 57.3 |

### Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`), re-test → tuning 1

| Task | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s |
|---|---|---|---|---|---|---|
| c-feature | PASS → PASS | 8 → 10 | 7 → 9 (0) | 42354 → 56777 | 4377 (2364) | 24.1 → 68.3 |
| c-fix | PASS → PASS | 10 → 8 | 9 → 7 (0) | 53554 → 42517 | 2336 (1253) | 34.9 → 31.5 |
| cpp-feature | PASS → PASS | 9 → 10 | 8 → 9 (1) | 49921 → 54769 | 1737 (573) | 23.9 → 26.8 |
| cpp-fix | PASS → PASS | 11 → **15** | 10 → 14 (0) | 64983 → 100482 | 13342 (**11322**) | 79.9 → **219.4** |
| py-feature | PASS → PASS | 8 → 8 | 7 → 7 (0) | 43375 → 44029 | 1565 (393) | 22.2 → 20.9 |
| py-fix | PASS → PASS | 8 → 11 | 7 → 10 (0) | 39970 → 60873 | 3364 (1910) | 39.2 → 62.1 |
| rust-feature | PASS → PASS | 10 → 8 | 9 → 7 (0) | 56346 → 44439 | 1705 (331) | 49.1 → 24.1 |
| rust-fix | PASS → PASS | 11 → **21** | 10 → 20 (0) | 72129 → 183755 | 17342 (**13287**) | 106.2 → **286.3** |

The one tool error is a model typo (cpp-feature step 4: a `read` of `/private/var/folders/fy/z1np191sq6…`, with 2
characters of the temp path missing). It triggered an `external_directory` ask, which `--auto` approved, and the read
returned "File not found".

### Bolt (`nvidia/nemotron-3.5-bolt-e4b`), 3 runs

Each cell gives the result and steps for runs 1 / 2 / 3. The re-test 2 result is shown for reference.

| Task | Re-test 2 | Tuning 1 runs (steps) | Pass | How the failures ended |
|---|---|---|---|---|
| c-feature | PASS | F (15) / F (25) / P (20) | 1/3 | false "done" claim; max_steps |
| c-fix | PASS | F (1) / F (1) / F (1) | **0/3** | pseudo-markup at step 1, all 3 runs |
| cpp-feature | FAIL | F (23) / F (25) / P (19) | 1/3 | empty answer after a doom rejection; max_steps |
| cpp-fix | PASS | P (11) / F (1) / P (16) | 2/3 | pseudo-markup at step 1 |
| py-feature | FAIL | F (25) / F (25) / F (25) | 0/3 | max_steps ×3 (stale `oldString`) |
| py-fix | FAIL | F (2) / F (1) / F (1) | 0/3 | empty answer at step 2; pseudo-markup ×2 |
| rust-feature | PASS | P (15) / F (25) / F (20) | 1/3 | max_steps; gave up ("failed due to string matching inconsistencies with the `edit` tool") |
| rust-fix | FAIL | F (1) / F (17) / F (1) | 0/3 | pseudo-markup ×2; false "done" claim with a test failing |

## New failure mode: Bolt answers with pseudo tool-call markup (T6-001)

**11 of the 24 Bolt task runs ended in 1-2 steps with 0 edits.** 9 of them made no tool call on step 1 and wrote the call
as text instead. Each was reported as `completed`, exit code 0:

- `<execute_bash>\ncc -std=c11 -Wall -Werror -o test_stats test_stats.c stats.c && ./test_stats\n</execute_bash>` (bolt3 c-fix)
- `<execute_tool>\nglob{pattern: "**/*.rs"}\n</execute_tool>` (bolt3 rust-fix)
- `<execute_bash>\nls -R\n</execute_bash>` (bolt2 py-fix)

The other 2 sent an **empty** answer: bolt1 py-fix after one `list` call, and bolt1 cpp-feature right after a doom-loop
rejection. It hits only the *fix* tasks: c-fix 3/3, py-fix 3/3 (2 markup, 1 empty), rust-fix 2/3, cpp-fix 1/3. This one
mode costs Bolt more than any round-1 change gained. c-fix had passed in all 3 earlier runs, and now it fails in all 3.

Across the 24 earlier Bolt runs (baseline, re-test, re-test 2), only one comparable run exists. Re-test rust-fix ended
after 1 step with 21 completion tokens, and its log is gone. That makes 9/24 now against at most 1/24 before. The step-1
request changed only through round 1: the 2 prompt lines and the longer `edit` description raised the step-1 prompt from
3,629 to 3,780-3,810 tokens. The correlation is strong, but these runs cannot show which change causes it. The harness
gap is certain, though. The new intent reminder looks only for English intent phrases, so it lets a markup answer or an
empty answer end the turn. Filed as T6-001 (`docs/bugs/T6-001.md`).

## Evidence per tuning change

### 1. Edit description: inserting (`873ba1b`). No measurable effect on destructive insert-by-replace

The check: every applied `edit` whose `newString` keeps none of the non-trivial lines of `oldString`. Legitimate one-line
fixes, such as `size_ == N - 1` → `size_ == N`, were removed by hand.

| | Ultra | Lightning | Bolt (3 runs) |
|---|---|---|---|
| destructive insert-by-replace | 0 | 0 | **7 of 12 feature-task runs**: c-feature ×3, cpp-feature ×3, rust-feature ×1 |
| anchor kept in both strings (the pattern the description shows) | 4 feature tasks | 4 feature tasks | 7 task runs (14 edits) |

The same two edits recur in every run:

- cpp-feature (×3): `{"oldString": "    bool operator==(const Matrix& other) const;", "newString": "    Matrix transpose() const;"}`.
  In runs 1 and 3, the next step also replaced the whole `Matrix::operator==` body with `Matrix::transpose`.
- c-feature (×3): `{"oldString": "/* Uppercase ASCII letters of s in place. */\nvoid str_upper(char *s);", "newString": "/* Count words in string s … */\nsize_t count_words(const char *s);"}`.
  bolt2 swapped the declaration back at step 11 (`count_words` → `str_upper`), then replaced the `str_upper` body
  with `count_words` at step 14.

The baseline had this mode in 4/8 Bolt tasks, all of them feature tasks. Now it is in 7/12 feature-task runs, so the rate
is unchanged. 3 of those 7 runs repaired the damage and passed (bolt1 rust-feature, bolt3 c-feature, bolt3 cpp-feature).
Bolt does use the anchor-in-both pattern for some inserts, but in the same runs it still replaces a declaration when it
wants to add one. Ultra and Lightning never made a destructive edit, as before.

Edit misses (`Could not find oldString`) were 10 / 16 / 11 per Bolt run (mean 12.3), against 13 in re-test 2 and 10 in
the baseline. "Multiple matches" appeared 0 / 4 / 0 times. Ultra and Lightning had 0 edit errors in 39 edits.

### 2. Lenient argument coercion (`873ba1b`). Did not fire

No call in the 40 runs sent a string for an integer or boolean field (`offset`, `limit`, `timeout`, `replaceAll`) or a
quoted `glob`/`grep` pattern, so the coercion had nothing to change. The 9 schema errors were all Bolt's `glob {}`, a
call with no arguments at all (the raw `arguments` string from the stream is `{}`): `"pattern" is a required property`.
Coercion cannot fix that. **No measurable effect.** It costs nothing, so keep it.

### 3. `read` footer outside `<content>` (`873ba1b`). Did not fire

0 edits used `(End of file - total N lines)` as `oldString`, against 2 in the baseline (Bolt py-feature). That mode was
rare, so 0 in 24 runs is consistent with a fix, but it does not prove one. **No measurable effect.**

### 4. Intent reminder (`bb4e29e`). Fired 0 times

The reminder is not an `AgentEvent`. A firing shows in the logs as a tool-less step that is followed by another step,
and no such step exists in the 40 logs. All 40 tool-less steps were the last step of their turn. Each one was replayed
through a copy of `announces_next_step`, and none matched:

| Final tool-less answer | Ultra | Lightning | Bolt (24) |
|---|---|---|---|
| summary | 8 | 8 | 13 (some are false "done" claims, for example rust-fix run 2: "The test failure in `to_roman_examples` remains, but the implementation of `to_roman` appears correct") |
| pseudo tool-call markup | 0 | 0 | **9** |
| empty | 0 | 0 | **2** |
| ends with an announced next step | 0 | 0 | **0** |

Announced intent ended all 7 Bolt failures in the baseline, but it was already gone in re-test 2 ("Premature stop: not
seen"). The new prompt line ("Do not end your turn after describing what you will do") therefore cannot be credited
either. **No measurable effect.** Bolt's early stops now take the shapes the reminder does not detect (T6-001).

### 5. Doom-loop guard: failing calls, rejected headless (`bb4e29e`). Fires often and helps in a minority of cases

46 `doom_loop` asks were rejected and 1 was approved. The approved one was the consecutive-repeat trigger, with a single
earlier failure (bolt3 cpp-fix step 2). Ultra and Lightning had 0 asks. Every rejection sends "You have sent this
identical call N times and it failed each time. Re-read the file and change your approach." Bolt's next step after a
rejection (45 distinct rejecting steps):

| Next step | Count |
|---|---|
| `read`/`glob`/`list` (re-reads, as told) | 19 |
| another failing call, usually the **identical** rejected one | 17 |
| `bash` (runs the tests) | 5 |
| text, ending the turn | 3 (1 empty answer, 2 max-steps summaries) |
| `write` of the whole file | 1 |

- **Helped, 2 runs.** bolt3 cpp-fix: Bolt sent `glob {}` 11 times, and 8 of those were rejected. It then switched to
  `bash ls -F` and passed in 16 steps. Without the rejections, the approved repeats would have looped to `max_steps`, as
  re-test 2 rust-fix did with 10 no-op edits. bolt3 cpp-feature: the third rejection (step 14) was followed by a
  full-file `write`, and the task passed.
- **Did not help, most runs.** bolt3 py-feature sent the same stale `class Square:\n    def __init__(self, side): …`
  `oldString` 12 times, and 10 of them were rejected. Each rejection was followed by a `read`, then the identical edit
  again, up to `max_steps`. bolt3 rust-feature: 7 rejections, then it gave
  up. Bolt re-reads as told but does not change `oldString`, so a rejection only turns an approved failure into a
  rejected failure.
- **Side effects.** No-op edits (`oldString` and `newString` identical) fell from 11 in re-test 2 to 0 / 3 / 1, because a
  repeated no-op is now rejected at its third try. The rejections inflate the "tool errors" total (above). For `glob {}`,
  the feedback "Re-read the file" points at no file at all.

### 6. Lightning `reasoning_budget` 2048 (`bb4e29e`). The cap holds per step, and the task gets slower

Reasoning tokens per step peak at exactly **2,047** (9 steps hit the cap: c-feature 1, cpp-fix 5, rust-fix 3). The
largest single-step reasoning text was 6,811 characters, against 14,043 in the baseline. So the budget is sent and
honoured. But the total went **up**:

| | Baseline | Re-test | Tuning 1 |
|---|---|---|---|
| Reasoning tokens (8 tasks) | 18,915 | 14,216 | **31,433** |
| Wall s (8 tasks) | 493 | 380 | **739** |
| cpp-fix reasoning / wall | 8,224 / 116.7 s | 4,507 / 79.9 s | **11,322 / 219.4 s** |
| rust-fix reasoning / wall | 6,293 / 142.1 s | 5,351 / 106.2 s | **13,287 / 286.3 s** |

The transcripts show why. When a step hits the cap, the model emits a filler call and thinks again on the next step.
cpp-fix steps 4-8 are 5 capped steps in a row (`2047, 2047, 2047, 2047, 2047` reasoning tokens): it re-runs the failing
test, writes a todo, re-runs the test with `| head -40`, runs `c++ … -dM -E ring_buffer.hpp | grep -i static_assert`,
and writes another todo. The first edit comes at step 9. rust-fix wandered through a debug detour (steps 12-16: an ad-hoc
`cat > /tmp/debug_roman.rs << 'ENDRUST'`, then `zsh: command not found: rust`, then `which rustc`) before it fixed
`from_roman` at step 17. The 5 tasks that never hit the cap are close to the re-test. This is one sample, but both long
tasks doubled together, which is consistent. **The change hurt.**

Two of those Lightning `bash` calls are the first heredocs the eval has seen (`<< 'EOF'`, `<< 'ENDRUST'`). Neither was
refused or asked.

### 7. Prompt stop condition (`bb4e29e`). Small and within noise

The count is of tool calls after the last passing verify command when no `edit`/`write` comes after it. The final
summary is not counted.

| | Ultra | Lightning | Bolt |
|---|---|---|---|
| tasks with extra calls after the passing test | 1/8 (c-fix: one `read`) | 3/8 (cpp-fix `todowrite`, py-fix `todowrite`, rust-fix `read` + `todowrite`) | 0 of 5 passes |

In the baseline, Ultra re-read files after passing tests in py-fix and cpp-fix, and Lightning re-read and re-ran a
passing test in cpp-feature. Ultra's 53 steps are its lowest total in four runs (56, 54, 57). That direction is right,
but at one sample it is within noise. Lightning's remaining extra calls are mostly todo-list bookkeeping, which the
prompt line does not name.

### 8. Bolt note in `nemo models` (`bb4e29e`)

The eval does not exercise it. The 3 runs back the note: Bolt averages 1.67/8 and ranges from 0/8 to 3/8.

## Failure modes that remain

| Mode | Model | Status | Evidence |
|---|---|---|---|
| Pseudo tool-call markup or empty answer ends the turn | Bolt | **New / much more frequent** (T6-001) | 11/24 runs, all failed, in 1-2 steps |
| Destructive insert-by-replace | Bolt | Remains, unchanged | 7/12 feature-task runs |
| Edit misses from a stale `oldString` | Bolt | Remains | 37 misses over 3 runs; py-feature resends one stale block up to 12 times |
| Repeating a rejected identical call | Bolt | New shape of the doom loop | 17 of 45 post-rejection steps |
| False "done" claim with tests failing | Bolt | Remains | c-feature run 1, rust-fix run 2 |
| Over-long reasoning / slow tasks | Lightning | **Worse** (cascading capped steps) | 31.4k reasoning tokens, 739 s |
| Wasted steps after passing tests | Ultra, Lightning | Mostly gone for Ultra; Lightning `todowrite` remains | table above |

## Recommendations for round 2 (prioritized)

1. **Fix T6-001.** Take the reminder path when a tool-less answer is empty or starts with
   `<execute_…>`/`<tool_call>`/`<function=`. Also emit an event when any reminder fires, so the eval can count them.
   *Evidence:* 11/24 Bolt runs lost at step 1-2. It is the largest single loss in this round.
2. **Find out whether round 1 triggers the markup.** Run Bolt fix tasks ×3 with the 2 new prompt lines removed, and ×3
   with the old `edit` description. *Evidence:* markup in 9/24 runs now against at most 1/24 before. The only step-1
   difference is those texts (+~180 prompt tokens).
3. **Remove or raise Lightning's `reasoning_budget`.** A/B `2048` against none against `8192` through the existing
   `ModelOverride.reasoning_budget` config, with no code change, ×2 on cpp-fix and rust-fix. *Evidence:* the cap makes
   capped steps cascade (cpp-fix 5 in a row), and reasoning 31.4k vs 14.2k, wall 739 s vs 380 s.
4. **Make doom-loop rejections and edit misses actionable.** When an `edit` is not found, return the closest matching
   block of the current file (with line numbers) instead of "Re-read the file". After about 5 rejections of the same
   signature, end the turn and stop burning steps. Word the feedback for schema errors (`glob {}` → "`pattern` is
   required"). *Evidence:* 17/45 post-rejection steps repeated the call, and bolt3 py-feature had 10 rejections, then
   `max_steps`.
5. **Warn on destructive edits.** When an applied `edit` removes every non-trivial line of `oldString` and `newString` is
   no shorter, append to the result: "This removed `<first line of oldString>`. If you meant to add code, put the
   original text back in `newString`." Or add an `insertAfter` mode. *Evidence:* the description change left the mode
   unchanged (7/12 feature-task runs, the same `operator==` and `str_upper` edits in every run).
6. **Keep** coercion, the read footer and the stop-condition prompt lines (if recommendation 2 clears them). They cost
   nothing measurable. Coercion and the footer did not fire in 40 runs.
7. **Measure Bolt with ≥3 runs from now on, or drop it from the build-agent eval.** One run ranges from 0/8 to 4/8 across
   the 6 samples taken so far.
