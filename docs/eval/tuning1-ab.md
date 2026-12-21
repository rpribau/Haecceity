# Nemotron eval: tuning round 1, A/B experiments

**Date:** 2026-11-12. **Question:** [tuning1.md](tuning1.md) recommendations 2 and 3. Does round 1 cause Bolt's pseudo
tool-call markup (T6-001 (`docs/bugs/T6-001.md`))? Which Lightning `reasoning_budget` should ship?

**Harness:** 5 `cargo build --release` binaries from `8ecbf45` (this branch's HEAD; the same code as `860f6cb` under
`crates/`), each copied to a temp dir. The source changes were temporary and not committed:

| Binary | Change from HEAD | Step-1 prompt tokens (run 1, 4 tasks) |
|---|---|---|
| control | none | 3,778-3,810 |
| P | the 2 base-prompt lines from `bb4e29e` removed ("Keep working until the task is verified. Do not end your turn after describing what you will do." and "When the verify command passes, reply with a short summary. …") | 3,733-3,759 |
| E | `edit` description reverted to its text before `873ba1b` | 3,677-3,705 |
| PE | both | 3,630-3,657 |
| N | Lightning's built-in `reasoning_budget: Some(2048)` set to `None` (experiment B only) | n/a |

Each run used `eval/run.sh --nemo <binary>` as in [tuning1.md](tuning1.md): `nemo run --format json --auto` in one fresh
temp dir per task, 25 steps, 300 s. Bolt ran 4 variants × 3 rounds × 4 fix tasks = 48 runs, interleaved by round
(control, P, E, PE, then the next round), so all variants saw the same API conditions. Lightning ran 3 budgets × 2
rounds × 2 tasks = 12 runs, at the same time. **No 429s, no retries, no `error` events.** Every process exited 0, except
one Lightning run killed at the 300 s timeout. The raw logs are in `eval/results/ab-{bolt,lt}-*` (gitignored).

## Experiment A: Bolt (`nvidia/nemotron-3.5-bolt-e4b`) pseudo tool-call markup

"Markup" counts runs in which a tool-less step's text starts with `<execute_…>`, `<tool_call>` or `<function=`. Each cell
gives the result and steps per round (`m` = markup).

| Variant | Prompt lines | Edit desc | Markup runs | Empty-text runs | Ended at step 1-2 | Passes |
|---|---|---|---|---|---|---|
| control | new | new | **7/12** | 0 | 7 | 4/12 |
| P | removed | new | **2/12** | 0 | 2 | 8/12 |
| E | new | old | **10/12** | 0 | 10 | 2/12 |
| PE | removed | old | **0/12** | 0 | 0 | 9/12 |

| Task | control | P | E | PE |
|---|---|---|---|---|
| c-fix | P(11) F(1m) P(10) | F(1m) P(8) P(10) | F(1m) P(9) F(1m) | P(9) P(8) P(12) |
| cpp-fix | P(8) P(10) F(1m) | F(1m) F(13) P(13) | F(1m) P(8) F(1m) | P(10) P(8) F(7) |
| py-fix | F(1m) F(1m) F(1m) | P(16) P(20) P(22) | F(1m) F(1m) F(1m) | P(14) P(20) P(23) |
| rust-fix | F(1m) F(25) F(1m) | F(25) P(25) P(25) | F(1m) F(1m) F(1m) | F(25) P(21) F(23) |

All 19 markup runs ended at step 1, and each one was the first and only step. Every markup run failed, and no run ended at step 1-2 for
any other reason. The shapes match tuning 1: `<execute_tool>\nglob{pattern: "**/*.py"}\n</execute_tool>`,
`<execute_bash>\nls -R\n</execute_bash>`, `<execute_bash>\ncommand: ls -F\ndescription: …\n</execute_bash>`, and a new
one, `<execute_commands>\n  <command>glob --pattern "src/**/*.rs"</command>…`. No empty answers appeared in the 48 runs.

Each factor, pooled over the other (two-sided Fisher exact test):

| Factor | Markup with | Markup without | p |
|---|---|---|---|
| The 2 prompt lines (control + E vs P + PE) | 17/24 | 2/24 | 2 × 10⁻⁵ |
| New `edit` description (control + P vs E + PE) | 9/24 | 10/24 | 1.0 |
| Within the new prompt: control vs E | 7/12 | 10/12 | 0.37 |
| Within the old prompt: P vs PE | 2/12 | 0/12 | 0.48 |

**Conclusion A: the 2 prompt lines cause the markup. The `edit` description does not.** With the lines, Bolt wrote
markup at step 1 in 17 of 24 runs. Without them, it did so in 2 of 24. That is far outside sampling noise, and it agrees
with tuning 1's 9/24 and the at most 1/24 before round 1. The edit description makes no difference (9/24 vs 10/24). It is
not prompt length either: E's step-1 prompt is ~100 tokens shorter than control's, and E has the most markup. Passes
follow the markup: 6/24 with the lines and 17/24 without. py-fix goes from 0/6 to 6/6. **Remove both lines for Bolt**,
or for all models (see below), and still fix T6-001: PE was 0/12, but P was 2/12, so markup happens without them too.

What 12 runs per variant cannot tell:
- **Which of the 2 lines** does it. They were removed together. A guess, untested: "Do not end your turn after describing
  what you will do" pushes Bolt to act in the text itself.
- **Whether the edit description has a small effect.** A difference of a few runs in 24 would not be visible. The
  within-prompt comparisons (p 0.37 and 0.48) are noise.
- **What removing the lines costs Ultra and Lightning.** The stop-condition line had a small, within-noise effect for them
  in tuning 1 (Ultra 53 steps vs 54-57). Neither was run here, and neither ever wrote markup.
- **Feature tasks.** Tuning 1 saw the markup only on fix tasks, so only those were run.
- The pass rates (4, 8, 2, 9 of 12) depend mostly on the markup count. Beyond that, 12 runs cannot rank P and PE.

## Experiment B: Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`) reasoning budget

`ModelOverride.reasoning_budget` is an `Option<u32>`, and the engine resolves it as `override.or(model default)`
(`crates/nemo-core/src/run.rs:775`). So config can raise or lower the budget but **cannot unset it**. 2048 is the control
binary's built-in default (no override). 8192 is the control binary with `NEMO_CONFIG` pointing to
`{"models":{"nvidia/nemotron-3.5-lightning-30b-a3b":{"reasoning_budget":8192}}}`. That layer merges under the runner's
`NEMO_CONFIG_CONTENT`, which does not set `models`. "None" is **binary N**, a build with the 2048 default removed, so no
`reasoning_budget` is sent. "Capped" counts steps whose reasoning tokens reached budget − 1. The 8192 override took
effect: its peak step used 7,316 reasoning tokens, above the 2048 cap.

| Budget | Task | Result | Steps | Reasoning tok | Wall s | Capped steps | Peak step reasoning |
|---|---|---|---|---|---|---|---|
| 2048 | cpp-fix | PASS / PASS | 10 / 11 | 3,211 / 5,201 | 62.6 / 116.1 | 1 / 1 | 2,047 / 2,047 |
| 2048 | rust-fix | **FAIL (timeout 300 s)** / PASS | 17 / 15 | 11,773 / 6,592 | 300.0 / 136.8 | 3 / 1 | 2,047 / 2,047 |
| 8192 | cpp-fix | PASS / PASS | 10 / 11 | 5,039 / 2,320 | 274.0 / 67.7 | 0 / 0 | 3,438 / 1,365 |
| 8192 | rust-fix | PASS / PASS | 9 / 10 | 4,833 / 10,591 | 88.0 / 180.4 | 0 / 0 | 3,983 / 7,316 |
| none | cpp-fix | PASS / PASS | 8 / 8 | 4,298 / 4,187 | 90.8 / 82.5 | 0 / 0 | 3,022 / 3,074 |
| none | rust-fix | PASS / PASS | 9 / 16 | 5,207 / 5,089 | 88.4 / 141.6 | 0 / 0 | 4,328 / 1,626 |

| Budget | Passes | Steps | Reasoning tok | Wall s | Capped steps |
|---|---|---|---|---|---|
| 2048 | 3/4 | 53 | 26,777 | 615.5 | 6 |
| 8192 | 4/4 | 40 | 22,783 | 610.1 | 0 |
| none | 4/4 | 41 | 18,781 | 403.3 | 0 |

The 8192 cpp-fix run 1 took 274 s for 10 steps and 5,039 reasoning tokens. That run alone accounts for most of 8192's wall
time, and its token count does not explain it (likely API latency). Without it, 8192 is close to "none".

**Conclusion B: ship no budget. Remove Lightning's `reasoning_budget: Some(2048)` from `nemo-provider/src/models.rs`.**
2048 is the only budget with capped steps (6) and the only failure: rust-fix run 1 hit the cap 3 times and ran out of
time at step 17. That repeats tuning 1's pattern (rust-fix 21 steps, 286 s). Without a budget, no step reasoned past
4,328 tokens, and the totals were the lowest (41 steps, 18.8k reasoning tokens, 403 s). The per-step cap bought no
saving, so there is no case for keeping one. 8192 never capped either, and with 4 runs it cannot be told apart from no
budget. Use it only if a hard per-step ceiling is wanted as a guard.

What 4 runs per budget cannot tell:
- **Whether "none" beats 8192.** The differences are one slow run (274 s) and one long rust-fix (10.6k reasoning). Both
  are within single-run noise.
- **Whether 2048 lowers the pass rate.** 3/4 against 4/4 is one run. The evidence against 2048 is the mechanism, seen in
  both tuning 1 and here: capped steps, then more steps and more reasoning.
- **Other tasks.** Only the 2 tasks that hit the cap in tuning 1 were run. The other 6 rarely reason past 2k.

## Recommendations

1. Remove the 2 prompt lines from `bb4e29e` (`crates/nemo-core/src/prompt.rs`), at least for Bolt. Then re-check
   Ultra and Lightning on all 8 tasks, since the stop-condition line was meant for them.
2. Keep the `873ba1b` `edit` description. It has no effect on the markup.
3. Still fix T6-001 (tuning1.md recommendation 1): without the lines, the markup still appeared in 2 of 24 runs.
4. Remove Lightning's built-in `reasoning_budget` (2048 → `None`). Optionally, make `ModelOverride.reasoning_budget` able
   to turn off a built-in default (today, config cannot unset it).
