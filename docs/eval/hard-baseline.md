# Nemotron eval: hard-task baseline

**Date:** 2026-11-12. **Harness:** `nemo` built once from `cbb9c7b` with `cargo build --release` (`crates/` is
unchanged since `aab70c9`, the tuning-3b binary). The binary was copied to a temp dir, and every run used that copy
through `eval/run.sh --tier hard --nemo <copy>`. One fresh temp dir per task, `--auto`, **40 steps and 600 s per task**
(set in each hard task's `task.json`; the base suite keeps 25 / 300 s). The 4 suites ran at the same time. The raw logs
are in `eval/results/hard-{ultra1,ultra2,lightning1,lightning2}/` (gitignored).

**Why:** Ultra passed 8/8 in every run of the base suite, and Lightning nearly did, so that suite could only show cost
([tuning2.md](tuning2.md), "Can the 8-task suite still measure Ultra and Lightning?"). This round adds 8 harder tasks
and measures a first baseline on them.

**API budget:** 32 `nemo run` invocations: Ultra ×2 and Lightning ×2 over 8 tasks. No Bolt. The endpoint was healthy.
There were no HTTP 400/5xx errors and no step-1 stalls. Each suite hit one `429 Too Many Requests`, and the retry
succeeded every time. No run needed a rerun, and no failure below is an API failure.

## The new tasks

`eval/tasks/hard-*`, with `"tier": "hard"` in `task.json`. A plain `eval/run.sh` still selects only the 12 base tasks,
so earlier reports stay comparable. `--tier hard` selects the new tasks, and `--tier all` selects both. Prompts read
like user requests and do not name the file that holds the cause. Each one names the verify command, as the base
tasks do. Protected files are restored from `starter/` before the check, as before.
`eval/run.sh --verify --tier hard` shows that each starter fails and starter+solution passes, for all 8 tasks in 6.5 s.

| Task | Kinds | What the agent must do |
|---|---|---|
| hard-c-build | build | `parser.h` was split out of `loader.c`: missing `<stdbool.h>`, no include guard (struct redefinition), and `build.sh` does not compile `parser.c` (a link error that only appears after the compile errors are fixed). |
| hard-rust-build | build | A two-crate workspace. Three manifest errors appear one at a time: `edition.workspace` with no `workspace.package.edition`; a dependency named `geo` whose package is `geo-core`; and the `haversine` feature not enabled. The geo sources and the tests are protected. |
| hard-c-search | search | 27 files. The March report's meals total is short. The cause is `""` handling in `src/csv.c`, which makes `ledger.c` silently skip one line. A legitimately skipped line in the same data acts as a decoy. |
| hard-py-search | search | 29 files. A quote to an `HS` postcode is too cheap. The cause is a missing comma in `zones.REMOTE_AREAS` (`"HS" "KA"` → `"HSKA"`), 3 imports away from the failing test. |
| hard-cpp-multi | multi-file | Job priority across `job.hpp`, `job.cpp`, `scheduler.cpp` and `report.cpp`. Jobs with equal priority must keep FIFO order, so a plain `std::priority_queue` fails. |
| hard-py-multi | multi-file | A `csv` export format across `exporters.py` (reusing `_cell`), `defaults.ini`, the CLI help table, and 2 visible tests that hard-code the old format list. |
| hard-cpp-long | long-file | `records.cpp` is 897 lines with 12 near-identical encode/decode/validate blocks. Shipment decode reads 2 fields swapped. The swapped 2-line sequence also appears, correctly, in 3 other blocks. Container validate uses the Pallet limit, a line that also appears in the Pallet block. |
| hard-rust-long | long-file | `units.rs` is 657 lines. Add `NauticalMile` and `System::Nautical` across about 15 `match` blocks. `symbol`/`ascii_symbol` share identical arms, so a short `oldString` is ambiguous. `system()`, `plural()`, `offset()` and `FromStr` fall through `_ =>` or match on strings, so the compiler does not flag them. |

Each kind has 2 tasks. Runner changes (`eval/run.py`): an optional `tier`, `steps` and `timeout` per task, the
`--tier` flag, `step_cap` in `results.json`, and the new binaries plus `Cargo.lock` in the diff excludes.

## Results

| Model | Run 1 | Run 2 | Total |
|---|---|---|---|
| Ultra (`nvidia/nemotron-3-ultra-550b-a55b`) | 7/8 | 7/8 | **14/16 (88%)** |
| Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`) | 6/8 | 7/8 | **13/16 (81%)** |

| Model, run | Steps | Tool calls | Tool errors | Prompt tok | Completion tok (reasoning) | Wall s |
|---|---|---|---|---|---|---|
| Ultra 1 | 128 | 130 | 3 | 1,551,105 | 50,263 (30,744) | 1000 |
| Ultra 2 | 112 | 130 | 1 | 1,216,078 | 52,997 (32,370) | 1066 |
| Lightning 1 | 183 | 174 | 6 | 2,445,821 | 68,766 (30,525) | 1057 |
| Lightning 2 | 188 | 180 | 6 | 2,515,876 | 75,865 (36,019) | 1307 |

For comparison, Ultra used 57 steps and 299 s on the whole base suite in tuning 3b. The hard suite costs about 2× the
steps and 3.5× the wall time. Most of Ultra's reasoning tokens (51k of 63k) went to hard-c-search.

### Ultra, run 1 / run 2

| Task | Kind | Result | Steps | Tool calls (err) | Reasoning tok | Wall s | End, if not `completed` |
|---|---|---|---|---|---|---|---|
| hard-c-build | build | **FAIL** / PASS | 12 / 10 | 11 (0) / 13 (0) | 786 / 460 | 102.1 / 39.7 | |
| hard-c-search | search | PASS / **FAIL** | 21 / 13 | 20 (0) / 12 (0) | 24,749 / 26,420 | 490.1 / 600.0 | — / timeout (600 s) |
| hard-cpp-long | long-file | PASS / PASS | 5 / 7 | 5 (0) / 8 (0) | 581 / 711 | 32.1 / 35.0 | |
| hard-cpp-multi | multi-file | PASS / PASS | 9 / 13 | 14 (0) / 22 (0) | 590 / 1,201 | 55.2 / 70.3 | |
| hard-py-multi | multi-file | PASS / PASS | 25 / 24 | 24 (0) / 27 (0) | 931 / 888 | 92.5 / 76.7 | |
| hard-py-search | search | PASS / PASS | 12 / 10 | 11 (0) / 10 (0) | 985 / 1,066 | 38.0 / 54.3 | |
| hard-rust-build | build | PASS / PASS | 13 / 13 | 15 (0) / 16 (0) | 1,000 / 876 | 47.3 / 54.9 | |
| hard-rust-long | long-file | PASS / PASS | 31 / 22 | 30 (3) / 22 (1) | 1,122 / 748 | 142.9 / 135.1 | |

### Lightning, run 1 / run 2

| Task | Kind | Result | Steps | Tool calls (err) | Reasoning tok | Wall s | End, if not `completed` |
|---|---|---|---|---|---|---|---|
| hard-c-build | build | PASS / PASS | 16 / 27 | 15 (0) / 26 (2) | 1,131 / 2,423 | 52.9 / 111.6 | |
| hard-c-search | search | **FAIL** / PASS | 40 / 24 | 39 (0) / 23 (0) | 13,255 / 9,138 | 354.1 / 476.0 | max_steps / — |
| hard-cpp-long | long-file | PASS / PASS | 7 / 13 | 6 (0) / 12 (0) | 2,802 / 8,113 | 62.3 / 139.5 | |
| hard-cpp-multi | multi-file | PASS / PASS | 20 / 34 | 19 (0) / 33 (0) | 4,017 / 9,482 | 189.0 / 234.0 | |
| hard-py-multi | multi-file | PASS / PASS | 26 / 21 | 25 (1) / 20 (0) | 2,128 / 1,470 | 89.8 / 80.9 | |
| hard-py-search | search | PASS / PASS | 18 / 9 | 17 (1) / 8 (0) | 3,301 / 1,335 | 99.8 / 35.2 | |
| hard-rust-build | build | PASS / PASS | 16 / 20 | 15 (0) / 19 (0) | 1,445 / 1,827 | 54.0 / 69.2 | |
| hard-rust-long | long-file | **FAIL** / **FAIL** | 40 / 40 | 38 (4) / 39 (4) | 2,446 / 2,231 | 154.6 / 160.2 | max_steps / max_steps |

## The failures

**Ultra 1, hard-c-build: degenerate output was accepted as completion (step 12).** At step 10 it added `parser.c` to
`build.sh`, the right fix for one of the three problems. At step 11 it ran `sh build.sh && ./test_config`, and the
output showed `unknown type name 'bool'` and `redefinition of 'parse_error'`. At step 12 it emitted no tool call, only
about 1,300 tokens of word salad in several languages ("Functions functions to must functions. 极… функ …"). The
harness ended the turn as `completed`. The fix for `parser.h` was never attempted. Run 2 of the same task passed in
10 steps.

**Ultra 2, hard-c-search: hit the wall-clock limit while tracing code in its head (step 13).** It read 10 source files
and ran no code apart from the test suite at step 1. At steps 11-13 it traced `csv_split` by hand, with 6-10k reasoning
tokens per step. Its reasoning at step 13 named the bug exactly (the `""` branch advances one character instead of
two). The 600 s limit killed it before it could make the edit. Run 1 passed, with 24,749 reasoning tokens and 490 s,
also close to the limit.

**Lightning 1, hard-c-search: confirmed the bug, then lost its steps to its own debug program (steps 9-39).** At step 9
it piped a file list into `cc -x c -`. From step 11 it wrote debug programs to `/tmp` (outside the workdir; `--auto`
allowed it). It re-sent near-identical programs 5 times (steps 12-16), each failing on the same
`-Wformat %d for size_t` error. At step 18 its program printed `Field 1: [The "]`, which proves the CSV bug, but it did
not open `csv.c` to fix it. It then hex-dumped the test file (steps 20 and 28) and wrote more debug programs, and it
ended at `max_steps` with no source edit.

**Lightning 1, hard-rust-long: an ambiguous `oldString` and one edit per step ran out the step budget (steps 9-40).**
Edits at steps 9, 10, 11 and 13 failed with `Found multiple matches for oldString`, because `Unit::Mile => "mi",` is in
both `symbol` and `ascii_symbol`. At step 16 it fell back to `replaceAll: true`. It then made one arm edit per step and
ran `cargo test` for the first time at step 38. Two errors were left: the `ALL` array length and the non-exhaustive
`dimension()` match. Step 40 was `max_steps`.

**Lightning 2, hard-rust-long: the same pattern, plus a semantic error the compiler cannot catch.** It had 4
multiple-match errors, then a `replaceAll` fallback, and ran its first `cargo test` at step 37. It fixed the compile
errors at steps 38-39, but its `system()` edit had added `NauticalMile` to the `Imperial` or-list. The check fails
`left: Imperial, right: Nautical`. It ended at `max_steps`, so it never saw that test.

### Failure modes across runs

| Failure mode | Ultra (2 runs) | Lightning (2 runs) | Runs |
|---|---|---|---|
| Degenerate final text accepted as `completed`, after a failed build | 1 | 0 | Ultra 1 c-build |
| Long in-head tracing instead of a small experiment, then a wall-clock timeout | 1 | 0 | Ultra 2 c-search |
| Debug loop: the same scratch-program error repeated, root cause found but never edited | 0 | 1 | Lightning 1 c-search |
| Ambiguous `oldString`, one edit per step, first compile in the last 3 steps, `max_steps` | 0 | 2 | Lightning 1+2 rust-long |
| Semantic error hidden behind a `_ =>` or or-list, which the compiler does not flag | 0 | 1 (co-occurring) | Lightning 2 rust-long |

Errors that did not cause a failure: all 4 hard-rust-long runs hit `Found multiple matches for oldString`, 12 times in
total (Ultra 3 and 1, Lightning 4 and 4). Ultra recovered each time. Lightning had 3 `File not found`
path errors (c-build and py-search) and recovered. There were 4 rate-limit retries, one per suite.

## Do the new tasks discriminate?

**Yes for Lightning, partly for Ultra.** Ultra scored 14/16 (88%): below 100% and above 0%, which meets the target.
Ultra had never failed a base-suite task. Both Ultra failures were single occurrences on tasks it passed in the other
run, so the pass rate per task is noisy. With 2 runs, a change of 1 task cannot be told from noise. Use 3 or more runs
per model when comparing harness changes.

What discriminates:
- **hard-c-search** failed in 2 of 4 runs and is the costliest task for both models (350-600 s, 9-26k reasoning
  tokens).
- **hard-rust-long** failed for Lightning in 2 of 2 runs, and Ultra took 22-31 steps with edit errors.
- **hard-c-build** caught the one Ultra degeneration. That failure is about the model, not the task.

What does not discriminate: **hard-cpp-long, hard-cpp-multi, hard-py-multi, hard-py-search and hard-rust-build** passed
4/4. They still show cost: Lightning took 1.4-2.6× Ultra's steps on cpp-multi and cpp-long.

**The 2 tasks I would harden first:**
1. **hard-cpp-long.** Ultra needed only 5-7 steps. The prompt names both symptoms ("weight and volume swapped",
   "rejected as over the weight limit"), and both models used the function signature as `oldString` context, so the
   duplicate-line trap never triggered. Fix: describe only the user-visible effect ("shipments from the Lyon hub come
   back wrong"), and move the swap into a block whose start differs from its neighbour's only below the 2 duplicate
   lines (for example, a Shipment v2 next to Shipment), so the `oldString` must anchor below the edit.
2. **hard-py-search.** Both models passed in 9-18 steps. The prompt's contrast with Inverness points straight at
   remote-area logic. Fix: drop the Inverness hint, and move the cause one hop further. For example, `postcode_area`
   could take its prefix from a normalized postcode that only `make_address` produces, so the cause is in
   `address.py`, which the failing test does not import.

Raising the step cap or timeout would not turn the current failures into a better measure. Those limits are part of
what the c-search and rust-long failures show. Keep 40 steps and 600 s for comparisons.

## Harness changes the failures point to, in priority order

1. **Don't accept degenerate text as a final answer** (Ultra 1 c-build). When a step has no tool calls and the
   text is mostly non-words or mixes scripts, or when the last command failed and the reply makes no claim, treat it
   as a bad sample. Resample once, or inject a reminder ("the last build failed; continue"), instead of ending
   `completed`.
2. **Show the exit code to the model** (Ultra 1 c-build, and every failed build). `bash` puts `exit` only in metadata
   (`crates/nemo-tools/src/builtin/bash.rs:262`), so the model sees compiler output with no `exit 1`. Append
   `<exit code 1>` to the output text when the code is non-zero. This is cheap, and it removes an ambiguity the
   degenerate step followed.
3. **Make `Found multiple matches` actionable** (12 errors across all 4 rust-long runs; 4-8 lost steps in each
   Lightning run). List the line numbers of the matches with 1-2 lines of context, so the next `oldString` can be
   extended in one try. Do not suggest `replaceAll` first: both Lightning runs took it as the way out.
4. **Batch edits to one file** (Lightning rust-long, about 25 one-arm edits). Allow several `{oldString, newString}`
   pairs in one `edit` call, or say in the tool description that independent edits can go in one step. Run 1 used
   40 steps for about 15 insertions.
5. **Nudge for verification after edits** (Lightning rust-long: first compile at step 37 or 38). After N edits (for
   example 5) with no command run since, add a reminder to build or test. A compile at step 20 would have surfaced
   both remaining errors in time.
6. **A doom guard on repeated identical errors, not only identical calls** (Lightning 1 c-search, steps 12-16). The 5
   commands differed slightly, so the guard did not fire, but the error text was identical each time. Warn after 3
   identical tool errors in a row.
7. **Keep scratch files in the workdir** (Lightning 1 c-search wrote `/tmp/*.c`). Say in the `bash` description that
   scratch files belong in the project directory. Outside it they trigger `external_directory` permission prompts in
   interactive use.
8. **Suggest experiments over long mental tracing** (Ultra c-search: 25k reasoning tokens per run, one timeout). A
   system-prompt line such as "to check a hypothesis about code behaviour, run a minimal program rather than tracing
   it by hand" could save the most wall time. It has the least direct evidence of the changes listed here, so A/B it
   on c-search with 3 runs.
