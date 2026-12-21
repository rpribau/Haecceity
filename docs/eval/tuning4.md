# Nemotron tuning round 4: measured on the hard tier

**Date:** 2026-11-12. **Harness:** `nemo` built once from `2d295bc` with `cargo build --release`, copied to a temp dir,
and every run used that copy through `eval/run.sh --nemo <copy>`. Hard tasks: 40 steps and 600 s each (from `task.json`);
base tasks: 25 steps and 300 s. One fresh temp dir per task, `--auto`. Raw logs: `eval/results/t4-*` (gitignored).

**Compared with:** [hard-baseline.md](hard-baseline.md) (`cbb9c7b`, Ultra ×2 and Lightning ×2). Since then the only
model-facing changes are round 4:

| Change | What the model sees |
|---|---|
| Exit code | `bash` output ends with `<exit code N>` when N ≠ 0. |
| Multiple matches | The edit error lists each match with its line number and ±2 lines, says "extend oldString with 1-2 surrounding lines", and mentions `replaceAll` last. |
| `failed_command` | A tool-less final answer right after a failed tool call or non-zero exit gets a reminder: "The last command failed: … Continue working, or say explicitly that you are stopping and why." |
| `degenerate` | A tool-less answer that is mostly non-word characters or mixes 3+ scripts gets a reminder. |
| `verify_edits` | The 5th applied edit/write with no `bash` call since gets a note: "5 edits since the last build or test run. Consider running it now." |
| `repeated_error` | The 3rd consecutive identical error (digits collapsed) from the same tool, with differing arguments, gets a note: "Try a different approach." |

**API budget:** hard tier Ultra ×3 and Lightning ×3 (48 runs), base tier Ultra ×1 and Lightning ×1 (8 runnable tasks
each; C# and Go SKIPPED, nothing installed), plus 1 rerun (below): 65 `nemo run` invocations. No Bolt. Two waves of 4
suites at once, as in the baseline (the second wave overlapped the last 2 tasks of Lightning run 2, so 5 suites ran
for a few minutes). The endpoint was healthy: no HTTP 400/5xx, no step-1 stalls. There were 119 `429 Too Many Requests`
retries, all of which succeeded; 105 of them were in Lightning run 3's rust-build (38) and rust-long (67), which inflates that
run's wall time but not its steps. No result below is an API failure. One run is a bad sample, discussed next.

**The bad sample.** Ultra run 2, hard-cpp-long, ended `completed` after 2 steps and 0 tool calls. Both steps produced
only multilingual gibberish as reasoning (`"Personal� Treaty a ,\ intr.enter users … 那些_response回 își_US第 …"`) and no
text. The harness ended the turn `completed` (bug T13-001 (`docs/bugs/T13-001.md`)). A rerun of that task with the same
binary passed in 6 steps. The tables count the run as scored, a FAIL, in the same way the baseline counted Ultra's
c-build degeneration. The totals are also given with the rerun in its place.

## Results

| Model | Baseline (2 runs) | Round 4 (3 runs) | Fisher exact, two-sided |
|---|---|---|---|
| Ultra | 7, 7 → **14/16 (88%)** | 7, 7, 8 → **22/24 (92%)**; 23/24 with the rerun | p = 1.0; 0.55 with the rerun |
| Lightning | 6, 7 → **13/16 (81%)** | 6, 8, 6 → **20/24 (83%)** | p = 1.0 |
| Both | 27/32 (84%) | 42/48 (88%); 43/48 with the rerun | p = 0.75; 0.51 with the rerun |

**These pass rates are not distinguishable from the baseline.** 16 against 24 runs cannot show a change of a few
points: even a perfect 24/24 for Ultra would give p ≈ 0.15 against 14/16. Per-task differences (2 runs against 3) say
nothing on their own and are not claimed below as effects.

| Base tier (regression check) | Pass | Steps | Tool errors | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| Ultra, tuning 3b | 8/8 | 57 | 0 | 3,336 | 299 |
| **Ultra, round 4** | **8/8** | **53** | **0** | **4,442** | **371** |
| Lightning, tuning 3b (7 tasks without rust-fix) | 6/7 measured | 83 | 10 | 11,264 | 606 |
| **Lightning, round 4 (8 tasks)** | **8/8** | **82** (69 without rust-fix) | **5** | **15,460** | **415** |

No base-tier regression. No round-4 reminder fired on the base tier. Lightning's 5 errors are all in rust-feature (21
steps): `File not found` on paths that dropped the `T/nemo-eval-…` part of the temp dir, one of them a doom-guard rejection (see "Path errors" below).

### Cost per run

| Model, run | Steps | Tool calls | Tool errors | Prompt tok | Completion tok | Reasoning tok | Wall s | 429 retries |
|---|---|---|---|---|---|---|---|---|
| Ultra base 1 / 2 | 128 / 112 | 130 / 130 | 3 / 1 | 1.55M / 1.22M | 50,263 / 52,997 | 30,744 / 32,370 | 1000 / 1066 | 1 / 1 |
| **Ultra r4 1 / 2 / 3** | **133 / 139 / 127** | **139 / 144 / 135** | **0 / 3 / 1** | **1.46M / 1.61M / 1.39M** | **60,863 / 46,947 / 42,391** | **34,099 / 25,222 / 22,020** | **1198 / 949 / 1059** | **0 / 1 / 0** |
| Lightning base 1 / 2 | 183 / 188 | 174 / 180 | 6 / 6 | 2.45M / 2.52M | 68,766 / 75,865 | 30,525 / 36,019 | 1057 / 1307 | 1 / 1 |
| **Lightning r4 1 / 2 / 3** | **186 / 167 / 202** | **179 / 159 / 194** | **22 / 0 / 7** | **2.21M / 2.03M / 2.80M** | **78,619 / 95,276 / 95,791** | **49,117 / 52,841 / 58,238** | **1163 / 1491 / 2000** | **3 / 2 / 110** |

- **Ultra:** the same steps, wall time and tokens. Its mean reasoning per run went from 31.6k to 27.1k, most of it
  still in c-search.
- **Lightning:** the same steps. Reasoning tokens went up by about 60% (33k → 53k per run). This is spread over
  c-search, cpp-multi, cpp-long, py-search and rust-build, in runs where no reminder fired. So it is not the reminders'
  text, and I cannot attribute it to round 4. Lightning run 3's 2000 s includes its 110 rate-limit retries.
- **Tool errors:** Ultra's are all multiple-match errors (4 in both rounds). Lightning's rose from 12 to 29, all
  path errors and edit misses (below), not the errors round 4 targets.

### Per task, baseline → round 4

Pass counts are out of 2 → 3. Steps, wall and reasoning are means per run.

| Task | Ultra pass | Ultra steps | Ultra wall s | Ultra reasoning | Lightning pass | Lightning steps | Lightning wall s | Lightning reasoning |
|---|---|---|---|---|---|---|---|---|
| hard-c-build | 1 → 3 | 11.0 → 12.7 | 71 → 40 | 623 → 435 | 2 → 3 | 21.5 → 14.3 | 82 → 51 | 1,777 → 748 |
| hard-c-search | 1 → 2 | 17.0 → 20.3 | 545 → 521 | 25,584 → 20,227 | 1 → 2 | 32.0 → 30.7 | 415 → 453 | 11,196 → 18,313 |
| hard-cpp-long | 2 → 2 (bad sample) | 6.0 → 4.7 | 34 → 37 | 646 → 1,302 | 2 → 3 | 10.0 → 10.0 | 101 → 111 | 5,458 → 7,374 |
| hard-cpp-multi | 2 → 3 | 11.0 → 15.0 | 63 → 89 | 896 → 1,235 | 2 → 3 | 27.0 → 23.3 | 212 → 226 | 6,750 → 10,929 |
| hard-py-multi | 2 → 3 | 24.5 → 24.3 | 85 → 109 | 910 → 846 | 2 → 3 | 23.5 → 28.7 | 85 → 120 | 1,799 → 3,179 |
| hard-py-search | 2 → 3 | 11.0 → 13.0 | 46 → 42 | 1,026 → 823 | 2 → 2 | 13.5 → 19.0 | 68 → 100 | 2,318 → 4,390 |
| hard-rust-build | 2 → 3 | 13.0 → 18.3 | 51 → 82 | 938 → 1,357 | 2 → 2 | 18.0 → 25.3 | 62 → 214 | 1,636 → 5,828 |
| hard-rust-long | 2 → 3 | 26.5 → 24.7 | 139 → 148 | 935 → 887 | **0 → 2** | 40.0 → 33.7 | 157 → 277 | 2,338 → 2,639 |

Results per run (P/F and steps): Ultra c-search F18 (timeout) / P23 / P20, cpp-long P7 / F2 (bad sample) / P5;
Lightning c-search F40 / P22 / P30, py-search F21 / P26 / P10, rust-build P17 / P19 / F40, rust-long P34 / P27 / F40.
Everything else passed in every run.

Lightning hard-rust-long, 0/2 → 2/3, is the largest per-task change. On its own it is p = 0.4 (Fisher), and it is
what the multiple-match change targets, so the mechanism evidence below matters more than the count.

## Each change, from the transcripts

### Reminder firings

| Kind | Hard tier (24 runs) | Base tier (2 runs) |
|---|---|---|
| `failed_command` | 0 | 0 |
| `degenerate` | 0 | 0 |
| `verify_edits` | 14 | 0 |
| `repeated_error` | 2 | 0 |
| (older) `empty_answer` | 1 (the bad sample) | 0 |

**`failed_command`: never fired.** In 26 suites, no model gave a tool-less answer right after a failed call or a
non-zero exit. The situation it targets did not occur. Ultra's baseline c-build failure (gibberish after a failed
build) did not recur in 3 runs, but it happened once in 2 baseline runs, so 0 of 3 is not evidence that this reminder,
or the exit code, prevented it. **False firings:** none, because no final answer followed a failing command. The
non-zero exits that were not build or test failures did occur: `find` returning 1 while printing its matches (Lightning
1 c-search step 32), `ls`/`cat` on a wrong path, `git diff` with exit 129, a `python3 -c` probe that raised. Each was
followed by another tool call, so the reminder did not apply.

**`degenerate`: never fired.** The one degenerate output in round 4 was reasoning-only with empty text (the bad
sample), which the check does not see: T13-001 (`docs/bugs/T13-001.md`).

**`verify_edits`: 14 firings, and no visible change in behaviour.**

| Where | Firings | Next `bash` after the note | Edits in between |
|---|---|---|---|
| cpp-multi (Ultra 1, 2, 3; Lightning 1, 2) | 5 | +1 to +2 steps | 0-1 |
| py-multi (Ultra 1, 2, 3) | 3 | +2 to +4 steps | 0-1 |
| rust-long (Ultra 1, 2, 3; Lightning 1, 2, 3) | 6 | +11 to +17 steps | 7-10 |

On the multi-file tasks the note landed on the last edit of a plan, and the next steps were `todowrite` and then
the test run, as in the baseline runs where no note existed. Nothing shows the note caused the build. On rust-long, the
case it was built for, the model ignored it all 6 times and made 7-10 more one-arm edits first. Lightning's first
`cargo test` on rust-long moved from step 37-38 (baseline) to 25, 25 and 33. The steps saved come from fewer
multiple-match errors, not from the note. Lightning 3 got the note at step 16, compiled first at step 33, and ran out
of steps (below). **False firings:** the 8 multi-file firings came when the model was about to build anyway. They cost
nothing and changed nothing.

**`repeated_error`: 2 firings.**
- Ultra 2 rust-long, step 10: the 3rd multiple-match error in a row. At step 11 the model read the region, and the
  step-12 edit applied. The task passed. This plausibly helped, but the model had already recovered from the same
  situation without help in the baseline.
- Lightning 1 py-search, step 18: the 3rd `workdir is not a directory` on a mangled path (`…0000gn_T/…` for
  `…0000gn/T/…`). At steps 19-20 the model ran `pwd` and `ls`, which printed the right path. At step 21 it went back to
  the mangled path, and the doom guard ended the turn (`permission_rejected`, FAIL). No effect on the outcome.
- It did not fire in Lightning 1 c-search, where 9 `File not found` errors alternated with the successful `ls`
  calls that fixed each one. A successful call resets the streak. It also did not fire in Lightning 3 rust-build,
  where failing builds alternated with successful edits.

### `<exit code N>`

There were 88 non-zero exits: 80 on the hard tier, 8 on the base tier. In no step after one, and nowhere else in any
transcript, does the reasoning or text mention an exit code ("exit code", "exit status", "exited", "non-zero"). The
models reacted to the compiler or test output, as before. The line costs a few tokens and did no harm. No round-4 run
shows the confusion it was meant to remove: every failed build was followed by more work, not by a claim of success.

### Multiple-match errors

| | Baseline (4 rust-long runs) | Round 4 (all 24 hard runs) |
|---|---|---|
| Errors | 12 (Ultra 3+1, Lightning 4+4) | **7** (Ultra 2: 3, Ultra 3: 1, Lightning 1: 1, Lightning 3: 1 on rust-long + 1 on cpp-long) |
| Next edit succeeded | 4 of 12 | **5 of 7** |
| ... via `replaceAll` | 3 of 4 | **1 of 5** (Ultra 3 rust-long) |
| Longest streak | 4 (both Lightning runs) | 3 (Ultra 2) |

In 3 rust-long runs (Ultra 3, Lightning 1, Lightning 3) and in Lightning 3 cpp-long, the error was hit once and the
next edit, with a longer `oldString`, applied. Ultra 1 and Lightning 2 never hit it. The listing does what it should. Its weakness shows in Ultra 2: `symbol` and `ascii_symbol` have
identical arms, so every ±2-line window around both matches is the same. The model extended `oldString` upwards twice
with lines that were also duplicated, and the third attempt was still ambiguous. It succeeded only after the `repeated_error` note and a re-read of
the region.

## Baseline failure modes, one by one

| Failure mode (baseline) | Round 4 | Status |
|---|---|---|
| Ultra c-build: gibberish accepted as `completed` after a failed build | 3/3 passed, no degenerate text. A different degeneration (reasoning-only, step 1, cpp-long) was accepted as `completed` once: T13-001. | **Gone in this sample**, but the class is still open. The new check misses the reasoning-only form. |
| Ultra c-search: wall-clock timeout from in-head tracing | Ultra 1 timed out at step 18: 3.5-6.6k reasoning tokens per step at steps 8-14 while reading, the first experiment at step 16. The 2 passing runs started running code at steps 10-13 (456 s and 506 s). | **Still there** (1 of 3; baseline 1 of 2). Nothing in round 4 targets it. |
| Lightning c-search: scratch-program loop, root cause found but never edited | Lightning 1 again proved the bug (step 37 printed `f[1] = "The ""`) and hit `max_steps` at step 40 without editing `csv.c`. This time the steps went to path errors: 9 `File not found` reads with the `T/nemo-eval-…` part dropped, each followed by an `ls`. Lightning 3's debug programs failed 4 times (steps 11-17) with different errors, then it passed. Debug programs still go to `/tmp`. | **Still there** (1 of 3; baseline 1 of 2), with a different step sink. The repeated-identical-error loop itself did not recur. |
| Lightning rust-long: ambiguous `oldString`, late first compile, `max_steps` | 2 of 3 passed (34 and 27 steps). Lightning 3 failed: 1 multiple-match error, then one `read` plus one one-arm `edit` per step, first compile at step 33, and 40 steps ran out with `ALL`'s declared length still wrong (the check fails `expected an array with a size of 34,
found one with a size of 35`). | **Reduced, not gone.** Fewer edit errors leave more steps, but the one-edit-per-step pattern and the late compile remain. |
| Lightning rust-long: semantic error behind `_ =>` (co-occurring) | Not seen: no rust-long check failed on `system()`. | Not observed (it was 1 of 2 before). |

### New failure modes in round 4

- **Lightning path mangling** (Lightning 1 c-search and py-search, base rust-feature). Absolute paths with the
  `T/nemo-eval-…` component dropped or turned into `gn_T`. There were 18 path errors on the hard tier against 3 in the
  baseline, plus 5 on the base tier (rust-feature). In py-search the model kept returning to the bad path after `pwd` showed the right
  one, and the doom guard stopped it. This looks like a sampling problem with the long macOS temp path, not a round-4
  effect: nothing in round 4 touches paths.
- **Lightning 3 rust-build: a fix/unfix oscillation.** From step 12 to step 37 it switched the dependency between
  `geo = …` and `geo-core = …`, and the `use` lines between `geo::` and `geo_core::`, 4 times. Each build failed with
  one of two alternating errors. It never wrote `package = "geo-core"` and ran out of steps. Neither `repeated_error`
  nor the doom guard can see this, because the edits between builds succeed.

## Verdict

**No effect on outcomes that this sample can detect, and nothing hurt.** Pass rates are 22/24 and 20/24 against
14/16 and 13/16 (p = 1.0 for each model). Cost is unchanged for Ultra. For Lightning, reasoning tokens are up by about
half, but in runs where no reminder fired. Per change:

- **Multiple-match listing: helped**, in mechanism: 7 errors against 12, 5 of 7 next edits succeeded against 4 of
  12, and `replaceAll` was no longer the way out. Keep it.
- **`<exit code N>`: no visible effect.** Never referenced by a model. Keep it: it is cheap and correct.
- **`failed_command`, `degenerate`: untested.** 0 firings and 0 false firings; the target situation did not occur.
  Keep both, and fix T13-001 so `degenerate` covers the reasoning-only form that did occur.
- **`verify_edits`: no effect.** Ignored 6 of 6 times on rust-long; redundant on the multi-file tasks. Harmless; keep
  it for now, but do not count on it.
- **`repeated_error`: little effect.** 2 firings, 1 plausibly helpful, 1 ignored. The patterns that cost steps
  (alternating errors, path errors interleaved with successful calls) do not trigger it.

Nothing to revert.

## Recommendations for round 5, in priority order

1. **Batch edits to one file** (baseline item 4, not yet done). rust-long still took 15-16 `edit` calls in 15-16
   separate steps in every run, with 0 steps holding more than one edit. That pattern is what cost Lightning 3 its
   run. Accept several `{oldString, newString}` pairs in one `edit` call, and say in the description that independent
   edits to one file belong in one call. This is the change most likely to move a pass count.
2. **Recover from mangled paths.** When `read`, `edit` or a `bash` `workdir` gets a path that does not exist, and the
   cwd holds a file with the same trailing components (`src/ledger.c`, `shipping/quote.py`), say "Did you mean
   `<cwd>/src/ledger.c`?" in the error. This would have saved 9 steps in Lightning 1 c-search and the whole of Lightning
   1 py-search. Also tell the model in the system prompt that relative paths work.
3. **Fix T13-001.** Run `is_degenerate` on the reasoning when the answer is empty, and do not report a turn with no
   tool call and no text as `completed`.
4. **Point the multiple-match listing at a distinguishing line.** When the ±2-line windows are identical, show the
   nearest line above each match that differs between them (here the `fn symbol` / `fn ascii_symbol` lines), and say
   "include a line that differs between the matches" instead of "1-2 surrounding lines".
5. **Catch fix/unfix oscillation.** Compare each failing `bash` result with the earlier failing results of the same
   command in the turn, not only with the previous call. A second recurrence of an earlier error should get a note
   saying it is back and to stop reverting (Lightning 3 rust-build).
6. **Suggest experiments over mental tracing** (baseline item 8), A/B on c-search with 3 runs. Ultra's c-search timeout
   recurred (1 of 3), and its passing runs were the ones that ran code by step 10-13.
7. **`verify_edits`:** either make it a stronger, separate user-turn reminder once 10+ edits pile up, or drop it.
   As an appended note at 5 edits it changed nothing.

**Harden cpp-long and py-search now? Yes, as new task ids, keeping the old ones.**
- **cpp-long:** apart from the bad sample, all runs passed: Ultra in 5-7 steps, Lightning in 8-13. Only one run hit
  the duplicate-line trap.
- **py-search:** 5 of 6 runs passed. The one fail was path mangling, not the search.

Neither task measures what it was built for. Add `hard-cpp-long2` and `hard-py-search2` with the changes proposed in
hard-baseline.md, and keep the current tasks unchanged, so round 5 stays comparable with this round and the baseline.
Run them at least 3 times per model.
