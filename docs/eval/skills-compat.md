# Skills compatibility: the 8 measures (EV1, offline part)

The measures of the hermes-agent research note, §3.3 that a folder of skills answers
offline, from `scripts/skills_compat.py <dir>` (it runs the real loader on each folder, one at a time, then scans the
bodies with the research's regex rule). Re-run with:

```sh
python3 scripts/skills_compat.py ~/.hermes/skills          # or any folder; --json for the numbers
python3 scripts/skills_compat.py --self-test               # the scan rules, without cargo
```

The research's corpora (185 official skills, a 315-skill third-party sample) need a fetch into a scratch folder,
which is not part of this script; the numbers below are the two folders available offline.

## 2026-12-08, at the SK4 commit

| # | Measure | Research target | Owner's `~/.hermes/skills` (read-only) | Hand-written fixtures (`crates/hae-config/tests/fixtures/hermes-skills`) |
|---|---|---|---|---|
| 1-2 | Skills that parse | 100% official, ≥ 98% sample | **73 of 73** (100%) | 8 of 8 |
| 3 | Usable unchanged or with the name/path mapping (T1+T2) | ≥ 59.5% of official | **46 of 73 (63.0%)**: T1 24, T2 22, T3 27 | 8 of 8 (T1) |
| 4 | T3 skills (a missing tool or the `hermes` command) that the list marks as not ready | 100% | **5 of 27** | n/a (no T3) |
| 5 | Loaded skills that print no warning | 0 warnings for a clean official skill | **72 of 73** (the one: a name that differs from its folder) | 7 of 8 (`setup` warns, as meant) |
| 6 | Installed skills' scripts run without an approval bound to their content | 0 | 0, by test (`crates/hae-core/tests/trust_skills.rs`) | |
| 7 | Installs that write provenance | 100% | 100%, by test (`crates/hae-skills/src/tests.rs`) | |
| 8 | Index cost with the default filter | ≤ 1.5k tokens | **~517 tokens** (12 of 60 ready skills listed, the rest by `query` or `/name`) | ~231 |

Readiness on this machine (environment and `PATH` of the shell that ran it, built-in tools only): 60 of 73 ready;
the 13 others need a command (`memo`, `remindctl`, `imsg`, `himalaya`, `songsee`, `box`, `xurl`, `pygount`), a
variable (`$TENOR_API_KEY`, `$AIRTABLE_API_KEY`, `$NOTION_API_KEY`, three `$MSGRAPH_*`) or the `kanban` toolset.

## Reading the numbers

- **Measure 4 is the gap.** Readiness (SK2) only sees what a skill *declares* (`requires_toolsets`, `requires_tools`,
  prerequisites, variables). Most T3 skills name a missing tool or the `hermes` command in their body without
  declaring it, so the list calls them ready. Closing it needs a body scan in the loader (the same regex) or the
  missing tools themselves (web search and browser as MCP servers first, research §3.3); neither is in SK4.
- The tiers are a regex scan (`` `name` `` or `name(` for tool names; `~/.hermes`, `$HERMES_HOME`,
  `${HERMES_SKILL_DIR}`; `hermes <word>`), as in the research: a skill that says "do not use the `memory` tool"
  counts as needing it. The research estimated ±5 skills on 185.
- This folder is not the official corpus: it holds the owner's bundled, hub-installed and imported skills
  (the five `*-imports`/symlink duplicates are counted once per folder).
- All of these load only through the trust rules: Hermes hub skills (every entry of `.hub/lock.json`, TR4) are
  pending items until approved at `/trust`; the script applies the frontmatter rules alone, since the question is
  whether a skill parses.
