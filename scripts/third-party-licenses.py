#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.md from `cargo metadata`, `cargo tree` and the web bundle's THIRD-PARTY.json.

Run from the repository root: python3 -I scripts/third-party-licenses.py
Uses only Cargo.lock, the local registry cache (--offline) and the committed bundle; no network, no extra tools.
Appends the licence and NOTICE files of every linked crate, read from the local cargo registry sources
(`cargo fetch` first if a crate's sources are missing).

  python3 -I scripts/third-party-licenses.py --check
writes nothing and exits 1 when THIRD-PARTY-LICENSES.md is stale or a licence is outside the allow-lists.

  python3 -I scripts/third-party-licenses.py --npm crates/hae-serve/web/THIRD-PARTY.json
checks only the bundled web packages against the allow-list (no cargo, nothing written).
Every form exits 1 when a bundled web package or a linked crate has a licence outside its allow-list.
"""
import collections
import json
import os
import re
import subprocess
import sys

OUT = "THIRD-PARTY-LICENSES.md"
NPM = "crates/hae-serve/web/THIRD-PARTY.json"
NOTICES = "crates/hae-serve/web/THIRD-PARTY-NOTICES.txt"

MIT_TEXT = [
    "> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and",
    "> associated documentation files (the \"Software\"), to deal in the Software without restriction, including",
    "> without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell",
    "> copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the",
    "> following conditions:",
    ">",
    "> The above copyright notice and this permission notice shall be included in all copies or substantial",
    "> portions of the Software.",
    ">",
    "> THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT",
    "> LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO",
    "> EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER",
    "> IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR",
    "> THE USE OR OTHER DEALINGS IN THE SOFTWARE.",
]

# Source code ported from other projects (not crates): kept here by hand, with its notice (CS1).
PORTED = [
    "## Source ported from other projects",
    "",
    "Text derived from OpenCode (prompts and tool descriptions) is listed in `NOTICE.md`.",
    "",
    "The `claude-subscription` provider (`crates/hae-provider/src/claude_code/`) is a port, in Rust, of the",
    "hermes-agent plugin `claude-subscription-directsdk`",
    "(https://github.com/NousResearch/hermes-official-plugins/tree/main/claude-subscription-directsdk, commit",
    "`4ddf7c2c7ed6d4664e7c17b24f17c20e94225116`): the relay's request-body transforms in `transform.rs` follow",
    "`admission.py` function by function, and `catalog.rs`, `relay.rs`, `setup.rs`, `extra_usage.rs` and `mod.rs`",
    "follow `model_catalog.py`, `admission.py`, `directsdk_setup.py`, `extra_usage.py` and `directsdk.py`. Its",
    "licence:",
    "",
    "> MIT License",
    ">",
    "> Copyright (c) 2026 Nous Research and contributors",
    ">",
    *MIT_TEXT,
    "",
    "`strip_nullable_unions` in `claude_code/mod.rs` follows hermes-agent's `tools/schema_sanitizer.py`, MIT,",
    "Copyright (c) 2025 Nous Research (the same permission notice as above).",
    "",
]
# Licences a bundled web package may have (docs/design/UI.md §8): permissive.
NPM_ALLOWED = ("MIT", "ISC", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "Unlicense", "CC0-1.0")
# Allowed too, listed apart: Apache-2.0 asks that its text and any NOTICE ship with the bundle.
NPM_APACHE = ("Apache-2.0",)
# The owner approved OFL-1.1 for the Inter font files only (UI-VISUAL §4.1), never for a package.
FONT_OFL = ("Inter (font, ", "OFL-1.1")
# Licences a linked crate may be used under (the project is MIT): an expression must be satisfiable with these.
CRATE_ALLOWED = ("MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-1-Clause", "BSD-2-Clause",
                 "BSD-3-Clause", "0BSD", "ISC", "Zlib", "zlib-acknowledgement", "Unicode-3.0", "Unicode-DFS-2016",
                 "Unlicense", "CC0-1.0", "BSL-1.0", "MPL-2.0", "CDLA-Permissive-2.0")
COPYLEFT = re.compile(r"\b(A|L)?GPL")
# Files in a crate's root that carry its licence or notice.
LICENCE_FILE = re.compile(r"^(?!.*\.(rs|toml|py|sh|json)$)(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)([-_.].*)?$", re.I)
# Licence families the owner does not need to look at (prefix match on the SPDX id).
COMMON = ("MIT", "Apache-2.0", "BSD", "0BSD", "ISC", "Zlib", "Unicode", "Unlicense", "CC0", "BSL")


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def terms(expr):
    """SPDX expression -> tokens; old-style `A/B` means `A OR B`; `X WITH Y` stays one term."""
    expr = re.sub(r"\s*/\s*", " OR ", expr)
    toks = re.findall(r"\(|\)|[^\s()]+", expr)
    out = []
    for t in toks:
        if out and out[-1] == "WITH":
            out.pop()
            out[-1] += " WITH " + t
        else:
            out.append(t)
    return out


def needs_apache(expr):
    """True when every way to satisfy `expr` includes an Apache-2.0 term."""
    py = []
    for t in terms(expr):
        if t in ("(", ")"):
            py.append(t)
        elif t in ("OR", "AND"):
            py.append(t.lower())
        else:
            py.append(str(not t.startswith("Apache-2.0")))
    return not eval(" ".join(py))  # tokens are only True/False/and/or/parentheses


def satisfiable(expr, ok):
    """True when `expr` can be met using only ids for which `ok(id)` holds."""
    py = []
    for t in terms(expr):
        if t in ("(", ")"):
            py.append(t)
        elif t in ("OR", "AND"):
            py.append(t.lower())
        else:
            py.append(str(ok(t)))
    try:
        return bool(eval(" ".join(py)))  # tokens are only True/False/and/or/parentheses
    except SyntaxError:
        return False


def npm_check(entries):
    """(problems, apache): entries whose licence is outside the list, and those that need Apache-2.0."""
    problems, apache = [], []
    for e in entries:
        lic = (e.get("license") or "").strip()
        name = e.get("name", "")
        font = name.startswith(FONT_OFL[0]) and lic == FONT_OFL[1]
        if not lic or not (font or satisfiable(lic, lambda t: t in NPM_ALLOWED + NPM_APACHE)):
            problems.append(e)
        elif not font and not satisfiable(lic, lambda t: t in NPM_ALLOWED):
            apache.append(e)
    return problems, apache


def npm_read(path):
    with open(path) as f:
        entries = json.load(f)
    assert isinstance(entries, list) and all({"name", "version", "license"} <= set(e) for e in entries), path
    return entries


def unusual(expr):
    ids = {t.split(" WITH ")[0] for t in terms(expr) if t not in ("(", ")", "OR", "AND")}
    return sorted(i for i in ids if not i.startswith(COMMON))


assert needs_apache("Apache-2.0") and needs_apache("Apache-2.0 AND ISC")
assert needs_apache("Apache-2.0 WITH LLVM-exception") and needs_apache("BSD-2-Clause AND Apache-2.0")
assert not needs_apache("MIT OR Apache-2.0") and not needs_apache("Apache-2.0/MIT")
assert not needs_apache("ISC AND (Apache-2.0 OR ISC)") and not needs_apache("Apache-2.0 OR BSL-1.0")
assert unusual("MIT OR MPL-2.0") == ["MPL-2.0"] and unusual("Apache-2.0 WITH LLVM-exception") == []
_e = lambda n, l: {"name": n, "version": "1", "license": l}
assert npm_check([_e("a", "MIT"), _e("b", "ISC AND MIT"), _e("c", "MIT OR GPL-3.0")]) == ([], [])
assert npm_check([_e("d", "Apache-2.0")]) == ([], [_e("d", "Apache-2.0")])
assert npm_check([_e("e", "GPL-3.0"), _e("f", ""), _e("g", "MIT AND GPL-2.0"), _e("h", "OFL-1.1")])[0] == [
    _e("e", "GPL-3.0"), _e("f", ""), _e("g", "MIT AND GPL-2.0"), _e("h", "OFL-1.1")]
assert npm_check([_e("Inter (font, src/fonts/)", "OFL-1.1")]) == ([], [])
assert npm_check([_e("Inter (font, x)", "OFL-1.1 OR GPL-3.0")])[0]  # the font exception is exact


def crate_problem(expr):
    """Why a linked crate's declared licence fails the allow-list, or None."""
    if not expr:
        return "no SPDX licence declared"
    if not satisfiable(expr, lambda t: t in CRATE_ALLOWED):
        return f"licence {expr!r} is not allowed"
    return None


def licence_files(p):
    """[(file name, text)] of the licence and NOTICE files in the crate's root, plus `license-file`."""
    root = os.path.dirname(p["manifest_path"])
    names = sorted(n for n in os.listdir(root) if LICENCE_FILE.match(n) and os.path.isfile(os.path.join(root, n)))
    if p.get("license_file") and os.path.basename(p["license_file"]) not in names:
        names.append(p["license_file"])
    out = []
    for n in names:
        with open(os.path.join(root, n), encoding="utf-8", errors="replace") as f:
            out.append((os.path.basename(n), f.read().strip()))
    return out


def fence(text):
    """A code fence longer than any backtick run in `text`."""
    return "`" * max(3, 1 + max((len(m) for m in re.findall(r"`+", text)), default=0))


assert crate_problem("MIT OR Apache-2.0") is None and crate_problem("MIT OR Apache-2.0 OR LGPL-2.1-or-later") is None
assert crate_problem("MPL-2.0") is None and crate_problem("Apache-2.0 WITH LLVM-exception") is None
assert crate_problem("GPL-3.0") and crate_problem("MIT AND LGPL-2.1") and crate_problem("WTFPL") and crate_problem("")
assert COPYLEFT.search("MIT OR LGPL-2.1") and not COPYLEFT.search("MIT OR Apache-2.0")
assert LICENCE_FILE.match("LICENSE-APACHE") and LICENCE_FILE.match("NOTICE") and LICENCE_FILE.match("COPYING.md")
assert not LICENCE_FILE.match("license.rs") and not LICENCE_FILE.match("LICENSES")
assert fence("a ``` b") == "````" and fence("x") == "```"


def npm_only(path):
    entries = npm_read(path)
    problems, apache = npm_check(entries)
    for e in problems:
        print(f"{path}: {e['name']} {e['version']}: licence {e['license']!r} is not allowed", file=sys.stderr)
    print(f"{path}: {len(entries)} bundled, {len(apache)} need Apache-2.0, {len(problems)} not allowed",
          file=sys.stderr)
    return 1 if problems else 0


USAGE = "usage: third-party-licenses.py [--check | --npm THIRD-PARTY.json]"


def main():
    if sys.argv[1:2] == ["--npm"]:
        if len(sys.argv) != 3:
            print(USAGE, file=sys.stderr)
            return 2
        return npm_only(sys.argv[2])
    check = sys.argv[1:] == ["--check"]
    if len(sys.argv) > 1 and not check:
        print(USAGE, file=sys.stderr)
        return 2
    web = npm_read(NPM)
    web_problems, web_apache = npm_check(web)
    meta = json.loads(run("cargo", "metadata", "--format-version", "1", "--offline"))
    ws = set(meta["workspace_members"])
    pkgs = [p for p in meta["packages"] if p["id"] not in ws]
    # Normal edges from the two shipped programs, every target: what can be linked into a release.
    tree = run("cargo", "tree", "-e", "normal", "-p", "hae", "-p", "hae-app", "--target", "all",
               "--prefix", "none", "--format", "{p}", "--offline")
    normal = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    tree = run("cargo", "tree", "-e", "normal,build,dev", "--workspace", "--target", "all",
               "--prefix", "none", "--format", "{p}", "--offline")
    built = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}

    def role(p):
        if (p["name"], "v" + p["version"]) not in built:
            return "not built (in Cargo.lock only)"
        if (p["name"], "v" + p["version"]) not in normal:
            return "build/dev only"
        if any("proc-macro" in t["kind"] for t in p["targets"]):
            return "proc-macro (runs at compile time, not linked)"
        return "linked"

    for p in pkgs:
        p["lic"] = p["license"] or f"none declared (license file: {p['license_file']})"
        p["role"] = role(p)

    def row(p):
        return f"| {p['name']} | {p['version']} | {p['lic']} | {p['repository'] or ''} | {p['role']} |"

    head = "| Crate | Version | Licence | Repository | Use |\n|---|---|---|---|---|"
    apache = [p for p in pkgs if p["license"] and needs_apache(p["license"])]
    odd = [p for p in pkgs if not p["license"] or unusual(p["license"])]
    linked = sorted((p for p in pkgs if p["role"] == "linked"), key=lambda p: (p["name"], p["version"]))
    crate_problems = [(p, crate_problem(p["license"])) for p in linked if crate_problem(p["license"])]
    copyleft = [p for p in linked if p["license"] and COPYLEFT.search(p["license"])]
    texts = collections.OrderedDict()  # licence text -> [(crate label, file name)], first seen first
    no_file = []
    for p in linked:
        files = licence_files(p)
        if not files:
            no_file.append(p)
        for name, text in files:
            texts.setdefault(text, []).append((f"{p['name']} {p['version']}", name))
    by_lic = collections.defaultdict(list)
    for p in pkgs:
        by_lic[p["lic"]].append(p)

    key = lambda p: (p["name"], p["version"])
    lines = [
        "# Third-party licences",
        "",
        "Generated by `scripts/third-party-licenses.py` from `cargo metadata` and `cargo tree`; do not edit by",
        "hand, run the script again after changing `Cargo.lock` (`--check` fails when this file is stale). Haecceity",
        "itself is MIT licensed (see `LICENSE`). This file lists facts taken from each crate's declared SPDX licence",
        "and its published licence files; it is not legal advice.",
        "",
        f"{len(pkgs)} third-party packages are in `Cargo.lock`. **Use** says how each reaches the build: `linked`",
        "means a normal (non-dev, non-build) dependency path from `hae` or `hae-app` on some target (`cargo tree",
        "-e normal --target all`, so a superset of what one platform links); `proc-macro` crates are on that path",
        "but only run inside the compiler; `build/dev only` crates are reached only through build scripts or tests;",
        "`not built` crates are recorded in `Cargo.lock` but no dependency path of this workspace reaches them.",
        "",
        "## Licence check of the linked crates",
        "",
        f"{len(linked)} crates are linked into `hae` or `hae-app` (the desktop app). Each must be usable under one of: "
        + ", ".join(CRATE_ALLOWED) + " (the script fails otherwise). Their licence and NOTICE files are",
        "reproduced at the end of this file, as MIT, BSD, ISC and Apache-2.0 ask for binaries; MPL-2.0 crates",
        "are used unmodified, and their source is at the repository named in their row.",
        "",
        "Linked crates whose expression names a copyleft licence (used under the permissive alternative it offers): "
        + (", ".join(f"`{p['name']} {p['version']}` ({p['license']})" for p in copyleft) or "none") + ".",
        "Linked crates that fail the allow-list: "
        + (", ".join(f"`{p['name']} {p['version']}` ({why})" for p, why in crate_problems) or "none") + ".",
        "Linked crates that ship no licence file (their declared SPDX licence applies): "
        + (", ".join(f"`{p['name']} {p['version']}` ({p['lic']})" for p in no_file) or "none") + ".",
        "",
        *PORTED,
        "## Dependencies that require Apache-2.0",
        "",
        "These crates offer no licence choice without Apache-2.0 (Apache-2.0 alone, or Apache-2.0 combined with",
        "AND): the Apache-2.0 text and any NOTICE file of the `linked` ones must ship with the binary.",
        "",
        head,
        *[row(p) for p in sorted(apache, key=lambda p: (p["role"] != "linked", p["role"], key(p)))],
        "",
        "## Licences outside the common permissive families",
        "",
        "Crates whose licence expression names an id that is none of MIT, Apache-2.0, BSD, ISC, Zlib, Unicode,",
        "Unlicense, CC0 or BSL (or that declare no SPDX id), listed for the owner to look at. A crate that also",
        "offers a common licence through OR can be used under that one.",
        "",
        head,
        *[row(p) for p in sorted(odd, key=key)],
        "",
        "## All packages by licence",
    ]
    for lic in sorted(by_lic, key=lambda l: (-len(by_lic[l]), l)):
        lines += ["", f"### {lic} ({len(by_lic[lic])})", "", head, *[row(p) for p in sorted(by_lic[lic], key=key)]]
    npm_head = "| Package | Version | Licence |\n|---|---|---|"
    npm_row = lambda e: f"| {e['name']} | {e['version']} | {e['license']} |"
    lines += [
        "",
        "## Web UI (bundled npm packages and assets)",
        "",
        f"Read from `{NPM}`, which the web build writes (`ui/vite.config.ts`). Only what is bundled into the",
        "web app embedded in `hae` and `hae-app` is listed: build and test tools are not distributed. The full licence text",
        f"of every entry is in `{NOTICES}`, written by the same build. Allowed: "
        + ", ".join(NPM_ALLOWED) + "; Apache-2.0 listed apart; OFL-1.1 only for the Inter font",
        "files, embedded and served as separate font files (owner decision, UI-VISUAL §4.1). Anything else",
        "fails this script and `ui/vite.config.ts`.",
        "",
        "### Assets that are not npm packages",
        "",
        npm_head,
        *[npm_row(e) for e in web if " (" in e["name"]],
        "",
        "### npm packages",
        "",
        npm_head,
        *[npm_row(e) for e in web if " (" not in e["name"]],
    ]
    if web_apache:
        lines += ["", "### Bundled web packages that require Apache-2.0", "", npm_head,
                  *[npm_row(e) for e in web_apache]]
    lines += [
        "",
        "## Licence texts of the linked crates",
        "",
        "Every licence and NOTICE file found in the root of each linked crate's published package, read from the",
        "local cargo registry sources. Identical texts are printed once, after the crates that ship them.",
    ]
    for text, users in texts.items():
        f = fence(text)
        lines += ["", "### " + ", ".join(f"{c} ({n})" for c, n in users), "", f + "text", text, f]
    for e in web_problems:
        print(f"{NPM}: {e['name']} {e['version']}: licence {e['license']!r} is not allowed", file=sys.stderr)
    for p, why in crate_problems:
        print(f"crate {p['name']} {p['version']}: {why}", file=sys.stderr)
    if web_problems or crate_problems:
        print(f"{OUT} not written: fix the licences first", file=sys.stderr)
        return 1
    body = "\n".join(lines) + "\n"
    if check:
        with open(OUT) as f:
            if f.read() != body:
                print(f"{OUT} is stale: run python3 -I scripts/third-party-licenses.py", file=sys.stderr)
                return 1
        print(f"{OUT}: up to date, {len(linked)} linked crates allowed", file=sys.stderr)
        return 0
    with open(OUT, "w") as f:
        f.write(body)
    print(f"{OUT}: {len(pkgs)} packages, {len(apache)} require Apache-2.0, {len(odd)} unusual; "
          f"web: {len(web)} bundled, {len(web_apache)} need Apache-2.0", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
