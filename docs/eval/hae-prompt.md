# Nemotron after the scope change (EV4)

**Date:** 2026-12-08. **Harness:** `hae` built once (`nice -n 10 cargo build --release -p hae -j 4`) from
`7f2714b` (main `3795073` plus the protocol-5 reader fixes of this package; no engine or prompt change). Event protocol
5. **Scripts:** `eval/thinking_budget_check.py`, `eval/plan_mode_check.py`, `eval/ask_user_check.py`, `eval/run.py
--tier all` (the 23-task suite), all unchanged except `run.py` (below). Raw streams: `eval/results/{ev4-*,
plan_mode/20261208-052414, ask_user/20261208-052736, thinking-budget/20261208-033816.jsonl}` (gitignored). I scanned
all of them and the logs for `nvapi-` and `Bearer`: nothing. Decisions: `../design/notes/EV-LIVE.md`.
Design row: `../design/HAE-SCOPE.md` §6.2 EV4.

**Verdict: no, the scope change did not hurt Nemotron.** No task that passed in the v0.2 baseline fails in both of
its two reruns; plan mode and `ask_user` are as good or better than v0.2; the reasoning cap still holds; the new
reminder rules (colon, Spanish, Chinese) fired **zero** times in 70 runs (44 suite runs, 26 check runs). One old reminder phrase gives one false
positive (`now i` matches "Now **it** …", §5); it predates the change and cost one step.

## 1. What changed in the request

Captured from the binary against a local mock server (no API), Lightning, py-fix starter, isolated config:

| Part | In the eval suite's request | v0.2 |
|---|---|---|
| Base prompt | `You are Haecceity, a general-purpose AI agent running in a terminal harness; you also write and change code.` | `You are NeMoSentinel, an AI coding agent running in a terminal harness.` |
| Reasoning fields (PV3) | `chat_template_kwargs.enable_thinking: true`, no `reasoning_budget` (Lightning/Ultra default `high`) | same values |
| Sampling, `max_tokens`, `parallel_tool_calls`, tools | unchanged (9 built-ins) | – |
| Skills index (SK2) | **absent**: the suite's work dirs have no skills | absent |
| Pending-trust line (TR2) | **absent**: no project MCP server | – |
| Reminders | `announces_next_step` + colon rule, Spanish and Chinese phrases (PV4) | English phrases only |

First request on the C prompt (`ask_user` offered): Ultra 4 935 and Lightning 4 935-4 937 prompt tokens now, against
4 905 and 4 899-4 905 in v0.2 (`ask-user.md`): about +11 tokens on V and +30 on C, the longer first sentence plus the
temporary path. The skills index reached the prompt only in the two overlay runs of §4.

## 2. Checks

### Reasoning budget (`thinking_budget_check`, 28 calls, 0 retries)

This script calls the API directly (not the binary), so it measures the models, not the harness. Reasoning tokens:

| Model | No budget (now / v0.2) | 1024 | 4096 | Verdict 1024 / 4096 now | v0.2 |
|---|---|---|---|---|---|
| Ultra | 6 876, 6 138 / 7 023, 5 032 | 1 023 ×2 / same | 4 095 ×2 / 4 095, 3 122 | fail (wrong answer) / pass | pass / pass |
| Super-VL | 3 351, 1 755 / 2 751, 3 974 | 1 023 ×2 / same | 4 095, 3 791 / 4 095, 2 258 | pass / inconclusive | pass / inconclusive |
| Nano Omni | 4 029, 3 356 / 4 623, 15 350 | 1 023 ×2 / same | 4 095 ×2 / 4 095, 3 979 | fail (wrong) / inconclusive | fail / pass |
| Lightning | 8 053, 16 384 (`length`) / 8 677, 13 086 | 1 023 ×2 / same | 4 095 ×2 / same | pass / pass | fail (`length`) / pass |

The cap holds on every call (1 023 and ≤ 4 095); the verdict letters change only by answer correctness at the cap,
which is run-to-run noise at n = 2. Nano Omni's tool run gave `tool_calls` with no parseable call (v0.2: parsed).
`verified_budgets` need no change.

### Plan mode (`plan_mode_check`, 13 runs, 36 calls, 0 retries)

| Model | V (vague) now | V v0.2 | C (py-fix) now | C v0.2 |
|---|---|---|---|---|
| Lightning | **pass (flaky, 2/3)**: asked, asked; run 2 asked in prose (4 options as a numbered list, no `ask_user` call) | pass 2/2 | pass 2/2 (planned, 2 numbered steps) | pass 2/2 |
| Bolt | pass 2/2 | pass 2/2 | pass 2/2 (4 steps each) | pass 2/2 |
| Ultra | pass 2/2 | pass 2/2 | pass 2/2 (5 and 3 steps) | pass 2/2 |

No file changed in any run; 4 `plan mode` denies (`python3 -m unittest`), as in v0.2 (6).

### `ask_user` outside plan mode (`ask_user_check`, 13 runs, 83 calls)

| Model | V now | V v0.2 | C now | C v0.2 |
|---|---|---|---|---|
| Lightning | **pass (flaky, 2/3)**: asked, asked in prose, asked | **fail 0/2** (never asked, built the page) | pass 2/2 | pass 2/2 |
| Bolt | pass 2/2 | pass 2/2 | fail 2/2 (8-step cap) | fail 2/2 (same) |
| Ultra | pass 2/2 | pass 2/2 | pass 2/2 | pass 2/2 |

Lightning improved on V (0/2 → 2/3 through the tool; the third run asked too, in text). The "general-purpose agent"
sentence is the only change on this path, so it may be the cause; n is too small to claim it.

## 3. The 23-task suite (Ultra and Lightning, once each)

`eval/run.py --tier all`, 25 steps / 300 s (base) and 40 / 600 s (hard), `provider.requests_per_minute: 20`
(deviation, EV-LIVE.md 3). C# and Go are SKIPPED (no `dotnet`/`go` on the host), as in every earlier report: 19 runs
per model. Baseline: [`tuning5.md`](tuning5.md) round 5 (3 runs per hard task; steps as median [min-max]) and the base
tier 8/8 for both models; `hard-skill-convention` without its skill: [`extensions.md`](extensions.md) B2.3 control.

| Task | Ultra v0.2 | Ultra now (steps) | Ultra steps v0.2 | Lightning v0.2 | Lightning now (steps) | Lightning steps v0.2 |
|---|---|---|---|---|---|---|
| c-feature | pass (8/8 tier) | PASS 14 (300 s cap, host stall) | – | pass | PASS 8 | – |
| c-fix | pass | PASS 17 (300 s cap, host stall) | – | pass | PASS 8 | – |
| cpp-feature | pass | **FAIL 16** (300 s cap, host stall); reruns **PASS 8, PASS 6** | – | pass | PASS 8 | – |
| cpp-fix | pass | PASS 12 | – | pass | PASS 11 | – |
| py-feature | pass | PASS 6 | – | pass | PASS 8 | – |
| py-fix | pass | PASS 6 | – | pass | PASS 11 | – |
| rust-feature | pass | PASS 7 | – | pass | PASS 12 | – |
| rust-fix | pass | PASS 13 | – | pass | PASS 9 (300 s cap after the fix) | – |
| hard-c-build | 3/3 | PASS 15 | 12 [7-13] | 3/3 | PASS 13 | 16 [14-16] |
| hard-c-search | 3/3 | PASS 19 | 17 [17-20] | 2/3 | **FAIL 28** (600 s); reruns **PASS 39, FAIL 14** (600 s) | 34 [34-40] |
| hard-cpp-long | 3/3 | PASS 5 | 6 [5-7] | 3/3 | PASS 8 | 7 [7-10] |
| hard-cpp-long2 | 2/3 | PASS 18 | 12 [5-15] | 1/3 | PASS 13 | 27 [14-27] |
| hard-cpp-multi | 3/3 | PASS 11 | 17 [11-27] | 3/3 | PASS 21 | 20 [19-40] |
| hard-py-multi | 2/3 | PASS 22 | 24.5 [24-25] | 3/3 | PASS 25 | 25 [23-36] |
| hard-py-search | 3/3 | PASS 12 | 11 [9-11] | 3/3 | PASS 8 | 12 [10-17] |
| hard-py-search2 | 3/3 | PASS 28 | 28 [26-34] | 3/3 | PASS 31 | 30 [25-34] |
| hard-rust-build | 3/3 | PASS 23 | 17 [16-18] | 3/3 | PASS 23 | 17 [16-36] |
| hard-rust-long | 3/3 | PASS 34 | 23 [21-33] | 1/3 | PASS 34 | 40 [27-40] |
| hard-skill-convention (no skill) | 0/5 | FAIL 7 | – | 0/5 | FAIL 8 | – |

| Totals | Ultra now | Ultra v0.2 | Lightning now | Lightning v0.2 |
|---|---|---|---|---|
| Base tier (8) | **7/8** (8/8 with the reruns) | 8/8 | **8/8** | 8/8 |
| Base steps / tool errors / reasoning tok / wall s | 91 / 0 / 5 815 / 1 358 | 61 / 0 / 4 461 / 387 | 75 / 0 / 17 427 / 691 | 84 / 4 / 18 642 / 294 |
| Hard tier (10, without the skill task) | **10/10** | 28/30 runs | **9/10** | 25/30 runs |
| Hard steps / tool errors / reasoning tok / wall s | 187 / 0 / 28 522 / 1 852 | – | 204 / 4 / 66 791 / 2 025 | – |
| Retries (429/5xx) | 0 | – | 1 | – |
| API calls (steps + retries) | 285 | – | 288 | – |

### The two first-run failures, from the traces

- **Ultra cpp-feature (host, not model).** The model's edit was right (both reruns, and the same code, pass). Every
  `./test_matrix` it ran hung until bash's timeout (6 times, 120 s down to 10 s), and the runner's own check timed out
  at 300 s too; minutes later the same binary ran in 0.3 s. All four C/C++ base tasks of the Ultra run hit the stall
  (5, 6, 2 and 6 bash timeouts), which is why their step and wall numbers above are high; no other run did. Fresh
  executables in the temp dir stalled for about 25 minutes (06:00-06:25): a host effect (macOS first-launch checks are
  the likely cause; not proven). Reruns 2/2 → **not a regression**.
- **Lightning hard-c-search (model).** Run 1 wrote five throw-away C programs under `/tmp` to debug the CSV split, ran
  out of the 600 s budget at step 28 with 3 checks failing; rerun 1 passed in 39 steps (511 s); rerun 2 spent its
  600 s on 14 steps of reading and three `todowrite`s (long reasoning steps, 1 000-4 200 completion tokens each).
  1 of 3, against 2 of 3 in v0.2 and in the round before: the known slow task for Lightning (tuning5 "c-search L 30
  [22-40] steps, 403 s"). One rerun passed → **not a regression** by the rule.

## 4. Skills index and trust line (overlay runs)

`hard-skill-convention` with its own skill (`--overlay eval/tasks/hard-skill-convention/extensions`, a project skill in
`.hae/skills/`), one run per model, so the SK2 index is in the request:

| Model | Now | v0.2 (`extensions.md` B2.3) |
|---|---|---|
| Ultra | `skill {"name": "billing-conventions"}` first, PASS (8 steps) | 10/10 loaded, 10/10 pass |
| Lightning | never called `skill`, FAIL (7 steps) | 0/10 loaded, 0/10 pass |

Same as v0.2: the SK2 index format did not change either model's behaviour. No `trust_pending` event in any of the 70
runs: a project skill is not a trust item and the suite has no project MCP server, so the TR2 line was never sent
(its text is pinned by a snapshot test only).

## 5. Reminders

| Kind | Ultra (19 + 3 runs) | Lightning (19 + 3 runs) | Plan / ask checks (26 runs) |
|---|---|---|---|
| `announced_intent` | 0 | **1** | 0 |
| … by the new colon rule | 0 | 0 | 0 |
| … by a Spanish or Chinese phrase | 0 | 0 | 0 |
| `verify_edits` | 3 | 2 | 0 |
| markup, empty answer, degenerate, failed command, repeated error, cut-off | 0 | 0 | 0 |

The one `announced_intent` (Lightning cpp-fix, step 9) is a **false positive of an old English phrase**: the answer
ended "… causing out-of-bounds array access on subsequent pops. Now it properly wraps around the circular buffer." and
`"now i"` matches the start of "now **it**". The model answered with one more check and ended (PASS, 11 steps). One
Lightning answer did end with a colon ("Now update `test_cli.py` to include `csv` in the help text expectations:",
hard-py-multi step 20) but in the same step as a tool call, so no reminder was due; the colon rule saw nothing to
fire on. The Spanish V prompts got Spanish answers and Spanish `ask_user` questions with no reminder.

**Proposed fix (not applied; the task forbids engine changes):** in `crates/hae-core/src/run.rs::announces_next_step`,
an ASCII phrase matches only when no letter or digit follows it (the Chinese phrases keep plain substring matching,
since Chinese has no spaces between words):

```rust
let ends = |rest: &str, p: &str| !p.is_ascii() || !rest.starts_with(|c: char| c.is_alphanumeric());
PHRASES.iter().any(|p| {
    (last.starts_with(p) && ends(&last[p.len()..], p))
        || [format!(" {p}"), format!("，{p}")].iter().any(|q| {
            last.match_indices(q.as_str()).any(|(i, m)| ends(&last[i + m.len()..], p))
        })
})
```

plus the test line `assert!(!announces_next_step("Fixed the wrap. Now it properly wraps around the buffer."));`.

## 6. Verdict classes

| Class | Ultra (19) | Lightning (19) | M2 control v0.2, 4 hard tasks × 3 (`verdict.md`) |
|---|---|---|---|
| `checked` | 16 | 17 | Ultra 7, Lightning 7 of 12 |
| `unchecked` | 0 | 0 | Ultra 5, Lightning 4 |
| none (timeout) | 3 | 2 | Lightning 1 other end |

Every completed turn ran a check after its last change. The task mix differs from M2 (all 19 tasks vs 4 hard ones),
so the absence of `unchecked` is a fact of these runs, not a measured improvement.

## 7. Budget

| Part | Runs | API calls |
|---|---|---|
| `thinking_budget_check` | – | 28 (≤ 40) |
| `plan_mode_check` | 13 | 36 |
| `ask_user_check` | 13 | 83 |
| Suite, Ultra | 19 (+4 SKIPPED) | 285 |
| Suite, Lightning | 19 (+4 SKIPPED) | 288 |
| Reruns (4) and skill overlays (2) | 6 | 82 |
| **Total** | **44 suite runs (≤ 50)** + 26 check runs | **802 (≤ 1 500)** |

## 8. What I propose (no change made)

1. The word-boundary fix of §5 (one false positive in 70 runs; harmless today).
2. Nothing for the base prompt: the "general-purpose agent" sentence shows no cost on either model.
3. For Lightning's habit of asking in prose (2 of 6 V runs across both checks), the tool line could end with one
   sentence; measure before adopting: `QUESTIONS_LINE` += ` Ask through ask_user, not in your reply text.`
4. Re-measure the C/C++ base tasks on Ultra when convenient: their step and wall numbers here carry the host stall.
