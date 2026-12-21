# Nemotron eval: second re-test (round-3 fixes)

**Date:** 2026-11-11. **Harness:** `nemo` built from `5a312b1` (main with T3-001..T3-010 and T4-001), using
`cargo build --release`. It was run through `eval/run.sh` exactly as in [baseline.md](baseline.md) and
[retest.md](retest.md): `nemo run --format json --auto`, one fresh temp dir per task, 25 steps, 300 s. The same 8
runnable tasks were used. C# and Go stay **SKIPPED** (`dotnet`/`go` not installed). The raw logs are in
`eval/results/retest2-ultra/` and `eval/results/retest2-bolt/` (gitignored).

**API budget:** 16 `nemo run` invocations (8 Ultra + 8 Bolt) out of the 20 allowed. There were no 429s, no retries and
no `error` events. As before, there is one sample per task and model at temperature 1.0, so a difference of a few steps
or tokens, or a single-task flip, is sampling noise.

## Pass rate per language (baseline → re-test → re-test 2)

| Language | Ultra | Bolt |
|---|---|---|
| C | 2/2 → 2/2 → 2/2 | 1/2 → 1/2 → 2/2 |
| C++ | 2/2 → 2/2 → 2/2 | 0/2 → 0/2 → 1/2 |
| C# | SKIPPED | SKIPPED |
| Go | SKIPPED | SKIPPED |
| Python | 2/2 → 2/2 → 2/2 | 0/2 → 1/2 → 0/2 |
| Rust | 2/2 → 2/2 → 2/2 | 0/2 → 0/2 → 1/2 |
| **Total** | **8/8 → 8/8 → 8/8** | **1/8 → 2/8 → 4/8** |

## Totals over the 8 tasks (baseline → re-test → re-test 2)

| Model | Steps | Tool calls | Tool errors | Prompt tok | Completion tok | Reasoning tok | Wall s | Ended `max_steps` |
|---|---|---|---|---|---|---|---|---|
| Ultra | 56 → 54 → 57 | 61 → 61 → 65 | 0 → 0 → 0 | 324,394 → 300,554 → 324,193 | 11,715 → 11,290 → 12,442 | 3,148 → 3,136 → 4,098 | 245 → 244 → 253 | 0 → 0 → 0 |
| Bolt | 76 → 115 → 137 | 74 → 116 → 131 | 10 → 39 → 25 | 390,610 → 690,864 → 854,090 | 14,472 → 18,381 → 24,937 | 0 → 0 → 3,561 | 259 → 342 → 428 | 0 → 3 → 3 |

## Per task

Each cell reads baseline → re-test → re-test 2. The completion and reasoning tokens are from re-test 2.

### Ultra (`nvidia/nemotron-3-ultra-550b-a55b`)

| Task | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s | End |
|---|---|---|---|---|---|---|---|
| c-feature | PASS → PASS → PASS | 6 → 6 → 6 | 7 → 8 → 7 (0) | 31528 → 31753 → 31673 | 1057 (184) | 23.5 → 20.9 → 29.7 | completed |
| c-fix | PASS → PASS → PASS | 7 → 6 → 7 | 8 → 7 → 9 (0) | 37650 → 31735 → 38136 | 1363 (373) | 22.9 → 20.6 → 26.7 | completed |
| cpp-feature | PASS → PASS → PASS | 5 → 6 → 7 | 6 → 7 → 10 (0) | 27247 → 32317 → 39778 | 1298 (288) | 14.6 → 14.9 → 27.2 | completed |
| cpp-fix | PASS → PASS → PASS | 8 → 7 → 8 | 8 → 8 → 8 (0) | 44884 → 38053 → 44790 | 1545 (607) | 28.1 → 50.9 → 41.5 | completed |
| py-feature | PASS → PASS → PASS | 6 → 6 → 6 | 7 → 7 → 7 (0) | 32753 → 32579 → 32595 | 1047 (162) | 18.8 → 38.8 → 18.5 | completed |
| py-fix | PASS → PASS → PASS | 6 → 8 → 7 | 6 → 8 → 7 (0) | 31296 → 43938 → 37389 | 1458 (650) | 22.6 → 27.2 → 30.1 | completed |
| rust-feature | PASS → PASS → PASS | 6 → 6 → 6 | 7 → 7 → 7 (0) | 32831 → 32607 → 32716 | 1234 (190) | 35.2 → 26.2 → 18.6 | completed |
| rust-fix | PASS → PASS → PASS | 12 → 9 → 10 | 12 → 9 → 10 (0) | 86205 → 57572 → 67116 | 3440 (1644) | 79.4 → 44.9 → 60.9 | completed |

### Bolt (`nvidia/nemotron-3.5-bolt-e4b`)

| Task | Result | Steps | Tool calls (err) | Prompt tok | Compl tok (reasoning) | Wall s | End |
|---|---|---|---|---|---|---|---|
| c-feature | FAIL → FAIL → **PASS** | 8 → 13 → 16 | 9 (0) → 14 (2) → 15 (0) | 37954 → 70668 → 88506 | 2587 (0) | 30.8 → 43.1 → 46.6 | completed |
| c-fix | PASS → PASS → PASS | 9 → 8 → 12 | 8 (0) → 7 (0) → 11 (0) | 43466 → 36506 → 58807 | 804 (0) | 23.9 → 20.1 → 23.6 | completed |
| cpp-feature | FAIL → FAIL → FAIL | 7 → 25 → 9 | 8 (0) → 24 (19) → 10 (0) | 33731 → 142636 → 45373 | 1845 (0) | 26.3 → 61.6 → 28.7 | completed |
| cpp-fix | FAIL → FAIL → **PASS** | 6 → 8 → 9 | 5 (0) → 7 (0) → 8 (0) | 24456 → 38242 → 44897 | 1384 (0) | 21.3 → 46.8 → 26.5 | completed |
| py-feature | FAIL → FAIL → FAIL | 19 → 25 → 25 | 18 (9) → 24 (14) → 24 (11) | 119967 → 180378 → 179123 | 5464 (0) | 74.2 → 72.9 → 84.6 | max_steps |
| py-fix | FAIL → PASS → FAIL | 13 → 25 → 25 | 12 (1) → 24 (1) → 24 (2) | 66836 → 161844 → 167695 | 2174 (0) | 33.2 → 53.3 → 52.1 | max_steps |
| rust-feature | FAIL → FAIL → **PASS** | 7 → 10 → 16 | 8 (0) → 16 (3) → 15 (2) | 31762 → 56961 → 94072 | 3853 (0) | 17.8 → 43.1 → 61.1 | completed |
| rust-fix | FAIL → FAIL → FAIL | 7 → 1 → 25 | 6 (0) → 0 (0) → 24 (10) | 32438 → 3629 → 175617 | 6826 (3561) | 31.6 → 0.8 → 105.0 | max_steps |

## Did the round-3 fixes hurt the agent?

**No.** Ultra stays 8/8 with no tool errors, and its totals are within the noise of both earlier runs. No event log has
a harness-side error, a retry or an `error` event. Bolt's 4/8 is sampling. Each newly passing task (c-feature, cpp-fix,
rust-feature) and the one that failed again (py-fix) shows the same model-side behaviour as before, and nothing in these
runs touched a changed code path differently (below).

### Bash calls refused or asked because of quoting or heredoc handling: 0

| | Ultra | Bolt |
|---|---|---|
| `bash` calls | 13 | 16 |
| … containing a quote, a heredoc or a newline | 0 | 0 |
| refused (`unterminated quote or heredoc`) | 0 | 0 |
| `bash` permission asks | 0 | 0 |

Every bash call was a build-and-test line, for example `cargo test --offline`, `python3 -m unittest -v`,
`cc -std=c11 -Wall -Werror -o test_stats test_stats.c stats.c && ./test_stats`, and
`c++ -std=c++17 -Wall -Werror -o test_ring test_ring.cpp && ./test_ring`. Both models wrote files with `write`/`edit`
and never with `cat <<EOF`. The eval therefore does not exercise the splitter, so T3-001/T4-001 usability is covered
offline instead: `common_model_commands_are_not_refused` runs 19 typical model commands (heredocs with apostrophes,
`python3 - <<'PY'`, `git commit -m "it's"`, sed/awk/JSON/printf). All run, and the only refusal found is
`echo $((1<<4))` (T5-001). The only permission ask in the 16 runs was a `doom_loop` ask for `edit` (Bolt py-feature),
which `--auto` approved.

### Fuzzy edits that were re-indented: Ultra 0, Bolt 2 (1 correct, 1 harmful)

The edits were counted by replaying each run's `write` calls and the `edit` diffs (`metadata.diff`) onto the starter
files, and checking for each applied edit whether `oldString` was in the file verbatim beforehand.

| | Ultra | Bolt |
|---|---|---|
| `edit` calls | 17 | 52 |
| applied (no error) | 17 | 27 |
| exact and unique (`simple`, never re-indented) | 17 | 25 |
| fuzzy, re-indented | 0 | 2 |

1. **Correct (T3-004 logic).** Bolt rust-fix:
   `{"oldString": "             Some(&next) if next > v => total += v,", "newString": "             Some(&next) if next > v => total -= v,"}`.
   The model used 13 spaces and the file has 12. The fuzzy match moved the line to the file's 12 columns:
   `            Some(&next) if next > v => total -= v,`.
2. **Harmful (ambiguous exact match, not T3-004).** Bolt c-feature: `{"oldString": "}\n", "newString": "size_t
   count_words(const char *s) {\n    if (s == NULL …"}`. Bolt had already overwritten `str_upper` in an earlier edit,
   and `}\n` occurred several times in what was left, so the exact replacer reported "multiple". `line_trimmed` then
   found one unique `            }` line inside `count_words`, and the new 17-line function was pasted there, its first
   line moved to 12 columns. The diff begins `+            size_t count_words(const char *s) {` right after
   `                in_word = 1;`. Bolt repaired the file in later steps, and the task passed. OpenCode's cascade
   behaves the same way (a candidate that is not unique is skipped and the next replacer is tried), so this is filed as
   an observation in T5-summary.md, not as a bug.

### Other checks against the fixes

- **T3-006 / T2-002:** no `<tool_call>` or `<function=` text appears in any streamed `text_delta` of the 16 logs. Bolt's
  3 `max_steps` endings stream a clean summary, for example rust-fix:
  `"Maximum steps for this agent have been reached.\n\n**Summary of what has been accomplished so far:**\n1. Identified the failing tests in `tests/roman.rs`. …"`.
- **T3-003/T3-008, T3-005/T3-007, T3-009, T3-010:** not exercised by the eval (no background jobs, TUI, queued prompts,
  symlinked rules or MCP servers). They are covered offline (T5-summary).

## Baseline failure modes that remain (Bolt)

| Mode | Status in re-test 2 | Evidence |
|---|---|---|
| Edit misses (`oldString` not found) | Remains | 13 of 25 errors: py-feature 11, rust-feature 2. |
| Repeated no-op edits (doom loop) | Remains | rust-fix: 10 × `No changes to apply: oldString and newString are identical.`, then the 25-step cap. py-fix: 1 no-op edit and 1 "multiple matches". The doom-loop guard fired once (py-feature) and was approved headless. |
| Destructive "insert by replace" | Remains | c-feature (above) overwrote `str_upper` before recovering. |
| Premature stop | Not seen | cpp-feature ended `completed` after 9 steps with failing tests. That is the same mode, but with a summary, not announced intent. |

**Bottom line:** the round-3 fixes cost nothing measurable against the real API. Ultra stays 8/8, and Bolt's results
move by sampling only. The splitter and the re-indent changes were barely exercised by real model traffic: 0 quoted or
heredoc bash calls, and 2 fuzzy re-indents in 44 applied edits. Their risks are the offline findings T5-001..T5-007.
