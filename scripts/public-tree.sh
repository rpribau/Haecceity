#!/bin/sh
# Export the public tree of Haecceity: the committed tree of HEAD minus the paths that are never published, then scan
# what is left and fail with file:line on anything that must not go out. docs/RELEASING.md says how it is used.
#
#   sh scripts/public-tree.sh <out-dir>
#
# <out-dir> must not exist, or be empty, and must be outside this repository. Only committed files are exported
# (git archive): nothing untracked or ignored can enter, and uncommitted edits are not in the result. This script
# never pushes and never runs git inside <out-dir>.
#
# Optional: HAE_PUBLIC_DENYLIST=<file> names a private file of words (one per line, case-insensitive, # comments) that
# must appear nowhere in the tree. Keep that file outside the repository.

set -eu

# The paths that are never published, relative to the repository root. The one list: edit it here only.
NOT_PUBLIC="
docs/design
docs/research
docs/bugs
docs/bench
bench
graphify-out
CLAUDE.md
docs/TUI-MANUAL-TEST.md
docs/UI-MANUAL-TEST.md
docs/TEAM-GITEA-TEST.md
docs/V0.1-CHECKLIST.md
"

die() {
    printf 'public-tree: error: %s\n' "$*" >&2
    exit 2
}

[ $# -eq 1 ] || die "usage: sh scripts/public-tree.sh <out-dir>"
command -v python3 >/dev/null 2>&1 || die "python3 is needed for the scan"

repo=$(cd "$(dirname "$0")/.." && pwd -P)
git -C "$repo" rev-parse --git-dir >/dev/null 2>&1 || die "$repo is not a git repository"

out=$1
if [ -e "$out" ]; then
    [ -d "$out" ] || die "$out exists and is not a directory"
    [ -z "$(ls -A "$out")" ] || die "$out is not empty"
else
    mkdir -p "$out"
fi
out=$(cd "$out" && pwd -P)
case "$out/" in
    "$repo"/*) die "$out is inside the repository; choose a directory outside it" ;;
esac

head=$(git -C "$repo" rev-parse HEAD)
if [ -n "$(git -C "$repo" status --porcelain --untracked-files=no)" ]; then
    printf 'public-tree: note: uncommitted changes are not exported (HEAD %s only)\n' "$head" >&2
fi

git -C "$repo" archive --format=tar "$head" | tar -x -C "$out"
for p in $NOT_PUBLIC; do
    rm -rf "${out:?}/$p"
done

# The owner's own addresses, read from this repository's identity: they must appear nowhere, not even in a notice.
owner_emails=$(
    {
        git -C "$repo" config user.email || true
        git -C "$repo" log -1 --format='%ae%n%ce' "$head"
    } | grep -v 'noreply' | sort -u
)

printf 'public-tree: exported %s to %s\n' "$head" "$out"
NOT_PUBLIC=$NOT_PUBLIC OWNER_EMAILS=$owner_emails python3 -I - "$out" <<'PY'
import os, re, sys

root = sys.argv[1]
removed = [p for p in os.environ["NOT_PUBLIC"].split() if p]
owner = [e.lower() for e in os.environ.get("OWNER_EMAILS", "").split() if e]
deny = []
if os.environ.get("HAE_PUBLIC_DENYLIST"):
    with open(os.environ["HAE_PUBLIC_DENYLIST"], encoding="utf-8") as f:
        deny = [w.strip().lower() for w in f if w.strip() and not w.startswith("#")]

# Private keys made for the tests (certificates for CN=localhost and CN=fixture.test); they protect nothing.
TEST_KEYS = {
    "crates/hae-tools/tests/fixtures/tls-localhost.key",
    "crates/hae-tools/tests/fixtures/tls-fixture-web.key",
    "crates/hae-tools/tests/fixtures/tls-localhost-root2.key",
    "crates/hae-tools/tests/fixtures/tls-localhost-expired.key",
    "crates/hae-tools/tests/fixtures/tls-localhost-selfsigned.key",
}
# Third-party licence notices reproduce their authors' addresses, as their licences require.
NOTICES = {"THIRD-PARTY-LICENSES.md", "crates/hae-serve/web/THIRD-PARTY-NOTICES.txt", "crates/hae-serve/web/THIRD-PARTY.json"}
# The built web bundle: minified third-party code (its notices are in NOTICES).
BUNDLE = "crates/hae-serve/web/assets/"
# Team fixtures: a 10-digit number there must be an obviously fake time near 1 700 000 000 (2023-11-14), ± 2 000 000.
TEAM_FIXTURES = re.compile(r"(?:tests?|e2e)/.*team|team.*/tests/", re.I)
# A part of a public Markdown file that names the private paths (for this repository's own agents) is wrapped in
# <!-- private --> ... <!-- /private --> (inline or over lines) and removed from the export, before the scan.
PRIVATE = re.compile(r"^[ \t]*<!-- private -->.*?<!-- /private -->[ \t]*\n|<!-- private -->.*?<!-- /private -->", re.S | re.M)
# A read of a removed path that the code skips when the path is absent says so on its line: "public-tree: optional".
# This script's own patterns, and the leaks its test plants, are not findings.
SELF = {"scripts/public-tree.sh", "scripts/test-public-tree.sh"}

# A macOS home path. The prefix alone (the secret detector's pattern) and obviously made-up users are not findings.
USERS = re.compile(r"/Users/([A-Za-z0-9._-]+)")
FAKE_USERS = {"me", "jane", "someone", "x", "alice", "bob", "user", "you", "name", "example"}
# A real NVIDIA key is nvapi- and 64 random characters; test fakes are shorter, or a repeated filler.
NVAPI = re.compile(r"nvapi-([A-Za-z0-9_-]{60,70})(?![A-Za-z0-9_-])")
BEARER = re.compile(r"Bearer\s+[A-Za-z0-9._~+/-]{32,}=*")
# A private key header followed by a key's body (100+ base64 characters before its END line); a header alone, as
# the secret detector's samples have, is not a key.
PRIVKEY = re.compile(r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----")
B64 = re.compile(r"[A-Za-z0-9+/=]{40,}")  # the lines of a PEM body (64 characters each)
EMAIL = re.compile(r"[A-Za-z0-9._%+-]+@([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})")
TEN = re.compile(r"(?<![0-9A-Za-z_-])([0-9](?:_?[0-9]){9})(?![0-9A-Za-z_-])")  # also 1_700_000_000
MDLINK = re.compile(r"\]\(\s*<?([^)\s>]+)>?(?:\s+\"[^\"]*\")?\s*\)|^\s*\[[^\]]+\]:\s*<?(\S+?)>?\s*$|(?:src|href)=\"([^\"]+)\"")
READS = re.compile(r"include_str!|include_bytes!|include!|read_to_string|read_dir|fs::read|File::open|Path::new|PathBuf::from|"
                   r"CARGO_MANIFEST_DIR|readFileSync|readdirSync|readFile|REPO\s*/|open\(|^\s*(?:\.|source)\s")

# A removed path as a path (a directory followed by "/", a file by its name), with or without a "../" before it.
# CLAUDE.md alone is a file name the product reads in the user's projects, so only paths with a "/" count.
REMOVED_RX = [(r, re.compile(r"(?<![A-Za-z0-9_.-])((?:\.\./)+)?" + re.escape(r if "." in r.rsplit("/", 1)[-1] else r + "/")))
              for r in removed if "/" in r or "." not in r]

def email_ok(line, m):
    start, local, dom = m.start(), m.group(0).split("@", 1)[0], m.group(1)
    if line[max(0, start - 3):start] == "://" or line[max(0, start - 1):start] == ":":
        return True  # credentials in a URL (scheme://user@host, user:secret@host): a test of URL redaction
    if local.lower() == "git" or dom.rsplit(".", 1)[-1].lower() in ("txt", "md", "rs", "json", "ts", "js", "py"):
        return True  # an SSH remote (git@host:path), or an @file reference
    return fake_domain(dom) or "noreply" in local.lower()

def private_key(text, pos):
    body = text[pos:pos + 600].split("-----END", 1)[0]
    return sum(len(r) for r in B64.findall(body)) >= 100

def fake_domain(d):
    d = d.lower()
    return (d in ("example.com", "example.org", "example.net", "localhost") or d.endswith((".example.com", ".example.org",
            ".example.net", ".test", ".invalid", ".example", ".localhost")) or "noreply" in d)

_anchors = {}
def anchors(path):
    """The heading anchors GitHub makes for a Markdown file (lowercase, punctuation dropped, spaces to -, -1 for repeats)."""
    if path not in _anchors:
        seen, out, fence = {}, set(), False
        with open(path, encoding="utf-8", errors="replace") as f:
            for line in f:
                if line.lstrip().startswith(("```", "~~~")):
                    fence = not fence
                m = None if fence else re.match(r"^#{1,6}\s+(.*?)\s*#*\s*$", line)
                if m:
                    slug = re.sub(r"[^\w\- ]", "", re.sub(r"<[^>]+>", "", m.group(1)).lower()).replace(" ", "-")
                    k = seen.get(slug, 0)
                    seen[slug] = k + 1
                    out.add(slug if k == 0 else f"{slug}-{k}")
                for a in re.findall(r'<a (?:name|id)="([^"]+)"', line):
                    out.add(a.lower())
        _anchors[path] = out
    return _anchors[path]

# First pass: drop the private parts of every Markdown file, so the scan and the anchors see the public text.
for dirpath, _, files in os.walk(root):
    for name in files:
        full = os.path.join(dirpath, name)
        if name.endswith(".md") and not os.path.islink(full):
            with open(full, encoding="utf-8") as f:
                text = f.read()
            if "<!-- private -->" in text:
                with open(full, "w", encoding="utf-8") as f:
                    f.write(PRIVATE.sub("", text))

findings = []
def find(path, n, what):
    findings.append(f"{path}:{n}: {what}")

for dirpath, dirs, files in os.walk(root):
    dirs.sort()
    for name in sorted(files):
        full = os.path.join(dirpath, name)
        rel = os.path.relpath(full, root)
        if os.path.islink(full):
            continue
        with open(full, "rb") as f:
            data = f.read()
        if b"\0" in data[:8192]:
            continue  # binary
        text = data.decode("utf-8", "replace")
        if rel in SELF:
            continue
        is_md = rel.endswith(".md")
        fence = False
        offsets, at = [], 0
        for l in text.splitlines(True):
            offsets.append(at)
            at += len(l)
        team = bool(TEAM_FIXTURES.search(rel))
        for n, line in enumerate(text.splitlines(), 1):
            low = line.lower()
            for m in USERS.finditer(line):
                if m.group(1).lower() not in FAKE_USERS:
                    find(rel, n, f"absolute path /Users/{m.group(1)}")
            for m in NVAPI.finditer(line):
                if len(set(m.group(1))) >= 12:
                    find(rel, n, "NVIDIA key shape (nvapi- and 64 random characters)")
            if BEARER.search(line):
                find(rel, n, "Bearer token shape")
            if rel not in TEST_KEYS:
                for m in PRIVKEY.finditer(line):
                    if private_key(text, offsets[n - 1] + m.end()):
                        find(rel, n, "private key (header and body)")
            for e in owner:
                if e in low:
                    find(rel, n, "the owner's e-mail address")
            if rel not in NOTICES and not rel.startswith(BUNDLE):
                for m in EMAIL.finditer(line):
                    if not email_ok(line, m):
                        find(rel, n, f"e-mail address {m.group(0)}")
            for w in deny:
                if w in low:
                    find(rel, n, "a word of HAE_PUBLIC_DENYLIST")
            if team:
                for m in TEN.finditer(line):
                    if not 1_698_000_000 <= int(m.group(1).replace("_", "")) < 1_702_000_000:
                        find(rel, n, f"10-digit number {m.group(1)} in a team fixture (use one near 1700000000)")
            if is_md and ("<!-- private -->" in line or "<!-- /private -->" in line):
                find(rel, n, "a private marker without its pair")
            if is_md and line.lstrip().startswith(("```", "~~~")):
                fence = not fence
            if is_md and not fence and rel not in NOTICES:
                for m in MDLINK.finditer(re.sub(r"`[^`]*`", "", line)):
                    target = next(g for g in m.groups() if g)
                    if re.match(r"^[a-z][a-z0-9+.-]*:", target) or target.startswith(("#", "//", "{", "$")):
                        continue
                    path, _, frag = target.split("?", 1)[0].partition("#")
                    base = root if path.startswith("/") else os.path.dirname(full)
                    dest = os.path.normpath(os.path.join(base, path.lstrip("/"))) if path else full
                    if not os.path.exists(dest):
                        find(rel, n, f"link to a missing path: {target}")
                    elif frag and dest.endswith(".md") and frag.lower() not in anchors(dest):
                        find(rel, n, f"link to a missing heading: {target}")
            else:
                for r, rx in REMOVED_RX if "public-tree: optional" not in line else ():
                    m = rx.search(line)
                    if m and (m.group(1) or READS.search(line)):
                        find(rel, n, f"reads a removed path: {r}")
                        break

for f in findings:
    print(f)
if findings:
    print(f"public-tree: FAILED: {len(findings)} finding(s) in {root}", file=sys.stderr)
    sys.exit(1)
print(f"public-tree: clean: {root}")
PY
