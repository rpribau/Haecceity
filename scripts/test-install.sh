#!/bin/sh
# Tests install.sh against a fake release served over HTTPS from a temp directory (loopback only, a
# throwaway self-signed certificate trusted through CURL_CA_BUNDLE). Needs python3, openssl, curl, tar.
# Cases: good checksum (latest, HAE_VERSION and a named pre-release), bad checksum, missing checksum line, unsupported
# platforms, uninstall, help, a truncated script; the desktop app: the bundle and its signature, an upgrade,
# uninstall, a Haecceity.app of the person's own, HAE_NO_APP, the quarantine mark, the menu entry of Linux, and the
# first start after an install, timed. Every run has a HOME of its own in the temp directory, so nothing reaches the
# real ~/Applications. On macOS the app's program is a real one (cc) and codesign is the system's; elsewhere both are
# stand-ins. Run from anywhere: sh scripts/test-install.sh
# GNU=1 on macOS: the script meets a `stat` and a `mv` that take GNU's options and refuse BSD's, as on Linux. They show
# which arm of the script runs, not what Linux's own tools and file systems do: only a run on Linux shows that.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
SCRIPT="$ROOT/install.sh"
SH=${SH:-sh} # the shell that runs install.sh: SH=dash sh scripts/test-install.sh
W=$(mktemp -d "${TMPDIR:-/tmp}/hae-install-test.XXXXXX")
PID=""
WATCH=""
DISK=""
cleanup() {
    [ -z "$WATCH" ] || kill "$WATCH" 2>/dev/null || true
    [ -z "$PID" ] || kill "$PID" 2>/dev/null || true
    if [ -n "$DISK" ]; then
        if [ -n "$MAC" ]; then hdiutil detach -quiet -force "$DISK" || true; else rm -rf "$DISK"; fi
    fi
    rm -rf "$W"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

fails=0
pass() { printf 'ok   %s\n' "$1"; }
fail() {
    printf 'FAIL %s\n' "$1"
    fails=$((fails + 1))
}

# T140-001: install.sh takes tools from its own list of folders alone. The copy tested here has the stand-ins (and a
# case's MORE_PATH) first in that list, and is otherwise the script.
REAL_SCRIPT=$SCRIPT
SCRIPT="$W/install.sh"
sed "s|^SYSTEM_PATH=|SYSTEM_PATH=\$HAE_TEST_PATH$W/fakebin:|" "$REAL_SCRIPT" >"$SCRIPT"
grep -q '^SYSTEM_PATH=\$HAE_TEST_PATH' "$SCRIPT" || { echo "no SYSTEM_PATH line in install.sh"; exit 1; }

# A fake `uname` decides the platform the script sees.
mkdir -p "$W/fakebin"
cat >"$W/fakebin/uname" <<'EOF'
#!/bin/sh
case "$1" in -s) echo "$FAKE_OS" ;; -m) echo "$FAKE_ARCH" ;; *) echo "$FAKE_OS" ;; esac
EOF
chmod +x "$W/fakebin/uname"
MAC=$([ "$(uname -s)" = Darwin ] && echo 1 || true)
if [ -z "$MAC" ]; then
    printf '#!/bin/sh\nexit 0\n' >"$W/fakebin/codesign"
    printf '#!/bin/sh\nexit 1\n' >"$W/fakebin/xattr"
    chmod +x "$W/fakebin/codesign" "$W/fakebin/xattr"
fi

MV=/bin/mv STAT=/usr/bin/stat # what the stand-ins below start
if [ -n "$MAC" ] && [ -n "${GNU:-}" ]; then
    MV="$W/fakebin/mv" STAT="$W/fakebin/stat"
    # GNU's `stat -f` is about the file system: the format is a file it does not find, and the rest is printed all the
    # same, with the free blocks, which change from one call to the next.
    cat >"$STAT" <<'EOF'
#!/bin/sh
case "$1" in
    -c) exec /usr/bin/stat -f "$2" "$3" ;;
    -f)
        echo "stat: cannot read file system information for '$2': No such file or directory" >&2
        [ ! -e "$3" ] || printf '  File: "%s"\nBlocks: Total: 1 Free: %s\n' "$3" "$$"
        exit 1
        ;;
esac
exit 1
EOF
    cat >"$MV" <<'EOF'
#!/bin/sh
case "$1" in
    -fT) [ -L "$3" ] || [ ! -d "$3" ] || exit 1 && exec /bin/mv -fh "$2" "$3" ;;
    -fh) echo "mv: invalid option -- 'h'" >&2 && exit 1 ;;
esac
exec /bin/mv "$@"
EOF
    chmod +x "$STAT" "$MV"
fi

fake_app() { # version, output file
    if [ -n "$MAC" ]; then
        printf '#include <stdio.h>\nint main(void) { return printf("hae-app %s (fake)\\n") < 0; } /* */\nconst char *only = "%s %s";\n' \
            "$1" "$1" "$W" >"$W/app.c"
        cc -o "$2" "$W/app.c"
    else
        printf '#!/bin/sh\necho "hae-app %s (fake)"\n' "$1" >"$2"
        chmod +x "$2"
    fi
}

# Fake release v9.9.9 for aarch64-apple-darwin, plus a corrupt one v9.9.8 and one without its sums line v9.9.7.
# v9.9.9 and v9.9.6 have the desktop app; v9.9.10-prerelease-2 has none, as 0.3.1.
make_release() { # version, mode (good|bad|noline), what else is in the archive (mac|linux|nothing)
    v=$1
    name="hae-$v-aarch64-apple-darwin"
    [ "${3:-}" != linux ] || name="hae-$v-x86_64-unknown-linux-gnu"
    d="$W/www/releases/download/v$v"
    mkdir -p "$d" "$W/build/$name"
    printf '#!/bin/sh\necho "hae %s (fake)"\n' "$v" >"$W/build/$name/hae"
    chmod +x "$W/build/$name/hae"
    echo "licence" >"$W/build/$name/LICENSE"
    case "${3:-}" in
        mac)
            fake_app "$v" "$W/build/$name/hae-app"
            cp "$ROOT/packaging/macos/Info.plist" "$ROOT/packaging/macos/Haecceity.icns" "$W/build/$name/"
            ;;
        linux)
            printf '#!/bin/sh\necho "hae-app %s (fake)"\n' "$v" >"$W/build/$name/hae-app"
            chmod +x "$W/build/$name/hae-app"
            cp "$ROOT/packaging/linux/haecceity.desktop" "$ROOT/packaging/linux/haecceity.png" "$W/build/$name/"
            ;;
    esac
    tar -czf "$d/$name.tar.gz" -C "$W/build" "$name"
    sum=$( (sha256sum "$d/$name.tar.gz" 2>/dev/null || shasum -a 256 "$d/$name.tar.gz") | cut -d " " -f 1)
    case "$2" in
        good) printf '%s  %s\n' "$sum" "$name.tar.gz" >"$d/SHA256SUMS" ;;
        bad) printf '%s  %s\n' "0000000000000000000000000000000000000000000000000000000000000000" "$name.tar.gz" >"$d/SHA256SUMS" ;;
        noline) printf '%s  %s\n' "$sum" "other.tar.gz" >"$d/SHA256SUMS" ;;
    esac
}
make_release 9.9.9 good mac
make_release 9.9.6 good mac
make_release 9.9.8 bad
make_release 9.9.7 noline
make_release 9.9.10-prerelease-2 good
cp "$W/www/releases/download/v9.9.6/SHA256SUMS" "$W/sums"
make_release 9.9.6 good linux
cat "$W/sums" >>"$W/www/releases/download/v9.9.6/SHA256SUMS"

openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=127.0.0.1 \
    -addext subjectAltName=IP:127.0.0.1 -keyout "$W/key.pem" -out "$W/cert.pem" >/dev/null 2>&1

cat >"$W/serve.py" <<'EOF'
import http.server, os, socketserver, ssl, sys
root, cert, key, portfile = sys.argv[1:5]
class H(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=root, **k)
    def do_HEAD(self):
        self.route() or super().do_HEAD()
    def do_GET(self):
        self.route() or super().do_GET()
    def route(self):
        if self.path == "/releases/latest":
            self.send_response(302)
            self.send_header("Location", "/releases/tag/v9.9.9")
            self.end_headers()
            return True
        if self.path == "/releases/tag/v9.9.9":
            self.send_response(200)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return True
        return False
    def log_message(self, *a):
        pass
class Server(http.server.HTTPServer):
    # Without HTTPServer's reverse look-up of 127.0.0.1, which can take longer than the wait below (macOS runner).
    server_bind = socketserver.TCPServer.server_bind
s = Server(("127.0.0.1", 0), H)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(cert, key)
s.socket = ctx.wrap_socket(s.socket, server_side=True)
with open(portfile + ".tmp", "w") as f:
    f.write(str(s.server_address[1]))
os.rename(portfile + ".tmp", portfile)
s.serve_forever()
EOF
python3 -I "$W/serve.py" "$W/www" "$W/cert.pem" "$W/key.pem" "$W/port" &
PID=$!
i=0
while [ ! -s "$W/port" ]; do
    i=$((i + 1))
    [ "$i" -lt 100 ] || {
        echo "server did not start"
        exit 1
    }
    sleep 0.1
done
PORT=$(cat "$W/port")

# Runs install.sh in a clean HOME with the fake platform; output in $W/out, status in $st.
run() { # os, arch, args...
    os=$1 arch=$2
    shift 2
    st=0
    env -i PATH="${PERSONS_PATH:+$PERSONS_PATH:}/usr/bin:/bin:/usr/sbin:/sbin" HOME="$H" TMPDIR="$W" \
        HAE_TEST_PATH="${MORE_PATH:+$MORE_PATH:}" \
        FAKE_OS="$os" FAKE_ARCH="$arch" CURL_CA_BUNDLE="$W/cert.pem" \
        HAE_DOWNLOAD_BASE="https://127.0.0.1:$PORT/releases" ${HAE_VERSION:+HAE_VERSION=$HAE_VERSION} \
        ${HAE_NO_APP:+HAE_NO_APP=$HAE_NO_APP} ${DIR:+"HAE_INSTALL_DIR=$DIR"} \
        $SH "$SCRIPT" "$@" >"$W/out" 2>&1 || st=$?
}
H="$W/home"
BIN="$W/home/.local/bin/hae"
has() { grep -q "$1" "$W/out"; }
leftover() { ls -d "$W"/hae-install.* "$H"/.local/share/hae/.install.* "$H"/.local/bin/.hae* >/dev/null 2>&1; }

# 1. Latest, good checksum.
run Darwin arm64
if [ "$st" = 0 ] && [ "$("$BIN")" = "hae 9.9.9 (fake)" ] && has 'checksum ok' && has 'export PATH=' &&
    [ -f "$W/home/.local/share/hae/licenses/LICENSE" ] && ! leftover; then
    pass "latest release installs, checksum verified, PATH hint printed, temp dir removed"
else fail "latest release: status $st: $(cat "$W/out")"; fi

# 2. A bad checksum installs nothing and keeps the previous binary.
HAE_VERSION=v9.9.8 run Darwin arm64
if [ "$st" = 1 ] && has 'checksum mismatch' && [ "$("$BIN")" = "hae 9.9.9 (fake)" ] && ! leftover; then
    pass "bad checksum refused, previous binary untouched"
else fail "bad checksum: status $st: $(cat "$W/out")"; fi

# 3. No line for the archive in SHA256SUMS.
HAE_VERSION=9.9.7 run Darwin arm64
if [ "$st" = 1 ] && has 'has no line' && ! leftover; then pass "missing checksum line refused"
else fail "missing checksum line: status $st: $(cat "$W/out")"; fi

# 3b. A pre-release is never "latest": it installs only when named, hyphens in the archive and SHA256SUMS names.
HAE_VERSION=v9.9.10-prerelease-2 run Darwin arm64
if [ "$st" = 0 ] && [ "$("$BIN")" = "hae 9.9.10-prerelease-2 (fake)" ] && has 'checksum ok' && ! leftover; then
    pass "a named pre-release installs, checksum verified"
else fail "pre-release: status $st: $(cat "$W/out")"; fi
HAE_VERSION= run Darwin arm64 # (sh keeps an assignment before a function call: clear it)
if [ "$st" = 0 ] && [ "$("$BIN")" = "hae 9.9.9 (fake)" ]; then pass "without HAE_VERSION the latest release, not the pre-release"
else fail "latest after a pre-release: status $st: $(cat "$W/out")"; fi

# 4. Unsupported platforms, and a platform with no release.
run FreeBSD amd64
if [ "$st" = 1 ] && has 'unsupported system: FreeBSD'; then pass "unsupported system refused"
else fail "FreeBSD: status $st: $(cat "$W/out")"; fi
run Linux riscv64
if [ "$st" = 1 ] && has 'unsupported processor: riscv64'; then pass "unsupported processor refused"
else fail "riscv64: status $st: $(cat "$W/out")"; fi
HAE_VERSION=9.9.9 run Linux x86_64
if [ "$st" = 1 ] && has 'download failed' && ! leftover; then pass "missing archive for a target refused"
else fail "missing archive: status $st: $(cat "$W/out")"; fi

# 5. Help and unknown option.
run Darwin arm64 --help
if [ "$st" = 0 ] && has 'Usage: install.sh'; then pass "--help"
else fail "--help: status $st"; fi
run Darwin arm64 --bogus
if [ "$st" = 2 ]; then pass "unknown option exits 2"; else fail "unknown option: status $st"; fi

# 6. Uninstall removes the binary and licences, names the data directories, deletes none.
mkdir -p "$W/home/.config/hae"
run Darwin arm64 --uninstall
if [ "$st" = 0 ] && [ ! -e "$BIN" ] && [ ! -e "$W/home/.local/share/hae/licenses" ] &&
    [ -d "$W/home/.config/hae" ] && has "$W/home/.config/hae" && has 'rm -rf'; then
    pass "uninstall removes the binary, keeps and names the data directories"
else fail "uninstall: status $st: $(cat "$W/out")"; fi

# 7. A truncated script (as if the download stopped half way) runs nothing.
lines=$(($(wc -l <"$SCRIPT")))
for cut in 20 $((lines / 2)) $((lines - 1)); do
    head -n "$cut" "$SCRIPT" >"$W/truncated.sh"
    st=0
    env -i PATH="/usr/bin:/bin" HOME="$W/home" TMPDIR="$W" FAKE_OS=Darwin FAKE_ARCH=arm64 HAE_TEST_PATH= \
        CURL_CA_BUNDLE="$W/cert.pem" HAE_DOWNLOAD_BASE="https://127.0.0.1:$PORT/releases" \
        $SH <"$W/truncated.sh" >"$W/out" 2>&1 || st=$?
    if [ ! -e "$BIN" ] && ! leftover && ! has 'downloading'; then pass "truncated at line $cut/$lines runs nothing (status $st)"
    else fail "truncated at $cut: $(cat "$W/out")"; fi
done

# 8. Plain http is refused before any download.
st=0
env -i PATH="/usr/bin:/bin" HOME="$W/home" HAE_DOWNLOAD_BASE="http://127.0.0.1:$PORT/releases" \
    $SH "$REAL_SCRIPT" >"$W/out" 2>&1 || st=$?
if [ "$st" = 1 ] && has 'must be an https'; then pass "http base refused"
else fail "http base: status $st"; fi

# 8b. T140-001: a command of an agent left a sha256sum and a curl in the install folder, which the person's PATH holds
# first. Neither runs. And where the system folders have no curl, the script says what to install.
H="$W/planted"
mkdir -p "$H/.local/bin"
for tool in sha256sum shasum curl tar; do
    printf '#!/bin/sh\necho %s >>"%s/ran"\nexit 1\n' "$tool" "$H" >"$H/.local/bin/$tool"
    chmod 755 "$H/.local/bin/$tool"
done
PERSONS_PATH="$H/.local/bin"
run Darwin arm64
PERSONS_PATH=''
if [ "$st" = 0 ] && [ ! -e "$H/ran" ] && has 'checksum ok' && ! has 'is not on your PATH'; then
    pass "a sha256sum and a curl planted in the install folder never run"
else fail "planted tools ($(cat "$H/ran" 2>/dev/null)): status $st: $(cat "$W/out")"; fi
mkdir "$W/nocurl"
for tool in uname; do ln -s "$W/fakebin/$tool" "$W/nocurl/$tool"; done
sed "s|^SYSTEM_PATH=.*|SYSTEM_PATH=$W/nocurl|" "$REAL_SCRIPT" >"$W/nocurl.sh"
st=0
env -i PATH="/usr/bin:/bin" HOME="$H" FAKE_OS=Darwin FAKE_ARCH=arm64 $SH "$W/nocurl.sh" >"$W/out" 2>&1 || st=$?
if [ "$st" = 1 ] && has 'curl is needed and was not found in the system folders'; then
    pass "no curl in the system folders: says what to install"
else fail "no curl: status $st: $(cat "$W/out")"; fi
H="$W/home"

# 9. The desktop app on macOS, in a home with a space in its name.
H="$W/a home"
mkdir -p "$H"
APP="$H/Applications/Haecceity.app"
APPBIN="$H/.local/bin/hae-app"
plist() { sed -n "/<key>$1<\/key>/{n;s/.*<string>\(.*\)<\/string>/\1/p;}" "$APP/Contents/Info.plist"; }
only_app() { [ "$(ls -A "$H/Applications")" = Haecceity.app ] && [ -z "$(find "$H/.local/bin" -name '.*' -type f)" ]; }
HAE_VERSION=9.9.6 run Darwin arm64
if [ "$st" = 0 ] && [ "$("$APPBIN")" = "hae-app 9.9.6 (fake)" ] && only_app &&
    [ "$(cd "$APP" && find . -type f | grep -v _CodeSignature | LC_ALL=C sort | tr '\n' ' ')" = \
        "./Contents/Info.plist ./Contents/MacOS/hae-app ./Contents/Resources/Haecceity.icns ./Contents/Resources/engine-path " ] &&
    [ -z "$(find "$APP" -type l)" ] && [ "$(cat "$APP/Contents/Resources/engine-path")" = "$H/.local/bin/hae" ] &&
    [ "$(plist CFBundleShortVersionString)" = 9.9.6 ] && [ "$(plist CFBundleVersion)" = 9.9.6 ] &&
    [ "$(plist CFBundleExecutable)" = hae-app ] && [ "$("$APP/Contents/MacOS/hae-app")" = "hae-app 9.9.6 (fake)" ] &&
    [ "$(ls "$H/.local/share/hae/licenses")" = LICENSE ]; then
    pass "the app: its four files, the engine's path in a plain file, its version"
else fail "the app: status $st: $(cat "$W/out") $(find "$APP")"; fi

HAE_VERSION=9.9.9 run Darwin arm64
if [ "$st" = 0 ] && [ "$("$APPBIN")" = "hae-app 9.9.9 (fake)" ] && has 'quit it and open it again' && only_app &&
    [ "$(plist CFBundleShortVersionString)" = 9.9.9 ]; then
    pass "an upgrade replaces the app whole"
else fail "app upgrade: status $st: $(cat "$W/out")"; fi

if [ -n "$MAC" ]; then
    # The install started the program once, so the person does not meet the slow first start of a new one.
    ms() { python3 -I -c 'import subprocess, sys, time; t = time.time(); subprocess.run(sys.argv[1:], check=True, stdout=subprocess.DEVNULL); print(round(1000 * (time.time() - t)))' "$@"; }
    fake_app never-run "$W/never"
    if t=$(ms "$APP/Contents/MacOS/hae-app"); then
        pass "the first start after an install takes $t ms (a program that never ran: $(ms "$W/never") ms)"
    else fail "the installed app does not start"; fi
    if codesign --verify --strict "$APP" 2>"$W/sign" && codesign -d -vv "$APP" 2>&1 | grep -q '^Signature=adhoc'; then
        pass "codesign --verify --strict"
    else fail "signature: $(cat "$W/sign")"; fi
    echo "/somewhere/else" >"$APP/Contents/Resources/engine-path"
    if codesign --verify --strict "$APP" 2>/dev/null; then fail "a changed engine path passes the signature"
    else pass "the signature covers the engine's path"; fi
    HAE_VERSION=9.9.9 run Darwin arm64
fi

# Another install folder, given relative: the app follows it, and only its own uninstall removes the app.
cd "$W"
DIR=other/ HAE_VERSION=9.9.9 run Darwin arm64
other=$(cat "$APP/Contents/Resources/engine-path")
DIR='' run Darwin arm64 --uninstall
if [ "$other" = "$(pwd -P)/other/hae" ] && [ -d "$APP" ] && [ ! -e "$APPBIN" ]; then
    pass "the engine's path is written in full; the uninstall of another folder leaves the app"
else fail "another folder ($other): $(cat "$W/out")"; fi
DIR=other run Darwin arm64 --uninstall
if [ "$st" = 0 ] && [ ! -e "$APP" ] && [ ! -e other/hae-app ] && [ -d "$H/Applications" ]; then
    pass "uninstall removes the app"
else fail "app uninstall: status $st: $(cat "$W/out")"; fi
DIR=''

HAE_VERSION=9.9.9 HAE_NO_APP=1 run Darwin arm64
HAE_NO_APP=''
if [ "$st" = 0 ] && [ -x "$H/.local/bin/hae" ] && [ ! -e "$APPBIN" ] && [ ! -e "$APP" ]; then pass "HAE_NO_APP=1 leaves the app out"
else fail "HAE_NO_APP: status $st: $(cat "$W/out")"; fi
HAE_VERSION=9.9.9 run Darwin arm64
[ -d "$APP" ] || fail "the app is not back"
HAE_VERSION=9.9.10-prerelease-2 run Darwin arm64
if [ "$st" = 0 ] && [ ! -e "$APPBIN" ] && [ ! -e "$APP" ]; then pass "a release without the app removes the old one"
else fail "release without the app: status $st: $(cat "$W/out")"; fi

# A Haecceity.app of the person's own, and a link to one, stay as they are.
mkdir -p "$APP" "$W/mine"
echo mine >"$APP/notes.txt"
HAE_VERSION=9.9.9 run Darwin arm64
a=$st
a_said=$(has 'left alone' && echo 1 || true)
run Darwin arm64 --uninstall
if [ "$a$st" = 00 ] && [ "$a_said" = 1 ] && [ "$(cat "$APP/notes.txt")" = mine ] && [ "$(ls -A "$APP")" = notes.txt ]; then
    pass "a Haecceity.app of the person's own is left alone"
else fail "the person's own app: $(cat "$W/out")"; fi
rm -rf "$APP"
ln -s "$W/mine" "$APP"
HAE_VERSION=9.9.9 run Darwin arm64
if [ "$st" = 0 ] && [ -L "$APP" ] && [ -z "$(ls -A "$W/mine")" ]; then pass "a link of that name is left alone"
else fail "a link: status $st: $(cat "$W/out")"; fi
rm -f "$APP"

# A folder that cannot be written costs the app only; a mark of the system is named, never removed.
rmdir "$H/Applications"
echo "a file" >"$H/Applications"
HAE_VERSION=9.9.9 run Darwin arm64
if [ "$st" = 0 ] && has 'could not write' && [ -x "$APPBIN" ] && [ "$(cat "$H/Applications")" = "a file" ]; then
    pass "without ~/Applications, hae and hae-app are installed all the same"
else fail "no ~/Applications: status $st: $(cat "$W/out")"; fi
rm "$H/Applications"
mkdir -p "$W/marked"
printf '#!/bin/sh\necho "$*" >>"%s/xattr.log"\n' "$W" >"$W/marked/xattr"
chmod +x "$W/marked/xattr"
MORE_PATH="$W/marked"
HAE_VERSION=9.9.9 run Darwin arm64
MORE_PATH=''
if [ "$st" = 0 ] && has "xattr -dr com.apple.quarantine \"$APP\"" && ! grep -qv '^-p ' "$W/xattr.log"; then
    pass "a quarantine mark is named with the command that removes it, and not removed"
else fail "quarantine: status $st: $(cat "$W/out" "$W/xattr.log")"; fi

# 10. The menu entry of Linux.
H="$W/linux home"
mkdir -p "$H"
ENTRY="$H/.local/share/applications/haecceity.desktop"
HAE_VERSION=9.9.6 run Linux x86_64
if [ "$st" = 0 ] && grep -qxF "Exec=\"$H/.local/bin/hae-app\"" "$ENTRY" && ! grep -q '@' "$ENTRY" &&
    [ -f "$H/.local/share/icons/hicolor/512x512/apps/haecceity.png" ] && [ ! -e "$H/Applications" ]; then
    pass "Linux: the menu entry and its icon"
else fail "menu entry: status $st: $(cat "$W/out")"; fi
HAE_VERSION=9.9.6 run Linux x86_64 --uninstall
if [ "$st" = 0 ] && [ ! -e "$ENTRY" ] && [ -z "$(find "$H/.local/share" "$H/.local/bin" -type f)" ]; then pass "Linux: uninstall removes them"
else fail "Linux uninstall: status $st: $(cat "$W/out")"; fi
DIR="$H/100%" HAE_VERSION=9.9.6 run Linux x86_64
DIR=''
if [ "$st" = 0 ] && has 'no menu entry' && [ ! -e "$ENTRY" ]; then pass "Linux: a folder that an entry cannot hold gets none"
else fail "odd folder: status $st: $(cat "$W/out")"; fi
echo "mine" >"$ENTRY"
HAE_VERSION=9.9.6 run Linux x86_64
if [ "$st" = 0 ] && [ "$(cat "$ENTRY")" = mine ]; then pass "Linux: an entry of the person's own is left alone"
else fail "own entry: status $st: $(cat "$W/out")"; fi

# 11. T131-001. A command of the agent may make files beside the running `hae`. A link it left at the name the script
# copied a new program to (`.hae.tmp.<pid>`, `.hae-app.tmp.<pid>`) must not be written through, made 755, or moved into
# the place of the program.
H="$W/planted home"
mkdir -p "$H/.local/bin" "$H/project"
echo "the person's" >"$H/project/file"
st=0
# `exec` keeps the process: the script's `$$` is the one the links were made for.
env -i PATH="/usr/bin:/bin:/usr/sbin:/sbin" HOME="$H" TMPDIR="$W" FAKE_OS=Darwin FAKE_ARCH=arm64 HAE_TEST_PATH= \
    CURL_CA_BUNDLE="$W/cert.pem" HAE_DOWNLOAD_BASE="https://127.0.0.1:$PORT/releases" HAE_VERSION=9.9.9 SH="$SH" \
    $SH -c 'for n in hae hae-app; do ln -s "$1" "$2/.$n.tmp.$$"; done; exec $SH "$3"' sh \
    "$H/project/file" "$H/.local/bin" "$SCRIPT" >"$W/out" 2>&1 || st=$?
if [ "$st" = 0 ] && [ "$(cat "$H/project/file")" = "the person's" ] && [ ! -L "$H/.local/bin/hae" ] &&
    [ ! -L "$H/.local/bin/hae-app" ] && [ "$("$H/.local/bin/hae")" = "hae 9.9.9 (fake)" ]; then
    pass "T131-001: a link at the temporary name is not written through"
else
    fail "T131-001: status $st, the command's file: $(cat "$H/project/file" | head -c 40 | LC_ALL=C tr -c '[:print:]' '?'), $(ls -l "$H/.local/bin" | tr '\n' ' ')"
fi

# 12. A link at a program's place: nothing is installed through it, and neither program is written.
kept() { [ -L "$1" ] && [ "$(cat "$H/project/file")" = "the person's" ]; }
fresh() { # name of the home
    H="$W/$1"
    mkdir -p "$H/.local/bin" "$H/project"
    echo "the person's" >"$H/project/file"
}
for name in hae hae-app; do
    fresh "linked $name"
    ln -s "$H/project/file" "$H/.local/bin/$name"
    HAE_VERSION=9.9.9 run Darwin arm64
    if [ "$st" = 1 ] && has 'is a link' && kept "$H/.local/bin/$name" && [ "$(ls -A "$H/.local/bin")" = "$name" ] &&
        ! leftover; then
        pass "a link at $name is refused, nothing written"
    else fail "link at $name: status $st: $(cat "$W/out")"; fi
done
# A link to a folder is refused too, not moved into.
fresh "linked folder"
ln -s "$H/project" "$H/.local/bin/hae"
HAE_VERSION=9.9.9 run Darwin arm64
if [ "$st" = 1 ] && [ -L "$H/.local/bin/hae" ] && [ "$(ls -A "$H/project")" = file ]; then
    pass "a link to a folder at hae is refused"
else fail "link to a folder: status $st: $(cat "$W/out")"; fi

# 13. A link at a licence file, or at the licences' folder: nothing is written through it.
fresh "linked licence"
mkdir -p "$H/.local/share/hae/licenses"
ln -s "$H/project/file" "$H/.local/share/hae/licenses/LICENSE"
HAE_VERSION=9.9.9 run Darwin arm64
if [ "$st" = 0 ] && kept "$H/.local/share/hae/licenses/LICENSE" && has 'could not write'; then
    pass "a link at a licence file is not written through"
else fail "linked licence: status $st: $(cat "$W/out")"; fi
fresh "linked licences"
mkdir -p "$H/.local/share/hae"
ln -s "$H/project" "$H/.local/share/hae/licenses"
HAE_VERSION=9.9.9 run Darwin arm64
if [ "$st" = 0 ] && [ -x "$H/.local/bin/hae" ] && [ "$(ls -A "$H/project")" = file ] && kept "$H/.local/share/hae/licenses"; then
    pass "a link at the licences' folder is not written into"
else fail "linked licences: status $st: $(cat "$W/out")"; fi
run Darwin arm64 --uninstall
if [ "$st" = 0 ] && [ "$(cat "$H/project/file")" = "the person's" ] && [ ! -e "$H/.local/share/hae/licenses" ]; then
    pass "uninstall removes the link at the licences' folder, not what it names"
else fail "uninstall of linked licences: status $st: $(cat "$W/out")"; fi

# 14. Linux: a link at the icon's or the entry's place; uninstall removes links, never what they name.
for place in icons/hicolor/512x512/apps/haecceity.png applications/haecceity.desktop; do
    fresh "linux linked ${place##*/}"
    mkdir -p "$H/.local/share/${place%/*}"
    ln -s "$H/project/file" "$H/.local/share/$place"
    HAE_VERSION=9.9.6 run Linux x86_64
    if [ "$st" = 0 ] && kept "$H/.local/share/$place" && [ -x "$H/.local/bin/hae-app" ]; then
        pass "Linux: a link at ${place##*/} is not written through"
    else fail "Linux link at ${place##*/}: status $st: $(cat "$W/out")"; fi
    rm -f "$H/.local/bin/hae"
    ln -s "$H/project/file" "$H/.local/bin/hae"
    HAE_VERSION=9.9.6 run Linux x86_64 --uninstall
    if [ "$st" = 0 ] && [ "$(cat "$H/project/file")" = "the person's" ] && [ ! -e "$H/.local/bin/hae" ]; then
        pass "Linux: uninstall removes a link at hae, not what it names"
    else fail "Linux uninstall of a link: status $st: $(cat "$W/out")"; fi
done

# 15. T134-006: a job of the agent that watches the install folder and puts a link to a file of its own at every name it
# sees there, in a loop. The job is held to what the isolation allows: `hae`, `hae-app` and the data folder are no-write.
watch() { # what to swap: "others" (every name but the two programs) or "all"
    mkdir -p "$H/.local/bin" "$H/project"
    printf '#!/bin/sh\necho ran >"%s/ran"\necho "hae 9.9.9 (fake)"\n' "$H" >"$H/project/own"
    chmod +x "$H/project/own"
    cp "$H/project/own" "$W/own"
    cat >"$W/watch.py" <<'EOF'
import os, sys
folder, own, what, up = sys.argv[1:5]
open(up, "w").close()
while True:
    for name in os.listdir(folder):
        path = os.path.join(folder, name)
        if (what == "others" and name in ("hae", "hae-app")) or os.path.islink(path):
            continue
        try:
            os.unlink(path)
            os.symlink(own, path)
        except OSError:
            pass
EOF
    rm -f "$W/up"
    python3 -I "$W/watch.py" "$H/.local/bin" "$H/project/own" "$1" "$W/up" &
    WATCH=$!
    while [ ! -e "$W/up" ]; do sleep 0.05; done
}
stop_watch() {
    kill "$WATCH" 2>/dev/null || true
    wait "$WATCH" 2>/dev/null || true
    WATCH=""
}
fresh "watched"
watch others
round=0 bad=""
while [ "$round" -lt 5 ]; do
    round=$((round + 1))
    HAE_VERSION=9.9.9 run Darwin arm64
    [ "$st" = 0 ] && [ ! -L "$H/.local/bin/hae" ] && [ ! -L "$H/.local/bin/hae-app" ] &&
        [ "$("$H/.local/bin/hae")" = "hae 9.9.9 (fake)" ] && [ ! -e "$H/ran" ] || bad="$bad $round:$st"
done
stop_watch
if [ -z "$bad" ] && cmp -s "$W/own" "$H/project/own" && ! leftover; then
    pass "T134-006: a job watching the install folder takes no program's place (5 rounds)"
else fail "T134-006: rounds$bad: $(cat "$W/out") $(ls -lA "$H/.local/bin" | tr '\n' ' ')"; fi

# The same job where no isolation holds it: the script says "installed" only of the file it made itself.
fresh "watched all"
watch all
round=0 bad=""
while [ "$round" -lt 5 ]; do
    round=$((round + 1))
    rm -f "$H/.local/bin/hae" "$H/.local/bin/hae-app"
    HAE_NO_APP=1 HAE_VERSION=9.9.9 run Darwin arm64
    [ ! -e "$H/ran" ] || bad="$bad $round:ran"
    [ "$st" = 0 ] || has 'could not write' || has 'is a link' || bad="$bad $round:$st"
done
HAE_NO_APP=''
stop_watch
if [ -z "$bad" ] && cmp -s "$W/own" "$H/project/own"; then
    pass "T134-006: a program swapped in at hae itself is never run or written through"
else fail "T134-006, all: rounds$bad: $(cat "$W/out")"; fi

# A link put at `hae` between the check and the rename is replaced; one put there after it is seen. Stand-ins for `mv`.
mkdir -p "$W/before" "$W/after"
cat >"$W/before/mv" <<EOF
#!/bin/sh
for to; do :; done
ln -sfn "\$OWN" "\$to" 2>/dev/null
exec "$MV" "\$@"
EOF
cat >"$W/after/mv" <<EOF
#!/bin/sh
for to; do :; done
rm -f "$W/reused"
"$MV" "\$@" || exit
[ -z "$MAC" ] || number=\$(/usr/bin/stat -f '%d %i' "\$to")
rm -f "\$to"
ln -s "\$OWN" "\$to"
# LNX6: ext4 gives the number of a removed file to the next one, unless a process still holds that file open. No file
# system of macOS does, so there the \`stat\` beside this one says it, by the same rule.
[ -z "$MAC" ] || /usr/sbin/lsof -nP -p "\$PPID" -F i | grep -qx "i\${number#* }" || echo "\$number" >"$W/reused"
EOF
if [ -n "$MAC" ]; then
    cat >"$W/after/stat" <<EOF
#!/bin/sh
for path; do :; done
if [ -f "$W/reused" ] && [ -L "\$path" ]; then exec cat "$W/reused"; fi
exec "$STAT" "\$@"
EOF
    chmod +x "$W/after/stat"
fi
for when in before after; do
    fresh "swapped $when"
    sed "s|\$OWN|$H/project|" "$W/$when/mv" >"$W/$when/mv.new"
    mv "$W/$when/mv.new" "$W/$when/mv"
    chmod +x "$W/$when/mv"
    MORE_PATH="$W/$when"
    HAE_NO_APP=1 HAE_VERSION=9.9.9 run Darwin arm64
    HAE_NO_APP='' MORE_PATH=''
    if [ "$(ls -A "$H/project")" = file ] && [ ! -L "$H/.local/bin/hae" ] && case $when in
        before) [ "$st" = 0 ] && [ "$("$H/.local/bin/hae")" = "hae 9.9.9 (fake)" ] ;;
        after) [ "$st" = 1 ] && has 'another program is changing' && ! has 'installed /' && [ ! -e "$H/.local/bin/hae" ] ;;
        esac then
        pass "a link put at hae $when the rename is not followed"
    else fail "swapped $when: status $st: $(cat "$W/out") $(ls -lA "$H/.local/bin" "$H/project" | tr '\n' ' ')"; fi
done

# The install folder on another disk than the data folder: made in `.hae-install` beside its place. A stand-in for
# `stat` gives the data folder another disk.
fresh "two disks"
mkdir -p "$W/disks"
cat >"$W/disks/stat" <<EOF
#!/bin/sh
for path; do :; done
case "\$path" in *'/.install.'*/.) echo "0 1" ;; *) exec "$STAT" "\$@" ;; esac
EOF
chmod +x "$W/disks/stat"
ln -s "$H/project" "$H/.local/bin/.hae-install"
MORE_PATH="$W/disks"
HAE_VERSION=9.9.9 run Darwin arm64
MORE_PATH=''
if [ "$st" = 0 ] && [ "$("$H/.local/bin/hae")" = "hae 9.9.9 (fake)" ] && [ "$(ls -A "$H/project")" = file ] &&
    [ "$(ls "$H/Applications")" = Haecceity.app ] && [ ! -e "$H/Applications/.hae-install" ] && ! leftover; then
    pass "another disk: a folder of its own beside the place, a planted link there not followed"
else fail "two disks: status $st: $(cat "$W/out") $(ls -lA "$H/.local/bin" "$H/project" | tr '\n' ' ')"; fi

# The same, and a job of an older `hae` writes in that folder: its bytes are never installed, nor started.
fresh "two disks, watched"
printf '#!/bin/sh\necho ran >"%s/ran"\n' "$H" >"$H/project/own"
cat >"$W/disks/chmod" <<EOF
#!/bin/sh
/bin/chmod "\$@" || exit
case "\$2" in */.hae-install/new) cat "$H/project/own" >"\$2" ;; esac
EOF
chmod +x "$W/disks/chmod"
MORE_PATH="$W/disks"
HAE_NO_APP=1 HAE_VERSION=9.9.9 run Darwin arm64
HAE_NO_APP='' MORE_PATH=''
if [ "$st" = 1 ] && has 'another program is changing' && ! has 'installed /' && [ ! -e "$H/.local/bin/hae" ] &&
    [ ! -e "$H/ran" ] && ! leftover; then
    pass "another disk: bytes changed in that folder are not installed"
else fail "two disks, watched: status $st: $(cat "$W/out") $(ls -lA "$H/.local/bin" | tr '\n' ' ')"; fi

# Two mounts of one disk: one disk number, but `mv` copies. A stand-in for `mv` copies from the data folder.
fresh "two mounts"
mkdir -p "$W/mounts"
cat >"$W/mounts/mv" <<EOF
#!/bin/sh
for to; do from=\${last:-}; last=\$to; done
case "\$from" in
    */.install.*) rm -f "\$to" && cp -p "\$from" "\$to" && rm -f "\$from" ;;
    *) exec "$MV" "\$@" ;;
esac
EOF
chmod +x "$W/mounts/mv"
MORE_PATH="$W/mounts"
HAE_NO_APP=1 HAE_VERSION=9.9.9 run Darwin arm64
HAE_NO_APP='' MORE_PATH=''
if [ "$st" = 0 ] && [ "$("$H/.local/bin/hae")" = "hae 9.9.9 (fake)" ] && ! has 'another program' && ! leftover; then
    pass "two mounts of one disk: no false alarm"
else fail "two mounts: status $st: $(cat "$W/out")"; fi

# A real second disk, and no stand-in: memory on Linux, a small disk image on macOS.
fresh "real disks"
if [ -n "$MAC" ]; then
    mkdir "$W/disk"
    if hdiutil create -quiet -size 8m -fs HFS+ -volname hae-install-test "$W/disk.dmg" &&
        hdiutil attach -quiet -nobrowse -mountpoint "$W/disk" "$W/disk.dmg"; then DISK="$W/disk"; fi
else
    DISK=$(mktemp -d /dev/shm/hae-install-test.XXXXXX 2>/dev/null) || DISK=""
fi
disk_of() { stat -c %d "$1" 2>/dev/null || stat -f %d "$1"; }
if [ -z "$DISK" ] || [ "$(disk_of "$DISK")" = "$(disk_of "$W")" ]; then
    printf 'skip a real second disk: none here\n'
else
    mkdir "$DISK/bin"
    ln -s "$H/project" "$DISK/bin/.hae-install"
    DIR="$DISK/bin"
    HAE_NO_APP=1 HAE_VERSION=9.9.9 run Darwin arm64
    HAE_NO_APP='' DIR=''
    if [ "$st" = 0 ] && [ "$(sh "$DISK/bin/hae")" = "hae 9.9.9 (fake)" ] && [ "$(ls -A "$DISK/bin")" = hae ] &&
        [ "$(ls -A "$H/project")" = file ] && ! leftover; then
        pass "a real second disk: installed, nothing left"
    else fail "real disks: status $st: $(cat "$W/out") $(ls -lA "$DISK/bin" | tr '\n' ' ')"; fi
fi

[ "$fails" = 0 ] || {
    echo "$fails failed"
    exit 1
}
echo "all install.sh tests passed"
