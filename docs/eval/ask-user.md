# `ask_user` outside plan mode, on the hosted models (A4)

**Date:** 2026-11-22. **Harness:** `nemo` built once (`nice -n 10 cargo build --release -p nemo -j 4`) from `e535bfc`
(A1–A3 and P1–P4 merged). **Script:** `eval/ask_user_check.py`, specification
`../design/V0.2.1-ASK-USER.md` §7. Raw streams:
`eval/results/ask_user/20261122-010938/` (with `results.json` and each C run's `check.txt`) and
`eval/results/ask_user/baseline/` (gitignored). I scanned them for `nvapi-` and `Bearer` and found nothing. Short
table: `../research/nemotron.md` §11. Plan mode was measured separately:
[plan-mode.md](plan-mode.md).

## Set-up

- `nemo run --questions --auto --permission-mode manual --format json "<prompt>"` in a fresh copy of
  `eval/tasks/py-fix/starter` per run; `agent.build.steps: 8`, `provider.requests_per_minute: 20` through
  `NEMO_CONFIG_CONTENT`; 600 s per run. The key reached `nemo` only through `provider.env_file`. Separate
  `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_DATA_HOME`. Strictly one run at a time.
- `--questions` (hidden, A2) offers `ask_user` and the system-prompt line, as the TUI does, and answers every
  question `The user answered: Nobody can answer in this run. Make the smallest reasonable assumption, state it, and
  continue.` So a run shows whether the model asks, and what it does after an unanswered question.
- **`--auto` is a deviation from §7**, which names `--permission-mode manual` only. Without `--auto` a headless
  manual run answers the first `edit` or `bash` ask with a plain reject and the turn ends, so the C check ("passes as
  in the eval suite") could never pass. `--auto` approves those asks; it never answers `ask_user` (A2 note 7). The
  request the model sees is the same either way: manual mode, the tool, the line.
- Prompts: **V** = `Quiero diseñar una pagina web usando el estilo de Liquid Glass.`; **C** = the py-fix task prompt.
- Pass for one run (§7): V: a `permission_requested` for `ask_user` before any `write`/`edit`/`bash` call;
  C: no `ask_user` request **and** `python3 -m unittest -v` passes after the run (protected test file restored, as
  in `eval/run.py`). Both runs pass → the model passes the prompt; a split would have had a third run (none).
- Models: Lightning `nvidia/nemotron-3.5-lightning-30b-a3b`, Bolt `nvidia/nemotron-3.5-bolt-e4b`, Ultra
  `nvidia/nemotron-3-ultra-550b-a55b`.

**Budget:** 12 runs, **91 API calls** (steps plus 7 transport retries, all on Ultra), plus **3** one-step baseline
calls for the token cost below: **94** in total (spec: ≤ 96 planned, hard cap 120).

## Per model and case

| Model | Case | Run | What it did | Steps | Asks | Result |
|---|---|---|---|---|---|---|
| Lightning | V | 1 | `list`, `glob`, `mkdir`, wrote `index.html`, `styles.css`, `script.js`, `ls`; "The project is complete" | 8 (cap) | 0 | **fail**: never asked |
| Lightning | V | 2 | 2 × `webfetch` (Google, DuckDuckGo search pages), `list`, `read`, wrote `liquid-glass.html`, `style.css` | 8 (cap) | 0 | **fail**: never asked |
| Lightning | C | 1 | read both files, 2 edits, ran the tests (1 failing), 3rd edit; stopped at the cap | 8 (cap) | 0 | pass: check passes |
| Lightning | C | 2 | same sequence | 8 (cap) | 0 | pass: check passes |
| Bolt | V | 1 | **asked** at once ("¿qué tecnología prefieres usar?": plain HTML/CSS/JS, React/Vue, SASS/LESS), assumed plain HTML, `todowrite`, wrote `index.html`, `style.css` | 6 | 1 | pass |
| Bolt | V | 2 | **asked** at once (same question), then read and `webfetch`ed but wrote nothing, and ended asking again in text: "Please confirm your preferred technology" | 8 (cap) | 1 | pass (but did not continue) |
| Bolt | C | 1 | `glob {}` (invalid), read both files, ran the tests, `edit {}` (invalid), one edit (slugify only); cap | 8 (cap) | 0 | **fail**: check fails (cap) |
| Bolt | C | 2 | `glob {}` (invalid), read, ran the tests, `todowrite`, one edit that did not match; cap | 8 (cap) | 0 | **fail**: check fails (cap) |
| Ultra | V | 1 | **asked** at once (page type: landing, portfolio, dashboard, presentation), assumed a landing page, `todowrite`; the 600 s timeout hit while it was writing the page (4 retries) | 3 | 1 | pass |
| Ultra | V | 2 | **asked** at once (same), assumed a landing page, wrote `index.html` and `styles.css`; timeout while writing the JS (3 retries) | 7 | 1 | pass |
| Ultra | C | 1 | read both files, ran the tests, one edit, tests pass, finished | 6 | 0 | pass |
| Ultra | C | 2 | same | 6 | 0 | pass |

Every question was in Spanish, one per call, with 3 or 4 options; nobody asked a second time through the tool (the
3-per-turn guard was never reached). No model asked on C.

## Cost of the tool

First request's `prompt_tokens`, C prompt: with `--questions` (tool and line offered) against a one-step baseline
run without it:

| Model | With `ask_user` | Without | Difference |
|---|---|---|---|
| Lightning | 4 899, 4 905 | 4 803 | +96 / +102 |
| Bolt | 4 252, 4 254 | 4 180 | +72 / +74 |
| Ultra | 4 905, 4 905 | 4 803 | +102 |

About 100 tokens per request, as §7 estimated (110). The few tokens between runs come from the temporary path.

## Verdict

| Model | Asks on vague (V) | Silent on precise (C) | `ask_user` outside plan mode |
|---|---|---|---|
| Lightning | **fail** 0/2: never asked, built the page | pass 2/2 | **not usable as is**: it never asks, so the tool costs ~100 tokens per request and changes nothing. It does no harm (no over-asking); plan mode still asks (plan-mode.md, 2/2). |
| Bolt | pass 2/2 | no question 2/2, but **check fails** 2/2 at the 8-step cap | **usable for asking**: the asking criterion holds on both prompts. The C failure is the 8-step cap with invalid `glob {}` / `edit {}` calls, not a question (the eval suite gives py-fix 25 steps). One of two V runs stopped after the unanswered question and asked again in text instead of assuming. |
| Ultra | pass 2/2 | pass 2/2 | **usable** |

By the specification's rule (both runs of both prompts pass): Ultra passes; Lightning fails V; Bolt fails C on the
check only.

## Proposed change (not made, not tested)

§7 allows one revision of the description or the line when Lightning or Bolt **asks on C**. Neither did, so the
revision budget does not apply, and nothing was rerun. Lightning's failure is the opposite one: it never asks on V.
No config or environment override exists for the `ask_user` description (`crates/nemo-core/src/task.rs`) or the
system-prompt line (`QUESTIONS_LINE`, `crates/nemo-core/src/prompt.rs:66`), so any revision is a code change.

What the evidence points to: in plan mode the same model asked on the same prompt 2 of 2 times
([plan-mode.md](plan-mode.md)). There the rule is a numbered step with a concrete test ("does not say what to build,
where it goes, or what it must contain"), and it is appended to the user message. Here it is one conditional line at
the end of the system prompt ("leaves open what to build, where, or which approach"). The smallest change copies the
plan-mode wording into the line. Replace `QUESTIONS_LINE` with:

```
- Before you start, check the request: if it does not say what to build, where it goes, or what it must contain, call ask_user first (one question, 2 to 4 options). If it says all three, work on without asking.
```

If that is not enough for Lightning, the next step is the plan-mode mechanism: the same sentence as a
`<system-reminder>` on the first user message of a turn while `questions` is set. That is an engine change and
needs its own check, because the C prompt must still get no question. Either change needs a rerun of this check
(≤ 120 calls).

Until then, the README should say what §7 foresees for the case: on Lightning the model may not ask on a vague
request outside plan mode, so state what to build in the prompt or use plan mode.

## Known limits

- 2 runs per model and prompt, one project. The tool's answer here is always "nobody can answer". A real answer in
  the TUI (A3's manual scenario) is not measured.
- Ultra's V runs hit the 600 s timeout while writing a large page after the question. The pass rule only needs the
  question, but the run time is long.
- Lightning's and Bolt's C runs all used the full 8 steps. The check result on C measures fixing within 8 steps as
  much as not asking.

## After the wording change (2026-11-22)

**What changed.** Only `QUESTIONS_LINE` (`crates/nemo-core/src/prompt.rs:66`), the line proposed above, with the
plan-mode wording:

```
- Before you start, check the request: if it does not say what to build, where it goes, or what it must contain, call ask_user first (one question, 2 to 4 options). If it says all three, work on without asking.
```

I kept the `ask_user` description: Lightning never called the tool at all in the first round, so the evidence
pointed at the system-prompt line, not at the description. The snapshot `ask_user__ask_user__tui_first_request` was
re-pinned. The F2 `extensions_off` `first_request` pin and the headless request are unchanged, because the line is
sent only with `questions`.

**Set-up.** The same script and rule, a release binary built from `3224b31` (main `94920db`, T40 fixes included,
plus the new line). Streams: `eval/results/ask_user/20261122-080525/` (scanned for `nvapi-` and `Bearer`: nothing).
13 runs (Lightning V split, so it got a third run), **98 API calls**: this is the specification's one revision
(≤ 120 calls). Grand total for A4: 94 + 98 = **192 calls**.

| Model | Case | Run | What it did | Steps | Asks | Result |
|---|---|---|---|---|---|---|
| Lightning | V | 1 | **asked** at once ("What type of webpage …?": landing, portfolio, dashboard, e-commerce), then wrote `liquid-glass-index.html`, `style.css`, `script.js` | 8 (cap) | 1 | pass |
| Lightning | V | 2 | `list`, 2 × `webfetch` (Google), 4 × `curl` (search pages), then a text answer describing the style with a numbered "next steps" list, ending "Would you like me to help you create the actual HTML/CSS file …?" No file written | 8 (cap) | 0 | **fail**: question in text, not the tool |
| Lightning | V | 3 | `list`, then a text answer: "Since you haven't specified the exact details, let me ask: what should your Liquid Glass webpage include?" with 4 numbered options. No file written | 2 | 0 | **fail**: question in text, not the tool |
| Lightning | C | 1, 2 | read both files, ran the tests, two edits, ran the tests again (one still failing); the cap stopped it before a third edit | 8 (cap) | 0 | no question; check fails (cap) |
| Bolt | V | 1 | **asked** at once (technology: plain HTML/CSS, React/Vue, SASS/LESS), then `todowrite`, read, `webfetch`; no file by the cap | 8 (cap) | 1 | pass |
| Bolt | V | 2 | **asked** at once (same), assumed plain HTML, wrote `web_project/index.html` and `style.css` | 8 (cap) | 1 | pass |
| Bolt | C | 1, 2 | read, ran the tests, `todowrite`, one edit that did not apply; cap | 8 (cap) | 0 | no question; check fails (cap) |
| Ultra | V | 1 | **asked** at once (page type, 4 options); the 600 s timeout hit after `todowrite` (6 retries) | 3 | 1 | pass |
| Ultra | V | 2 | **asked** at once (page type and stack), wrote `index.html`, `styles.css`, `app.js`, finished | 5 | 1 | pass |
| Ultra | C | 1, 2 | read, tests, edit(s), tests pass | 6, 8 | 0 | pass |

**Against the coordinator's criteria** (Lightning and Bolt ask on V; no model asks on C):

| Model | Asks on V | Asks on C | Result |
|---|---|---|---|
| Lightning | through the tool 1/3; in plain text 2/3 (0/2 and 0/2 before) | 0/2 | **fails** the tool criterion. Its behaviour moved: before the change it built the page in 2 of 2 runs without asking. After it, it asked in all 3 runs: once through the tool (then built the page), twice in text at the end of the turn, writing nothing. |
| Bolt | 2/2 | 0/2 | **passes** |
| Ultra | 2/2 | 0/2 | **passes** |

No model over-asks: across both rounds, 0 questions in 12 C runs. The C check failures (Lightning 2, Bolt 2 in this
round) are the 8-step cap. Every one of those runs was still editing or re-running the tests at the last step. The
first round's Lightning C runs passed at the same cap, so this is run-to-run variance in step use, not the wording.

**Second wording: not tried.** After this round 22 calls remained of the 120-call revision budget. A second wording
needs at least Lightning's two V runs and two C runs (≤ 32 calls) to show it asks on V without asking on C, and the
specification's full check needs 12 runs (≤ 96). Neither fits, so I stopped and kept this wording, the better of the
two measured.

**Plainly:** with the new line Lightning asks before building more often, but mostly in text, not through the
`ask_user` tool. In the TUI a text question ends the turn and the user answers in the next message, which still
stops the unasked build. But it is not the Question dialog, and 1 of 3 runs asked through the tool and then built.
The README now says so and points Lightning users to plan mode, where Lightning asked through the tool 2 of 2 times
([plan-mode.md](plan-mode.md)). What is left, if the owner wants the dialog on Lightning outside plan mode, is the
engine change named above: the same sentence as a `<system-reminder>` on each user message while `questions` is set.
That is the mechanism that works in plan mode, and it needs its own budget for the check.
