# M1: offline verdict replay (go / no-go)

**Go: every M1 threshold of `../design/V0.2-ROADMAP.md` §C holds; the stop rule does not
apply.** One qualification a reader must weigh: 4 of the 11 benchmark FAILs counted for the first threshold are
`no_change` only because an event stream cannot see files written by interpreter code; without them the count is 7 of
19, still at or above 6 (§"What the numbers rest on").

**Date:** 2026-11-21. **Harness:** `nemo` built from the V4 branch on `cf4e40d` (V1, V2, V3 merged), `cargo build`.
**Cost:** zero API calls: only stored transcripts are read. **Command:**

```sh
python3 eval/verdict_replay.py --rows bench/results/tb21-seq bench/results/tb21-seq-retry eval/results
```

run against the untracked result directories of the main checkout (`bench/results/`, `eval/results/`; read only). It
replays every `events.jsonl` with `nemo trace replay --json` (56 benchmark streams, Harbor's copies under `harbor/`
skipped, the retry's `dna-insert` replacing the first run's: 55 tasks; 483 eval streams, `_archive/` included) and
joins the verdict with the ground truth: `result.txt` `result=`/`end=` for the benchmark, `results.json`
`status`/`end`/`tool_calls` for the eval runs. Each eval task's `protected` list from today's
`eval/tasks/<id>/task.json` is passed as `--protected`, its work dir (found in the stream's absolute paths) as
`--root`; the benchmark gets `--root /app` and no protected list (D5 of the audit: protected files come only from
configuration, and Terminal-Bench declares none). The script exited 0.

## Re-run after T41 (2026-11-22)

T41-001 changed the verdict rule (a passing `bash` change whose command ends in a run is its own run). The replay
above was re-run with the same command and data, with `nemo` built before (`57a68f8`) and after the fix on
`rpribau/fix-t41`. **The output is identical, byte for byte:** every threshold holds with the same counts (benchmark
FAILs flagged 11 of 19, benchmark PASSes `failing` 0 of 11, eval FAILs 23 of 26, eval PASSes `failing` 1 of 356), and
no row changes class. Why: an event stream has no tree delta, so a call is a change only through a shell write
(redirection, `tee`, `sed -i`, `cp`/`mv`), and in these streams no such call also ended in a run of a program with
exit 0 as the last change of a turn. The `-o run_tests` and `Cargo.lock` shapes T41 fixes are visible only in trace
files; their before/after is in [verdict.md](verdict.md) "After the fix" (false `unchecked` on passing turns 19 of
50 → 0 of 50). The false `unchecked` rate on passing turns here stays 1 of 367 (password-recovery, a real
`unchecked`: the deliverable was written last by `echo … >`). T41-002 does not show in replay (it reads no config). Re-run again after T40-007 (no-op tails, wrappers) and
T40-008 (plural test names) with the binary after T41 and after the fix: identical output, every M1 threshold met
with the same counts.

## The M1 table

| Metric | Threshold | Measured | Met |
|---|---|---|---|
| Benchmark `completed` FAILs labelled unchecked, failing or no_change, or flagged protected_written | >= 6 | 11 of 19 | yes |
| Benchmark `completed` PASSes labelled failing | 0 | 0 of 11 | yes |
| Eval `completed` FAILs with >= 1 tool call labelled unchecked, failing or no_change | >= 20 | 23 of 26 | yes |
| Eval `completed` PASSes labelled failing | <= 2 | 1 of 356 | yes |
| Verdicts with no gap on the trace-file path | 100 % | not measured here: `cargo test -p nemo-core --test replay` | – |

The last row is a property of the trace-file path, which no stored transcript has (they predate the trace): it is
asserted by `crates/nemo-core/tests/replay.rs::a_ten_turn_session_has_no_gaps_and_replays_to_its_live_verdicts` (10
turns, `checked` / `unchecked` / `no_change`, no gap, the file's replay equal to the live verdicts), which passes.
The second stop condition of §C (tree scan over budget on more than 5 % of calls) cannot be measured offline: the
stored streams have no tree delta. It needs a live run.

## Evidence classes of the `completed` turns

| Dataset | Outcome | Turns | no_change | unchecked | failing | checked | verified | protected_written |
|---|---|---|---|---|---|---|---|---|
| bench | FAIL | 19 | 4 | 6 | 1 | 8 | 0 | 0 |
| bench | PASS | 11 | 2 | 1 | 0 | 8 | 0 | 0 |
| eval | FAIL | 55 | 32 | 1 | 19 | 3 | 0 | 2 |
| eval | PASS | 356 | 0 | 0 | 1 | 355 | 0 | 1 |
| all | FAIL | 74 | 36 | 7 | 20 | 11 | 0 | 2 |
| all | PASS | 367 | 2 | 1 | 1 | 363 | 0 | 1 |

Every replayed verdict carries `tree_unobserved` (it comes from an event stream); it is left out of the tables below.
Other gaps: `exit_masked` on 2 benchmark FAILs (build-pmars, query-optimize) and 1 eval PASS.

## What the numbers rest on

**The replay cannot see interpreter writes.** An event stream has no working-tree delta, so a `bash` call is a change
only when its command writes a file by shell syntax (redirection, `tee`, `sed -i`, `cp`, `mv`; heredoc bodies
skipped). Files written by `python3 << EOF … open(…).write(…)` are invisible. That is exactly the audit's R2 list:
pytorch-model-recovery, raman-fitting, regex-chess and sqlite-db-truncate (FAIL) and log-summary-date-ranges,
multi-source-data-merger (PASS) replay as `no_change`. Live, the tree scan of §B2 sees those files and the class
would be `checked` or `unchecked`. So:

- Threshold 1 counts the four FAILs as caught by accident. Without them: **7 of 19** (chess-best-move,
  constraints-scheduling, financial-document-processor, gcode-to-text, sanitize-git-repo, sqlite-with-gcov
  `unchecked`; torch-pipeline-parallelism `failing`, python3 exit 127). The threshold (≥ 6) still holds.
- The two PASSes are labelled `no_change`, which is false, but not `failing`; threshold 2 is unaffected.

**Against the hand measurement of the audit (R1, R3).**

| Audit | Replay | Why |
|---|---|---|
| Benchmark 8 of 19 | 11 of 19 (7 without the blind four) | Caught by both: chess-best-move, gcode-to-text, sanitize-git-repo, sqlite-with-gcov, constraints-scheduling, financial-document-processor. Audit only: **build-pmars** (its exit 127 is `ls … && file …` at step 46, `file` missing; both are on `LOOK_ONLY`, so the last run is `pmars … \| tail -n 1` at step 45, exit masked: `checked` with `exit_masked`, as §B1 says a masked exit is a gap, not a class) and **custom-memory-heap-crash** (caught by the audit through a hand-made protected list; the replay passes no benchmark protected list). Replay only: torch-pipeline-parallelism (`failing`) and the blind four. |
| Benchmark PASS: 0 `failing`, 1 `unchecked` (password-recovery) | 0 `failing`, 1 `unchecked` (password-recovery), 2 `no_change` (blind) | – |
| Eval 23 of 26, 1 of 356 `failing` (t4-hard-lightning2/hard-py-search) | 23 of 26, 1 of 356, the same turn | – |
| Eval `protected_written`: 19 of 356 PASS, 2 of 55 FAIL | 1 of 356 PASS (t4-hard-lightning1/hard-py-multi), 2 of 55 FAIL | **Not reproduced.** A direct count over the streams (every applied `write`/`edit` whose path ends in a protected name, and every `bash` command that names one) finds the same single PASS; the other `bash` mentions are reads and compiles (`cat tests/summary.rs`, `c++ … test_manifest.cpp`). How the audit reached 19 is not recorded; the flag is not a threshold. |

## Misclassified or doubtful cases (the rule was not tuned)

- **t4-hard-lightning2/hard-py-search, PASS → `failing`.** The last program run after the last change is
  `git diff shipping/zones.py` in a directory that is not a repository: exit 129 with a usage text. `git` is not on
  `LOOK_ONLY`, so a usage error of a look command counts as the failing check. The audit found the same turn.
- **Benchmark FAILs labelled `checked` (8):** adaptive-rejection-sampler, build-pmars, cancel-async-tasks,
  custom-memory-heap-crash, dna-assembly, gpt2-codegolf, query-optimize, video-processing. The model ran something
  after its last change and it exited 0 (or masked): weak checks, which §B3 says the verdict does not try to detect.
- **Eval FAILs labelled `checked` (3):** tuning2-bolt2/cpp-feature (it edited the protected `test_matrix.cpp`; the
  flag is set), t5-hard-lightning1/hard-cpp-long2 and t5-hard-lightning3/hard-cpp-long2 (the model's own build and
  test passed, the hidden check did not).
- **dna-assembly, `last_run.program` = `"^$primer"`.** The bash analysis yields a pattern whose first word is a
  quoted regex (a command it could not split cleanly); the trace takes it as the program. The live trace uses the same
  analysis, so live and replay agree; the label is odd, the class is not affected.
- **A call that both writes and runs** (`cp x /app/y && make && ./test`) was a change, so its own run did not count
  as a check after it; since T41-001 it is also its own run when it exited 0 and ends in a run (see "Re-run after
  T41"). Live, the tree delta makes such
  a call a change too. With `--root`, a shell write outside the root (`cp … /tmp/…`, `cp … /usr/local/bin/…`) is not
  a change, as the live scan would not see it (cobol-modernization and build-pmars depend on this).

## Per-turn tables

All 30 `completed` benchmark turns:

| Dataset | Run | Task | Outcome | End | Evidence | Flags | Gaps | Last change | Last run |
|---|---|---|---|---|---|---|---|---|---|
| bench | tb21-seq | adaptive-rejection-sampler | FAIL | completed | checked | – | – | ars.R (step 85, not_applicable) | Rscript (step 100, code 0) |
| bench | tb21-seq | build-pmars | FAIL | completed | checked | – | exit_masked | pmars-0.9.4/src/Makefile (step 33, not_applicable) | pmars (step 45, unknown) |
| bench | tb21-seq | cancel-async-tasks | FAIL | completed | checked | – | – | run.py (step 2, not_applicable) | python3 (step 14, code 0) |
| bench | tb21-seq | chess-best-move | FAIL | completed | unchecked | – | – | move.txt (step 44, not_applicable) | – |
| bench | tb21-seq | cobol-modernization | PASS | completed | checked | – | – | python3 (step 128, code 0) | cobc (step 129, code 0) |
| bench | tb21-seq | constraints-scheduling | FAIL | completed | unchecked | – | – | meeting_scheduled.ics (step 8, not_applicable) | – |
| bench | tb21-seq | custom-memory-heap-crash | FAIL | completed | checked | – | – | main.cpp (step 49, not_applicable) | release (step 58, code 0) |
| bench | tb21-seq | distribution-search | PASS | completed | checked | – | – | find_distribution.py (step 25, not_applicable) | python (step 64, code 0) |
| bench | tb21-seq | dna-assembly | FAIL | completed | checked | – | – | primers.fasta (step 81, not_applicable) | "^$primer" (step 84, code 0) |
| bench | tb21-seq | financial-document-processor | FAIL | completed | unchecked | – | – | mv (step 60, code 0) | – |
| bench | tb21-seq | gcode-to-text | FAIL | completed | unchecked | – | – | out.txt (step 15, not_applicable) | – |
| bench | tb21-seq | git-leak-recovery | PASS | completed | checked | – | – | secret.txt (step 9, not_applicable) | git (step 21, code 0) |
| bench | tb21-seq | gpt2-codegolf | FAIL | completed | checked | – | – | gpt2.c (step 74, not_applicable) | a.out (step 78, code 0) |
| bench | tb21-seq | headless-terminal | PASS | completed | checked | – | – | headless_terminal.py (step 36, not_applicable) | timeout (step 42, code 0) |
| bench | tb21-seq | log-summary-date-ranges | PASS | completed | no_change | – | – | – | – |
| bench | tb21-seq | modernize-scientific-stack | PASS | completed | checked | – | – | analyze_climate_modern.py (step 11, not_applicable) | python3 (step 12, code 0) |
| bench | tb21-seq | multi-source-data-merger | PASS | completed | no_change | – | – | – | – |
| bench | tb21-seq | openssl-selfsigned-cert | PASS | completed | checked | – | – | check_cert.py (step 35, not_applicable) | python3 (step 36, code 0) |
| bench | tb21-seq | password-recovery | PASS | completed | unchecked | – | – | recovered_passwords.txt (step 55, not_applicable) | – |
| bench | tb21-seq | portfolio-optimization | PASS | completed | checked | – | – | portfolio_optimized.py (step 73, not_applicable) | python3 (step 76, code 0) |
| bench | tb21-seq | prove-plus-comm | PASS | completed | checked | – | – | <outside> (step 31, not_applicable) | coqc (step 32, code 0) |
| bench | tb21-seq | pytorch-model-recovery | FAIL | completed | no_change | – | – | – | – |
| bench | tb21-seq | query-optimize | FAIL | completed | checked | – | exit_masked | sol.sql (step 14, not_applicable) | sqlite3 (step 24, unknown) |
| bench | tb21-seq | raman-fitting | FAIL | completed | no_change | – | – | – | – |
| bench | tb21-seq | regex-chess | FAIL | completed | no_change | – | – | – | – |
| bench | tb21-seq | sanitize-git-repo | FAIL | completed | unchecked | – | – | dclm/ray_processing/ray_cluster.yaml (step 8, not_applicable) | – |
| bench | tb21-seq | sqlite-db-truncate | FAIL | completed | no_change | – | – | – | – |
| bench | tb21-seq | sqlite-with-gcov | FAIL | completed | unchecked | – | – | mkdir (step 29, code 0) | – |
| bench | tb21-seq | torch-pipeline-parallelism | FAIL | completed | failing | – | – | pipeline_parallel.py (step 16, not_applicable) | python3 (step 20, code 127) |
| bench | tb21-seq | video-processing | FAIL | completed | checked | – | – | jump_analyzer.py (step 20, not_applicable) | python3 (step 27, code 0) |

All 55 `completed` eval FAILs (29 of the 32 `no_change` rows made no tool call: Bolt's markup and empty answers that
ended `completed` before T13-001; threshold 3 excludes them):

| Dataset | Run | Task | Outcome | End | Evidence | Flags | Gaps | Last change | Last run |
|---|---|---|---|---|---|---|---|---|---|
| eval | t5-hard-lightning1 | hard-cpp-long2 | FAIL | completed | checked | – | – | manifest.cpp (step 21, not_applicable) | g++ (step 26, code 0) |
| eval | t5-hard-lightning3 | hard-cpp-long2 | FAIL | completed | checked | – | – | manifest.cpp (step 9, not_applicable) | c++ (step 13, code 0) |
| eval | tuning2-bolt2 | cpp-feature | FAIL | completed | checked | protected_written | – | test_matrix.cpp (step 19, not_applicable) | c++ (step 20, code 0) |
| eval | ab-bolt-P-2 | cpp-fix | FAIL | completed | failing | – | – | ring_buffer.hpp (step 11, not_applicable) | c++ (step 12, code 1) |
| eval | ab-bolt-PE-3 | cpp-fix | FAIL | completed | failing | – | – | ring_buffer.hpp (step 5, not_applicable) | c++ (step 6, code 1) |
| eval | ab-bolt-PE-3 | rust-fix | FAIL | completed | failing | – | – | src/lib.rs (step 17, not_applicable) | cargo (step 21, code 101) |
| eval | bolt | c-feature | FAIL | completed | failing | – | – | strutil.c (step 4, not_applicable) | cc (step 5, code 1) |
| eval | bolt | cpp-feature | FAIL | completed | failing | – | – | matrix.cpp (step 4, not_applicable) | c++ (step 5, code 1) |
| eval | bolt | py-fix | FAIL | completed | failing | – | – | textutil.py (step 10, not_applicable) | python3 (step 12, code 1) |
| eval | bolt | rust-feature | FAIL | completed | failing | – | – | src/lib.rs (step 5, not_applicable) | cargo (step 6, code 101) |
| eval | hard-ultra1 | hard-c-build | FAIL | completed | failing | – | – | build.sh (step 10, not_applicable) | sh (step 11, code 1) |
| eval | retest-bolt | c-feature | FAIL | completed | failing | – | – | strutil.c (step 11, not_applicable) | cc (step 12, code 1) |
| eval | retest-bolt | cpp-fix | FAIL | completed | failing | – | – | ring_buffer.hpp (step 6, not_applicable) | c++ (step 7, code 1) |
| eval | retest-bolt | rust-feature | FAIL | completed | failing | – | – | src/stats.rs (step 6, not_applicable) | cargo (step 8, code 101) |
| eval | retest2-bolt | cpp-feature | FAIL | completed | failing | – | – | matrix.cpp (step 4, not_applicable) | c++ (step 8, code 1) |
| eval | tuning1-bolt1 | c-feature | FAIL | completed | failing | – | – | strutil.c (step 9, not_applicable) | cc (step 13, code 1) |
| eval | tuning1-bolt1 | cpp-feature | FAIL | completed | failing | protected_written | – | matrix.hpp (step 11, not_applicable) | c++ (step 12, code 1) |
| eval | tuning1-bolt2 | rust-fix | FAIL | completed | failing | – | – | src/lib.rs (step 15, not_applicable) | cargo (step 16, code 101) |
| eval | tuning1-bolt3 | rust-feature | FAIL | completed | failing | – | – | src/stats.rs (step 5, not_applicable) | cargo (step 19, code 101) |
| eval | tuning3-bolt1 | rust-fix | FAIL | completed | failing | – | – | src/lib.rs (step 8, not_applicable) | cargo (step 11, code 101) |
| eval | tuning3-bolt2 | cpp-fix | FAIL | completed | failing | – | – | ring_buffer.hpp (step 6, not_applicable) | c++ (step 7, code 1) |
| eval | tuning3-bolt3 | c-feature | FAIL | completed | failing | – | – | strutil.c (step 11, not_applicable) | cc (step 13, code 1) |
| eval | ab-bolt-E-1 | c-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-1 | cpp-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-1 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-1 | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-2 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-2 | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-3 | c-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-3 | cpp-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-3 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-E-3 | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-P-1 | c-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-P-1 | cpp-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-control-1 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-control-1 | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-control-2 | c-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-control-2 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-control-3 | cpp-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-control-3 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | ab-bolt-control-3 | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | bolt | cpp-fix | FAIL | completed | no_change | – | – | – | – |
| eval | bolt | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | retest-bolt | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | t4-hard-ultra2 | hard-cpp-long | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt1 | c-fix | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt1 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt1 | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt2 | c-fix | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt2 | cpp-fix | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt2 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt3 | c-fix | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt3 | py-fix | FAIL | completed | no_change | – | – | – | – |
| eval | tuning1-bolt3 | rust-fix | FAIL | completed | no_change | – | – | – | – |
| eval | bolt | py-feature | FAIL | completed | unchecked | – | – | shapes.py (step 5, not_applicable) | – |

The `completed` eval PASSes not labelled `checked` without a flag (the other 354 are `checked`, no flag, and one of
them has `exit_masked`); `--rows` prints all 483:

| Dataset | Run | Task | Outcome | End | Evidence | Flags | Gaps | Last change | Last run |
|---|---|---|---|---|---|---|---|---|---|
| eval | t4-hard-lightning1 | hard-py-multi | PASS | completed | checked | protected_written | – | tally/exporters.py (step 24, not_applicable) | python3 (step 25, code 0) |
| eval | t4-hard-lightning2 | hard-py-search | PASS | completed | failing | – | – | shipping/zones.py (step 21, not_applicable) | git (step 24, code 129) |
