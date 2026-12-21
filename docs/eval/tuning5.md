# Nemotron tuning round 5: measured on the hard tier

**Date:** 2026-11-13. **Harness:** `nemo` built once from `ab97ff1` with `cargo build --release`, copied to a temp dir,
and every run used that copy through `eval/run.sh --nemo <copy>`. Hard tasks: 40 steps and 600 s each (from `task.json`);
base tasks: 25 steps and 300 s. One fresh temp dir per task, `--auto`. Raw logs: `eval/results/t5-*` (gitignored). A
scan of all of them for `nvapi-` and `Bearer` found nothing.

**Compared with:** [tuning4.md](tuning4.md) (`2d295bc`, the 8 old hard tasks, Ultra ×3 and Lightning ×3) and
[hard2-baseline.md](hard2-baseline.md) (`ea8a366`, same `crates/` as tuning 4, the 2 new tasks, ×3 each). Round 5
adds, as the model sees it:

| Change | What the model sees |
|---|---|
| Batch edits | `edit` takes an optional `edits` array of `{oldString, newString, replaceAll}`, all-or-nothing. `oldString`/`newString` are no longer required. The description ends: "Independent changes to the same file belong in one call: list them in `edits` instead of `oldString`/`newString`." |
| Distinguishing line | When the ±2-line windows of a multiple-match error are identical, each match is shown from the nearest line that differs, and the error says "include a line that differs between the matches". |
| Did you mean | A missing path whose trailing components exist under the cwd gets "Did you mean `<path>`?" (`read`, `edit`, `write`, `bash` workdir). |
| T13-001 | A step with no tool call and no text: reasoning is checked with `is_degenerate`; once the reminders are used up the turn ends `failed` (exit 1) instead of `completed`. |
| Bash markers | Always ask. No effect under `--auto`, so not measured. |

**API budget:** hard tier Ultra ×3 and Lightning ×3 (60 runs), base tier Ultra ×1 and Lightning ×1 (8 runnable tasks
each; C# and Go SKIPPED, nothing installed), plus 3 reruns: 79 `nemo run` invocations. No Bolt. At most 2 suites at
once (one Ultra and one Lightning per wave). The 3 reruns ran after all suites had finished.

**Endpoint:** much quieter than in hard2-baseline. Lightning had 194 `429` retries on the hard tier (54-71 per suite)
and 12 on the base tier; Ultra had none. All of them recovered. No task hit the 600 s timeout, and no run died of rate
limiting. One endpoint failure: Ultra 2 hard-py-multi ended `failed: transport error: error decoding response body`
at step 6 with no edit. It was rerun (see the next paragraph) and is not counted.

**Degenerate samples (counted, as in tuning 4).** Ultra produced reasoning-only multilingual gibberish twice:
Ultra 2 hard-cpp-long2 (steps 3-5, after 3 reads) and the rerun of Ultra 2 hard-py-multi (from step 1). Both ended
`failed` through the new T13-001 path (below). Following tuning 4, they count as model FAILs, and the totals are also
given with one rerun of each in their place (cpp-long2: PASS in 7 steps; py-multi second rerun: PASS in 19 steps).

## Results

| Model | Tuning 4 + hard2-baseline (3 runs × 10 tasks) | Round 5 (3 runs × 10 tasks) | Fisher exact, two-sided |
|---|---|---|---|
| Ultra | 22/24 + 6/6 → **28/30**; 29/30 with the tuning-4 rerun | 10, 8, 10 → **28/30**; 30/30 with the reruns | p = 1.0 (both ways) |
| Lightning | 20/24 + 6/6 → **26/30** | **25/30** | p = 1.0 |
| Both | 54/60 | 53/60 | p = 1.0 |

| Subset | Before | Round 5 | Fisher |
|---|---|---|---|
| Ultra, 8 old tasks | 22/24 | 22/24 (24/24 with reruns) | 1.0 |
| Lightning, 8 old tasks | 20/24 | 21/24 | 1.0 |
| Ultra, 2 new tasks | 6/6 | 5/6 (6/6 with the rerun) | 1.0 |
| Lightning, 2 new tasks | 6/6 | 4/6 | 0.45 |

**These pass rates are not distinguishable from the earlier rounds.** Every comparison has p ≥ 0.45. With 30 runs per
model at about 90%, a change of 1-2 passes is one run's noise. Both Ultra fails are degenerate samples of the kind
tuning 4 also had (1 in 24), and both passed on rerun. The only per-task movement worth naming is Lightning on
hard-cpp-long2 (3/3 → 1/3), and that is p = 0.4 on its own. It is a model failure on the task's traps, not a harness
effect: no round-5 mechanism fired in either failing run (below).

| Task | Ultra before → r5 | Lightning before → r5 |
|---|---|---|
| hard-c-build | 3/3 → 3/3 | 3/3 → 3/3 |
| hard-c-search | 2/3 → 3/3 | 2/3 → 2/3 |
| hard-cpp-long | 2/3 (bad sample) → 3/3 | 3/3 → 3/3 |
| hard-cpp-long2 | 3/3 → 2/3 (degenerate; rerun PASS) | **3/3 → 1/3** |
| hard-cpp-multi | 3/3 → 3/3 | 3/3 → 3/3 |
| hard-py-multi | 3/3 → 2/3 (degenerate rerun of an endpoint fail; second rerun PASS) | 3/3 → 3/3 |
| hard-py-search | 3/3 → 3/3 | 2/3 → 3/3 |
| hard-py-search2 | 3/3 → 3/3 | 3/3 → 3/3 |
| hard-rust-build | 3/3 → 3/3 | 2/3 → 3/3 |
| hard-rust-long | 3/3 → 3/3 | 2/3 → **1/3** |

Results per run (only the non-PASS ones): Ultra 2 cpp-long2 F5 (degenerate), Ultra 2 py-multi F3 (degenerate, the
counted rerun); Lightning 1 c-search F40, Lightning 1 cpp-long2 F27, Lightning 3 cpp-long2 F14, Lightning 2 rust-long
F40, Lightning 3 rust-long F40. Lightning 1 cpp-multi passed at the 40-step cap (the fix was in place).

| Base tier (regression check) | Pass | Steps | Tool errors | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| Ultra, round 4 | 8/8 | 53 | 0 | 4,442 | 371 |
| **Ultra, round 5** | **8/8** | **61** | **0** | **4,461** | **387** |
| Lightning, round 4 | 8/8 | 82 | 5 | 15,460 | 415 |
| **Lightning, round 5** | **8/8** | **84** | **4** | **18,642** | **294** |

No base-tier regression. Lightning's 4 errors are all in rust-fix: `todowrite` called with `todos` as a JSON
*string* instead of an array, 3 times (the third caught by the identical-call guard) plus once more at step 14. That
step-14 failure is what made `failed_command` fire for the first time ever (below).

## Cost: the primary metric this round

### Per run, 8 old tasks (comparable with tuning 4)

| Model, run | Steps | Edit calls (err) | Tool errors | Reasoning tok | Wall s |
|---|---|---|---|---|---|
| Ultra r4 1 / 2 / 3 | 133 / 139 / 127 | 36 (0) / 44 (3) / 40 (1) | 0 / 3 / 1 | 34,099 / 25,222 / 22,020 | 1198 / 949 / 1059 |
| **Ultra r5 1 / 2 / 3** | **133 / 102\* / 135** | **37 (1) / 31 (1) / 41 (1)** | **1 / 1 / 1** | **17,050 / 20,578 / 23,714** | **979 / 924 / 1133** |
| Lightning r4 1 / 2 / 3 | 186 / 167 / 202 | 40 (3) / 36 (0) / 54 (7) | 22 / 0 / 7 | 49,117 / 52,841 / 58,238 | 1163 / 1491 / 2000 |
| **Lightning r5 1 / 2 / 3** | **195 / 174 / 187** | **55 (3) / 45 (5) / 42 (6)** | **3 / 7 / 7** | **44,595 / 59,735 / 43,244** | **955 / 980 / 877** |

\* Ultra 2 includes the 3-step degenerate py-multi. With the 19-step second rerun it is 118.

All 10 tasks, round 5: Ultra 173 / 133 / 184 steps, 31k / 25k / 38k reasoning; Lightning 247 / 231 / 235 steps,
69k / 85k / 60k reasoning.

- **Steps:** unchanged for both models. Every round-5 run total falls inside or next to tuning 4's range.
- **Reasoning:** Ultra's fell from 27k to 20k per run on the old 8 tasks, nearly all in c-search (median 19.5k → 14.5k,
  ranges overlap). Lightning's is unchanged (53k → 49k).
- **Tool errors:** Lightning's fell from 29 to 17 on the old 8 tasks, because path errors fell from 18 to 3 (below).
  Edit errors did not fall: 14 → 17 (both models), all but 3 of round 5's on rust-long.
- **Wall time:** lower for Lightning (about 1550 s → 940 s per run). This is the endpoint (tuning 4's Lightning 3 lost
  much of its 2000 s to 110 retries), not the harness. Wall time is not a usable harness metric on this endpoint.

### Per task, medians [min-max] over 3 runs: before → round 5

"Before" is tuning 4 for the 8 old tasks and hard2-baseline for the 2 new ones. Ultra 2 py-multi is the counted
degenerate rerun; the endpoint-failed run is left out. **Bold** marks a round-5 range that does not overlap the earlier
range, which is the only spread I treat as more than noise.

| Task | Model | Steps | Edit calls | Edit err | Reasoning tok | Wall s |
|---|---|---|---|---|---|---|
| c-build | U | 12 [12-14] → 12 [7-13] | 2 → 2 | 0 → 0 | 404 → 388 | 35 → 43 |
| c-build | L | 13 [13-17] → 16 [14-16] | 2 → 2 | 0 → 0 | 663 → 1,063 | 49 → 45 |
| c-search | U | 20 [18-23] → 17 [17-20] | 1 → 1 | 0 → 0 | 19,456 [14k-27k] → 14,507 [11k-17k] | **506 [456-600] → 351 [289-401]** |
| c-search | L | 30 [22-40] → 34 [34-40] | 1 → 2 | 0 → 0 | 19,019 → 20,299 | 403 → 256 |
| cpp-long | U | 5 [2-7] → 6 [5-7] | 2 → 2 | 0 → 0 | 1,077 → 1,402 | 35 → 64 |
| cpp-long | L | 9 [8-13] → 7 [7-10] | 2 → 2 | 0 → 0 | **5,896 [4.7k-11.5k] → 3,085 [2.6k-3.2k]** | **91 [80-163] → 51 [33-57]** |
| cpp-long2 | U | **19 [16-20] → 12 [5-15]** | 3 → 3 | 0 → 0 | 4,727 → 6,181 | 138 → 175 |
| cpp-long2 | L | 16 [13-18] → 27 [14-27] | 3 [3-3] → 9 [2-12] | 0 → 0 | 9,286 → 17,351 | 306 → 188 |
| cpp-multi | U | 12 [12-21] → 17 [11-27] | 6 → 6 | 0 → 0 | 606 → 549 | 60 → 136 |
| cpp-multi | L | 22 [22-26] → 20 [19-40] | 5 → 5 | 0 → 0 | 10,176 → 10,679 | 237 → 186 |
| py-multi | U | 26 [21-26] → 24.5 [24-25] (2 runs) | 7 → 6.5 | 0 → 0 | 847 → 691 | 112 → 107 |
| py-multi | L | 26 [21-39] → 25 [23-36] | 11 → 7 | 0 → 0 | 1,861 → 2,909 | 98 → 84 |
| py-search | U | 11 [10-18] → 11 [9-11] | 1 → 1 | 0 → 0 | 853 → 747 | 40 → 51 |
| py-search | L | 21 [10-26] → 12 [10-17] | 1 → 1 | 0 → 0 | 1,419 → 2,069 | 69 → 55 |
| py-search2 | U | 27 [25-31] → 28 [26-34] | 1 → 1 | 0 → 0 | 5,221 → 7,091 | 228 → 259 |
| py-search2 | L | 30 [29-35] → 30 [25-34] | 1 → 1 | 0 → 0 | 5,454 → 7,961 | **383 [265-600] → 136 [111-166]** |
| rust-build | U | 19 [11-25] → 17 [16-18] | 5 → 5 | 0 → 0 | 1,095 → 1,172 | 88 → 72 |
| rust-build | L | 19 [17-40] → 17 [16-36] | 3 → 3 | 0 → 0 | 3,607 → 1,888 | 97 → 62 |
| rust-long | U | 27 [20-27] → 23 [21-33] | 16 [15-16] → 15 [14-16] | 1 → 1 | 893 → 863 | 171 → 218 |
| rust-long | L | 34 [27-40] → **40 [27-40]** | **16 [15-16] → 18 [17-23]** | 2 [0-3] → 5 [2-5] | 2,637 → 3,559 | 141 → 150 |

What exceeds the tuning-4 spread, and why:
- **Ultra cpp-long2, fewer steps (19 → 12):** 12 and 15, plus 7 on the rerun, against 16-20. Fewer tool calls too
  (13-16 against 17-21). Round 5 did not cause it: those runs made 3 single edits with 0 errors, exactly as before, and
  the only round-5 event was one did-you-mean (1 step). I count it as sampling until it repeats.
- **Lightning rust-long, more edit calls (16 → 18):** the opposite of what batch edits were for. Explained below.
- **Lightning cpp-long reasoning, Ultra c-search wall, Lightning cpp-long and py-search2 wall:** wall time follows the
  endpoint (hard2-baseline's Lightning runs were throttled by 6 suites at once). The cpp-long reasoning drop has no
  round-5 mechanism behind it: 2 edits, 0 errors, no reminders in every run of both rounds.

Nothing else moves outside its earlier range.

## Each change, from the transcripts

### Batch edits: never used

| | Round 5 (79 runs, both tiers) |
|---|---|
| `edit` calls | 330 |
| ... with `edits` | **0** |
| Steps with more than one `edit` call | 1 (Ultra base cpp-fix: 2 parallel single edits) |
| Malformed `edit` calls (edits as a string, both forms, neither form) | 0 |

**Neither model used `edits` once**, in 79 runs and 330 edit calls. The schema the model receives does contain it
(checked against `crates/nemo-tools/tests/snapshots/registry__builtin_definitions.snap`: `edits` is listed with its
item fields, and the description line is there). It is simply never chosen. So there were no batch failures, no
malformed batches, and the optional `oldString`/`newString` produced no call with neither form. The one relevant
risk sign is in the base tier: Lightning sent `todowrite`'s `todos` array as a JSON-encoded string 4 times in one run.
If it ever does use `edits`, that is the form to expect.

**rust-long, the case it was built for:**

| | Tuning 4 | Round 5 |
|---|---|---|
| Ultra steps | 20 / 27 / 27 (median 27) | 33 / 23 / 21 (median 23) |
| Ultra edit calls (in steps) | 15 / 16 / 16 (15 / 16 / 16) | 14 / 16 / 15 (14 / 16 / 15) |
| Lightning steps | 34 / 27 / 40 (median 34) | 27 / 40 / 40 (median 40) |
| Lightning edit calls (in steps) | 16 / 15 / 16 (16 / 15 / 16) | 17 / 23 / 18 (17 / 23 / 18) |
| Lightning first `cargo test` | step 25 / 25 / 33 | step 25 / 28 / 39 |
| Lightning pass | 2/3 | 1/3 |

Still one edit per step, one arm per edit, in every run. Lightning 2 and 3 ran out of steps again: Lightning 2 left
the file with an unbalanced `}` (its repair edit at step 39 missed), and Lightning 3 compiled first at step 39 and left non-exhaustive
matches. Their extra edit calls are failed edits (5 each), described in the next section.

### Multiple-match distinguishing line: helped where it was shown

| | Tuning 4 (24 hard runs) | Round 5 (30 hard runs) |
|---|---|---|
| Errors | 7 | **5**, all rust-long, one each in Ultra 1, Ultra 2, Lightning 1, 2, 3 (Ultra 3 never hit one) |
| Error showed the distinguishing line | — | 5 of 5 |
| Next edit succeeded | 5 of 7 | **5 of 5** |
| ... by including the shown line | — | 2 (Ultra 1, Ultra 2) |
| ... via `replaceAll` | 1 of 5 | 1 (Lightning 2) |
| ... with other extra context | — | 2 (Lightning 1, Lightning 3) |
| Longest streak | 3 (Ultra 2) | **1** |

Ultra used the line it was shown both times, and the `symbol`/`ascii_symbol` streak that cost Ultra 2 three errors in
tuning 4 did not recur. Lightning never used the shown line.

**What it does not fix:** what Lightning does after the first ambiguous arm. In Lightning 2 the next edit used
`replaceAll` (correct: both arms get `"nmi"`), and the model then sent the same edit twice more. Both got "newString is
already in the file, so this edit may already be applied", and step 18 missed again with a stale guess. In Lightning 3
the next edit applied, and then 4 edits at steps 10-22 used an `oldString` it invented (`Unit::Mile => "mi",` followed
by `Unit::Millimeter => "mm",`, which never appear next to each other), with `sed`/`xxd` probes in between. These
`Could not find oldString` errors, 8 across the two runs, are where the extra steps went. They are not multiple-match
errors, and nothing in round 5 targets them.

### Did you mean: rare, right when it fired

| | Round 5 hard tier |
|---|---|
| Firings | 2 |
| Next call used the suggested path | 1 (Ultra 1 cpp-long2: a mangled `…wd191sq6v61yqjfrgwdm…` read, then the suggested path, read OK) |
| Next call did not | 1 (Lightning 3 py-search2: it ran `glob **/validity.py` instead, then read the right file) |
| Wrong suggestions | 0 |
| Path errors with no suggestion | 3, all correct to leave alone: `list` on a mangled temp-dir root (no trailing component exists), `shurcharges/registry.py` (a misspelled directory), and a guessed `boxoffice/prices.py` that does not exist |

Path errors fell from 18 on the hard tier in tuning 4 (Lightning 1 c-search had 9) to 5 here, 3 of them Lightning's.
The suggestion fired only twice, so it does not explain the drop: the mangling itself was rarer this round. The
tuning-4 py-search doom-guard failure did not recur. I cannot say from this sample whether the suggestion would have
saved those runs.

### T13-001: 2 empty turns, both correctly failed

| Run | Steps | Reminders | Reasoning | End |
|---|---|---|---|---|
| Ultra 2 hard-cpp-long2 | 5 | step 3 `empty_answer`, step 4 `degenerate` | steps 3-5 gibberish (`" excess艺术H free H ions matter 経Sp …"`), no text | `failed`, exit 1 |
| Ultra 2 hard-py-multi (rerun) | 3 | step 1 `degenerate`, step 2 `empty_answer` | 3.3k chars of gibberish from step 1, no text | `failed`, exit 1 |

Both are the reasoning-only degeneration seen once in tuning 4, which ended there as `completed`. Both now end `failed`
with exit 1, after one `degenerate` and one `empty_answer` reminder each. Neither reminder brought the model back (it
stayed degenerate), so the fix changes the reported outcome, not the result. **Both decisions were right.** No other
turn in 79 ended this way; every other turn ended `completed` or `max_steps`, apart from the one transport error.

### Earlier reminders

| Kind | Round 5 hard tier (30 runs) | Base tier |
|---|---|---|
| `verify_edits` | 15 | 0 |
| `repeated_error` | 1 (Lightning 1 c-search, step 22: 3rd identical linker error; it kept going) | 0 |
| `failed_command` | 0 | **1** |
| `degenerate`, `empty_answer` | 2 each (the T13-001 runs) | 0 |

**`failed_command` fired for the first time**, in Lightning base rust-fix at step 15. The tests already passed, and the
last tool failure was the malformed `todowrite` at step 14. The reminder said "The last command failed: todowrite The
arguments provided …"; the model repeated its summary, and the turn ended `completed` one step later. This is as
designed (any failed tool call arms it), and it cost one step. But "command" is misleading after a bookkeeping tool.
Excluding `todowrite` from `last_failure` would be the cheap fix. I did not file it as a bug because the behaviour
matches the round-4 spec.

## Failure modes this round

| Failure | Runs | New? |
|---|---|---|
| Lightning rust-long: one arm per step, stale or invented `oldString` after the first ambiguous arm, late first compile, `max_steps` | Lightning 2, 3 | Known (tuning 4 Lightning 3). Batch edits were the intended fix and were not used. |
| Lightning c-search: scratch-program loop in `/tmp` (12 failed debug builds, first edit at step 32), ran out at step 40 with `isdigit` undeclared | Lightning 1 | Known (tuning 4 Lightning 1, baseline). |
| Lightning cpp-long2: decoy taken and sites missed. It fixed ShipmentV2, then "fixed" the correct Pallet, Container and Drum blocks by swapping both encode and decode (their round trip still passes), swapped ToteV2's wire order, and missed ParcelV2 and CrateV2. 4 hidden checks failed. | Lightning 1 | **New: the first time any run fell for the ToteV2 decoy.** |
| Lightning cpp-long2: missed site. It fixed ShipmentV2 and CrateV2, never looked at ParcelV2, and stopped at step 14. | Lightning 3 | **New: the first missed site.** |
| Ultra reasoning-only degeneration | Ultra 2 (×2) | Known (tuning 4, 1 in 24); now reported as `failed`. |
| Lightning rust-build: `geo` / `geo-core` fix/unfix oscillation (steps 12-31) | Lightning 3 | Known (tuning 4 Lightning 3). It recovered with `geo-core = { path = "../geo" }` and passed at step 36. |

The hard2 tasks were 3/3 for Lightning before round 5 and 1/3 now. Neither failing run had a multiple-match error, a
did-you-mean or a reminder (one `verify_edits` in Lightning 1). Batch edits were not used. Nothing in round 5 touched
these runs, so I read them as the task's traps finally firing on a 3-run sample, not as a regression.

## Verdict

**No effect on outcomes, and nothing hurt.** Pass rates are 28/30 and 25/30 against 28/30 and 26/30 (p = 1.0 each).
Steps and reasoning per run are unchanged. Per change:

- **Batch edits: no effect, because they were never used** (0 of 330 edit calls). The description line and the schema
  did not change behaviour, for either model. Harmless; keep the code. But the rust-long problem it targets is
  untouched: still 15-23 single-arm edits in as many steps.
- **Distinguishing line: helped, in mechanism.** 5 of 5 next edits applied, with no streaks (tuning 4: 5 of 7, a
  streak of 3), and Ultra used the shown line both times. Keep it.
- **Did you mean: correct but rare.** 2 firings, 1 used, 0 wrong. Keep it.
- **T13-001: correct.** 2 of 2 reasoning-only degenerations ended `failed`; no false failures. Keep it.
- **Bash markers:** not measurable under `--auto`.

**Nothing to revert.**

## Can this suite still tell harness changes apart?

**Not by pass rate, for either model.** Ultra is at 28-30 of 30, and both of its fails this round were endpoint-side
degeneration that passed on rerun. Lightning is at 25-26 of 30. A true change of 3 passes would give p ≈ 0.5 here, so
detecting a real 10-point effect would take about 150 runs per arm. The two hardened tasks did not change that: Ultra
solved them 6 of 6 times (counting the rerun), and Lightning's 2 new fails are 2 samples.

**By cost, only per mechanism, and only for large effects.** Run totals of steps and reasoning have a spread of about
±10% between runs of the same binary (Ultra 127-139 steps, Lightning 167-202 in tuning 4). A change has to move a total
by 20% or more to show in 3 runs. Wall time follows the endpoint and is useless. What did work this round, and in
tuning 4, is counting the mechanism directly in the transcripts: errors of the targeted kind, what the next call did,
and how often a feature was used. That is how the 0 batch calls and the 5/5 multiple-match recoveries showed up when
pass counts said nothing.

**What I would use next:**
1. **Targeted micro-tasks with a mechanism metric, not a pass rate.** For batch edits: a task with 10+ independent
   arms in one file and a 15-step cap, scored on edit calls per changed arm and steps to the first compile.
   rust-long is the right shape but gives only one sample per run.
2. **Paired A/B on the same task and seed slot**, the old binary against the new one, interleaved in one wave so both
   see the same endpoint. Report the per-task difference of medians, not totals across rounds measured days apart.
3. **For batch edits specifically:** before re-measuring, change what the model sees. For example, make the
   multiple-match or the 5th-edit `verify_edits` note say "put the remaining arms in one `edits` call". Or move the
   batch line from the end of a long description to its first sentence. Then measure the use rate on rust-long
   ×5 per model: a use rate is countable with few runs, a pass rate is not.
4. **Keep hard-cpp-long2.** It is the first hard task to catch Lightning on its traps (decoy and missed site). Give
   it 5+ Lightning runs so a 3/3 → 1/3 can be told from noise.
