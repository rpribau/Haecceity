# Nemotron eval: tuning round 3b (regression check)

**Date:** 2026-11-12. **Harness:** `nemo` built once from `aab70c9` with `cargo build --release`. The binary was copied
to a temp dir, and every run used that copy through `eval/run.sh --nemo <copy>`. The setup matches
[tuning3.md](tuning3.md): `nemo run --format json --auto`, one fresh temp dir per task, 25 steps, 300 s, and the same 8
runnable tasks. C# and Go stay **SKIPPED**. The raw logs are in
`eval/results/tuning3b-{ultra,lightning,bolt1,bolt2,bolt3,lightning-rerun,lightning-rerun2}/` (gitignored).

**What changed since tuning 3** (`9c3ff3d` → `aab70c9`):
1. The `bash` tool description now covers `git commit -F -` with a quoted heredoc, quoted heredoc delimiters, and
   writing a script to a file instead of piping it into an interpreter. The bash permission check is stricter (T10-001..006).
2. For Bolt, content before a lone `<channel|>` is held and routed to reasoning (T11-001 (`docs/bugs/T11-001.md`)).
3. The destructive-edit warning now decides by the declared name, so it also fires on one-line declaration swaps
   and plain renames (T11-002 (`docs/bugs/T11-002.md`)).

A model-facing text change caused a large regression once before ([tuning1-ab.md](tuning1-ab.md)), so the question
here is whether anything regressed.

**API budget:** 42 `nemo run` invocations: Ultra ×8, Lightning ×8 plus 2 reruns of rust-fix, and Bolt ×24 (3 runs). The
5 suites ran at the same time. **The Lightning endpoint was degraded.** rust-fix failed at step 1 with
`bad request: … DEGRADED function cannot be invoked` after 0.2 s. Both reruns stalled at step 1 (`stream idle for
120000 ms` twice, 0 tokens) and were killed at 300 s. rust-feature hit the same 400 at step 10, after its code was
already correct (it PASSED the check). Ultra and Bolt saw no retries and no errors.

## Pass rate per language

Each cell reads tuning 3 → **tuning 3b**. Bolt cells list the 3 runs.

| Language | Ultra | Lightning | Bolt |
|---|---|---|---|
| C | 2/2 → **2/2** | 2/2 → **1/2** | 1,1,1 → **2, 2, 2** |
| C++ | 2/2 → **2/2** | 2/2 → **2/2** | 2,1,2 → **2, 1, 2** |
| C# | SKIPPED | SKIPPED | SKIPPED |
| Go | SKIPPED | SKIPPED | SKIPPED |
| Python | 2/2 → **2/2** | 2/2 → **2/2** | 1,1,2 → **1, 1, 1** |
| Rust | 2/2 → **2/2** | 1/2 → **1/2, rust-fix unmeasured (API down)** | 1,0,1 → **1, 0, 1** |
| **Total** | 8/8 → **8/8** | 7/8 → **6/7 measured** (+1 API failure) | 5,3,6 → **6, 4, 6 of 8** |

**Timeouts and API failures, counted apart from fails.** Lightning rust-fix has no sample in this round: 1 API error
and 2 API stalls, each at step 1 before any model output. There were no timeouts on a working endpoint. In tuning 3
the only timeout was the same Lightning rust-fix, at step 10.

### Bolt: 16/24 against 14/24, within noise

- **Tuning 3b:** 16/24 task runs passed (mean 5.33/8, range 4-6).
- **Tuning 3:** 14/24 (mean 4.67, range 3-6). Two-sided Fisher exact test: **p = 0.77**. Against tuning 2 (15/24):
  p = 1.0. Against tuning 1 (5/24): p = 0.003.
- **Split:** fix tasks 9/12 → **9/12**, feature tasks 5/12 → **7/12** (p = 0.68).
- **Per task:** c-feature 0/3 → **3/3**, cpp-fix 2/3 → 3/3, rust-feature 1/3 → 2/3, cpp-feature 3/3 → 2/3, py-feature
  1/3 → 0/3, rust-fix 1/3 → 0/3. c-fix and py-fix stay at 3/3. With 3 samples per task, any single-task move of 1 is noise.
  The c-feature 0 → 3 move is the largest. All 3 runs got the header warning (new in this round, see below) and
  recovered.

**Noise statement:** a 3-run Bolt suite has varied by 3 tasks within one binary (3-6 in tuning 3, 4-6 here). A
difference of 2 tasks over 24 runs cannot be told from sampling noise. **Neither a gain nor a loss is shown.**

## Totals over the 8 tasks

| Model | Steps | Tool calls | Tool errors | Prompt tok | Completion tok | Reasoning tok | Wall s | Ended `max_steps` |
|---|---|---|---|---|---|---|---|---|
| Ultra (t3 → **t3b**) | 60 → **57** | 68 → **62** | 0 → **0** | 355,064 → **332,063** | 12,688 → **11,864** | 3,767 → **3,336** | 466 → **299** | 0 → 0 |
| Lightning (t3 → **t3b**), 7 tasks without rust-fix | 65 → **83** | 58 → **76** | 0 → **10** | — | — | 7,438 → **11,264** | 332 → **606** | 0 → **1** |
| Bolt t3, mean (range) | 125 (120-129) | 126 (120-133) | 29 (24-38), doom rejections 11 (7-15) | 851,478 | 26,201 | 326 (0-977) | 487 (443-552) | 0.7, plus doom stops 1.7 |
| **Bolt t3b, mean (range)** | **130 (120-138)** | **128 (118-134)** | **28 (19-35)**, doom rejections **7.7 (2-12)** | **869,748 (800,856-914,648)** | **27,283 (23,207-29,757)** | **424 (0-1,272)** | **487 (438-516)** | **2.3 (2-3)**, plus doom stops **0.7 (0-1)** |

- **Ultra** used fewer steps and calls, with 0 errors, and its wall time is back near tuning 2 (231 s). The tuning-3 jump
  was API latency.
- **Lightning:** the extra steps, all 10 tool errors and the `max_steps` all come from c-feature (25 steps, see below).
  The other 6 tasks took 58 steps against 53 in tuning 3. py-fix (188 s) and rust-feature (165 s, which had API
  retries) are what make the wall time higher.
- **Bolt:** the same steps and wall time. Fewer doom rejections and more runs that ended at `max_steps` instead of a
  doom stop. Real tool failures, not counting doom rejections: 23, 22 and 17 (mean 20.7, against 18.7). Reasoning
  tokens stay near 0: the API's usage count does not see the text the harness routes, which is still counted as
  completion.

## Per task

### Ultra (`nvidia/nemotron-3-ultra-550b-a55b`), tuning 3 → tuning 3b

| Task | Result | Steps | Tool calls (err) | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| c-feature | PASS → PASS | 6 → 6 | 7 → 8 (0) | 183 → 339 | 29.3 → 37.1 |
| c-fix | PASS → PASS | 7 → 7 | 8 → 8 (0) | 270 → 367 | 63.4 → 31.1 |
| cpp-feature | PASS → PASS | 7 → 7 | 10 → 7 (0) | 254 → 138 | 32.4 → 26.3 |
| cpp-fix | PASS → PASS | 8 → 8 | 8 → 8 (0) | 563 → 424 | 37.8 → 53.6 |
| py-feature | PASS → PASS | 6 → 6 | 7 → 7 (0) | 161 → 279 | 29.0 → 24.6 |
| py-fix | PASS → PASS | 6 → 8 | 6 → 8 (0) | 691 → 693 | 77.1 → 43.5 |
| rust-feature | PASS → PASS | 7 → 6 | 9 → 7 (0) | 440 → 128 | 33.1 → 25.7 |
| rust-fix | PASS → PASS | 13 → 9 | 13 → 9 (0) | 1205 → 968 | 164.0 → 57.2 |

### Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`), tuning 3 → tuning 3b

| Task | Result | Steps | Tool calls (err) | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| c-feature | PASS → **FAIL** | 12 → 25 (`max_steps`) | 11 (0) → 24 (10) | 1137 → 1367 | 47.0 → 74.6 |
| c-fix | PASS → PASS | 7 → 8 | 6 → 7 (0) | 493 → 910 | 67.8 → 33.3 |
| cpp-feature | PASS → PASS | 11 → 10 | 10 → 9 (0) | 681 → 652 | 35.5 → 33.6 |
| cpp-fix | PASS → PASS | 8 → 8 | 7 → 7 (0) | 2285 → 4193 | 57.8 → 75.0 |
| py-feature | PASS → PASS | 10 → 12 | 9 → 11 (0) | 502 → 661 | 52.8 → 35.8 |
| py-fix | PASS → PASS | 9 → 10 | 8 → 9 (0) | 1905 → 2849 | 44.2 → 188.3 |
| rust-feature | PASS → PASS | 8 → 10 | 7 → 9 (0) | 435 → 632 | 27.3 → 165.1 (API retries, then the 400 at step 10) |
| rust-fix | FAIL (timeout) → **no sample** | 10 → 1 | 9 → 0 | 4902 → 0 | 300.0 → 0.2 / 300 / 300 (API) |

**Lightning c-feature is a model path error, not a harness regression.** At step 3 Lightning wrote the temp dir as
`…/0000gn_T/nemo-eval-c-feature-…` instead of `…/0000gn/T/…`, although `glob` at steps 1-2 had returned the right
path. It then alternated between the right and wrong paths. Reads with the right path succeeded (steps 4, 6, 7). The
`edit` (step 8) and every later call used the wrong one. It got `File not found` 6 times, sent `ls`/`cat` on the wrong
path 5 times, and ran `pwd` twice (each showed `…/0000gn/T/…`). It never noticed the difference. The doom guard
rejected the identical `read` 4 times, and the run ended at `max_steps` with no edit applied. The 4 `external_directory`
permission requests were the wrong path falling outside the workdir. `--auto` allowed them `once`. This shape appears
in **no other eval log** (grepped over every `*/eval/results/*` from the baseline on). None of the 3 changes touches
paths or `read`/`edit` errors. **Count it as one sampled model error.** Lightning's other 6 measured tasks are unchanged.

### Bolt (`nvidia/nemotron-3.5-bolt-e4b`), 3 runs

Each cell gives the result and steps for runs 1 / 2 / 3. `r` marks a doom stop (exit 3) and `m` marks `max_steps`.

| Task | Tuning 3 | Tuning 3b | Pass t3 → t3b | How tuning-3b failures ended |
|---|---|---|---|---|
| c-feature | F19r / F21r / F15 | P25m / P12 / P17 | 0/3 → **3/3** | |
| c-fix | P10 / P12 / P9 | P9 / P12 / P11 | 3/3 → 3/3 | |
| cpp-feature | P22 / P18 / P23 | P23 / F25m / P16 | 3/3 → 2/3 | run 2: warned twice, stale restores each time, `operator==` definition still missing at the end (link error) |
| cpp-fix | P14 / F8 / P8 | P8 / P13 / P9 | 2/3 → 3/3 | |
| py-feature | F23r / F25m / P22 | F13r / F15r / F25m | 1/3 → 0/3 | runs 1, 3: `class Square` → `class Rectangle` warned, then stale restores. Run 2: replaced Square's `perimeter` body (no declaration line, so no warning), then a stale-restore doom stop |
| py-fix | P10 / P8 / P8 | P8 / P11 / P9 | 3/3 → 3/3 | |
| rust-feature | P9 / F25m / F24r | P22 / F25m / P8 | 1/3 → 2/3 | run 2: `pub fn mean` → `pub fn median` warned (missed in t3), never restored, then `unclosed delimiter` loops |
| rust-fix | F13 / F8r / P20 | F25m / F25m / F25m | 1/3 → 0/3 | type errors (`u32`/`i64`) and wrong `to_roman` table order. Real coding errors, no harness message involved |

The step-1 `markup` reminder (T6-001) fired once (bolt2 c-fix, PASS), as in tuning 3.

## Evidence per change

### 1. Bash description and stricter permission check: no change in how models call bash

| | Tuning 3 | Tuning 3b |
|---|---|---|
| `bash` calls (Ultra / Lightning / Bolt) | 85 (12 / 14 / 59) | 99 (13 / 21 / 65) |
| heredocs (`<<`) | 0 | 0 |
| interpreter fed on stdin or by pipe (`python3 -`, `\| sh`, …) or `python3 -c` | 0 | 0 |
| `git commit` | 0 | 0 |
| bash calls refused or asked by the permission check | 0 | **0** |
| bash tool errors | 0 | 1 (Lightning's mangled `workdir`, `workdir is not a directory`) |
| pseudo tool-call markup in text / `markup` reminders | 0 / 1 | 0 / 1 |

The commands are the same shapes as before: `cc … && ./test_x` (17), `c++ …` (20), `cargo test --offline` (31, 3 of
them as `cd <workdir> && cargo test --offline` by Ultra), and `python3 -m unittest -v` (18). The extra calls are
Lightning's 9 `ls`/`cat`/`pwd` from the path loop. All 31 permission requests were `doom_loop` (27) or
`external_directory` (4, the Lightning path). **No regression.** But the suite never needs a heredoc, a commit or a
script, so it cannot show whether the new guidance helps. It only shows that the longer description did not change
the calls the tasks do need. Ultra's prompt tokens per step even fell (5,918 → 5,826).

### 2. Bolt thought blocks (T11-001): the leak is gone

| | Tuning 3 | Tuning 3b |
|---|---|---|
| steps whose text contains `<channel|>` (leaked thought) | **37** in 15 of 24 runs | **0** |
| steps routed to `reasoning_delta` | 1 (opener form) | **26** in 13 of 24 runs: 25 close-only, 1 opener (bolt3 c-fix step 6) |
| steps with unmarked text before a tool call (flushed as text, as designed) | 61 | 13 |

**Was held text lost or reordered?** Not as far as the logs can show:
- In all 25 close-only steps, the single `reasoning_delta` (822-9,260 chars) comes before the step's tool call. No text
  followed the `<channel|>`, and every one of those steps made exactly 1 tool call.
- No `<channel|>` or `<|channel>` is left in any text or reasoning.
- All 24 Bolt runs ended with a non-empty text answer. No final answer was routed to reasoning, so none was swallowed.
  The 2 tuning-3 "thought-text final answers" did not recur.
- The routed text reads as one whole thought, from the analysis to the "I will …" line before the call (for example,
  bolt1 cpp-fix step 4 ends "I will proceed with the edit.").

*Limit:* the events are logged after the splitter, so a chunk the splitter dropped would leave no trace. The checks
above (order, no leftover markers, non-empty answers) are indirect. The fall from 61 to 13 unmarked steps is
unexplained. It may be sampling, or some steps whose close arrived only after a long hold. It does not affect
correctness: held text before a call is still flushed as text.

Bolt's `reasoning_tokens` stay ~0 (only the opener step in bolt3 c-fix reported 1,272), because usage is counted by
the API.

### 3. Destructive-edit warning by declared name (T11-002)

13 warnings fired, all for Bolt (tuning 3: 16, of which Ultra 1 and Lightning 1).

| Warned edit | Tuning 3 | Tuning 3b | Examples (t3b) |
|---|---|---|---|
| real insert-by-replace | 10 | **12** | `bool operator==(…) const;` → `Matrix transpose() const;` in `matrix.hpp` (one line, **all 3 runs; missed in all 3 in t3**), `Matrix::operator==` → `transpose` in `matrix.cpp` ×3, `#ifndef STRUTIL_H` → `size_t count_words(…);` ×2 (missed in t3), `void str_upper` block, `class Square` → `class Rectangle` ×2, `pub fn mean` → `pub fn median` (**missed in t3**) |
| the model's own undo, which removed its new code | 0 | 1 | bolt1 cpp-feature step 10. The warning was true. Bolt then sent `transpose` + `operator==` together, which is what the warning asks for, and PASSED |
| a rewrite the model meant to make | 2 | 0 | |
| a line extended in place (false positive) | 4 | **0** | `from shapes import Circle, Square` → `…, Rectangle` no longer warns (Ultra, Lightning, Bolt) |
| a legitimate rename | — | **0** | no task asks for a rename and no run made one, so this could not be observed |

**Misses:** 1, bolt2 py-feature. Bolt replaced the body of Square's `perimeter` with Rectangle's. The edit had no
declaration line, so this is outside the name rule. A heuristic recount of every applied edit (a declared name in
`oldString` missing from `newString`) found no other miss. All 4 extended-line false positives and the 3-run
`matrix.hpp` miss from tuning 3 are fixed.

**Ultra and Lightning:** 0 warnings, so there was no reaction to measure. Both made the same `matrix.hpp`/`matrix.cpp`
insert-after edits as before (`operator==` kept, `transpose` added) and passed.

What Bolt did after the 12 real warnings:

| Next edit to that file | Tuning 3 (10) | Tuning 3b (12) |
|---|---|---|
| the exact undo (`oldString` = the warned `newString`) | 5, all applied | **1** (bolt1 cpp-feature `.cpp`), applied |
| a restore using the stale original `oldString` | 6, all missed | **7**, all missed |
| another edit that missed | — | 3 (2× `strutil.h` with a different `oldString`, 1× empty `oldString`) |
| no further edit | 1 | 1 (bolt2 rust-feature `stats.rs`) |

(Tuning 3 rows can overlap, see tuning3.md.) Exact-undo uptake fell from 5/10 to 1/12 (Fisher p = 0.056). That is
borderline. Much of it is cpp-feature: the newly caught `matrix.hpp` warning comes first at step 3, and Bolt answers it
with a stale restore. But the outcomes did not get worse. **7 of the 9 warned runs recovered the lost declaration**
(the final diff still has it), and **5 of 9 passed**: c-feature 3/3, cpp-feature 2/3, rust-feature 0/1, py-feature
0/2. The 2 runs that ended with the declaration still missing are bolt2 cpp-feature (`Matrix::operator==`) and bolt2
rust-feature (`pub fn mean`). The stale-restore loop is still the main Bolt failure (round-4 item 1 in tuning3.md).

## Verdict

**No regression.** Ultra 8/8 again. Bolt 16/24 against 14/24 (p = 0.77). Lightning 6/7 on the tasks
it could run. Its one fail is a path typo seen in no earlier log and unrelated to the changed code, and rust-fix has no
sample because the NVIDIA endpoint was down. The bash description change caused no change in bash usage, no refusals
and no asks. T11-001 removed all 37 thought leaks with no sign of lost or reordered content. T11-002 caught the 3
tuning-3 misses and dropped all 4 false positives. **Nothing to revert.**

Open items, none of them a regression:
1. **Re-measure Lightning rust-fix** when the endpoint is healthy. It is the only unmeasured cell.
2. **Exact-undo uptake fell to 1/12** with the extra warnings (borderline, p ≈ 0.06), while recoveries and pass
   counts held. The fix is still the stale-restore mechanic from tuning3.md round 4 item 1, not more wording.
3. **Lightning's path typo:** a `File not found` whose path is outside the workdir but one character away from a real
   path inside it could name that path ("Did you mean …/0000gn/T/…/strutil.h?"). That is cheap. One sample, so it is low
   priority.
4. The suite does not exercise heredocs, commits or scripts, so the bash guidance is untested for benefit. A task that
   needs a commit would measure it.

No harness bug was found in this round, so no `T12-NNN` file was written.

## Lightning rust-fix re-measure

**Date:** 2026-11-12. **Harness:** `nemo` built once with `cargo build --release` from `b00bdca`. That commit's code is
the same as `aab70c9`, since only this doc changed after it. The binary was copied to a temp dir and run through
`eval/run.sh --nemo <copy> --model nvidia/nemotron-3.5-lightning-30b-a3b --timeout 600 rust-fix`, 2 runs, one after the
other. **The timeout was raised to 600 s** with the runner's `--timeout` option (tuning 3 and 3b used 300 s). Neither run
came close to it. The step cap is 25, as before. The logs are in `eval/results/lrf-run{1,2}-a1/` (gitignored).

**Endpoint:** healthy. Both runs worked on the first attempt: no HTTP 400/5xx, no stalls, no retries and no `error`
events. The first token arrived quickly. So no retry attempts were needed.

| Run | Result | Steps | Tool calls (err) | Prompt tok | Completion tok | Reasoning tok | Wall s | End |
|---|---|---|---|---|---|---|---|---|
| 1 | **PASS** | 11 | 10 (0) | 78,336 | 7,892 | 4,870 | 108.8 | completed |
| 2 | **PASS** | 14 | 13 (1) | 111,183 | 9,925 | 6,033 | 113.9 | completed |

Both runs took the same path. At steps 1-4 it ran `list`, read `src/lib.rs` and `tests/roman.rs`, and ran the tests.
At step 5 it fixed the `to_roman` table order, and at step 6 it made its first `from_roman` edit. At step 7 the tests
failed with `attempt to subtract with overflow` (`src/lib.rs:48`). That is the same error that tuning 3's run was
stuck on when it was killed at 300 s.
- **Run 1** traced `MCMXCIV` by hand in a `cat << 'EOF'` heredoc (step 8). It fixed the subtraction at step 9 and the
  tests passed at step 10.
- **Run 2** sent an edit whose `oldString` and `newString` were identical (step 8, its only tool error:
  `No changes to apply`). It wrote a standalone test file to `/tmp` with a heredoc and compiled it (step 9 failed to
  compile, step 10 reproduced the overflow). It re-read the file (step 11), fixed the subtraction (step 12), and the
  tests passed at step 13.

Both runs used quoted heredocs in `bash`. No earlier round had any (see "Evidence per change" §1 above). The
permission check let all 3 through, with no refusals and no asks.

**Against earlier rounds** (Lightning rust-fix, one sample per round before this):

| Round | Result | Steps | Tool calls (err) | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| tuning 1 | PASS | 21 | — | 13,287 | 286.3 |
| tuning 2 | PASS | 16 | 15 (0) | 9,161 | 168.5 |
| tuning 3 | FAIL (timeout at 300 s) | 10 | 9 (0) | 4,902 (cut off) | 300.0 |
| tuning 3b | no sample (API 400, then 2 stalls) | 1 | 0 | 0 | 0.2 / 300 / 300 |
| **re-measure, run 1** | **PASS** | **11** | **10 (0)** | **4,870** | **108.8** |
| **re-measure, run 2** | **PASS** | **14** | **13 (1)** | **6,033** | **113.9** |

Both runs are faster and used fewer steps and less reasoning than tuning 2's pass (168.5 s, 16 steps, 9,161 tokens).
Both stayed well under the old 300 s limit, so the tuning-3 timeout looks like that day's API latency, not a slower
model. With 2 samples, this does not show a gain over tuning 2. It shows no loss.

**Conclusion: Lightning rust-fix is healthy at this commit (2/2 PASS, 109-114 s). Lightning's tuning-3b total becomes
8/9 runs, or 7/8 tasks counting one result per task.**
