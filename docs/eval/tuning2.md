# Nemotron eval: tuning round 2

**Date:** 2026-11-12. **Harness:** `nemo` built once from `7c3a584` (main with tuning round 2: `110516f` core, `0e1503d`
tools) with `cargo build --release`. The binary was copied to a temp dir, and every run used that copy through
`eval/run.sh --nemo <copy>`. The setup matches [tuning1.md](tuning1.md): `nemo run --format json --auto`, one fresh temp
dir per task, 25 steps, 300 s, and the same 8 runnable tasks. C# and Go stay **SKIPPED** (`dotnet`/`go` are not
installed). The raw logs are in `eval/results/tuning2-{ultra,lightning,bolt1,bolt2,bolt3}/` (gitignored).

**API budget:** 40 `nemo run` invocations: Ultra ×8, Lightning ×8, Bolt ×24 (3 runs). The 5 suites ran at the same
time. There were no 429s, no retries, no `error` events and no timeouts, and every process exited 0. That includes the
3 turns the doom-loop stop ended with `permission_rejected`. Ultra and Lightning have one sample per task, so a few steps
or a single flip is noise.

**What round 2 changed** (on top of round 1's edit description, argument coercion and read footer, which are still in):
1. The 2 prompt lines of round 1 were removed ([tuning1-ab.md](tuning1-ab.md)).
2. Lightning has no default `reasoning_budget`.
3. A reminder is sent on an empty or markup-only tool-less answer, and is emitted as `AgentEvent::Reminder`
   (T6-001 (`docs/bugs/T6-001.md`)).
4. In `--auto`, the 5th doom-loop rejection of one call signature ends the turn.
5. An edit miss returns the closest block of the file, with line numbers.
6. A warning follows an applied edit that looks like replace-instead-of-insert.
7. Schema errors name the field.

## Pass rate per language

Each cell reads baseline → re-test → re-test 2 → tuning 1 → **tuning 2**. Lightning was not run in re-test 2. Bolt's
tuning-1 and tuning-2 cells list the 3 runs.

| Language | Ultra | Lightning | Bolt |
|---|---|---|---|
| C | 2/2 → 2/2 → 2/2 → 2/2 → **2/2** | 2/2 → 2/2 → 2/2 → **2/2** | 1/2 → 1/2 → 2/2 → 0,0,1 → **2, 1, 1** |
| C++ | 2/2 → 2/2 → 2/2 → 2/2 → **2/2** | 2/2 → 2/2 → 2/2 → **2/2** | 0/2 → 0/2 → 1/2 → 1,0,2 → **2, 1, 2** |
| C# | SKIPPED | SKIPPED | SKIPPED |
| Go | SKIPPED | SKIPPED | SKIPPED |
| Python | 2/2 → 2/2 → 2/2 → 2/2 → **2/2** | 2/2 → 2/2 → 2/2 → **2/2** | 0/2 → 1/2 → 0/2 → 0,0,0 → **2, 1, 1** |
| Rust | 2/2 → 2/2 → 2/2 → 2/2 → **2/2** | 2/2 → 2/2 → 2/2 → **2/2** | 0/2 → 0/2 → 1/2 → 1,0,0 → **0, 1, 1** |
| **Total** | **8/8** (5 of 5 runs) | **8/8** (4 of 4 runs) | 1 → 2 → 4 → 2, 0, 3 → **6, 4, 5 of 8** |

### Is Bolt's gain beyond sampling noise? Yes

- **Tuning 2:** 15/24 task runs passed (mean 5.0/8, range 4-6).
- **Tuning 1:** 5/24 passed (mean 1.67, range 0-3). The two-sided Fisher exact test gives **p = 0.008**.
- **All 6 earlier Bolt samples:** 12/48 passed (1, 2, 4, 2, 0, 3 of 8). The test gives **p = 0.004**. The lowest
  tuning-2 run (4/8) equals the best earlier run.
- **Re-test 2 alone (4/8):** p = 0.68. One 8-task sample cannot separate the two.

The gain is on the fix tasks:

| Tasks | Tuning 1 | Tuning 2 | p |
|---|---|---|---|
| Fix tasks | 2/12 | **9/12** | 0.012 |
| Feature tasks | 3/12 | 6/12 | 0.40, noise |

9/12 on fix tasks is exactly what the PE variant scored in the A/B (the prompt lines removed: 9/12, markup 0/12). So the
gain is explained by removing the 2 prompt lines (change 1). The tool changes (5-7) show no measurable effect on the pass
rate (below).

## Totals over the 8 tasks

| Model | Steps | Tool calls | Tool errors | Prompt tok | Completion tok | Reasoning tok | Wall s | Ended `max_steps` |
|---|---|---|---|---|---|---|---|---|
| Ultra (rt2 → t1 → **t2**) | 57 → 53 → **55** | 65 → 59 → **63** | 0 → 0 → **0** | 324,193 → 302,412 → **312,682** | 12,442 → 11,864 → **11,493** | 4,098 → 3,866 → **3,230** | 253 → 229 → **231** | 0 |
| Lightning (rt → t1 → **t2**) | 75 → 91 → **78** | 67 → 83 → **70** | 1 → 1 → **2** | 422,632 → 587,641 → **479,225** | 25,549 → 45,768 → **33,949** | 14,216 → 31,433 → **21,299** | 380 → 739 → **541** | 0 |
| Bolt rt2 (1 run) | 137 | 131 | 25 | 854,090 | 24,937 | 3,561 | 428 | 3 |
| Bolt t1, mean (range) | 105 (93-120) | 101 (89-114) | 33 (17-45), of which doom rejections 15 (6-29) | 704,850 | 19,822 | 127 (0-382) | 337 (310-370) | 2 (1-4) |
| **Bolt t2, mean (range)** | **135 (126-147)** | **135 (125-144)** | **32 (29-33)**, of which doom rejections **9 (2-15)** | **936,876 (833,610-1,057,565)** | **26,765 (24,411-30,516)** | 468 (72-1,120) | **476 (437-544)** | **1.7 (1-2)**, plus doom stops 1 (0-2) |

Bolt now does more steps and spends more tokens and time, because runs no longer die at step 1. In tuning 1, 11 of 24
runs ended in 1-2 steps. Here, none did. Without the doom rejections, Bolt had 27, 18 and 23 real tool failures per run
(mean 22.7). That compares with 18 in tuning 1 and 25 in re-test 2, over more steps.

## Per task

### Ultra (`nvidia/nemotron-3-ultra-550b-a55b`), tuning 1 → tuning 2

| Task | Result | Steps | Tool calls (err) | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| c-feature | PASS → PASS | 6 → 6 | 8 → 8 (0) | 163 → 240 | 16.8 → 24.2 |
| c-fix | PASS → PASS | 7 → 7 | 8 → 8 (0) | 255 → 443 | 24.7 → 27.7 |
| cpp-feature | PASS → PASS | 5 → 7 | 6 → 10 (0) | 210 → 250 | 16.7 → 37.8 |
| cpp-fix | PASS → PASS | 7 → 7 | 7 → 7 (0) | 737 → 352 | 33.1 → 21.0 |
| py-feature | PASS → PASS | 6 → 6 | 7 → 7 (0) | 166 → 208 | 25.9 → 19.9 |
| py-fix | PASS → PASS | 7 → 7 | 7 → 7 (0) | 727 → 602 | 26.9 → 23.1 |
| rust-feature | PASS → PASS | 6 → 6 | 7 → 7 (0) | 202 → 281 | 27.4 → 32.0 |
| rust-fix | PASS → PASS | 9 → 9 | 9 → 9 (0) | 1406 → 854 | 57.3 → 45.1 |

### Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`), re-test → tuning 1 → tuning 2

| Task | Result | Steps (rt → t1 → t2) | Tool calls (err) | Reasoning tok (t1 → t2) | Peak step reasoning (t2) | Wall s (rt → t1 → t2) |
|---|---|---|---|---|---|---|
| c-feature | PASS | 8 → 10 → 8 | 7 (0) | 2364 → 365 | 195 | 24.1 → 68.3 → 30.3 |
| c-fix | PASS | 10 → 8 → 9 | 8 (0) | 1253 → 1651 | 817 | 34.9 → 31.5 → 60.2 |
| cpp-feature | PASS | 9 → 10 → 8 | 7 (0) | 573 → 448 | 276 | 23.9 → 26.8 → 36.8 |
| cpp-fix | PASS | 11 → 15 → **9** | 8 (0) | 11322 → **5200** | 3,308 | 79.9 → 219.4 → **99.5** |
| py-feature | PASS | 8 → 8 → 8 | 7 (0) | 393 → 351 | 161 | 22.2 → 20.9 → 28.4 |
| py-fix | PASS | 8 → 11 → 8 | 7 (0) | 1910 → 3443 | 1,879 | 39.2 → 62.1 → 75.8 |
| rust-feature | PASS | 10 → 8 → 12 | 11 (2) | 331 → 680 | 203 | 49.1 → 24.1 → 41.5 |
| rust-fix | PASS | 11 → 21 → **16** | 15 (0) | 13287 → **9161** | 3,407 | 106.2 → 286.3 → **168.5** |

Both tool errors are model path typos (rust-feature). `read /private/var/folders/fy/…/tests/summary.rs` and
`edit …/src/stats.rs` both lost the `T/nemo-eval-…` part of the path. Each triggered an `external_directory` ask, which
`--auto` approved. 4 such asks were approved in that run.

### Bolt (`nvidia/nemotron-3.5-bolt-e4b`), 3 runs

Each cell gives the result and steps for runs 1 / 2 / 3. `r` means the 5-rejection doom stop ended the run, and `m`
means `max_steps`.

| Task | Tuning 1 | Tuning 2 | Pass t1 → t2 | How tuning-2 failures ended |
|---|---|---|---|---|
| c-feature | F15 / F25 / P20 | P12 / F17r / F23r | 1/3 → 1/3 | runs 2 and 3: replaced `#ifndef STRUTIL_H`, then looped on a stale restore edit until the doom stop |
| c-fix | F1 / F1 / F1 | P10 / P9 / P8 | 0/3 → **3/3** | |
| cpp-feature | F23 / F25 / P19 | P14 / F21 / P16 | 1/3 → 2/3 | run 2: deleted `operator==` (no warning), then rewrote the test asserts to "bypass" it and claimed done |
| cpp-fix | P11 / F1 / P16 | P9 / P7 / P14 | 2/3 → **3/3** | |
| py-feature | F25 / F25 / F25 | P22 / F14r / F25m | 0/3 → 1/3 | `class Square` replaced by `class Rectangle`, then stale `oldString` loops |
| py-fix | F2 / F1 / F1 | P16 / P12 / P12 | 0/3 → **3/3** | |
| rust-feature | P15 / F25 / F20 | F25m / P21 / P24 | 1/3 → 2/3 | run 1: 9 failed edits, `max_steps` |
| rust-fix | F1 / F17 / F1 | F25m / F25m / F25m | 0/3 → 0/3 | type errors it never resolved (`mismatched types`, `cannot subtract-assign u32 from u64`) |

## Evidence per change

### 1. Prompt lines removed: markup almost gone, and no wasted steps came back

| | Tuning 1 (24 Bolt runs) | A/B PE (12) | Tuning 2 (24) |
|---|---|---|---|
| Runs with pseudo tool-call markup | 9 | 0 | **1** (bolt3 cpp-fix step 1: `<execute_tool>\nglob{pattern: "**/*.cpp"}\n</execute_tool>`) |
| Runs with an empty tool-less answer | 2 | 0 | **1** (bolt2 rust-fix step 3) |
| Runs ended in 1-2 steps | 11 | 0 | **0** |

The 2 lines were meant to stop Ultra and Lightning from wasting steps after a passing test. With them gone, the count of
tasks with tool calls after the last test run is Ultra 1/8 (cpp-feature: 2 `read`s) and Lightning **0/8**. In tuning 1
it was 1/8 and 3/8. Ultra's 55 steps lie between its earlier totals (53-57). **Removing the lines cost nothing
measurable.**

### 2. No Lightning budget: faster than tuning 1, still slower than the re-test

| | Re-test (no budget) | Tuning 1 (2048) | Tuning 2 (no budget) |
|---|---|---|---|
| Reasoning tok | 14,216 | 31,433 | **21,299** |
| Wall s | 380 | 739 | **541** |
| Steps | 75 | 91 | **78** |
| Steps at or past 2,047 reasoning | n/a | 9 | 2 (3,308 and 3,407, uncapped) |

No step reasoned past 3,407 tokens, and no step cascaded the way the capped steps did (tuning 1 cpp-fix: 5 capped steps
in a row). cpp-fix fell from 15 steps / 219 s to 9 / 99.5 s, and rust-fix from 21 / 286 s to 16 / 168.5 s. The A/B saw
no-budget runs at 82-142 s on these two tasks, so 168.5 s is one long sample, not a new pattern. The gap to the re-test
(541 vs 380 s) sits mostly in rust-fix (+62 s) and py-fix (+37 s). With one sample per task, that is within noise.
**The change helped, as the A/B predicted.**

### 3. Reminder on empty or markup answers (T6-001): 2 events, 1 rescued run

| Reminder kind | Events | What came next | Outcome |
|---|---|---|---|
| `markup` | 1 (bolt3 cpp-fix, step 1) | step 2: a real `glob {}` call. A schema error, 2 more `glob {}`, 3 doom rejections, then `bash ls`. | **PASS** in 14 steps. In tuning 1, the same shape ended the run at step 1. |
| `empty_answer` | 1 (bolt2 rust-fix, step 3, after 2 `glob {}` schema errors) | `glob {}` again, rejected 3 times, then `glob` with a pattern | FAIL at `max_steps`, from type errors much later |
| `announced_intent` | 0 | | |

Ultra and Lightning: 0 reminders. Since the markup has mostly gone (change 1), the reminder has little to catch. It works
when it fires.

### 4. The doom-loop stop after 5 rejections: fired 3 times, each on a hopeless loop

| Run | Ended at step | Rejected call | Saved steps |
|---|---|---|---|
| bolt2 c-feature | 17 | `edit` `#ifndef STRUTIL_H\n#define STRUTIL_H\n` → `count_words(...)`, after "newString is already in the file" | 8 |
| bolt2 py-feature | 14 | `edit` with the stale `class Square: …` block, which an earlier edit had removed | 11 |
| bolt3 c-feature | 23 | `edit` restoring the header from its original text (stale `oldString`) | 2 |

All 3 were the same call, unchanged, at least 7 times. None was close to passing. The stop saved 21 steps and changed no
result. A turn ended by the stop is
`permission_rejected` with **exit code 0**, the same as a pass. The runner scores by the check, so the eval is not
affected, but a headless caller cannot tell the difference.

There were 27 doom rejections in all (2, 15, 10), against 46 in tuning 1. After a rejection, Bolt did this next:

| Next step | Tuning 1 (45) | Tuning 2 (24) |
|---|---|---|
| the identical rejected call again | 17 ("usually identical" failing call) | **12** |
| `read`/`glob`/`list` | 19 | 11 |
| `bash` | 5 | 1 |

Rejections still mostly lead to the same call. The stop now caps the cost of that.

### 5. Closest block on an edit miss: fired 22 times, no better than a plain miss

Bolt had 51 "Could not find oldString" misses over 3 runs (25, 15, 22 including the "already in the file" variant;
tuning 1 had 37 over shorter runs). Ultra had 0 misses and Lightning 1 (the path typo above).

| Miss returned | Count | Next edit succeeded | Next edit failed |
|---|---|---|---|
| closest block (lines N-M) | 22 | **6 (29%)** | 15 |
| plain "Could not find" (no block scored ≥ 0.6) | 18 | 5 (29%) | 12 |
| "newString is already in the file" (existing hint) | 11 | 2 | 8 |

**No measurable effect.** The hinted block shows the current text, but Bolt often resends its stale `oldString`
unchanged. In bolt2 c-feature steps 5-6, the hint showed `1: size_t count_words(const char *s);\n2: #define STRUTIL_H…`
twice, and Bolt sent the original `#ifndef STRUTIL_H…` both times. 15 edits (10% of Bolt's 153) copied `N: `
line-number prefixes into `oldString`, and all 15 failed. 13 of them followed a `read` and 2 followed a hint. That is not
new: the A/B logs have 14 in 136 Bolt edits.

### 6. Destructive-edit warning: wrong in both directions (T9-001 (`docs/bugs/T9-001.md`))

24 warnings fired: Bolt 21, Lightning 3, Ultra 0.

| Warned edit | Count | Examples |
|---|---|---|
| real insert-by-replace | 6 | `#ifndef STRUTIL_H` → `size_t count_words(...)` (bolt2 and bolt3 c-feature), `"square": Square,` → `"rectangle": Rectangle,` |
| a rewrite the model meant to make | 4 | bolt2 test asserts in cpp-feature, the bolt2 py-fix `slugify` body |
| **a correct one-line fix** | **14** | `return sum / n;` → `return (double)sum / n;` (c-fix 4×, Lightning too), `head_ = head_ + 1;` → `head_ = (head_ + 1) % N;` (cpp-fix 4×) |

And the edits it was built for got **no warning**: `Matrix::operator==` replaced by `Matrix::transpose` (cpp-feature, all
3 runs), the `str_upper` body replaced by `count_words` (bolt1 c-feature), and `class Square` replaced by
`class Rectangle` (bolt3 py-feature). A shared `}` or `def area(self):` line counts as "kept", so a whole-function swap
passes. The rate of insert-by-replace is unchanged from tuning 1 (the same edits recur in every run).

After the 6 real warnings:
- **The repair missed in 3 cases.** In bolt2 c-feature, bolt3 c-feature and bolt3 py-feature, Bolt tried to put the text
  back, as told. But it used the **original** text as `oldString`, which no longer exists. Two of those runs then ended
  at the doom stop, and the third looped to `max_steps`. The warning started those loops.
- **bolt1 c-feature** did not react to the warning. It restored `str_upper` with a full-file `write` at step 9, after
  the compile failed, and passed.
- The other 2 (bolt1 rust-fix table entry, bolt3 c-feature step 8) were followed by a `read`, with no repair.

After the 14 false positives, the model ignored the warning and ran the tests. No damage was seen, but the noise teaches
it to ignore the message. **No benefit seen, and in 3 runs it set off a stale-restore loop.**

### 7. Schema errors name the field: Bolt still sends `glob {}`

All 9 schema errors were `glob {}` again (bolt1 rust-fix, bolt2 cpp-fix, py-fix and rust-fix, bolt3 cpp-fix), now
reported as "`pattern` is required". After one, Bolt sent a `glob` with a pattern 4 times, repeated `glob {}` 4 times,
and once gave an empty answer. In bolt2 rust-fix step 6, its leaked thought text says "My previous attempts to use
`glob{}` without a `pattern` failed because the `pattern` argument is required", and the call it made in that same step
was `glob {}` again. **The message is understood but does not change the call.** The doom feedback for `glob {}` still says
"Re-read the file".

### Round-1 changes still in

Coercion: still nothing to coerce (no string-typed integers or booleans). Read footer: 0 edits used
`(End of file - total N lines)`. Edit description: anchor-kept inserts appear, alongside the same destructive replaces.

## New finding: Bolt's thought channel leaks into content (T9-002 (`docs/bugs/T9-002.md`))

In 3 of 24 Bolt runs, a step's text was `<|channel>thought\n…<channel|>`, 374-2,591 characters, and the usage reported
72-1,120 reasoning tokens. No `reasoning_delta` was sent. The API streams Bolt's thinking as `content`. Each of those
steps also made a tool call, so no outcome changed. A thought-only answer would end the turn as "final", though.

## What showed no effect or hurt

- **No effect:** the closest-block hint (29% next-edit success, the same as a plain miss), schema field names (`glob {}`
  repeated anyway), coercion and the read footer (nothing to fire on).
- **Hurt:** the destructive warning. 14 of 24 warnings were false positives, it missed the main cases, and in 3 runs its
  advice led to a stale-`oldString` loop.
- **Helped:** removing the prompt lines (the whole Bolt gain), no Lightning budget (−32% reasoning, −27% wall time against
  tuning 1), the doom stop (saved 21 steps, no result changed), and the reminder (rescued 1 run).

## Recommendations for round 3 (prioritized)

1. **Fix T9-001.** Stop warning on single-line in-place changes. Flag a multi-line replace when its declaration or
   signature line is gone, not only when every line is gone. Make the warning give the exact undo:
   "call edit with oldString = <your newString>". *Evidence:* 14/24 false positives, ≥5 missed swaps, and 3 restore
   loops that came from the current advice.
2. **Tell Bolt the current text after a failed edit in the same terms it used.** When the miss looks like a stale
   `oldString` (the closest block differs from it), say "The file changed since you read it. Lines N-M now read: …".
   Also strip `N: ` prefixes from `oldString` when every line has them and the file has no such lines. *Evidence:* 51
   misses; 15 prefix-copied edits, all failed; hints changed nothing (29% vs 29%).
3. **For `glob {}`, return the call to make, not a schema.** For example: "glob needs a pattern, e.g.
   `{\"pattern\": \"**/*\"}`". Make the doom feedback tool-specific, not "Re-read the file". Or treat `glob {}` as `**/*`.
   *Evidence:* 9 schema errors, and 4 of 9 repeated `glob {}`, the model writing in its thoughts that `pattern` is required.
4. **Fix T9-002** (route `<|channel>thought … <channel|>` to reasoning). It is cheap, and it keeps a thought-only answer
   from ending a turn.
5. **Give the doom stop a non-zero exit code** (or a distinct `TurnEnd`) in headless mode, so callers can tell it from
   success.
6. **Keep** the doom stop, the T6-001 reminder, no Lightning budget, coercion and the read footer.

## Can the 8-task suite still measure Ultra and Lightning? Mostly not

Ultra has passed 8/8 in all 5 runs, and Lightning in all 4. Neither has ever made an insert-by-replace edit, written markup,
had a doom rejection or hit `max_steps`. Their totals move within ±5 steps of sampling noise. So the suite can only show
**cost**: steps, reasoning tokens and wall time, as the Lightning budget did. It cannot show pass-rate effects. To
measure them again, add harder tasks: multi-file features, a bug that needs a debugger-style search, and longer files
where `oldString` must be chosen carefully. Also install `go`/`dotnet` (or run on OpenShell as planned) to un-skip the 4
C#/Go tasks. For Bolt, the suite still discriminates (4-6/8). Keep 3 runs per change. The fix/feature split shows where
gains come from.
