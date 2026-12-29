#!/bin/sh
# Tests scripts/public-tree.sh and scripts/public-commit.sh on a throwaway repository: a clean tree passes, each kind
# of leak fails with its file:line, the removed paths are gone, private blocks are dropped, and the commit carries
# only the noreply address. The repository's own packaging/ is in the clean tree: the scan passes with the app's icons
# (binary files), they come out whole, and nothing there names the repository's owner. Needs git and python3. Run from anywhere: sh scripts/test-public-tree.sh
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
W=$(mktemp -d "${TMPDIR:-/tmp}/hae-public-test.XXXXXX")
trap 'rm -rf "$W"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1

fails=0
U=/Users at=@ B=Bearer # leak shapes are built from pieces, so that this file passes the scan itself
pass() { printf 'ok   %s\n' "$1"; }
fail() {
    printf 'FAIL %s\n' "$1"
    fails=$((fails + 1))
}

R=$W/repo
mkdir -p "$R/scripts" "$R/docs/design" "$R/docs/sub" "$R/crates/x/tests" "$R/bench"
cp "$ROOT/scripts/public-tree.sh" "$R/scripts/"
cp -R "$ROOT/packaging" "$R/packaging"
printf '# Guide\n\n## Set up\n\nSee [the map](sub/map.md#where), [setup](#set-up), `[not a link](nowhere.md)`.\n' >"$R/docs/GUIDE.md"
printf '# Map\n\n## Where\n<!-- private -->\nSee [design](../design/X.md).\n<!-- /private -->\nkept<!-- private --> [x](../design/X.md)<!-- /private -->.\n' >"$R/docs/sub/map.md"
echo "secret design" >"$R/docs/design/X.md"
echo "bench" >"$R/bench/run.sh"
printf 'const AT: u64 = 1_700_000_000;\nfn f() { let u = "019b2c4e-0000-7000-8000-0000000000"; }\n' >"$R/crates/x/tests/team.rs"
printf 'let a = "%s/me/x"; let b = "https://alice:tok@github.com/a"; let c = "git@github.com:a/b";\n' "$U" >"$R/crates/x/tests/ok.rs"
git -C "$R" init -q -b main
git -C "$R" -c user.name=t -c user.email=t@users.noreply.github.com add -A
git -C "$R" -c user.name=t -c user.email=t@users.noreply.github.com commit -q -m one

if sh "$R/scripts/public-tree.sh" "$W/out1" >"$W/log1" 2>&1; then pass "a clean tree passes"; else
    fail "a clean tree passes"
    cat "$W/log1"
fi
if [ ! -e "$W/out1/docs/design" ] && [ ! -e "$W/out1/bench" ] && [ -f "$W/out1/docs/GUIDE.md" ]; then
    pass "the removed paths are gone, the rest is there"
else fail "the removed paths are gone, the rest is there"; fi
if ! grep -q 'design\|private' "$W/out1/docs/sub/map.md" && grep -q '^kept\.$' "$W/out1/docs/sub/map.md"; then
    pass "private blocks are dropped"
else fail "private blocks are dropped"; fi
if [ -f "$W/out1/packaging/macos/Haecceity.icns" ] && diff -r "$ROOT/packaging" "$W/out1/packaging" >"$W/diff"; then
    pass "packaging/ is exported whole, icons too"
else fail "packaging/ is exported whole: $(cat "$W/diff")"; fi
person=$(sed -n 's|^REPO_URL="https://github.com/\([^/]*\)/.*|\1|p' "$ROOT/install.sh")
if [ -n "$person" ] && ! grep -rqai -e "$person" -e "$U/" -e "/home/" "$ROOT/packaging"; then
    pass "packaging/ names no person"
else fail "packaging/ names a person: $(grep -rlai -e "$person" -e "$U/" -e "/home/" "$ROOT/packaging")"; fi
if sh "$R/scripts/public-tree.sh" "$W/out1" >/dev/null 2>&1; then fail "a non-empty out-dir is refused"; else
    pass "a non-empty out-dir is refused"
fi

# One leak of each kind, each on a known line.
key=$(python3 -c 'import random,string;r=random.Random(7);print("".join(r.choice(string.ascii_letters+string.digits) for _ in range(64)))')
body=$(python3 -c 'print("A"*64)')
{
    echo "p = \"$U/ada/work\""
    echo "k = \"nvapi-$key\""
    echo "h = \"Authorization: $B abcdefghijklmnopqrstuvwxyz0123456789\""
    # Split so no scanner sees a whole PEM header in this file; the printed line is unchanged.
    echo 'pem = "-----BEGIN PRIVATE ''KEY-----'
    echo "$body"
    echo "$body\""
    echo "mail = \"someone${at}mail.example.co\""
    echo 'doc = include_str!("../../../docs/design/X.md");'
} >"$R/crates/x/tests/leak.rs"
echo 'const NOW: u64 = 1_766_052_000;' >>"$R/crates/x/tests/team.rs"
echo 'Read [it](../docs/design/X.md) and [that](GUIDE.md#nope).' >"$R/docs/LEAK.md"
mv "$R/docs/LEAK.md" "$R/docs/sub/LEAK.md"
printf 'See [the guide](../GUIDE.md#nope).\n' >>"$R/docs/sub/LEAK.md"
git -C "$R" -c user.name=t -c user.email=t@users.noreply.github.com add -A
git -C "$R" -c user.name=t -c user.email=t@users.noreply.github.com commit -q -m two
if sh "$R/scripts/public-tree.sh" "$W/out2" >"$W/log2" 2>&1; then fail "leaks fail the export"; else pass "leaks fail the export"; fi
for want in \
    "crates/x/tests/leak.rs:1: absolute path $U/ada" \
    "crates/x/tests/leak.rs:2: NVIDIA key shape" \
    "crates/x/tests/leak.rs:3: Bearer token shape" \
    "crates/x/tests/leak.rs:4: private key" \
    "crates/x/tests/leak.rs:7: e-mail address someone${at}mail.example.co" \
    "crates/x/tests/leak.rs:8: reads a removed path: docs/design" \
    "crates/x/tests/team.rs:3: 10-digit number 1_766_052_000" \
    "docs/sub/LEAK.md:1: link to a missing path: ../docs/design/X.md" \
    "docs/sub/LEAK.md:2: link to a missing heading: ../GUIDE.md#nope"; do
    if grep -qF "$want" "$W/log2"; then pass "finds: $want"; else fail "finds: $want"; fi
done
n=$(grep -c '^[^ ]*:[0-9]*: ' "$W/log2" || true)
if [ "$n" -eq 10 ]; then pass "nothing else is found (10 findings)"; else
    fail "nothing else is found: $n findings"
    cat "$W/log2"
fi

# public-commit.sh: one commit, the noreply address only, no remote.
if sh "$ROOT/scripts/public-commit.sh" "$W/out1" me@example.com x >/dev/null 2>&1; then
    fail "a non-noreply address is refused"
else pass "a non-noreply address is refused"; fi
if sh "$ROOT/scripts/public-commit.sh" "$W/out1" 1+t@users.noreply.github.com "Haecceity 0.0.0" >"$W/log3" 2>&1 &&
    [ "$(git -C "$W/out1" rev-list --count HEAD)" = 1 ] &&
    [ "$(git -C "$W/out1" log --format='%ae %ce')" = "1+t@users.noreply.github.com 1+t@users.noreply.github.com" ] &&
    [ -z "$(git -C "$W/out1" remote)" ]; then
    pass "one commit as the noreply address, no remote"
else
    fail "one commit as the noreply address, no remote"
    cat "$W/log3"
fi

if [ "$fails" -eq 0 ]; then echo "all public-tree tests passed"; else
    echo "$fails public-tree test(s) failed"
    exit 1
fi
