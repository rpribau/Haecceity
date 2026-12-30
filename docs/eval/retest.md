# Nemotron eval re-test (fixed build)

**Date:** 2026-11-11. **Harness:** `nemo` built from `d678fb4` (main with the 17 fixes T1-001..T1-014 and T2-001..T2-003),
`cargo build --release`, run through `eval/run.sh` exactly as in [baseline.md](baseline.md): `nemo run --format json --auto`,
one fresh temp dir per task, 25 steps, 300 s. Same 8 runnable tasks; C# and Go stay **SKIPPED** (`dotnet`/`go` not
installed). Raw logs are in `eval/results/retest-*/` (gitignored). The baseline logs are in the `eval-nemotron` worktree's
`eval/results/`.

**API budget:** 25 `nemo run` invocations (8 Ultra + 8 Lightning + 8 Bolt + 1 max-steps probe) out of the 30 allowed.
No 429s and no permanent errors. One `transport error: error sending request` was retried successfully (Ultra
py-feature, step 1). One sample per task and model at temperature 1.0, as in the baseline, so differences of a few steps
or tokens are sampling noise.

## Pass rate per language (baseline → re-test)

| Language | Ultra | Lightning | Bolt |
|---|---|---|---|
| C | 2/2 → 2/2 | 2/2 → 2/2 | 1/2 → 1/2 |
| C++ | 2/2 → 2/2 | 2/2 → 2/2 | 0/2 → 0/2 |
| C# | SKIPPED | SKIPPED | SKIPPED |
| Go | SKIPPED | SKIPPED | SKIPPED |
| Python | 2/2 → 2/2 | 2/2 → 2/2 | 0/2 → 1/2 |
| Rust | 2/2 → 2/2 | 2/2 → 2/2 | 0/2 → 0/2 |
| **Total** | **8/8 → 8/8** | **8/8 → 8/8** | **1/8 → 2/8** |

## Totals over the 8 tasks (baseline → re-test)

| Model | Steps | Tool calls | Tool errors | Prompt tok | Completion tok | Reasoning tok | Wall s | Ended `max_steps` |
|---|---|---|---|---|---|---|---|---|
| Ultra | 56 → 54 | 61 → 61 | 0 → 0 | 324,394 → 300,554 | 11,715 → 11,290 | 3,148 → 3,136 | 245 → 244 | 0 → 0 |
| Lightning | 77 → 75 | 69 → 67 | 1 → 1 | 429,667 → 422,632 | 31,253 → 25,549 | 18,915 → 14,216 | 493 → 380 | 0 → 0 |
| Bolt | 76 → 115 | 74 → 116 | 10 → 39 | 390,610 → 690,864 | 14,472 → 18,381 | 0 → 0 | 259 → 342 | 0 → 3 |

## Per task

Format: baseline → re-test. Completion and reasoning tokens are the re-test's.

### Ultra (`nvidia/nemotron-3-ultra-550b-a55b`)

| Task | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s | End |
|---|---|---|---|---|---|---|---|
| c-feature | PASS → PASS | 6 → 6 | 7 (0) → 8 (0) | 31528 → 31753 | 1049 (207) | 23.5 → 20.9 | completed |
| c-fix | PASS → PASS | 7 → 6 | 8 (0) → 7 (0) | 37650 → 31735 | 1108 (195) | 22.9 → 20.6 | completed |
| cpp-feature | PASS → PASS | 5 → 6 | 6 (0) → 7 (0) | 27247 → 32317 | 1062 (249) | 14.6 → 14.9 | completed |
| cpp-fix | PASS → PASS | 8 → 7 | 8 (0) → 8 (0) | 44884 → 38053 | 1282 (492) | 28.1 → 50.9 | completed |
| py-feature | PASS → PASS | 6 → 6 | 7 (0) → 7 (0) | 32753 → 32579 | 1186 (269) | 18.8 → 38.8 | completed |
| py-fix | PASS → PASS | 6 → 8 | 6 (0) → 8 (0) | 31296 → 43938 | 1648 (749) | 22.6 → 27.2 | completed |
| rust-feature | PASS → PASS | 6 → 6 | 7 (0) → 7 (0) | 32831 → 32607 | 1320 (202) | 35.2 → 26.2 | completed |
| rust-fix | PASS → PASS | 12 → 9 | 12 (0) → 9 (0) | 86205 → 57572 | 2635 (773) | 79.4 → 44.9 | completed |

### Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`)

| Task | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s | End |
|---|---|---|---|---|---|---|---|
| c-feature | PASS → PASS | 8 → 8 | 7 (0) → 7 (0) | 41373 → 42354 | 1584 (252) | 34.9 → 24.1 | completed |
| c-fix | PASS → PASS | 7 → 10 | 6 (0) → 9 (0) | 35271 → 53554 | 2428 (1289) | 28.1 → 34.9 | completed |
| cpp-feature | PASS → PASS | 10 → 9 | 9 (0) → 8 (0) | 55932 → 49921 | 1665 (423) | 45.8 → 23.9 | completed |
| cpp-fix | PASS → PASS | 12 → 11 | 11 (0) → 10 (1) | 69528 → 64983 | 5908 (4507) | 116.7 → 79.9 | completed |
| py-feature | PASS → PASS | 11 → 8 | 10 (0) → 7 (0) | 63865 → 43375 | 1672 (359) | 35.5 → 22.2 | completed |
| py-fix | PASS → PASS | 10 → 8 | 9 (0) → 7 (0) | 54765 → 39970 | 2679 (1657) | 51.8 → 39.2 | completed |
| rust-feature | PASS → PASS | 10 → 10 | 9 (1) → 9 (0) | 55395 → 56346 | 2117 (378) | 37.7 → 49.1 | completed |
| rust-fix | PASS → PASS | 9 → 11 | 8 (0) → 10 (0) | 53538 → 72129 | 7496 (5351) | 142.1 → 106.2 | completed |

### Bolt (`nvidia/nemotron-3.5-bolt-e4b`)

| Task | Result | Steps | Tool calls (err) | Prompt tok | Compl tok | Wall s | End |
|---|---|---|---|---|---|---|---|
| c-feature | FAIL → FAIL | 8 → 13 | 9 (0) → 14 (2) | 37954 → 70668 | 2714 | 30.8 → 43.1 | completed |
| c-fix | PASS → PASS | 9 → 8 | 8 (0) → 7 (0) | 43466 → 36506 | 914 | 23.9 → 20.1 | completed |
| cpp-feature | FAIL → FAIL | 7 → 25 | 8 (0) → 24 (19) | 33731 → 142636 | 2429 | 26.3 → 61.6 | max_steps |
| cpp-fix | FAIL → FAIL | 6 → 8 | 5 (0) → 7 (0) | 24456 → 38242 | 3173 | 21.3 → 46.8 | completed |
| py-feature | FAIL → FAIL | 19 → 25 | 18 (9) → 24 (14) | 119967 → 180378 | 4378 | 74.2 → 72.9 | max_steps |
| py-fix | FAIL → **PASS** | 13 → 25 | 12 (1) → 24 (1) | 66836 → 161844 | 2026 | 33.2 → 53.3 | max_steps |
| rust-feature | FAIL → FAIL | 7 → 10 | 8 (0) → 16 (3) | 31762 → 56961 | 2726 | 17.8 → 43.1 | completed |
| rust-fix | FAIL → FAIL | 7 → 1 | 6 (0) → 0 (0) | 32438 → 3629 | 21 | 31.6 → 0.8 | completed |

### Max-steps probe (Ultra, `--steps 3`, rust-fix)

FAIL → FAIL (`max_steps` is the expected outcome at 3 steps). 3 steps, 3 tool calls, 19.2 → 10.8 s.

## What changed and why

1. **T2-002 is fixed against the real model.** In the baseline, the last step's prompt dropped from 4,387 to **1,970**
   tokens (tools removed) and Ultra answered with `<tool_call>\n<function=exec>…`. In the re-test, the prompt tokens per
   step are `4219, 4371, 5716`: the tools stay in the request, and `MAX_STEPS_PROMPT` arrives as a user message. The last
   step's text has no markup:
   `"I've analyzed the code. The bug is in the from_roman function at line 47. … it should **subtract** the smaller value, but the code incorrectly adds it.\n\nLet me fix this:\n"`.
   The answer is clean but still ends with announced intent (baseline failure mode 5). Bolt hit the 25-step cap three
   times, and all three final answers are proper summaries, for example py-feature:
   `"Maximum steps for this agent have been reached.\n\nSummary of what has been accomplished so far: …"`. No
   `<tool_call>` or `<function=` text appears in any re-test step (a scan of all 25 event logs). So T3-006 (markup
   streamed on the last step) did not show up in practice with the fixed prompt.
2. **Ultra and Lightning: no change in outcome.** Both stay 8/8. Step, token and wall-time differences are within the
   single-sample noise of the baseline (for example Ultra rust-fix 12 → 9 steps, Ultra py-feature 18.8 → 38.8 s with one
   transport retry). Lightning's lower reasoning total (18.9k → 14.2k) is sampling: cpp-fix and rust-fix still spend 4.5k
   and 5.4k reasoning tokens. No fix targeted these models' behaviour.
3. **Bolt py-fix FAIL → PASS** is sampling, not T2-001. This time Bolt's edits matched exactly (`simple` replacer), for
   example `{"oldString": "words = re.findall(r\"[a-z0-9]+\", title)\n    return \"-\".join(words)", …}`, so the
   re-indent path did not run. Its tests first passed at step 23, and the run hit the 25-step cap right after. In the
   baseline, a wrong fuzzy match broke the file (T2-001).
4. **The T2-003 hint now fires only on real re-application.** Bolt cpp-feature step 6 onwards repeated
   `{"oldString": "    bool operator==(const Matrix& other) const;", "newString": "    Matrix transpose() const;"}` after
   that exact replacement had already succeeded at step 5. The hint "newString is already in the file" is correct there
   (a whole line of the file), unlike the baseline's docstring false positive.

## Regressions introduced by the fixes

**None observed in the eval.** No run failed or slowed because of a harness change, and no event log shows a harness
error. The only harness-side tool error is a model mistake (Lightning cpp-fix step 6:
`File /private/var/…/nemo-ell-cpp-fix-wf7kf9qj/ring_buffer.hpp not found`, a misspelt temp path). Bolt's higher error
count (10 → 39) is the model looping (below), not a new harness failure. The offline re-test did find regressions in the
fixes themselves (T3-003, T3-005, T3-007, T3-008, T3-009; see the T3 summary of bugs), but the
eval does not exercise them (no background jobs, TUI, symlinks or queued prompts).

## Baseline failure modes that remain

| # | Mode (baseline numbering) | Status in the re-test | Evidence |
|---|---|---|---|
| 3 | Edit misses (`oldString` not found) | **Remains (Bolt only).** 38 of Bolt's 39 errors (the other one is "oldString and newString are identical"). | py-feature: 14 failing `class Rectangle` edits (stale memory of the file). |
| 4 | Destructive "insert by replace" edits | **Remains, main Bolt failure** (c-feature, cpp-feature, rust-feature). | c-feature: `{"oldString": "void str_upper(char *s);", "newString": "size_t count_words(const char *s);"}` → `undeclared function 'str_upper'`. cpp-feature: `operator==` replaced by `transpose()`. rust-feature: `{"oldString": "    pub mean: Option<f64>,", "newString": "    pub median: Option<f64>,"}`. |
| 5 | Premature stop on announced intent | **Remains.** Bolt c-feature, cpp-fix and rust-feature end `completed` with an unexecuted plan. New variant: rust-fix ends after **1 step** with pseudo-call text. | rust-fix step 1 text: `"execute_tool>\nglob{pattern: \"**/*.rs\"}\n"`. cpp-fix ends `"The tests still fail, but the failure pattern has changed …"`. |
| 6 | Max-steps markup | **Fixed (T2-002).** | See "What changed" 1. |
| 7 | Doom loops, guard ineffective headless | **Remains and got worse.** | Bolt cpp-feature: 19 identical failing edits (steps 6-24). `doom_loop` was asked at every step from 9 to 24, and `--auto` approved each one. The turn ended only at the step cap. Recommendation 5 of the baseline (reject `doom_loop` headless, count failing repeats) is still open. |
| 8 | Over-long reasoning (Lightning) | **Remains.** | cpp-fix 4,507 and rust-fix 5,351 reasoning tokens. rust-fix took 106 s for 11 steps. |
| 9 | Wasted steps after passing tests | **Remains** (re-reads and re-runs after a passing test). | Ultra py-fix and Lightning c-fix took 2-3 more steps than in the baseline for the same result. |
| 1, 2 | Malformed JSON / wrong param types | No cases this run (0 argument errors over 247 calls). | |

**Bottom line:** the fixed build keeps Ultra and Lightning at 8/8 and removes the max-steps markup failure (T2-002)
against the real API. Bolt stays unsuitable for `build` (2/8). Its failures are model-side edit and stop behaviour, made
worse by the headless doom-loop guard, which still approves every repeat. That guard is the most valuable harness change
still open from the baseline recommendations (#2, #3, #5).
