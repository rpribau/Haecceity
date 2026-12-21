# Nemotron eval: tuning round 3

**Date:** 2026-11-12. **Harness:** `nemo` built once from `9c3ff3d` (main with tuning round 3: `8480f04` tools,
`daefaa2` T9-002, `7e914f9` the tree-sitter bash permission check) with `cargo build --release`. The binary was copied to
a temp dir, and every run used that copy through `eval/run.sh --nemo <copy>`. The setup matches
[tuning2.md](tuning2.md): `nemo run --format json --auto`, one fresh temp dir per task, 25 steps, 300 s, and the same 8
runnable tasks. C# and Go stay **SKIPPED** (`dotnet`/`go` are not installed). The raw logs are in
`eval/results/tuning3-{ultra,lightning,bolt1,bolt2,bolt3}/` (gitignored).

**API budget:** 40 `nemo run` invocations: Ultra ×8, Lightning ×8, Bolt ×24 (3 runs). The 5 suites ran at the same
time, as in tuning 2. There were no 429s, no retries and no `error` events. There was 1 timeout (Lightning rust-fix,
300 s). Exit codes: 0 for 34 runs, **3 for the 5 doom stops**, and −9 for the killed timeout. **API latency was higher
than in tuning 2.** Ultra took about the same steps (60 vs 55) but twice the wall time (466 vs 231 s), so compare wall
time across rounds with care. Ultra and Lightning have one sample per task.

**What round 3 changed** (on top of round 2):
1. Destructive-edit warning reworked (T9-001). It never fires on a one-line `oldString`. It fires when the first
   (declaration) line is gone from `newString`. It gives the exact undo: "call edit with oldString = the newString you
   just sent".
2. An edit miss is worded "The file changed since you read it (or oldString is not exact). Lines N-M now read: …".
3. `N: ` line-number prefixes copied from `read` are stripped from `oldString`/`newString`.
4. `glob` without `pattern` is answered with an example call: `{"pattern":"**/*"}`.
5. Headless doom feedback names the tool and quotes its last error. Edit advice: "Re-read the file". Other tools:
   "Change the arguments".
6. The 5-rejection doom stop exits with **code 3**.
7. Bolt `<|channel>thought … <channel|>` blocks are routed to reasoning (T9-002).
8. The bash permission check was rebuilt on tree-sitter-bash. Commands run only with bash or zsh.

## Pass rate per language

Each cell reads tuning 1 → tuning 2 → **tuning 3**. Bolt cells list the 3 runs.

| Language | Ultra | Lightning | Bolt |
|---|---|---|---|
| C | 2/2 → 2/2 → **2/2** | 2/2 → 2/2 → **2/2** | 0,0,1 → 2,1,1 → **1, 1, 1** |
| C++ | 2/2 → 2/2 → **2/2** | 2/2 → 2/2 → **2/2** | 1,0,2 → 2,1,2 → **2, 1, 2** |
| C# | SKIPPED | SKIPPED | SKIPPED |
| Go | SKIPPED | SKIPPED | SKIPPED |
| Python | 2/2 → 2/2 → **2/2** | 2/2 → 2/2 → **2/2** | 0,0,0 → 2,1,1 → **1, 1, 2** |
| Rust | 2/2 → 2/2 → **2/2** | 2/2 → 2/2 → **1/2** | 1,0,0 → 0,1,1 → **1, 0, 1** |
| **Total** | **8/8** (6 of 6 runs) | **7/8** (first miss in 5 runs) | 2,0,3 → 6,4,5 → **5, 3, 6 of 8** |

### Bolt against tuning 2: no change, within noise

- **Tuning 3:** 14/24 task runs passed (mean 4.67/8, range 3-6).
- **Tuning 2:** 15/24 passed (mean 5.0/8, range 4-6). The two-sided Fisher exact test gives **p = 1.0**.
- **Against tuning 1** (5/24): p = 0.017. **Against all 6 samples before tuning 2** (12/48): p = 0.009. Round 2's gain
  holds, and round 3 adds nothing measurable to it.
- **Split:** fix tasks 9/12 → **9/12**, feature tasks 6/12 → **5/12** (both p = 1.0).

### Lightning's miss is a timeout, not a harness failure

Lightning rust-fix was killed at 300 s at step 10. It had made 3 applied edits, had 0 tool errors and was still working:
the tests failed with `attempt to subtract with overflow`. Step 4 reasoned 3,221 tokens. This is Lightning's slowest
task in every round (286 s in tuning 1, 168.5 s in tuning 2), and latency was up in this run. **Count it as one sample at
the timeout edge, not a regression.** The runner's 300 s limit is now close to the slowest Lightning task.

## Totals over the 8 tasks

| Model | Steps | Tool calls | Tool errors | Prompt tok | Completion tok | Reasoning tok | Wall s | Ended `max_steps` |
|---|---|---|---|---|---|---|---|---|
| Ultra (t1 → t2 → **t3**) | 53 → 55 → **60** | 59 → 63 → **68** | 0 → 0 → **0** | 302,412 → 312,682 → **355,064** | 11,864 → 11,493 → **12,688** | 3,866 → 3,230 → **3,767** | 229 → 231 → **466** | 0 |
| Lightning (t1 → t2 → **t3**) | 91 → 78 → **75** | 83 → 70 → **67** | 1 → 2 → **0** | 587,641 → 479,225 → **422,175** | 45,768 → 33,949 → **24,202** | 31,433 → 21,299 → **12,340** | 739 → 541 → **632** (one 300 s timeout) | 0 |
| Bolt t2, mean (range) | 135 (126-147) | 135 (125-144) | 32 (29-33), of which doom rejections 9 (2-15) | 936,876 | 26,765 | 468 (72-1,120) | 476 (437-544) | 1.7 (1-2), plus doom stops 1 (0-2) |
| **Bolt t3, mean (range)** | **125 (120-129)** | **126 (120-133)** | **29 (24-38)**, of which doom rejections **11 (7-15)** | **851,478 (790,395-946,947)** | **26,201 (22,771-31,124)** | **326 (0-977)** | **487 (443-552)** | **0.7 (0-2)**, plus doom stops **1.7 (1-2)** |

Ultra's extra steps sit in rust-fix (9 → 13, with 4 `todowrite` calls). Lightning's lower reasoning is partly the cut-off
rust-fix (4,902 vs 9,161), but cpp-fix (5,200 → 2,285) and py-fix (3,443 → 1,905) fell too. With one sample per task,
that is within noise. Bolt used 10 fewer steps per run. Without doom rejections, it had 16, 23 and 17 real tool failures
(mean 18.7, against 22.7 in tuning 2). Bolt's reasoning tokens are still near 0, because its thinking arrives as content
(T11-001 (`docs/bugs/T11-001.md`)).

## Per task

### Ultra (`nvidia/nemotron-3-ultra-550b-a55b`), tuning 2 → tuning 3

| Task | Result | Steps | Tool calls (err) | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| c-feature | PASS → PASS | 6 → 6 | 8 → 7 (0) | 240 → 183 | 24.2 → 29.3 |
| c-fix | PASS → PASS | 7 → 7 | 8 → 8 (0) | 443 → 270 | 27.7 → 63.4 |
| cpp-feature | PASS → PASS | 7 → 7 | 10 → 10 (0) | 250 → 254 | 37.8 → 32.4 |
| cpp-fix | PASS → PASS | 7 → 8 | 7 → 8 (0) | 352 → 563 | 21.0 → 37.8 |
| py-feature | PASS → PASS | 6 → 6 | 7 → 7 (0) | 208 → 161 | 19.9 → 29.0 |
| py-fix | PASS → PASS | 7 → 6 | 7 → 6 (0) | 602 → 691 | 23.1 → 77.1 |
| rust-feature | PASS → PASS | 6 → 7 | 7 → 9 (0) | 281 → 440 | 32.0 → 33.1 |
| rust-fix | PASS → PASS | 9 → 13 | 9 → 13 (0) | 854 → 1205 | 45.1 → 164.0 |

### Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`), tuning 2 → tuning 3

| Task | Result | Steps | Tool calls (err) | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| c-feature | PASS → PASS | 8 → 12 | 7 → 11 (0) | 365 → 1137 | 30.3 → 47.0 |
| c-fix | PASS → PASS | 9 → 7 | 8 → 6 (0) | 1651 → 493 | 60.2 → 67.8 |
| cpp-feature | PASS → PASS | 8 → 11 | 7 → 10 (0) | 448 → 681 | 36.8 → 35.5 |
| cpp-fix | PASS → PASS | 9 → 8 | 8 → 7 (0) | 5200 → 2285 | 99.5 → 57.8 |
| py-feature | PASS → PASS | 8 → 10 | 7 → 9 (0) | 351 → 502 | 28.4 → 52.8 |
| py-fix | PASS → PASS | 8 → 9 | 7 → 8 (0) | 3443 → 1905 | 75.8 → 44.2 |
| rust-feature | PASS → PASS | 12 → 8 | 11 (2) → 7 (0) | 680 → 435 | 41.5 → 27.3 |
| rust-fix | PASS → **FAIL** | 16 → 10 | 15 → 9 (0) | 9161 → 4902 | 168.5 → **300.0 (timeout)** |

### Bolt (`nvidia/nemotron-3.5-bolt-e4b`), 3 runs

Each cell gives the result and steps for runs 1 / 2 / 3. `r` means the doom stop ended the run (exit 3), and `m` means
`max_steps`.

| Task | Tuning 2 | Tuning 3 | Pass t2 → t3 | How tuning-3 failures ended |
|---|---|---|---|---|
| c-feature | P12 / F17r / F23r | F19r / F21r / F15 | 1/3 → 0/3 | runs 1 and 2: warned, restored with the stale original `oldString` until the doom stop. Run 3: the `.c` was put back by the exact undo, the header restore missed, then it claimed done with `str_upper` undeclared |
| c-fix | P10 / P9 / P8 | P10 / P12 / P9 | 3/3 → 3/3 | |
| cpp-feature | P14 / F21 / P16 | P22 / P18 / P23 | 2/3 → **3/3** | |
| cpp-fix | P9 / P7 / P14 | P14 / F8 / P8 | 3/3 → 2/3 | run 2: fixed `full()` only, then a thought-text final answer: "The required fix has been applied" |
| py-feature | P22 / F14r / F25m | F23r / F25m / P22 | 1/3 → 1/3 | `class Square` replaced by `class Rectangle`, then stale-`oldString` loops (unchanged from t2) |
| py-fix | P16 / P12 / P12 | P10 / P8 / P8 | 3/3 → 3/3 | |
| rust-feature | F25m / P21 / P24 | P9 / F25m / F24r | 2/3 → 1/3 | run 2: `mean` replaced by `median` with no warning (T11-002 (`docs/bugs/T11-002.md`)). Run 3: warned, stale restore until the doom stop |
| rust-fix | F25m / F25m / F25m | F13 / F8r / P20 | 0/3 → 1/3 | run 1: gave up with a thought-text final answer. Run 2: 7× `glob {}`, doom stop at step 8 |

## Evidence per change

### 1. Destructive-edit warning (T9-001): false positives down from 18 to 6, but the true warnings still lead to stale restores

16 warnings fired: Bolt 14, Ultra 1, Lightning 1 (tuning 2: 24).

| Warned edit | Tuning 2 | Tuning 3 | Examples (t3) |
|---|---|---|---|
| real insert-by-replace | 6 | **10** | `Matrix::operator==` → `Matrix::transpose` in `matrix.cpp` (cpp-feature, all 3 runs), `str_upper` → `count_words` (c-feature ×3), `class Square` → `class Rectangle`, `#ifndef STRUTIL_H` block, `pub fn mean` (prefixed `oldString`), Rust `Summary` fields |
| a rewrite the model meant to make | 4 | 2 | slugify body (bolt1, bolt2 py-fix), ignored, both PASS |
| **a correct one-line fix** | **14** | **0** | |
| a line extended in place | 0 | **4** | `from shapes import Circle, Square` → `…, Rectangle` (Ultra, Lightning, bolt3 py-feature, all PASS), `let mut total = 0;` → `let mut total: i32 = 0;` |

**Missed (no warning):** 5 edits. `bool operator==(…) const;` → `Matrix transpose() const;` in `matrix.hpp` (one line,
all 3 runs), `#ifndef STRUTIL_H` → `size_t count_words(…);` (one line, bolt2 c-feature), and the multi-line
`pub fn mean` → `pub fn median` (bolt2 rust-feature). The last one counts as a rename because the two signatures are
0.95 similar. See T11-002 (`docs/bugs/T11-002.md`).

What Bolt did after the 10 real warnings:

| Next edit to that file | Count | Outcome |
|---|---|---|
| **the exact undo** (`oldString` = the warned `newString`) | 5, all applied | cpp-feature ×3 restored `operator==` (**3/3 PASS**, was 2/3). bolt3 c-feature `.c` and bolt2 rust-feature failed later for other reasons |
| a restore using the **stale original** `oldString` | 6 | all missed. 3 runs then looped to the doom stop (bolt1 and bolt2 c-feature, bolt3 rust-feature), 1 to `max_steps` (bolt2 py-feature) |
| ignored | 1 | bolt3 c-feature header, FAIL |

(One run can show both, so the rows sum to more than 10.) **The exact-undo wording works when Bolt follows it.** The
cpp-feature gain (2/3 → 3/3) is the clearest effect of the round. But half the time Bolt still restores from its memory
of the original text, which is the tuning-2 failure, and the edit-miss changes below do not break that loop.

### 2. "The file changed since you read it": no effect

Bolt had 40 misses over 3 runs (tuning 2: 51). These are recounted for both rounds the same way: the next non-rejected
edit was applied, or not.

| Miss returned | Tuning 2: count, next edit applied | Tuning 3: count, next edit applied |
|---|---|---|
| block with lines N-M (t2 "closest block", t3 "The file changed …") | 22, 5 (23%) | 15, **3 (20%)** |
| plain "Could not find" | 18, 2 (11%) | 17, 3 (18%) |
| "newString is already in the file" | 11, 3 (27%) | 8, 2 (25%) |
| **all** | 51, 10 (20%) | 40, **8 (20%)** |

(Tuning 2 reported 29% for the block. This recount, which skips doom rejections the same way for both rounds, gives
23%.) The next call was an identical resend 8 of 15 times after the new wording (10 of 22 before). **The wording
changes nothing.** Bolt does not reuse the quoted lines.

### 3. Stripping `N: ` prefixes: works, but rarely decides anything

9 of 141 Bolt edits (6%) had every `oldString` line prefixed. In tuning 2 it was 15 of 153, all failed. Here:

- **2 applied** because of the strip: bolt3 py-feature step 12 (`27:         return 2 * …`), and bolt3 rust-feature
  step 5 (8 lines). Step 5 was itself a destructive replace, and it was warned.
- **4 missed** in bolt2 py-feature steps 11-18. Bolt numbered the lines `1:, 3:, 4:, 5:` and left out the blank line 2,
  so the stripped text has no blank line and does not match. The block hint followed each time.
- **2 missed** as stale (`newString` already in the file), bolt3 rust-feature.

No false strip was seen. Ultra and Lightning never sent prefixes.

### 4. `glob {}` answered with an example call: no effect

There were 13 `glob {}` calls in 4 runs (tuning 2: 15 in 5 runs). Every error now ends
`Call glob with the required fields, for example: {"pattern":"**/*"}`. In 3 runs (bolt1, bolt2 and bolt3 cpp-fix), Bolt
sent 2 `glob {}` in parallel at step 1, then a call with a pattern or a `list`, and passed in 2 of them. In **bolt2
rust-fix**, after a markup reminder at step 1, Bolt sent `glob {}` 7 times in a row. That was 2 schema errors and 5 doom
rejections, each quoting the example, and the doom stop ended the run at step 8. The share of `glob {}` followed by
another `glob {}` is 9 of 13 here, against 10 of 15 before. **Bolt does not copy the example.** Only treating `glob {}`
as `**/*` would remove this.

### 5 and 6. Doom feedback and exit code 3

There were 32 doom rejections (10, 15, 7; tuning 2: 27). The feedback now reads, for example: "You have sent this
identical `edit` call 2 times and it failed each time. The last error was: Could not find oldString … Re-read the file
and change your approach."

| Next step after a rejection | Tuning 2 (27) | Tuning 3 (32) |
|---|---|---|
| the identical rejected call again | 12 | 12 |
| `read`/`glob`/`list` | 11 | 12 |
| `edit` (different) / `bash` | 1 | 3 |
| turn ended (doom stop) | 3 | 5 |

**Quoting the error and naming the tool changed nothing measurable.** 5 doom stops, each on a call sent 7 times
unchanged: 4 `edit`s (3 stale restores after a warning, and bolt1 py-feature's stale `class Square` block. That one was resent 7 times with a `read` between most of them. Its last thought: "use the exact block content from the *initial* read") and the `glob {}` loop. All 5
exited **3**, and `stderr` says `[doom loop] stopped: the same failing edit call was rejected 5 times`. No passing run
exited 3, and no failing run that did not hit the stop exited 3. So the exit code now separates a doom stop from success.
The stops saved 30 steps (6 + 2 + 4 + 17 + 1). The glob stop at step 8 is the only one that might have cost a pass. The
same task failed in all 3 tuning-2 runs, so this is unlikely.

### 7. Thought blocks (T9-002): the fix covers 1 block in 38 (T11-001 (`docs/bugs/T11-001.md`))

Only 1 Bolt step (bolt3 py-fix step 5) arrived as `<|channel>thought … <channel|>` and was routed to `reasoning_delta`
(3,200 chars; that run's 977 reasoning tokens). **37 steps in 15 of 24 runs** streamed their thinking as plain content
with no opener, ending in `<channel|>`, and the splitter passes those through as text. The tuning-2 logs have the same
shape 34 times. T9-002 was written from the 3 tuning-2 samples that had the opener. 2 of the 37 were tool-less final
answers (bolt1 rust-fix, bolt2 cpp-fix, both FAIL): analysis, `<channel|>`, then "The required fix has been applied".
Routing them right would not have changed either outcome. The model gave up in both. **Leak rate unchanged.** Ultra and
Lightning: 0.

### 8. Bash permission check on tree-sitter-bash: no effect seen

85 `bash` calls (Ultra 12, Lightning 14, Bolt 59): `cc … && ./test_x`, `cargo test --offline 2>&1`,
`python3 -m unittest -v`. **0 were refused, 0 asked** (the only permission requests in all 40 runs were the 32
`doom_loop` ones), and 0 failed. No output mentions a shell, permission or "not allowed". Under `--auto` the eval would
not see an `ask` as a failure, so it is worth noting that none was even raised.

### Still in from earlier rounds

The T6-001 reminder fired once (bolt2 rust-fix step 1, `markup`). It was followed by the `glob {}` loop above, so no rescue
this time. There were no empty-answer reminders.

## What showed no effect or hurt

- **No effect:** the "file changed" wording (20% next-edit success, the same as before), the `glob {}` example call
  (Bolt still loops on `glob {}` and once ran into the doom stop with it), the tool-named doom feedback (12 identical
  resends, as before), and T9-002 (1 of 38 thought blocks routed).
- **Small, sample-level effect:** prefix stripping (2 edits rescued out of 9), and the exact-undo wording (5 clean
  restores, cpp-feature 2/3 → 3/3).
- **Hurt:** nothing clearly. The warning still triggers stale-restore loops (6 of 10 true warnings, against 3 of 6),
  but the same edits looped in tuning 2 too. The new extended-line false positives were ignored, and every run that had
  one passed.
- **Helped:** the warning's precision (0 one-line false positives, against 14), and exit code 3 (the doom stop can now
  be told apart from success).
- **Bolt overall:** 14/24 against 15/24, p = 1.0. **Round 3 did not move Bolt's pass rate.**

## Recommendations for round 4 (prioritized)

1. **Break the stale-restore loop at the source.** The common failure is now a destructive edit followed by `edit` with
   the original text, which no longer exists. When a miss's `oldString` equals the `oldString` of an edit already
   applied in this session, say so directly: "You already replaced this text at step N. The file now has: <that
   newString>. To restore it, use that as oldString." Better still, keep a per-file undo of the last applied edit and
   offer it as a single call. *Evidence:* 6 of 10 true warnings were followed by stale restores. 4 of 5 doom stops and 4
   of the 10 Bolt failures came from this (plus bolt1 py-feature, a stale block not caused by a warning).
2. **Fix T11-002: warn by the declared name, and on one-line declaration swaps.** *Evidence:* the `matrix.hpp` swap was
   missed in all 3 runs, `mean` → `median` was missed and ended at `max_steps`, and there were 4 extended-line false
   positives.
3. **Fix T11-001.** Treat content before a lone `<channel|>` as reasoning. *Evidence:* 37 leaked blocks, 2 of them
   final answers. This is cheap.
4. **Treat `glob {}` as `glob **/*`** (or as `list`) instead of returning a schema error. *Evidence:* 3 rounds of
   message changes have not stopped it. 9 of 13 were followed by another `glob {}`, and one run ended on it at step 8.
5. **Raise the runner timeout to 450-600 s** or report timeouts apart from fails. *Evidence:* Lightning rust-fix hit
   300 s on a slow-API day. Ultra's wall time doubled with the same steps.
6. **Keep** the exit code 3, prefix stripping, the exact-undo wording, the doom stop and the reminder. **Drop nothing.**
   None of the round-3 changes hurt.

### Is further Bolt tuning still paying off?

**Not much through tool messages.** Round 2 moved Bolt from 5/24 to 15/24, and that came from removing 2 prompt lines.
Round 3 made 7 Bolt-facing changes and scored 14/24. Bolt reads the messages. In tuning 2 it restated the `glob` schema error in its thoughts, and here it re-`read` the file between stale resends. But the messages still did not change its next call. What did change outcomes were the mechanical changes: the exact undo when
followed, prefix stripping, and the doom stop. The remaining Bolt failures are stale-state loops and real coding errors
(rust-fix type errors, `to_roman` logic). Only harness mechanics that act for the model (item 1, the `glob` default) are
still likely to pay. Measure them on the fix/feature split with 3 runs. Message rewording is not worth a fourth round.
Ultra (8/8 in 6 runs) and Lightning are past what the 8-task suite can measure. Harder tasks and the C#/Go tasks on
OpenShell are still needed to measure them.
