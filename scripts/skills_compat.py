#!/usr/bin/env python3
"""Skill compatibility survey, offline part of E1 (docs/research/hermes-agent.md §3.2, §8).

    python3 scripts/skills_compat.py <skills dir> [--json]

Also prints the 8 measures of research §3.3 that a folder can answer offline (EV1): parse rate,
T1/T2/T3 tiers by a regex scan of the bodies (hermes tool names, paths, the `hermes` command),
how many T3 skills the list marks as not ready, warnings, and the `skill` tool's index cost;
measures 6 and 7 are guarantees pinned by tests, named, not measured.

Runs the real loader (example `skills_check` of hae-config, built with cargo) on every
skill folder under <skills dir>, one at a time, and prints how many load, why the rest fail
(grouped by the loader's message), which warnings are printed, and how many loaded skills are
ready on this host with the built-in tools (MCP tools are not known offline) and what each other
one needs. Environment variables are checked by name only; no value is read out or printed. Read-only: nothing in a skill
is run, nothing is written. Fetching a corpus is not part of this script: point it at any folder
(for example a scratch copy of the hermes-agent `skills/` and `optional-skills/` trees, or
~/.hermes/skills).
"""
import collections
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def check(skills_dir):
    out = subprocess.run(
        ["cargo", "run", "-q", "-p", "hae-config", "--example", "skills_check", "--", skills_dir],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    return [json.loads(line) for line in out.splitlines() if line.strip()]


# hermes-agent tool names with an equivalent here (hae-config readiness.rs HERMES_TOOLS) and
# the ones hae lacks (research §2.7); `kanban_*` stands for every kanban tool.
MAPPED = ["terminal", "read_file", "write_file", "patch", "search_files", "web_extract",
          "todo_list", "clarify", "delegate_task", "skill_view", "skills_list"]
MISSING = ["browser_exec", "web_search", "vision_analyze", "image_generate", "execute_code",
           "memory", "cronjob_manage", "skill_manage", "send_message", "text_to_speech",
           "x_search", "desktop_preview", "computer_use", "kanban_\\w+"]
HERMES_PATH = re.compile(r"~/\.hermes|\$HERMES_HOME|\$\{HERMES_HOME|\$\{HERMES_SKILL_DIR\}")
HERMES_CLI = re.compile(r"(?:^|[\s`$(])hermes\s+[a-z][a-z-]+")
# The `skill` tool's fixed text and per-skill cost (docs/EXTENSIONS.md §5), its index size.
INDEX_FIXED, INDEX_PER_SKILL, INDEX_SKILLS, INDEX_DESCRIPTION = 105, 15, 12, 160


def named(body, names):
    """The names written as `name` or name( in body (the research's survey rule)."""
    return [n.replace("\\w+", "*") for n in names
            if re.search(r"`%s`|\b%s\(" % (n, n), body)]


def body_of(path):
    try:
        text = open(path, encoding="utf-8", errors="replace").read()
    except OSError:
        return ""
    if text.startswith("---"):
        # "---\n<frontmatter>\n---<rest>": the body is what follows the closing line
        parts = text.split("\n---", 1)
        return parts[1] if len(parts) == 2 else ""
    return text


def tier(body):
    """T1 unchanged, T2 needs the mapping only, T3 needs a missing tool or the hermes command."""
    if named(body, MISSING) or HERMES_CLI.search(body):
        return "T3"
    if named(body, MAPPED) or HERMES_PATH.search(body):
        return "T2"
    return "T1"


def index_cost(ready):
    """Tokens of the `skill` tool's index for these skills (sorted by name, the first 12 listed)."""
    listed = sorted(ready, key=lambda r: r["name"])[:INDEX_SKILLS]
    cost = INDEX_FIXED + sum(
        INDEX_PER_SKILL + (len(r["name"]) + min(len(r["description"] or ""), INDEX_DESCRIPTION)) // 4
        for r in listed)
    return cost, len(listed)


def measures(rows, skills_dir):
    """The 8 measures of research §3.3 that a folder of skills can answer, offline."""
    loaded = [r for r in rows if r["loaded"]]
    tiers = collections.Counter()
    t3 = []
    for r in loaded:
        t = tier(body_of(os.path.join(skills_dir, r["dir"], "SKILL.md")))
        tiers[t] += 1
        if t == "T3":
            t3.append(r)
    ready = [r for r in loaded if r["status"] == "ready"]
    cost, listed = index_cost(ready)
    clean = sum(1 for r in loaded if not r["warnings"])
    return {
        "1_2_parse": {"loaded": len(loaded), "folders": len(rows)},
        "3_usable_t1_t2": {"t1": tiers["T1"], "t2": tiers["T2"], "t3": tiers["T3"],
                           "share": round(100 * (tiers["T1"] + tiers["T2"]) / len(loaded), 1) if loaded else 0},
        "4_t3_listed_as_needing": {"t3": len(t3), "status_not_ready": sum(1 for r in t3 if r["status"] != "ready")},
        "5_warnings": {"loaded_without_warning": clean, "loaded": len(loaded),
                       "max_per_skill": max((len(r["warnings"]) for r in loaded), default=0)},
        "6_installed_scripts_without_approval": "0 by test (crates/hae-core/tests/trust_skills.rs)",
        "7_installs_with_provenance": "100% by test (crates/hae-skills/src/tests.rs)",
        "8_index_tokens": {"tokens": cost, "listed": listed, "ready": len(ready)},
    }


def reason(warning):
    """The loader's message without the file path and line number."""
    text = warning.split(": ", 1)[1] if ": " in warning else warning
    text = re.sub(r"^frontmatter line \d+: ", "", text)
    return re.sub(r"`[^`]*`", "`…`", text) if text.startswith("name ") else text


def summarize(rows):
    loaded = [r for r in rows if r["loaded"]]
    failed = collections.Counter(reason(r["warnings"][-1]) for r in rows if not r["loaded"])
    warned = collections.Counter(
        reason(w) for r in loaded for w in r["warnings"]
    )
    names = collections.Counter(r["name"] for r in loaded)
    return {
        "folders": len(rows),
        "loaded": len(loaded),
        "failed": dict(failed.most_common()),
        "failed_dirs": [r["dir"] for r in rows if not r["loaded"]],
        "loaded_with_warnings": sum(1 for r in loaded if r["warnings"]),
        "warnings": dict(warned.most_common()),
        "duplicate_names": sorted(n for n, c in names.items() if c > 1),
        "ready": sum(1 for r in loaded if r["status"] == "ready"),
        "not_ready": {r["dir"]: r["status"] for r in loaded if r["status"] != "ready"},
    }


def self_test():
    """`--self-test`: the tier rules and the body split, without cargo."""
    assert tier("Use the `terminal` tool.") == "T2"
    assert tier("Read ~/.hermes/skills/x/run.py") == "T2"
    assert tier("call web_search(q)") == "T3"
    assert tier("run `kanban_move`") == "T3"
    assert tier("then `hermes cron add`") == "T3"
    assert tier("plain text with the word terminal") == "T1"
    assert index_cost([{"name": "ab", "description": "x" * 400}]) == (105 + 15 + 162 // 4, 1)
    print("self-test ok")


def main():
    if "--self-test" in sys.argv:
        return self_test()
    args = [a for a in sys.argv[1:] if a != "--json"]
    if len(args) != 1:
        sys.exit(__doc__)
    skills_dir = os.path.abspath(os.path.expanduser(args[0]))
    rows = check(skills_dir)
    summary = summarize(rows)
    summary["measures"] = measures(rows, skills_dir)
    if "--json" in sys.argv:
        print(json.dumps(summary, indent=2))
        return
    total = summary["folders"]
    share = 100 * summary["loaded"] / total if total else 0
    print(f"{summary['loaded']} of {total} skill folders load ({share:.1f}%)")
    for message, count in summary["failed"].items():
        print(f"  fail {count:4}  {message}")
    for path in summary["failed_dirs"]:
        print(f"        {path}")
    print(f"{summary['loaded_with_warnings']} loaded skills print at least one warning")
    for message, count in summary["warnings"].items():
        print(f"  warn {count:4}  {message}")
    print(f"{summary['ready']} of {summary['loaded']} loaded skills are ready (built-in tools, this host)")
    for path, status in summary["not_ready"].items():
        print(f"  {path}: {status}")
    m = summary["measures"]
    print("measures (research §3.3):")
    print(f"  1-2 parse: {m['1_2_parse']['loaded']} of {m['1_2_parse']['folders']}")
    u = m["3_usable_t1_t2"]
    print(f"  3   usable unchanged or with the mapping (T1+T2, by regex): {u['t1'] + u['t2']} ({u['share']}%):"
          f" T1 {u['t1']}, T2 {u['t2']}, T3 {u['t3']}")
    n = m["4_t3_listed_as_needing"]
    print(f"  4   T3 skills the list marks as not ready: {n['status_not_ready']} of {n['t3']}")
    w = m["5_warnings"]
    print(f"  5   loaded without a warning: {w['loaded_without_warning']} of {w['loaded']} (most on one skill: {w['max_per_skill']})")
    print(f"  6   installed scripts run without approval: {m['6_installed_scripts_without_approval']}")
    print(f"  7   installs with provenance: {m['7_installs_with_provenance']}")
    i = m["8_index_tokens"]
    print(f"  8   index cost: ~{i['tokens']} tokens ({i['listed']} of {i['ready']} ready skills listed)")
    if summary["duplicate_names"]:
        print("names in more than one folder: " + ", ".join(summary["duplicate_names"]))


if __name__ == "__main__":
    main()
