#!/usr/bin/env python3
"""Checks docs/site (the user documentation, English and Spanish) against the program.

    cargo build -p hae && python3 scripts/check-site-docs.py [path of hae]
    python3 scripts/check-site-docs.py --self-test      # the parsers alone, no program needed

Fails when a slash command, a CLI command, a flag or a settings key is documented and does not exist,
or exists and is not documented; when a page names one that does not exist; when a link or an anchor
does not resolve; when the two languages differ in pages, headings, examples or links; and when a text
holds a word the style forbids or something internal. It writes nothing. The program runs with a HOME
of its own.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SITE = os.path.join(ROOT, "docs", "site")
LANGS = ("en", "es")
# Commands of the examples (files a reader would write), and the end of an address.
EXAMPLES = {"errors", "test", "unit", "release-notes", "git:ship", "tickets:triage", "name", "nombre", "v1"}
# Every command takes these (`hae --help`); they have one table of their own.
GLOBAL = {"--model", "--agent", "--continue", "--session", "--permission-mode", "--help"}
MARKS = {"T": "tui", "P": "page", "S": "run"}
BANNED = {
    "en": r"powerful|seamless\w*|robust|simply|just|leverag\w+|unlock (?:your|the)|easily|effortless\w*|blazing\w*|in this guide",
    "es": r"potente|robust[oa]|simplemente|fácilmente|sin esfuerzo|aprovecha\w*|usted(?:es)?|vosotros|en esta guía",
}
INTERNAL = (
    r"\bT\d+[A-Z]?-\d+\b|docs/(?:design|research|bugs|bench)\b|/Users/|(?:DESIGN|AUDIT)\.md|"
    r"\bhae-(?:core|config|serve|tui|protocol|provider|knowledge|team|tools|host|web|mcp|lsp|skills|isolation|index|net|forge)\b|"
    r"[\w.+-]+@[\w-]+\.(?:com|org|net|mx|dev)\b"
)
problems = []


def bad(where, what):
    problems.append(f"{where}: {what}")


def fences(text):
    """(text without the fenced blocks, [(language, block)])."""
    blocks = []

    def take(m):
        blocks.append((m[1], m[2]))
        return "\n"

    return re.sub(r"^```(\w*)\n(.*?)^```$", take, text, flags=re.S | re.M), blocks


def anchor(heading):
    """GitHub's anchor of a heading."""
    plain = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading).replace("`", "").replace("*", "")
    return re.sub(r"[^\w\- ]", "", plain.strip().lower()).replace(" ", "-")


def anchors(prose):
    seen, out = {}, set()
    for heading in re.findall(r"^#+ (.+)$", prose, re.M):
        name = anchor(heading)
        n = seen.get(name, 0)
        seen[name] = n + 1
        out.add(f"{name}-{n}" if n else name)
    return out


def tables(prose):
    """Every table's rows: [[cells]], the header first; a `\\|` stays inside its cell."""
    for block in re.findall(r"(?:^\|.*\|\n?)+", prose, re.M):
        rows = [
            [c.strip().replace("\\|", "|") for c in re.split(r"(?<!\\)\|", line.strip())[1:-1]]
            for line in block.strip().splitlines()
        ]
        yield [rows[0]] + rows[2:]


def codes(text):
    return re.findall(r"`([^`]+)`", text)


def words_of(args):
    """The fixed words and flags of an argument text: `[stop <n>] [--json]` gives stop, --json."""
    return set(re.findall(r"(?<![\w-])(?:--)?[a-z][a-z-]*", re.sub(r"<[^>]*>", " ", args)))


def uncomment(block):
    """A block without its comments, which are translated."""
    return re.sub(r"\s*(?://|#) .*$", "", block, flags=re.M)


# ---- what the program has


def slash_commands(run):
    """{name or alias: (its names, the surfaces it works on, the words of its arguments)}"""
    rows = json.loads(run("commands", "--json"))
    out = {}
    visible = {c["name"] for c in rows if not c["hidden"]}
    for c in rows:
        if c["source"] != "built-in" or (c["hidden"] and c["name"] in visible):
            continue
        s = c["surfaces"]
        on = {k for k, v in (("tui", s["tui"]), ("run", s["headless"]), ("page", s["ui"])) if v}
        names, had, args = out.setdefault(c["name"], (set(), set(), set()))
        names.update([c["name"], *c["aliases"]])
        had.update(on)
        args.update(words_of(c["args"]))
    # What the page adds: its own list, and `/terminal`, which never reaches the engine.
    with open(os.path.join(ROOT, "crates/hae-serve/src/web_commands.rs")) as f:
        web = re.findall(r'^        name: "([\w-]+)"', f.read(), re.M)
    assert len(web) > 10, "web_commands.rs changed its form: fix this script"
    for name in [*web, "terminal"]:
        out.setdefault(name, ({name}, set(), set()))[1].add("page")
    return out


def cli_commands(run):
    """{("mcp", "add"): ({"--env", …}, its usage line)}, the root as ()."""

    def one(path):
        text = run(*path, "--help")
        flags = set(re.findall(r"^\s+(?:-\w, )?(--[a-z][a-z-]*)", text, re.M))
        listed = re.search(r"^Commands:\n(.*?)\n\n", text, re.S | re.M)
        subs = re.findall(r"^  ([a-z][\w-]*)(?=  |$)", listed[1], re.M) if listed else []
        return path, flags, re.search(r"^Usage: (.*)$", text, re.M)[1], [s for s in subs if s != "help"]

    out, level = {}, [()]
    with ThreadPoolExecutor(8) as pool:
        while level:
            done = list(pool.map(one, level))
            level = [(*path, s) for path, _, _, subs in done for s in subs]
            for path, flags, usage, subs in done:
                out[path] = (flags, usage, bool(subs))
    return out


def settings():
    """{"web.log": (what a project may do, applies at the next start, default or None)}"""
    with open(os.path.join(ROOT, "crates/hae-config/src/settings.rs")) as f:
        src = f.read()
    body = src[src.index("pub const ROWS") :]
    body = body[: body.index("\n];")]
    out = {}
    for m in re.finditer(r'\brow\(\s*"([^"]+)"(.*?)(?=\n    row\(|\n    //|\Z)', body, re.S):
        may = re.search(r"\.p\((\w+)\)", m[2])
        out[m[1]] = [may[1] if may else "No", ".start()" in m[2], None]
    assert len(out) > 150, "settings.rs changed its form: fix this script"
    for key, value in defaults().items():
        if key in out:
            out[key][2] = value
    return out


def defaults():
    """The plain defaults (numbers, words, true and false) of the config's structs."""
    prefix = {
        "ProviderConfig": "provider", "SubagentsConfig": "subagents", "McpCatalogConfig": "mcp_catalog",
        "McpServerOptions": "mcp.*", "CompactionConfig": "compaction", "ToolOutputConfig": "tool_output",
        "TuiConfig": "tui", "LearnConfig": "learn", "VerifyConfig": "verify", "KnowledgeConfig": "knowledge",
        "ChatsConfig": "knowledge.chats", "KnowledgeModelConfig": "knowledge.model", "TeamConfig": "team",
        "TeamChatsConfig": "team.chats", "LspConfig": "lsp", "LspServerConfig": "lsp.servers.*",
        "WebConfig": "web", "WebLimits": "web.limits", "WebFetchConfig": "web.fetch",
        "WebCacheConfig": "web.cache", "WebIndexConfig": "web.index", "WebCrawlConfig": "web.crawl",
        "ExtensionsConfig": "extensions", "TerminalConfig": "terminal", "FoldersConfig": "folders",
        "UpdateConfig": "update",
    }  # fmt: skip
    out = {}
    for name in ("schema.rs", "web.rs"):
        with open(os.path.join(ROOT, "crates/hae-config/src", name)) as f:
            src = f.read()
        for struct, body in re.findall(r"^impl Default for (\w+) \{(.*?)^\}", src, re.S | re.M):
            for field, value in re.findall(r"\b(\w+): ([^,\n{}]+?)(?:,|\s*\})", body):
                value = re.sub(r'^"(.*)"\.to_owned\(\)$', r'"\1"', value.replace("_", "") if value[0].isdigit() else value)
                value = {"Vec::new()": "[]", "BTreeMap::new()": "{}", "50 * 1024": "51200"}.get(value, value)
                if re.fullmatch(r'true|false|\[\]|\{\}|[\d.]+|"[^"]*"', value) and struct in prefix:
                    out[f"{prefix[struct]}.{field}"] = value[:-2] if value.endswith(".0") else value
    assert len(out) > 60, "the defaults changed their form: fix this script"
    return out


# ---- the three reference pages


def check_slash(where, prose, have):
    owner = {n: main for main, (names, _, _) in have.items() for n in names}
    named, marks, text = set(), {}, {}
    for rows in tables(prose):
        for row in rows[1:]:
            mains = set()
            for code in codes(row[0]):
                m = re.match(r"/([a-z][\w-]*)(.*)", code)
                if not m:
                    continue
                if m[1] not in owner:
                    bad(where, f"/{m[1]} does not exist")
                    continue
                named.add(m[1])
                mains.add(owner[m[1]])
                text.setdefault(owner[m[1]], set()).update(words_of(m[2]))
            for main in mains:
                if len(rows[0]) == 3 and not rows[0][2]:
                    marks.setdefault(main, set()).update(MARKS[x] for x in row[2].split())
                text[main] |= {w for c in codes(" ".join(row)) for w in words_of(c)}
    # A line of prose about a command documents its words too.
    for line in prose.splitlines():
        if not line.startswith("|"):
            for main in {owner.get(c[1:]) for c in codes(line)} & set(text):
                text[main] |= {w for c in codes(line) for w in words_of(c)}
    for name in sorted(set(owner) - named):
        bad(where, f"/{name} is not documented")
    for main, (_, on, args) in have.items():
        for word in sorted(args - text.get(main, set())):
            bad(where, f"/{main}: `{word}` is not documented")
        if main in marks and marks[main] != on:
            bad(where, f"/{main} works in {sorted(on)}, the page says {sorted(marks[main])}")


def check_cli(where, prose, have):
    leaves = {p for p, (_, _, group) in have.items() if p and not group}
    named, pairs = set(), set()
    for rows in tables(prose):
        for row in rows[1:]:
            first = codes(row[0])
            if first and first[0].startswith("hae "):
                path = tuple(re.match(r"hae((?: [a-z][\w-]*)+)", first[0])[1].split())
                named.add(path)
                if path not in have:
                    bad(where, f"`{first[0]}` does not exist")
                    continue
                for arg in re.findall(r"[<\[]([A-Z_|]+)[>\]]", first[0]):
                    if arg not in have[path][1]:
                        bad(where, f"`{first[0]}`: its usage has no {arg}")
            elif first and first[0].startswith("-") and len(rows[0]) == 3:
                flags = [re.match(r"--[a-z-]+", c)[0] for c in first if c.startswith("--")]
                out, _, less = row[1].partition(", except " if ", except " in row[1] else ", salvo ")
                paths = {tuple(c.split()) for c in codes(out)}
                if any(p[-1] == "…" for p in paths):
                    paths = {p for p in leaves if any(p[: len(w) - 1] == w[:-1] for w in paths)}
                paths -= {tuple(c.split()) for c in codes(less)}
                pairs |= {(p, f) for p in paths for f in flags if f not in GLOBAL}
            elif first and first[0].startswith("-"):
                pairs |= {((), re.match(r"--[a-z-]+", c)[0]) for c in first if c.startswith("--")}
    real = {(p, f) for p, (flags, _, group) in have.items() for f in flags if not group and p and f not in GLOBAL}
    real |= {((), f) for f in have[()][0]}
    for path in sorted(leaves - named):
        bad(where, f"`hae {' '.join(path)}` is not documented")
    for path, flag in sorted(real - pairs):
        bad(where, f"`{flag}` of `hae {' '.join(path)}` is not documented")
    for path, flag in sorted(pairs - real):
        bad(where, f"`hae {' '.join(path)}` has no `{flag}`")


PROJECT = {
    "en": {"no": "No", "yes": "Yes", "stricter": "Restrict", "approval": "Trust"},
    "es": {"no": "No", "sí": "Yes", "más estricto": "Restrict", "aprobación": "Trust"},
}


def check_config(where, lang, prose, have):
    named = set()
    for rows in tables(prose):
        for row in rows[1:]:
            key = re.sub(r"<[^>]+>", "*", codes(row[0])[0])
            named.add(key)
            if key not in have:
                bad(where, f"`{key}` does not exist")
                continue
            may, start, default = have[key]
            if PROJECT[lang].get(row[3]) != may:
                bad(where, f"`{key}`: a project may: {may}, the page says {row[3]}")
            if ("†" in row[0]) != start:
                bad(where, f"`{key}`: the † is wrong (applies at the next start: {start})")
            if default is not None and row[1] != f"`{default}`":
                bad(where, f"`{key}`: the default is {default}, the page says {row[1]}")
    for key in sorted(set(have) - named):
        bad(where, f"`{key}` is not documented")


# ---- what every page names


def flatten(value, at=()):
    if isinstance(value, dict) and value:
        for k, v in value.items():
            yield from flatten(v, (*at, k))
    else:
        yield at


def known_key(path, have):
    """Whether a path of the settings file is a setting, a group of settings, or inside a map setting."""
    path = list(path)
    for key in have:
        parts = key.split(".")
        n = min(len(parts), len(path))
        if all(a in ("*", b) or b == "*" for a, b in zip(parts[:n], path[:n])):
            if len(path) <= len(parts) or key.split(".")[-1] in MAPS or key in MAPS:
                return True
    return False


MAPS = {"permission", "headers", "environment", "env", "keybinds", "options", "settings", "parallel_by_provider", "initialization"}


def web_sources():
    with open(os.path.join(ROOT, "crates", "hae-web", "sources", "sources.toml")) as f:
        return set(re.findall(r"^\[source\.([\w-]+)\]", f.read(), re.M))


def check_names(where, prose, blocks, slash, cli, keys, variables):
    slash_names = {n for names, _, _ in slash.values() for n in names} | EXAMPLES
    tops = {k.split(".")[0] for k in keys}
    lines = codes(prose)
    for lang, block in blocks:
        if lang in ("sh", "text"):
            lines += [re.sub(r"^\$ ", "", x.strip()) for x in block.splitlines()]
        if lang == "jsonc":
            bare = re.sub(r"(?<![:\w])//.*$", "", block, flags=re.M).strip()
            try:
                data = json.loads(bare if bare.startswith("{") else "{%s}" % bare)
            except ValueError as e:
                bad(where, f"a jsonc block does not parse: {e}: {block[:60]!r}")
                continue
            plugin = "description" in data and "name" in data
            for path in flatten(data.get("config", {}) if plugin else data):
                if path and not known_key(path, keys):
                    bad(where, f"no setting `{'.'.join(path)}`")
            for name in data.get("web", {}).get("sources", {}):
                if name not in web_sources():
                    bad(where, f"no web source `{name}`")
    for line in lines:
        m = re.match(r"/([a-z][\w:-]*)(?=$| )", line)
        if m and m[1] not in slash_names:
            bad(where, f"`{line}`: no command /{m[1]}")
        m = re.search(r"(?:^|\| |\"| )hae((?: [a-z][\w-]*)+)", line)
        if m and re.match(r"(?:\w+=\S+ )*hae |.*\| hae ", line):
            path = ()
            for word in m[1].split():
                if (*path, word) not in cli:
                    break
                path = (*path, word)
            first = m[1].split()[0]
            if not path and first not in ("knows", "learns", "was"):
                bad(where, f"`{line}`: no command `hae {first}`")
            elif cli[path][2] and path and len(m[1].split()) > len(path):
                bad(where, f"`{line}`: no command `hae {' '.join([*path, m[1].split()[len(path)]])}`")
            ours = re.split(r" -- ", line)[0]
            for flag in re.findall(r"(?<= )--[a-z-]+", re.sub(r"\"[^\"]*\"|'[^']*'", "", ours)):
                if flag not in cli[path][0] | GLOBAL and "/" not in line.split("hae")[1][:6]:
                    bad(where, f"`{line}`: `hae {' '.join(path)}` has no {flag}")
        if re.fullmatch(r"[a-z_]+(?:\.[\w<>*-]+)+", line) and line.split(".")[0] in tops:
            if not known_key(re.sub(r"<[^>]+>", "*", line).split("."), keys):
                bad(where, f"no setting `{line}`")
    for name in set(re.findall(r"\bHAE_[A-Z_]+\b", prose + "".join(b for _, b in blocks))) - variables:
        bad(where, f"no variable {name}")


def check_style(where, lang, prose, blocks):
    said = re.sub(r"``.+?``|`[^`\n]*`|\]\([^)]*\)", " ", re.sub(r"<!--.*?-->", "", prose, flags=re.S))
    for m in re.finditer(rf"\b(?:{BANNED[lang]})\b", said, re.I):
        bad(where, f"a word the style forbids: {m[0]!r}")
    if re.search(r"[!¡]", said):
        bad(where, "an exclamation mark")
    if re.search("[\U0001f300-\U0001faff\u2600-\u26ff]", said):
        bad(where, "an emoji")
    for m in re.finditer(INTERNAL, prose + "".join(b for _, b in blocks)):
        bad(where, f"something internal: {m[0]!r}")


def check_pair(slug, en, es):
    """The two languages have the same shape: headings, examples, tables, links and figures."""
    (a, ablocks), (b, bblocks) = en, es
    for what, pick in (
        ("headings", lambda p: [h.count("#") for h in re.findall(r"^(#+) ", p, re.M)]),
        ("table rows", lambda p: [len(t) for t in tables(p)]),
        ("links", lambda p: sorted(x.split("#")[0] for x in re.findall(r"\]\(([^)]+)\)", p))),
        ("figures", lambda p: p.count("<!-- figure:")),
        ("list items", lambda p: len(re.findall(r"^(?:-|\d+\.) ", p, re.M))),
    ):
        if pick(a) != pick(b):
            bad(f"es/{slug}.md", f"its {what} differ from the English page: {pick(a)} and {pick(b)}")
    if len(ablocks) != len(bblocks):
        bad(f"es/{slug}.md", f"{len(bblocks)} examples, the English page has {len(ablocks)}")
    for (_, x), (_, y) in zip(ablocks, bblocks):
        if uncomment(x) != uncomment(y):
            bad(f"es/{slug}.md", f"an example differs from the English page: {y.strip().splitlines()[0]!r}")


def check_site(pages, index, slash, cli, keys, variables, langs=LANGS):
    slugs = [p["slug"] for p in index]
    for lang in langs:
        files = {s for (l, s) in pages if l == lang}
        for slug in sorted(files ^ set(slugs)):
            bad(f"{lang}/{slug}.md", "is not in both index.json and the folder")
    for p in index:
        if sorted(p) != ["section", "slug", "summary", "title"]:
            bad("index.json", f"{p['slug']}: its fields are {sorted(p)}")
        for lang in langs:
            text = pages.get((lang, p["slug"]))
            for field in ("section", "title", "summary"):
                if not p[field].get(lang):
                    bad("index.json", f"{p['slug']}: no {field} in {lang}")
            if text and text.split("\n", 1)[0] != f"# {p['title'][lang]}":
                bad(f"{lang}/{p['slug']}.md", f"its title is not {p['title'][lang]!r}, as in index.json")
    split = {k: fences(t) for k, t in pages.items()}
    ids = {k: anchors(prose) for k, (prose, _) in split.items()}
    for (lang, slug), (prose, blocks) in split.items():
        where = f"{lang}/{slug}.md"
        for link in re.findall(r"\]\(([^)\s]+)\)", prose):
            if re.match(r"https?://", link):
                continue
            file, _, at = link.partition("#")
            target = (lang, file[:-3] if file else slug)
            if (file and not file.endswith(".md")) or target not in pages:
                bad(where, f"the link {link} leads nowhere")
            elif at and at not in ids[target]:
                bad(where, f"the link {link}: no such heading")
        if slug == "slash-commands":
            check_slash(where, prose, slash)
        elif slug == "cli":
            check_cli(where, prose, cli)
        elif slug == "config":
            check_config(where, lang, prose, keys)
        check_names(where, prose, blocks, slash, cli, keys, variables)
        check_style(where, lang, prose, blocks)
    if len(langs) == 2:
        for slug in slugs:
            if ("en", slug) in split and ("es", slug) in split:
                check_pair(slug, split["en", slug], split["es", slug])


def self_test():
    assert anchor("Let the agent use a `.env` file") == "let-the-agent-use-a-env-file"
    assert anchor("¿Qué es? La página") == "qué-es-la-página"
    assert words_of("[stop <n>] [--json] | a|b") == {"stop", "--json", "a", "b"}
    assert [t for t in tables("| a | b |\n|---|---|\n| `x\\|y` | z |\n")] == [[["a", "b"], ["`x|y`", "z"]]]
    slash = {"undo": ({"undo"}, {"tui"}, set()), "tasks": ({"tasks"}, {"tui", "run"}, {"stop"})}
    cli = {(): ({"--yolo"}, "hae", True), ("run",): ({"--auto"}, "hae run <PROMPT>", False)}
    keys = {"web.log": ["No", True, "true"], "tui.theme": ["Yes", False, None]}
    head = "| A | B | |\n|---|---|---|\n"

    def found(check, *args):
        problems.clear()
        check(*args)
        got = " / ".join(problems)
        problems.clear()
        return got

    good = head + "| `/undo` | x | T |\n| `/tasks [stop <n>]` | x | T S |\n"
    assert found(check_slash, "p", good, slash) == ""
    assert "/tasks is not documented" in found(check_slash, "p", head + "| `/undo` | x | T |\n", slash)
    assert "/redo does not exist" in found(check_slash, "p", good + "| `/redo` | x | T |\n", slash)
    assert "`stop` is not documented" in found(check_slash, "p", good.replace("[stop <n>]", ""), slash)
    assert "works in" in found(check_slash, "p", good.replace("T S", "T"), slash)
    root = "| O | W |\n|---|---|\n| `--yolo` | x |\n\n"
    page = root + "| C | W |\n|---|---|\n| `hae run <PROMPT>` | x |\n\n| O | Of | W |\n|---|---|---|\n| `--auto` | `run` | x |\n"
    assert found(check_cli, "p", page, cli) == ""
    assert "has no `--fast`" in found(check_cli, "p", page + "| `--fast` | `run` | x |\n", cli)
    assert "`--auto` of `hae run` is not documented" in found(check_cli, "p", page.replace("| `--auto` | `run` | x |\n", ""), cli)
    rows = "| S | V | W | P |\n|---|---|---|---|\n| `web.log` † | `true` | x | no |\n| `tui.theme` | — | x | yes |\n"
    assert found(check_config, "p", "en", rows, keys) == ""
    assert "the default is true" in found(check_config, "p", "en", rows.replace("`true`", "`false`"), keys)
    assert "`web.log` is not documented" in found(check_config, "p", "en", rows.replace("web.log", "web.lag"), keys)
    names = lambda prose, blocks=(): found(check_names, "p", prose, blocks, slash, cli, keys, {"HAE_LOG"})
    assert names("`/undo` `web.log` `HAE_LOG` `hae run --auto x`") == ""
    check_source = lambda name: found(check_names, "p", "", [("jsonc", '{ "web": { "sources": { "%s": {} } } }' % name)], slash, cli, {"web.sources.*": {}}, set())
    for wrong in ("`/nope`", "`web.nope`", "`HAE_NOPE`", "`hae nope`", "`hae run --nope`"):
        assert names(wrong), wrong
    assert names("", [("jsonc", '{ "web": { "nope": 1 } }')])
    assert "no web source" in check_source("github") and not check_source("github-repos")
    assert "forbids" in found(check_style, "p", "en", "It is simply good.", []) and found(check_style, "p", "es", "¡Hola!", [])
    assert "differ" in found(check_pair, "x", ("# a\n## b\n", []), ("# a\n", []))
    print("self-test ok")


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    langs = LANGS
    args = sys.argv[1:]
    if args[:1] == ["--only-english"]:
        langs, args = ("en",), args[1:]
    hae = args[0] if args else os.path.join(ROOT, "target", "debug", "hae")
    if not os.access(hae, os.X_OK):
        sys.exit(f"no program at {hae}: cargo build -p hae, or give its path")
    self_test()
    with tempfile.TemporaryDirectory() as home:
        env = {"PATH": "/usr/bin:/bin", "HOME": home, "TMPDIR": home, "HAE_NO_REAL_CLAUDE": "1", "LANG": "en_US.UTF-8"}

        def run(*words):
            done = subprocess.run([hae, *words], cwd=home, env=env, capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL)
            if done.returncode:
                sys.exit(f"hae {' '.join(words)} failed: {done.stderr}")
            return done.stdout

        slash, cli = slash_commands(run), cli_commands(run)
    keys = settings()
    variables = set()
    for top in ("crates", "install.sh"):
        path = os.path.join(ROOT, top)
        files = [path] if os.path.isfile(path) else [
            os.path.join(d, f) for d, _, fs in os.walk(path) if f"{os.sep}src" in d for f in fs if f.endswith(".rs")
        ]
        for file in files:
            with open(file) as f:
                variables.update(re.findall(r"\bHAE_[A-Z_]+\b", f.read()))
    with open(os.path.join(SITE, "index.json")) as f:
        index = json.load(f)
    pages = {}
    for lang in langs:
        for name in os.listdir(os.path.join(SITE, lang)):
            with open(os.path.join(SITE, lang, name)) as f:
                pages[lang, name[:-3]] = f.read()
    check_site(pages, index, slash, cli, keys, variables, langs)
    for lang in langs:
        texts = [t for (l, _), t in pages.items() if l == lang]
        print(f"{lang}: {len(texts)} pages, {sum(len(t.split()) for t in texts)} words")
    print(f"checked: {len(slash)} slash commands, {len(cli) - 1} CLI commands, {len(keys)} settings")
    if problems:
        print("\n".join(problems))
        sys.exit(f"{len(problems)} problems")
    print("docs/site ok")


if __name__ == "__main__":
    main()
