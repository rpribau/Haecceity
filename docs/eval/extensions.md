# v0.1 extensions: measurement round (F15)

**Date:** 2026-11-20 to 2026-11-21. **Design:** `../design/V0.1-EXTENSIONS.md`, eval plans of
§B2 (skills), §B3 (subagents), §B4 (hooks), §B6 (`learned.md`), §B7 (LSP) and the cut triggers of §F.
**Raw logs:** `eval/results/f15-*` (gitignored), one directory per run, named `f15-<model>-<task>-<arm>-r<round>`.

## Set-up

**Binaries.** Every binary was a copy of a release build, run through `eval/run.py --nemo <copy>`.

| Binary | Built from | Used for |
|---|---|---|
| `nemo` | `24e3e1b` (main after F8) | All comparisons except B6 |
| `nemo-merged` | `5d5fc7b` (main after the T27/T28/T29 fixes, merged into this branch on the coordinator's instruction) | B6: `/learn` tries 3 and 4 (only one was needed) and both arms of the `learned.md` A/B |
| `nemo-pleasefix` | `24e3e1b` + the LSP header line replaced by OpenCode's `LSP errors detected in this file, please fix:` | E8 wording arm (`lspfix`) |
| `nemo-plainskills` | `24e3e1b` + the `skill` listing written as `Available skills:` / `- name: description` lines instead of `<available_skills><skill>…` tags | B2.1 changed-text re-run (`skills3plain`) |
| `nemo-skilltext` | `24e3e1b` + a firmer `skill` description (text in B2.3 below) | B2.3 changed-text re-measure |
| `nemo-skillsys` | `24e3e1b` + a system-prompt note listing the skills (text in B2.3 below) | B2.3 second re-measure |

The four variants exist only as measurement builds in a scratch directory. No product code or prompt was changed in
the repository. Between `24e3e1b` and `5d5fc7b` nothing the model sees changed in these configurations: the diff of
`skill.rs` and `nemo-lsp` adds trust checks only. So the B6 arms are comparable with each other, and the earlier
comparisons stand as the coordinator ruled.

**Runner.** `eval/run.py` with the F13 flags: `--overlay` for skills, the explore agent and `compile_flags.txt`, and
`--config` for hooks and LSP. Hard tasks ran at 40 steps and 600 s, base tasks at 25 steps and 300 s. Each run had a fresh
temp dir and `--auto`, and its own `XDG_CONFIG_HOME`/`XDG_STATE_HOME`. A driver script ran **strictly one `nemo run` at a
time**. Within each task and round, the arms ran back to back, and their order rotated by round and task, so that
rate-limit waves hit every arm alike. Control runs are shared: the hard-tier control of round *r* is the control for
skills, the explore subagent, hooks and LSP on that task. The driver would discard and repeat a run that ended on an API
or transport error; none did.

**Models.** The design names the model per comparison. B2.1 uses Bolt (`nvidia/nemotron-3.5-bolt-e4b`). Every other plan
says "Ultra and Lightning", so both `nvidia/nemotron-3.5-lightning-30b-a3b` (the owner's target) and
`nvidia/nemotron-3-ultra-550b-a55b` ran.

**Free checks before any API call.**

- `eval/run.sh --verify --tier all`: every runnable task OK (C# and Go skipped: not installed).
- `nemo extensions` on every fixture found the 3 irrelevant skills, the billing skill, the `explore` agent, the hook
  (`trusted`, from `NEMO_CONFIG_CONTENT`) and LSP `enabled`.
- A local mock of the chat API (scratch script, not committed) ran each arm end to end without the model. It checked:
  `skill` and `task` in the tool list with the expected text, a scripted `skill` and `task` call, the `turn_end` hook
  continuing 3 times and then stopping, and LSP blocks on a scripted bad edit. The mock found two problems:
  1. **rust-analyzer does not run on this host.** `~/.cargo/bin/rust-analyzer` is the rustup proxy, and the component is
     not installed (`error: Unknown binary 'rust-analyzer' in official toolchain`). Every Rust edit gave the error event
     `LSP rust-analyzer failed: initialize failed: server exited`. Installing it is not allowed, so **the Rust LSP arms
     (hard-rust-long, hard-rust-build) were not run**. Separately, `nemo extensions` reports such a proxy as
     `enabled (on PATH)`, which is misleading (see Defects).
  2. **clangd with no compile flags reports false errors on every C++ task.** clangd's default standard is older than
     C++17, so a one-line probe edit of `records.cpp` returned `no template named 'variant' in namespace 'std'`,
     `Unknown type name 'Record'`, … (20 errors, cut at the cap). It did the same on `manifest.cpp` and `scheduler.cpp`.
     A user without `compile_commands.json` or `compile_flags.txt` gets this on every edit. For the A/B, the LSP arms
     of the three C++ tasks got the overlay `eval/fixtures/extensions/clangd-cxx17/compile_flags.txt` (`-std=c++17`,
     `-Wall`; added in this package), and the probe then showed only the planted error. hard-c-build needs no flags:
     its `bool` error is the task's real bug. No model ever opened `compile_flags.txt` (0 tool calls name it).
- Design note confirmed by the mock: the server starts on the first `edit`/`write` of a matching file. That first edit
  never gets diagnostics.

**Machine sleep.** The Mac went into idle sleep 20 minutes into the first session (20:28). One Bolt run spanned the
sleep: `rust-fix control r2`, 282 s wall, with transport errors on wake. It is excluded and was repeated
(`r2redo`, `FAIL` at 13 steps, `permission_rejected`, the same end as before). From then on the driver ran under
`caffeinate -i -s`, and no further sleep occurred.

## Totals

| | Bolt | Lightning | Ultra | All |
|---|---|---|---|---|
| `nemo run` invocations counted | 61 | 142 | 137 | **340** |
| … plus `/learn` invocations (not A/B runs) | – | 4 | – | 4 |
| Wall time, sum of runs | 1.2 h | 3.4 h | 7.8 h | **12.4 h** |
| `429`/transport retries | 3 | 4 | 2,156 | 2,163 |
| Backoff time (sum of `delay_ms`) | 0 h | 0 h | 4.2 h (53 % of Ultra's wall) | 4.2 h |
| Runs discarded for API/transport errors | 0 | 0 | 0 | **0** |
| Runs excluded for another reason | 1 (machine sleep, repeated) | 0 | 0 | 1 |
| Runs ended by the 600 s timeout | 0 | 0 | 0 | 0 |

Ultra was rate-limited throughout (≈16 retries per run). Lightning was not, the reverse of tuning 5. Every retry
recovered, and no run timed out, so the backoff costs Ultra time but no results. Wall-time comparisons below are given
per model. Ultra's include about 50 % backoff in every arm, which makes them noisy.

**Prompt cost per request, measured.** This is the `prompt_tokens` of each run's first request, treatment minus the
control of the same task, rounded over tasks:

| Feature as configured here | Added prompt tokens per request |
|---|---|
| 3 irrelevant skills (`skill` tool + listing) | +261 (Lightning, Ultra); +245 (Bolt) |
| 1 project skill (billing-conventions) | +184 |
| `task` tool with one agent (`explore`) | +296 |
| `turn_end` hook | 0 (reminder only on exit 2; never happened) |
| LSP enabled | 0 until a file has errors; ≈25 + 12 per error when it does |
| `learned.md`, the approved 2 lines | ≈95 (366 bytes, in the system prompt) |

## Smallest effects these samples can detect

Two-sided Fisher exact test, p < 0.05, against the observed control:

| Comparison | n per arm | Control | Treatment would have to reach |
|---|---|---|---|
| Bolt markup runs | 24 vs 24 | 0 | ≥ 5 (12 vs 12: ≥ 5; the original regression was 17/24) |
| Hard-tier passes, Lightning | 30 vs 30 | 26 | ≤ 18 (an 8-pass drop) |
| Hard-tier passes, Ultra | 30 vs 30 | 30 | ≤ 24 |
| Subagent, hook, LSP passes | 9–12 vs 9–12 | 8/9–12/12 | a drop of 5+ passes |
| `learned.md` passes | 6 vs 6 | 6 | ≤ 1 |
| Skill load / pass rate | 5–10 vs 5 | 0 | ≥ 3–4 of 5 |

Every pass-rate verdict below is therefore "no large regression"; none can show a small one. The design's ±2-pass and
±10 % thresholds are inside the noise of these samples, as `[audit 15]` warned. The mechanism counts (markup, tool use,
firings) are what carry the verdicts.

## B2. Skills

### B2.1 Presence cost on Bolt

Tasks: py-fix, rust-fix, c-fix and cpp-fix (the 4 runnable base fix tasks). Arms: control vs. the 3 irrelevant skills.
Rounds 1–3 are the design's 12 runs per arm. R1 was then triggered, so rounds 4–6 re-ran the control, the current text
and a changed text, interleaved.

| Arm | Runs | Markup runs | Ended at step ≤ 2 | Passes | Steps | `skill` calls |
|---|---|---|---|---|---|---|
| Control, rounds 1–3 | 12 | **0** | 0 | 7 | 199 | – |
| Skills (current text), rounds 1–3 | 12 | **3** | 0 | 5 | 176 | 0 |
| Control, rounds 4–6 | 12 | 0 | 0 | 8 | 197 | – |
| Skills (current text), rounds 4–6 | 12 | **0** | 0 | 9 | 182 | 0 |
| Skills, plain-list text, rounds 4–6 | 12 | **3** | 0 | 7 | 183 | 0 |
| **Control, all** | 24 | **0** | 0 | 15 | 396 | – |
| **Skills, current text, all** | 24 | **3** | 0 | 14 | 358 | 0 |

The control row has 24 counted runs: the slept-through run is replaced by its repeat.

Fisher: current text 3/24 vs 0/24, p = 0.23. Any skill text 6/36 vs 0/24, p = 0.07. Plain text 3/12 vs 0/24, p = 0.03
(post hoc, pooled control).

**Transcripts.** All 6 markup runs have the same shape: step 1 is text such as `<execute_tool>⏎glob{pattern: "**/*.py"}⏎
</execute_tool>` or `<execute_bash>⏎ls -R⏎</execute_bash>`, the `markup` reminder fires, and the model then calls the
tool. On py-fix (4 of the 6) the next calls are `glob` with `{}` (no `pattern`), repeated until the doom-loop guard
ends the turn `permission_rejected` at step 8. This is the tuning1-ab failure mode. Bolt never called `skill` (0/36),
so the skills themselves were never used, only listed. No unknown tool names, no malformed `skill` arguments.

**Verdict against R1.** Rounds 1–3 gave markup 3 vs 0, which is exactly the trigger ("treatment markup ≥ control + 3").
The design's response is "change the description and re-run once". The changed text (plain list, no XML-like tags)
gave 3/12 vs 0/12 again, so it did not remove the effect, and the current text gave 0/12 in the same rounds. The effect
is real enough to report and too small to measure precisely (p = 0.07 pooled). Passes are not affected
(14/24 vs 15/24). **Verdict: keep the feature with its current text, and document skills as "experimental on Bolt:
may increase tool calls written as text"** (the R1 branch "if still regressing"). Bolt is already listed as "not
recommended for the build agent". The plain-list text is **not** proposed.

### B2.2 Presence cost on Lightning and Ultra (hard tier)

10 hard tasks × 3 rounds, control vs. the 3 irrelevant skills:

| Model | Arm | Passes | Steps | Reasoning tok | Wall s | Markup runs | Unknown tools | Spurious `skill` calls |
|---|---|---|---|---|---|---|---|---|
| Lightning | control | 26/30 | 695 | 242,767 | 3,064 | 0 | 0 | – |
| Lightning | skills | **28/30** | 729 (+4.9 %) | 234,010 (−3.6 %) | 2,969 | 0 | 0 | **0/30 runs** |
| Ultra | control | 30/30 | 566 | 116,835 | 7,349 | 0 | 0 | – |
| Ultra | skills | **30/30** | 500 (−11.7 %) | 93,730 (−19.8 %) | 6,958 | 0 | 0 | **0/30 runs** |

Thresholds (§B2 plan 2): passes within ±2 ✔ (Lightning +2, p = 0.67; Ultra ±0). Steps and reasoning within ±10 % ✔ for
Lightning. For Ultra both moved down by more than 10 %, i.e. outside the band in the harmless direction. With no
`skill` call in any run, that is run-to-run spread (Ultra's steps on one task vary up to 3× between runs, e.g. hard-cpp-long2 7–26), not an effect.
Spurious `skill` calls: 0 of 60 ✔ (threshold: more than 2 of 30). **Verdict: no regression; keep as designed.**

### B2.3 Use (`hard-skill-convention`)

The skill states rules the code does not show. The hidden test checks them, so a run that does not read the skill
cannot pass (control 0/10 across both models, confirming the task).

| Model | Arm (binary) | Runs | `skill` called before the first edit | Passes |
|---|---|---|---|---|
| Ultra | control | 5 | – | 0/5 |
| Ultra | skill, current text | 10 | **10/10** (1–2 calls each) | **10/10** (vs 0/5: p = 0.008) |
| Ultra | skill, `skilltext` | 5 | 5/5 | 5/5 |
| Lightning | control | 5 | – | 0/5 |
| Lightning | skill, current text | 10 | **0/10** | 0/10 |
| Lightning | skill, `skilltext` | 5 | **0/5** | 0/5 |
| Lightning | skill, `skillsys` | 5 | **0/5** (1 run read `SKILL.md` with `read`) | 1/5 |

**Transcripts, Lightning.** Every run reads `billing/invoice.py`, `money.py` and the test, then writes something like
"Now I understand the conventions" and implements a discount on the subtotal. One run (r4) had the path
`.nemosentinel/skills/billing-conventions/SKILL.md` in front of it, in a `glob` result, and still did not open it. In the `skillsys` run that passed, the model searched for `SKILL.md` (`glob`, then `bash find`), opened it with
`read`, and followed it: the system-prompt note made it look for the file, not call the tool. Lightning never called
`skill` in 50 runs (B2.2 and B2.3, 0 unknown or malformed calls).

**Transcripts, Ultra.** Every run calls `skill {"name": "billing-conventions"}` right after the first reads and before
any edit, then implements the `DISC-<percent>` line, the replacement rule and the 1–100 check. Two runs called it a
second time (re-reading before the edit), which is harmless.

**Verdict against §B2 plan 3** (keep if the load rate is ≥ 60 % on Ultra **and** Lightning; if < 30 %, change the text and
re-measure). Ultra: 100 %, keep. Lightning: 0 %, so the text was changed and re-measured twice:

- `skilltext` replaced the tool description with "Load a skill: instructions for one kind of task, provided by the
  user or this project. A skill states rules that the code does not show. If the task touches anything a skill below
  describes, call this tool with that skill's name before you edit those files, then follow the instructions it
  returns." Result: 0/5.
- `skillsys` kept the current tool text and appended to the system prompt: "This project has skills: rules the code
  does not show. Before you edit files a skill covers, load it with the `skill` tool and follow it.", followed by
  `- name: description` lines. Result: 0/5 tool calls, 1/5 reading the file by hand.

Neither reaches 30 %. **Verdict: inconclusive for a text fix. No wording tried makes Lightning load skills, so no
text change is proposed** (`skilltext` is harmless on Ultra, 5/5, but brings no gain to justify it). Ship skills as
designed, and state in `docs/EXTENSIONS.md` that Lightning did not load a skill on its own in these runs. A rule
Lightning must follow belongs in `AGENTS.md` (always in the prompt) rather than in a skill. A mechanism that does not
rely on the model choosing to load (for example, injecting a skill's body when a file under the paths it names is
first read or edited) is a v0.2 design question, not measured here.

## B3. Subagents (`explore`, read-only)

hard-py-search, hard-py-search2, hard-c-search × 3, control vs. the `explore` agent overlay:

| Model | Arm | Passes | `task` calls | Child tool calls | Caller steps | Mean peak prompt tok | Wall s | Backoff share |
|---|---|---|---|---|---|---|---|---|
| Lightning | control | 8/9 | – | – | 210 | 18,060 | 1,219 | 0 % |
| Lightning | explore | 9/9 | **0** | 0 | 222 | 17,119 | 1,006 | 0 % |
| Ultra | control | 9/9 | – | – | 181 | 14,294 | 2,889 | 44 % |
| Ultra | explore | 9/9 | **0** | 0 | 182 | 15,100 | 2,984 | 45 % |

Neither model delegated once in 18 runs. The peak-context and wall differences therefore cannot come from the feature:
there was no child, only the +296-token description. They are run-to-run spread. **Verdict against §B3** (keep if passes
are not lowered (±1) and either peak context drops ≥ 20 % **or** use is < 10 % of runs): passes +1 and ±0; use 0 % <
10 %. **Keep as designed**, at the cost of its description. R2 (wall +30 % with no context saving) is not triggered.
The design's question "does delegation lower the caller's context" cannot be answered: there was nothing to measure.
Document that the Nemotron models did not delegate on their own in 36 runs.

## B4. Hooks (`turn_end` running the task's visible check)

hard-rust-long, hard-rust-build, hard-cpp-long2, hard-py-multi × 3, control vs. the hook config:

| Model | Arm | Passes | Ended `completed` with the visible check failing | Hook runs | Continuations (exit 2) | Ended `max_steps` | Steps | Wall s |
|---|---|---|---|---|---|---|---|---|
| Lightning | control | 10/12 | **0** | – | – | 1 | 314 | 1,158 |
| Lightning | hook | 10/12 | 0 | 10 | **0** | 2 | 296 | 1,173 (+1 %) |
| Ultra | control | 12/12 | **0** | – | – | 0 | 270 | 3,122 |
| Ultra | hook | 12/12 | 0 | 12 | **0** | 0 | 234 | 3,242 (+4 %) |

The one control run that ended `completed` and failed (Lightning cpp-long2 r2) passed the visible half of the check
and failed only the hidden round trips (`FAIL hidden round trip: ToteV2 …`), which no `turn_end` hook may run. Every
hook run exited 0 (mean 0.3 s, max 1.1 s). The 4 non-passing runs on these tasks hit the 40-step cap, where no
`turn_end` hook runs (design: not run on `Failed`/`max_steps`). So the case the hook exists for, a turn that claims
completion against a failing visible check (TB2.1 H7), **never occurred in 24 control runs on these tasks with these
models**. The hook had nothing to rescue, and it cost 0.3 s per turn.

**Verdict:** keep (the feature is opt-in, as the design says, regardless). **Do not recommend this hook in the docs
on the strength of this round:** there is no evidence for or against it here, because the failure it targets did not
appear. TB2.1's H7 cases came from a different task set and the sandbox; that is where to measure it.

## B6. `learned.md`

**`/learn` on a failed transcript.** Lightning's failed hard-tier controls were c-search r1, cpp-long2 r2, cpp-multi r1
and rust-long r3. cpp-long2 r2 was chosen because C++ has two sibling hard tasks for the A/B. Ultra had **no failed run
in 105 hard-tier runs**, so there was no Ultra transcript to learn from (see the deviation below). `/learn` ran as
`nemo run --session <id> --auto "/learn"` in a work dir rebuilt from the starter plus the run's diff:

| Try | Binary | Work dir | Result |
|---|---|---|---|
| 1 | `24e3e1b` | scratch copy | No file. 5 `bash` calls (`ls ~/.nemosentinel`, `pwd`, …) denied by the `learn` agent. `write` to `/private/var/folders/…/T/.nemosentinel/learned.md` (the parent of the original work dir) denied as `external_directory`. Ended `max_steps` (10). |
| 2 | `24e3e1b` | re-created at the original path (`…/T/nemo-eval-hard-cpp-long2-e1ppgf45`) | No file. `write` to `…/T/.nemosentinel/learned.md`, again one level above the project root: `Permission denied`. Ended `completed`, with the lines shown only as text. |
| 3 | `5d5fc7b` (T28-001 fixed) | original path | **Wrote `.nemosentinel/learned.md` itself.** First `write` to `/tmp/learned_lesson.md` (denied, `external_directory`), second to `<root>/.nemosentinel/learned.md` (asked, approved by `--auto`). |

In every try the content ignored the template's limits: a `## Lessons learned…` heading, then paragraphs of 214
and 292 characters, then a paragraph with bullet lines. The template says "Each instruction is one line of at most
200 characters". Trying `bash` despite the `learn` agent's `bash * deny` cost 1–5 of the 10 steps in every try. The
guard worked as designed throughout: nothing outside `.nemosentinel/learned.md` was written.

**Approved text.** The coordinator, acting for the owner, approved lines 1 and 3 of the proposal, not line 2 (it
narrated that one run). They were rewritten to the 200-character limit without adding content, and used verbatim
(366 bytes):

```
When fixing V2 decode functions, use specific search patterns with 2-3 lines of surrounding context so they match only the V2 record types, not V1 types with similar patterns.
Verify exact line numbers and context before bulk edits. V1 decode functions read weight_g then volume_ml (encode order); V2 ones read volume_ml then weight_g (wrong) and must match it too.
```

**A/B** on `5d5fc7b`: hard-cpp-long and hard-cpp-multi × 3, without (`controlm`) and with the file as an overlay:

| Model | Arm | Passes | Steps per run | Markup runs | Empty answers |
|---|---|---|---|---|---|
| Lightning | without | 6/6 | 7, 25, 8, 26, 8, 22 (96) | 0 | 0 |
| Lightning | with | 6/6 | 8, 23, 7, 26, 8, 27 (99, +3 %) | 0 | 0 |
| Ultra | without | 6/6 | 6, 10, 7, 28, 6, 13 (70) | 0 | 0 |
| Ultra | with | 6/6 | 6, 12, 7, 17, 6, 12 (60, −14 %) | 0 | 0 |

**Deviation:** the design says to learn from one failed transcript per model. Ultra had none, so Ultra's arm used the
same approved text, which came from a Lightning run. That measures what the design wants to know (learned text does
not hurt) and nothing more.

**Verdict:** no regression, and no markup or empty-answer red flags (R8 not triggered). **Keep loading `learned.md` by
default.** As the design says, 6 runs per arm cannot show a gain: a pass drop would have had to reach ≤ 1/6 to show at
all. The learned lines are about `manifest.cpp`; on cpp-long and cpp-multi they are irrelevant text, so this measures
harm, not help.

**Proposed change (not applied)** to the `/learn` template in `crates/nemo-core/src/learn.rs`. The model aimed outside
the project root in all three tries and ignored the line format. Replace

```
.nemosentinel/learned.md. Append them to .nemosentinel/learned.md (create it if needed) with the edit or write tool,
then show the lines you added.
```

with

```
.nemosentinel/learned.md. Append them to {root}/.nemosentinel/learned.md (create it if needed) with the edit or write
tool: only the instruction lines, no heading, no blank line, no explanation. You cannot run commands in this turn.
Then show the lines you added.
```

where `{root}` is the project root's absolute path, filled in like `{summary}`. Each added sentence answers one observed
error: the relative path (writes to `/tmp` and the parent dir), headings and paragraphs, and the `bash` attempts. Not
measured.

**Note (2026-11-21), not a measurement.** The changed template (applied after this round) was run once by the owner in
the TUI against `nemotron-3.5-lightning-30b-a3b` after two tool errors. It wrote `<project root>/.nemosentinel/learned.md`
at the first try: one instruction line of 112 characters, no heading or explanation. The line had no trailing newline
(the template does not ask for one and `read_learned` does not add one, so a later append may join lines), and it was
generic advice rather than project-specific. One run shows only that this path can work; both observations are known
limits for 0.1.x (`CHANGELOG.md`, `docs/EXTENSIONS.md` §15).

## B7. LSP diagnostics

hard-cpp-long, hard-cpp-long2, hard-cpp-multi and hard-c-build × 3, LSP off (control) vs. on (`lsp`, current wording)
vs. on with OpenCode's wording (`lspfix`, E8). The C++ tasks' LSP arms carry `compile_flags.txt` (see Set-up). The
Rust tasks were not run (rust-analyzer not installed).

| Model | Arm | Passes | Diagnostic blocks (runs) | Errors shown | Edit to that file within 2 calls | Steps to first green build/test (sum; never) | Steps | Wall s |
|---|---|---|---|---|---|---|---|---|
| Lightning | off | 10/12 | – | – | – | 141; 1 never | 236 | 1,166 |
| Lightning | on | 11/12 | **0 (0)** | 0 | – | 149; 0 never | 179 | 834 |
| Lightning | on, "please fix" | 10/12 | **0 (0)** | 0 | – | 154; 0 never | 178 | 996 |
| Ultra | off | 12/12 | – | – | – | 139 | 178 | 2,001 |
| Ultra | on | 12/12 | **1 (1)** | 1 | 1 | 131 | 154 | 1,720 |
| Ultra | on, "please fix" | 12/12 | **0 (0)** | 0 | – | 144 | 165 | 1,668 |

**Transcripts.** The mechanism fired once in 48 LSP-on runs. Ultra, c-build r3, added an include guard to the top of
`parser.h`, and the block said `ERROR [1:2] Unterminated conditional directive`. The next two calls were `read
parser.h`, then an `edit` adding the `#endif`, before any build: a correct, useful reaction to an intermediate state.
In every other run there was nothing to report. Each run's sequence of edits and builds (e.g. Lightning cpp-multi r1:
`E E E E B1 E B0`) shows edits that compiled; the failing builds were test failures or `build.sh` problems. In c-build
the first edit, which carries the real error, is usually `build.sh` or comes before the server is up. A later edit of
`parser.h` already fixes the missing `<stdbool.h>`. No oscillation, no chasing of diagnostics, no false positive
(with the flags file).

**Verdict against §B7** (recommend `lsp.enabled` in the docs only if steps-to-green drops ≥ 15 % with no pass loss and
wall < +20 %): **not met; the mechanism did not fire often enough to measure anything.** Steps-to-green moved +6 %
(Lightning) and −6 % (Ultra). The step and wall drops in the "on" arms (−24 % steps on Lightning) happened with zero
diagnostic blocks, so they are spread, not effect. **Keep `lsp.enabled` default `false` and do not recommend it yet.**
**E8 (wording): inconclusive.** The "please fix" variant never showed a block, so the two wordings were never compared
on what they say. Keep the neutral wording, as decided.

**Proposed doc change (not applied):** in `docs/EXTENSIONS.md`, LSP section, add: "clangd needs your compile flags. In a
project without `compile_commands.json` (CMake `-DCMAKE_EXPORT_COMPILE_COMMANDS=ON`) or `compile_flags.txt`, clangd
guesses, and on C++17 code it reports errors that are not there (`no template named 'variant' in namespace 'std'`).
Those errors reach the model on every edit."

## Defects found (not filed as bug files; for the owner to triage)

1. `nemo extensions` reports `rust-analyzer  built-in  enabled (on PATH)` when `~/.cargo/bin/rust-analyzer` is only
   the rustup proxy, without the component. The first edit then gives `LSP rust-analyzer failed: initialize failed:
   server exited`. `servers::find_program` finds the proxy; the status cannot tell. Low severity: the failure is
   reported once per session.
2. clangd without compile flags floods every C++ edit with up to 20 false errors (above). This is a documentation gap
   rather than a code defect; a code-side option would be to skip the block when the first publish contains a fatal
   "file not found"/standard-library error. That is not proposed for 0.1.
3. `/learn` writes outside the project root, or not at all, on Lightning (B6). The guard holds; the template could be
   clearer (proposed above).

## What could not be measured

- **LSP on Rust** (hard-rust-long, hard-rust-build, both models): rust-analyzer is not installed, and installing is not
  allowed. **Python and TypeScript** LSP: no server installed, UNVERIFIED as the design expected.
- **Whether the LSP block helps or hurts**, and **E8**: 1 block in 48 runs; these tasks and models rarely leave a file
  with errors after an edit.
- **Whether delegation lowers the caller's context** (B3): no delegation happened.
- **Whether the `turn_end` hook rescues false completions** (B4): none happened in the control arm.
- **A gain from `learned.md`** (B6): 6 runs per arm can show only a collapse; the design says so.
- **B6 for Ultra from Ultra's own failure**: Ultra did not fail once on the hard tier.
- **Small pass-rate effects**: see "Smallest effects" above. The design's ±2-pass bands are inside the noise.

## Summary of verdicts

| Feature | Comparison | Numbers | Verdict |
|---|---|---|---|
| Skills, presence | Bolt, 3 irrelevant skills | markup 3/24 vs 0/24 (p = 0.23); changed text 3/12; passes 14/24 vs 15/24 | Keep; document "experimental on Bolt" (R1, still regressing after one text change) |
| Skills, presence | Lightning, Ultra, hard tier | passes 28/30 vs 26/30, 30/30 vs 30/30; 0/60 spurious calls | Keep as designed |
| Skills, use | hard-skill-convention | Ultra loads 10/10, passes 10/10 (control 0/5); Lightning loads 0/10, 0/5 and 0/5 with two changed texts | Ultra: keep. Lightning: inconclusive, no text change helps; document, rules in `AGENTS.md` |
| Subagents | explore on 3 search tasks | 0 `task` calls in 18 runs; passes 9/9 vs 8/9, 9/9 vs 9/9 | Keep (used < 10 %, costs +296 tok/request) |
| Hooks | `turn_end` visible check | 0 continuations in 24 runs; 0 false completions in 24 controls | Keep (opt-in); do not recommend yet: no evidence either way |
| `learned.md` | 2 approved lines, cpp-long/cpp-multi | 6/6 vs 6/6 both models; steps +3 %, −14 %; no markup | Keep loading by default; propose `/learn` template change |
| LSP | 4 C/C++ tasks; Rust not run | 1 block in 48 runs; steps-to-green +6 %/−6 % | Keep default off; do not recommend; E8 inconclusive |
