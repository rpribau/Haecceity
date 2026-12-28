#!/bin/sh
# Tests install.sh against a fake release served over HTTPS from a temp directory (loopback only, a
# throwaway self-signed certificate trusted through CURL_CA_BUNDLE). Needs python3, openssl, curl, tar.
# Cases: good checksum (latest, HAE_VERSION and a named pre-release), bad checksum, missing checksum line, unsupported
# platforms, uninstall, help, a truncated script. Run from anywhere: sh scripts/test-install.sh
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
SCRIPT="$ROOT/install.sh"
SH=${SH:-sh} # the shell that runs install.sh: SH=dash sh scripts/test-install.sh
W=$(mktemp -d "${TMPDIR:-/tmp}/hae-install-test.XXXXXX")
PID=""
cleanup() {
    [ -z "$PID" ] || kill "$PID" 2>/dev/null || true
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

# A fake `uname` decides the platform the script sees.
mkdir -p "$W/fakebin"
cat >"$W/fakebin/uname" <<'EOF'
#!/bin/sh
case "$1" in -s) echo "$FAKE_OS" ;; -m) echo "$FAKE_ARCH" ;; *) echo "$FAKE_OS" ;; esac
EOF
chmod +x "$W/fakebin/uname"

# Fake release v9.9.9 for aarch64-apple-darwin, plus a corrupt one v9.9.8 and one without its sums line v9.9.7.
make_release() { # version, mode (good|bad|noline)
    v=$1
    name="hae-$v-aarch64-apple-darwin"
    d="$W/www/releases/download/v$v"
    mkdir -p "$d" "$W/build/$name"
    printf '#!/bin/sh\necho "hae %s (fake)"\n' "$v" >"$W/build/$name/hae"
    chmod +x "$W/build/$name/hae"
    echo "licence" >"$W/build/$name/LICENSE"
    tar -czf "$d/$name.tar.gz" -C "$W/build" "$name"
    sum=$( (sha256sum "$d/$name.tar.gz" 2>/dev/null || shasum -a 256 "$d/$name.tar.gz") | cut -d " " -f 1)
    case "$2" in
        good) printf '%s  %s\n' "$sum" "$name.tar.gz" >"$d/SHA256SUMS" ;;
        bad) printf '%s  %s\n' "0000000000000000000000000000000000000000000000000000000000000000" "$name.tar.gz" >"$d/SHA256SUMS" ;;
        noline) printf '%s  %s\n' "$sum" "other.tar.gz" >"$d/SHA256SUMS" ;;
    esac
}
make_release 9.9.9 good
make_release 9.9.8 bad
make_release 9.9.7 noline
make_release 9.9.10-prerelease-2 good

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
    env -i PATH="$W/fakebin:/usr/bin:/bin:/usr/sbin:/sbin" HOME="$W/home" TMPDIR="$W" \
        FAKE_OS="$os" FAKE_ARCH="$arch" CURL_CA_BUNDLE="$W/cert.pem" \
        HAE_DOWNLOAD_BASE="https://127.0.0.1:$PORT/releases" ${HAE_VERSION:+HAE_VERSION=$HAE_VERSION} \
        $SH "$SCRIPT" "$@" >"$W/out" 2>&1 || st=$?
}
BIN="$W/home/.local/bin/hae"
has() { grep -q "$1" "$W/out"; }
leftover() { ls -d "$W"/hae-install.* >/dev/null 2>&1; }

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
    env -i PATH="$W/fakebin:/usr/bin:/bin" HOME="$W/home" TMPDIR="$W" FAKE_OS=Darwin FAKE_ARCH=arm64 \
        CURL_CA_BUNDLE="$W/cert.pem" HAE_DOWNLOAD_BASE="https://127.0.0.1:$PORT/releases" \
        $SH <"$W/truncated.sh" >"$W/out" 2>&1 || st=$?
    if [ ! -e "$BIN" ] && ! leftover && ! has 'downloading'; then pass "truncated at line $cut/$lines runs nothing (status $st)"
    else fail "truncated at $cut: $(cat "$W/out")"; fi
done

# 8. Plain http is refused before any download.
st=0
env -i PATH="/usr/bin:/bin" HOME="$W/home" HAE_DOWNLOAD_BASE="http://127.0.0.1:$PORT/releases" \
    $SH "$SCRIPT" >"$W/out" 2>&1 || st=$?
if [ "$st" = 1 ] && has 'must be an https'; then pass "http base refused"
else fail "http base: status $st"; fi

[ "$fails" = 0 ] || {
    echo "$fails failed"
    exit 1
}
echo "all install.sh tests passed"
