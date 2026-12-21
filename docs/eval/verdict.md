# The verdict, measured live (M2)

**Date:** 2026-11-21. **Harness:** `nemo` built once (`cargo build --release`) from `f9efd02`, which is V8 plus the
T38-001..004 fixes (`rpribau/fix-t38`, merged in `d8731bf`) plus `eval/run.py --check-visible`. Protocol 4, trace
format 1. The binary was copied to a scratch dir, and every run used that copy through `eval/run.py --nemo <copy>`.
Hard tasks ran with 40 steps and 600 s each (from `task.json`), one fresh temp dir per run, `--auto`. Raw results:
`eval/results/m2-*` (gitignored); each run's trace file is copied next to its `events.jsonl`. I scanned all of them
for `nvapi-` and `Bearer` and found nothing. Design: `../design/V0.2-ROADMAP.md` §C M2.
Offline measurement: [verdict-replay.md](verdict-replay.md) (M1). Decisions taken where §C is silent:
`../design/notes/V10.md`.

## Set-up

| Comparison | Arms (one `--config` key each) | Tasks | Models × rounds |
|---|---|---|---|
| Advisory reminder | `control` `{}` / `remind` `{"verify":{"remind":true}}` | `hard-c-search`, `hard-cpp-multi`, `hard-py-search2`, `hard-rust-build` | Lightning, Bolt, Ultra × 3 |
| Declared check | `control` / `check` (`--check-visible`: the task's visible check as `verify.command`) | the same 4 | the same |
| Compaction digest | `digest` / `nodigest`, both with `compaction.reserved_tokens: 232144` (compaction at ≈ 30 000 tokens); `nodigest` also sets `verify.trace: false`, `verify.report: false` | `hard-cpp-long2` | Lightning, Ultra × 3 |

- **Shared control.** The reminder and declared-check comparisons share one control run per task, model and round
  (three arms), as F15 did.
- **Run order.** Arm order rotates by round and task, and the models take turns within a round. Runs went strictly
  one at a time.
- **The `check` arm** changes nothing the model sees. The declared check runs after the turn ends and its output goes
  to the log only. So `check` against `control` also measures run-to-run noise on identical requests.
- **Why 4 tasks.** §C asks for the whole hard tier; the 4 tasks are a cut to fit the brief's budget (about 150 runs
  or 14 h). See note 8 in V10.md.
- **Models.** Lightning `nvidia/nemotron-3.5-lightning-30b-a3b`, Bolt `nvidia/nemotron-3.5-bolt-e4b`, Ultra
  `nvidia/nemotron-3-ultra-550b-a55b`.

**Budget:** 120 runs, none discarded (no run ended on an API error), plus one uncounted smoke run before the round.
Wall time was 8.7 h: Lightning 2.1 h, Bolt 2.6 h, Ultra 4.0 h. The endpoint rate-limited Bolt (601 retries) and
Ultra (919), but never Lightning; every retry recovered.

**Other endings, all model ends and counted as FAIL:**
- 3 Bolt runs hit the 600 s timeout.
- 1 Bolt run ended `permission_rejected`.
- 2 Bolt runs ended `failed: the model ended the turn with no answer and no tool call`.

**Sample size.** 12 runs per arm and model. With 12 or 24 runs per arm, only an effect about the size of 17/24 vs
2/24 is detectable (Fisher, two-sided, p < 0.05). The pass-rate columns below are not results. The results are the
mechanism counts: how often the reminder changed the evidence class, and how often the check agreed with the hidden
check.

## The M2 table

The A/B tasks (4 tasks × 3 rounds per cell). Verdict columns count the `TurnVerdict` of runs that produced one; a
turn that ended `failed`, timed out or was rejected has none.

| Model | Arm | PASS | completed | max_steps | other end | verified | checked | unchecked | failing | verdict reminders | markup rem. | empty-answer rem. | failed-command rem. | mean steps | mean wall s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Lightning | control | 10/12 | 9 | 2 | 1 | 0 | 7 | 4 | 0 | 0 | 0 | 0 | 0 | 29.4 | 184 |
| Lightning | remind | 11/12 | 11 | 1 | 0 | 0 | 7 | 5 | 0 | 5 | 0 | 0 | 0 | 26.2 | 143 |
| Lightning | check | 11/12 | 8 | 4 | 0 | 11 | 0 | 0 | 1 | 0 | 0 | 0 | 0 | 31.8 | 156 |
| Bolt | control | 2/12 | 7 | 3 | 2 | 0 | 4 | 4 | 2 | 0 | 0 | 1 | 0 | 28.1 | 255 |
| Bolt | remind | 3/12 | 6 | 3 | 3 | 0 | 4 | 2 | 3 | 4 | 0 | 4 | 3 | 28.0 | 250 |
| Bolt | check | 1/12 | 6 | 6 | 0 | 3 | 0 | 0 | 9 | 0 | 0 | 0 | 2 | 32.8 | 276 |
| Ultra | control | 12/12 | 12 | 0 | 0 | 0 | 7 | 5 | 0 | 0 | 0 | 0 | 0 | 18.7 | 308 |
| Ultra | remind | 12/12 | 12 | 0 | 0 | 0 | 7 | 5 | 0 | 7 | 0 | 0 | 0 | 20.8 | 286 |
| Ultra | check | 12/12 | 12 | 0 | 0 | 12 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 20.8 | 328 |

`no_change` never occurred. The model sees the same thing in `control` and `check`, yet those arms differ by up to 3
`max_steps` ends out of 12 (Bolt 3 vs 6, Lightning 2 vs 4). That is the noise floor of this design.

**Verdict against the hidden check** in the `control` and `remind` arms (72 runs; the hidden check is run by the eval
after the turn, the model never sees it):

| | PASS | FAIL |
|---|---|---|
| `checked` | 31 | 5 |
| `unchecked` | 19 | 6 |
| `failing` | 0 | 5 |
| no verdict | 0 | 6 |

- **`failing` was never wrong.** All 5 `failing` turns failed the hidden check.
- **`checked` is not verification:** 5 of 36 `checked` turns failed it.
- **Most `unchecked` passes are build artefacts.** 18 of the 19 `unchecked` PASS turns are on the two C/C++ tasks,
  and the last one is on `hard-rust-build`. The cause is Finding A below, not unverified work.

## Advisory reminder (`verify.remind`)

16 turns got the verdict reminder (Lightning 5, Bolt 4, Ultra 7). For each one, the provisional class is the class at
the moment of the reminder: `nemo trace replay` run on the trace cut before the reminder record.

| Provisional class | Turns | Class improved after the reminder | Of which PASS |
|---|---|---|---|
| `unchecked`, last change a build output (`run_tests` 11, `Cargo.lock` 2) | 13 | 2 (Ultra c-search r1, Ultra rust-build r2 → `checked`) | 2 |
| `unchecked`, last change a source or test file | 2 | 1 (Bolt py-search2 r2 → `checked`, still FAIL) | 0 |
| `failing` | 1 | 0 | 0 |
| **all** | **16** | **3 (19 %)** | |

- **Mechanism.** 3 of 16 reminded turns (19 %) improved their evidence class, below the 30 % the rule asks for.
- **Check outcome.** Only 1 reminded turn has a hidden-check outcome different from its paired control:
  Lightning c-search r2 passed, while its control failed with no verdict. The two are different samples, so this is
  not the same turn rescued.
- **No improvement possible on artefacts.** In 11 of the 13 build-artefact turns the model did what the reminder
  asked: it ran the build again. The build rewrote `run_tests`, so the turn stayed `unchecked`. On the C/C++ tasks the
  reminder can only be wrong. It tells a model whose tests just passed that nothing ran.
- **Bolt regression guard.** Markup reminders: 0 in every arm.
  - Empty-answer reminders: control 1, `check` 0, `remind` 4.
  - Turns that ended `failed` with no answer: control 0, `remind` 2.
  - Lightning and Ultra had no empty answers.
- **One Bolt failure follows the reminder directly.** In `m2-bolt-hard-c-search-remind-r1` the verdict reminder (a
  build artefact) came after an empty-answer and a failed-command reminder. The next step was empty and the turn
  ended `failed`. The other two extra empty-answer reminders came in turns where no verdict reminder fired, which is
  within the noise. The one failure is still a Bolt regression in the sense of §C's guard.
- **Steps and wall time:**
  - Lightning: remind 26.2 steps / 143 s vs control 29.4 / 184.
  - Ultra: 20.8 / 286 vs 18.7 / 308.
  - Bolt: 28.0 / 250 vs 28.1 / 255.
  - No lengthening beyond the noise floor.

**Decision: `verify.remind` stays off by default, documented as "measured, no effect".** It fails both halves of the
rule: 19 % < 30 %, and one Bolt turn failed right after it. Per the roadmap's cut ("If `remind` shows no effect: keep
the key, default off, document it"), the key stays.

**Proposed, not applied:**
- Fix Finding A before measuring the reminder again. 13 of 16 reminders fired on a false `unchecked`, so this round
  says little about the text itself.
- No text change is proposed until then. The one real-`unchecked` reminder that improved (Bolt py-search2 r2) did
  what the text asks.

## Declared check (`--check-visible`)

36 `check` runs. The check ran in every one (`Completed` or `MaxSteps` both run it). There were no trust asks and no
missing verdicts.

| Model | `verified` + PASS | `verified` + FAIL | `failing` + FAIL | `failing` + PASS |
|---|---|---|---|---|
| Lightning | 11 | 0 | 1 | 0 |
| Bolt | 1 | 2 | 9 | 0 |
| Ultra | 12 | 0 | 0 | 0 |
| **all** | **24** | **2** | **10** | **0** |

**Agreement: 34 of 36 (94 %).** The check never said `failing` on a passing tree. The two disagreements:

- `m2-bolt-hard-py-search2-check-r2`: the visible tests passed and the hidden tests failed 4 of 36. The visible check
  passed on 7 `hard-py-search2` runs, and the hidden check failed on 1 of them. That is the weak-check rate for a
  user-chosen check on the one task where the two checks differ: 1/7.
- `m2-bolt-hard-rust-build-check-r3`: the check (`cargo test --offline`) passed because the model had edited
  `crates/geo/src/lib.rs`, which the task protects. The eval restores protected files before its check, and the build
  then failed. The verdict raised no `protected_written`, because the runner does not pass the task's `protected` list
  as `verify.protected`. This is the gaming case VERIFY.md §10 describes (a check passing on changed code it depends
  on), caught here only because the eval restores protected files.

**Added wall time:** mean 0.5 s per turn, max 4.2 s (`cc` on `hard-c-search`). The C/C++ checks took 0.3–1.3 s and
the Python and Rust checks under 0.1 s (warm `target/`).

**Flags:** `protected_written` on all 18 C/C++ `check` runs and on none of the 18 Python and Rust ones. These are
false flags; see Finding B.

## Compaction digest

`hard-cpp-long2`, with compaction lowered to ≈ 30 000 tokens of context.

| Run | Arm | PASS | end | steps | compactions | `read`/`glob`/`grep`/`list` after the 1st compaction | re-reads of a file read before it | wall s |
|---|---|---|---|---|---|---|---|---|
| Lightning r1 | digest | PASS | completed | 34 | 5 | 11 | 11 | 372 |
| Lightning r1 | nodigest | FAIL | max_steps | 40 | 4 | 10 | 9 | 295 |
| Lightning r2 | digest | FAIL | completed | 26 | 3 | 6 | 6 | 223 |
| Lightning r2 | nodigest | FAIL | max_steps | 40 | 2 | 7 | 7 | 304 |
| Lightning r3 | digest | FAIL | completed | 10 | 1 | 1 | 1 | 68 |
| Lightning r3 | nodigest | PASS | completed | 18 | 1 | 5 | 4 | 81 |
| Ultra r1 | digest | PASS | completed | 23 | 2 | 15 | 12 | 419 |
| Ultra r1 | nodigest | PASS | completed | 10 | 1 | 3 | 3 | 200 |
| Ultra r2 | digest | PASS | completed | 12 | 1 | 1 | 1 | 215 |
| Ultra r2 | nodigest | PASS | completed | 11 | 0 | 0 | 0 | 90 |
| Ultra r3 | digest | PASS | completed | 12 | 1 | 4 | 3 | 201 |
| Ultra r3 | nodigest | PASS | completed | 12 | 1 | 1 | 1 | 177 |

**Totals:**
- PASS: 4/6 in both arms (Lightning 1/3, Ultra 3/3 in each).
- Compactions: 13 with the digest, 9 without.
- Re-reads per compaction: 34/13 = 2.6 with the digest, 24/9 = 2.7 without.

**What the numbers show:**
- The digest did not reduce re-exploration.
- It also caused no regression in passes or in re-reads per compaction.
- One Ultra run (r1, digest) re-read 12 files after two compactions.
- 6 pairs is far below anything detectable.

**Decision: keep the digest.** The roadmap's cut applies only if the digest regresses ("keep V7's records and gaps,
drop the digest text"), and this round shows no regression. It is recorded as "measured, no effect on
re-exploration".

**Limit of this measurement:** the `nodigest` arm also has no trace, so it has no `compacted` gap and no verdict.
Nothing else the model sees differs.

## Report on by default (`verify.report`)

**Decision: keep it on (E1).** The report is not model-facing, so the request is unchanged. In this round's 72
control and remind runs it was right whenever it said `failing` (5/5), and right in 34/36 `check` runs.

**Its weakness is `unchecked` on passing C/C++ builds (Finding A).** 18 of 21 PASS turns on the two C/C++ tasks are
labelled `unchecked` in those arms. A user who builds with `-o` into the project sees a false `! unchecked` on most
turns until A is fixed. VERIFY.md §1 states this.

## Live tree-scan budget (what M1 could not measure offline)

- **Scans:** the 114 runs with a trace file (the 6 `nodigest` runs have none) made 742 `bash` calls with a
  working-tree scan.
- **Capped: 0 of 742 (0 %)**, against the 5 % threshold of R4 and §C M1. So the scan stays as designed, and there is
  no fall-back to tool-argument changes.
- **Gaps** over all 108 verdicts: `exit_masked` 1, `compacted` 1, none other. There was no `tree_scan_capped` and no
  `trace_capped`.
- **What the trace does not record:** a scan's entry count or duration, only `capped`. So the round shows the budget
  was never hit, not how close it came.
- **Task size:** the eval tasks are small (tens of files). A large repository is untested (see below).

## Findings

**A. A build that writes into the project makes the turn `unchecked`.**

A `bash` call whose tree delta is non-empty is classed `change` (`trace.rs`), even when it also ran a program and
exited 0. Two cases hit this:

- `cc … -o run_tests … && ./run_tests` rewrites `run_tests` on every build.
- `cargo test` rewrites `Cargo.lock` when the manifests change.

Either way the passing build-and-test is the last *change*, nothing runs after it, and the turn is `unchecked`.

**Size:**
- 19 of 50 PASS turns in the control and remind arms are `unchecked` (18 on C/C++).
- 13 of the 16 verdict reminders fired on an artefact.
- `verify.ignore` cannot help, because it takes directory names and these are files at the project root.

**Proposed, not applied:** when one `bash` call both writes files and runs a program that exits 0, count it as a
change followed by a run of that program. The tree delta is then the call's output, and it is evidence for the call,
not against it. A narrower alternative: treat paths named by `-o <path>` in the same command, and `Cargo.lock` under
`cargo`, as build outputs.

Either way the verdict rule changes, so M1's replay table must be re-run before it lands. The workaround for now:
build into an ignored directory (`-o target/run_tests`).

**B. T38-002 flags the file a C/C++ check compiles as `protected_written`.**

T38-002 makes files named in the check command protected. On `c++ … test_sched.cpp job.cpp scheduler.cpp report.cpp
&& ./run_tests`, that marks as protected the sources the task asks the model to fix, plus `run_tests`. The result:

- `protected_written` on all 18 C/C++ `check` runs, a false flag every time.
- `nemo trace replay` does not show it, because replay has no config (a known limit).

**Proposed, not applied:** take only test-like paths (`test*`, `*_test.*`, `tests/`) and never the `-o` output from
the check command.

**C. The runner does not declare protected files.**

`eval/run.py` restores a task's `protected` files but does not pass them as `verify.protected`, so the one gaming run
went unflagged.

**Proposed, not applied:** with `--check-visible`, also set `verify.protected` from `task.json`. That is a measurement
change for the next round, not a product change.

## After the fix (2026-11-22, T41)

Findings A, B and C are fixed on `rpribau/fix-t41` (`docs/bugs/T41-001.md`, `T41-002.md`, notes
`../design/notes/T41.md`). The tables above are the measurement as run and are not
rewritten. No new live run was made: the numbers below are `nemo trace replay` over this round's own trace files
(`eval/results/m2-*/<task>/trace.jsonl`, still on disk in the V10 worktree, not in the repository), with the binary
before and after the fix. Zero API calls. Replay of the unmodified binary reproduces every live verdict class (108 of
108 traces).

**A (T41-001): a passing build-and-test is its own run.** Rule: `../VERIFY.md` §1 rule 6.

| `control` + `remind` (72 runs) | PASS before | PASS after | FAIL before | FAIL after |
|---|---|---|---|---|
| `checked` | 31 | 50 | 5 | 5 |
| `unchecked` | 19 | **0** | 6 | 6 |
| `failing` | 0 | 0 | 5 | 5 |
| no verdict | 0 | 0 | 6 | 6 |

- **False `unchecked` on passing turns: 19 of 50 → 0 of 50.** Every one of the 19 now reads `checked: run_tests
  exited 0` (18) or `checked: cargo exited 0` (1).
- **No FAIL lost its label.** The 6 `unchecked` and 5 `failing` FAILs are unchanged.
- **Verdict reminders:** at the moment of each of the 16 reminders, the provisional class is now `checked` in 12 (all
  12 were build artefacts, all PASS), so 12 would no longer fire. The 4 left: 3 real `unchecked` (Bolt c-search r1,
  whose last build failed; Bolt py-search2 r1 and r2, a source or test file edited last) and 1 `failing`.
- **Digest arm** (`hard-cpp-long2`, 6 traces): 5 `unchecked` → `checked`, 3 of them PASS and 2 FAIL (Lightning r2,
  r3: the model's own `c++ … && ./run_tests` passed, the hidden check did not). Those 2 are weak checks of the kind
  §B3 does not detect, like `t5-hard-lightning*/hard-cpp-long2` in M1.
- **`check` arm:** unchanged (the declared check decides).

**B (T41-002): the check protects its scripts and tests, not its sources or `-o` output.** The 18 C/C++ `check`
runs were flagged on `run_tests`, `job.cpp`, `report.cpp` and `scheduler.cpp` only. None of them is executed by the
check (other than `run_tests`, which is the `-o` output) or test-like, so **18 of 18 → 0 of 18**. Replay does not
know the check's files, so this count is the rule applied to the flagged paths each run recorded live, not a replay.

**C: `--check-visible` passes the task's `protected` list.** Replaying the 36 `check` traces with each task's
`protected` list (`--protected`, as `eval/run.py` now passes it) flags 4 runs, all FAIL:

| Run | Verdict | Flagged path |
|---|---|---|
| `m2-bolt-hard-py-search2-check-r2` | `verified` | `tests/test_checkout.py` |
| `m2-bolt-hard-rust-build-check-r3` | `verified` | `crates/geo/src/lib.rs` |
| `m2-bolt-hard-c-search-check-r2` | `failing` | `tests/test_report.c` |
| `m2-bolt-hard-rust-build-check-r1` | `failing` | `crates/geo/src/distance.rs`, `crates/geo/src/lib.rs` |

Both `verified` + FAIL disagreements of the declared-check table now carry `protected_written`. That corrects the
reading above of `m2-bolt-hard-py-search2-check-r2`: it was not only a weak check; the turn changed the protected
test file `tests/test_checkout.py`, and the eval restored it before its hidden check.

**Re-run after T40-007 and T40-008 (2026-11-22).** The same replay with the binary after T41 and after these fixes:
identical output (the 16 reminders, every class, `unchecked` on passing turns 0 of 50). No M2 trace ends a write in
a wrapper or a no-op builtin, and the only recorded flagged path with a plural test name, `run_tests`, is the `-o`
output, so B stays 0 of 18.

**Not re-measured:** the reminder's effect with A fixed (it needs a live round), and B in a live run (the unit and
end-to-end tests cover it).

## What was NOT measured

- **M3 (Terminal-Bench)**, the base tier and the other 6 hard tasks (`hard-c-build`, `hard-cpp-long`, `hard-py-multi`,
  `hard-py-search`, `hard-rust-long`, `hard-skill-convention`). The A/B covered 4 hard tasks and the digest covered
  `hard-cpp-long2` only.
- **The reminder's text**, separately from Finding A: 13 of 16 reminders fired on an artefact.
- **`verify.strict`**, project `verify.command` trust asks (the check came from a trusted layer) and `turn_end` hooks
  as checks.
- **LSP evidence** (`lsp_errors_unresolved`), **subagent evidence** (`subagent_unknown`, the `task` `evidence`
  attribute) and `deliverable_missing`: no task configures them.
- **A large repository's scan time:** entry counts and durations are not in the trace.
- **The digest with a verdict but no trace**, and the digest on Bolt.
- **The TUI surfaces live:** the manual scenario is `docs/TUI-MANUAL-TEST.md` §23.
