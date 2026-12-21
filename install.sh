#!/bin/sh
# Install Haecceity (the `hae` command) from a GitHub release.
#
#   curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh
#
# Options: --uninstall, --help. Environment: HAE_VERSION (default: the latest release),
# HAE_INSTALL_DIR (default: ~/.local/bin). Never uses sudo, never edits shell profiles.
# Everything is inside main(), called on the last line: a truncated download runs nothing.

set -eu

REPO_URL="https://github.com/rpribau/Haecceity"

say() { printf 'hae-install: %s\n' "$*"; }
die() {
    printf 'hae-install: error: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Install Haecceity (the `hae` command) from a GitHub release.

Usage: install.sh [--uninstall | --help]

  (no option)   download, verify (SHA-256) and install `hae`
  --uninstall   remove the installed `hae` binary and its licence files
  --help        show this text

Environment:
  HAE_VERSION       version to install, e.g. 0.3.0 (default: the latest release)
  HAE_INSTALL_DIR   where to put `hae` (default: ~/.local/bin)

Supported: macOS (arm64, x86_64) and Linux with glibc (x86_64, aarch64).
Nothing is installed with sudo and no shell profile is edited.
EOF
}

# Prints the release target for this machine, or stops.
detect_target() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$arch" in
        arm64 | aarch64) arch=aarch64 ;;
        x86_64 | amd64) arch=x86_64 ;;
        *) die "unsupported processor: $arch (supported: x86_64, arm64/aarch64). Build from source: $REPO_URL#building-from-source" ;;
    esac
    case "$os" in
        Darwin)
            # An x86_64 shell under Rosetta on Apple silicon: install the native build.
            if [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
                arch=aarch64
            fi
            echo "$arch-apple-darwin"
            ;;
        Linux)
            if ldd --version 2>&1 | grep -qi musl; then
                die "this Linux uses musl; the release binaries need glibc 2.35 or newer. Build from source: $REPO_URL#building-from-source"
            fi
            echo "$arch-unknown-linux-gnu"
            ;;
        *) die "unsupported system: $os (supported: macOS and Linux). Build from source: $REPO_URL#building-from-source" ;;
    esac
}

fetch() { # url, output file
    curl --proto '=https' --tlsv1.2 -fsSL --retry 2 -o "$2" "$1"
}

# Prints the version of the latest published release, from the redirect of /releases/latest (no API call).
latest_version() {
    url=$(curl --proto '=https' --tlsv1.2 -fsSLI -o /dev/null -w '%{url_effective}' "$BASE/latest") ||
        die "could not reach $BASE/latest"
    tag=${url##*/}
    case "$tag" in
        v[0-9]*) echo "${tag#v}" ;;
        *) die "no published release found at $BASE (got: $url)" ;;
    esac
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        die "neither sha256sum nor shasum is installed: cannot verify the download, so nothing was installed"
    fi
}

data_dir() { echo "${XDG_DATA_HOME:-$HOME/.local/share}/hae"; }

uninstall() {
    bin="$INSTALL_DIR/hae"
    if [ -e "$bin" ]; then
        rm -f "$bin"
        say "removed $bin"
    else
        say "no binary at $bin (set HAE_INSTALL_DIR if you installed elsewhere)"
    fi
    rm -rf "$(data_dir)/licenses"
    config="${XDG_CONFIG_HOME:-$HOME/.config}/hae"
    data=$(data_dir)
    state="${XDG_STATE_HOME:-$HOME/.local/state}/hae"
    say "your settings, sessions, knowledge stores and sign-in tokens were kept, in:"
    for d in "$config" "$data" "$state"; do
        if [ -d "$d" ]; then say "  $d"; else say "  $d (not present)"; fi
    done
    say "to delete them too:  rm -rf \"$config\" \"$data\" \"$state\""
}

install_hae() {
    command -v curl >/dev/null 2>&1 || die "curl is needed and was not found"
    command -v tar >/dev/null 2>&1 || die "tar is needed and was not found"
    target=$(detect_target)
    version=${HAE_VERSION:-}
    version=${version#v}
    [ -n "$version" ] || version=$(latest_version)
    case "$version" in
        *[!0-9A-Za-z.+-]* | "") die "invalid HAE_VERSION: $version" ;;
    esac

    name="hae-$version-$target"
    archive="$name.tar.gz"
    url="$BASE/download/v$version"

    TMP=$(mktemp -d "${TMPDIR:-/tmp}/hae-install.XXXXXX")
    trap 'rm -rf "$TMP"' EXIT
    trap 'exit 130' INT TERM

    say "downloading Haecceity $version for $target"
    fetch "$url/$archive" "$TMP/$archive" || die "download failed: $url/$archive"
    fetch "$url/SHA256SUMS" "$TMP/SHA256SUMS" || die "download failed: $url/SHA256SUMS"

    expected=$(awk -v f="$archive" '$2 == f || $2 == "*" f { print $1 }' "$TMP/SHA256SUMS")
    [ -n "$expected" ] || die "SHA256SUMS has no line for $archive; nothing was installed"
    actual=$(sha256_of "$TMP/$archive")
    [ "$expected" = "$actual" ] ||
        die "checksum mismatch for $archive (expected $expected, got $actual); nothing was installed"
    say "checksum ok"

    tar -xzf "$TMP/$archive" -C "$TMP"
    [ -f "$TMP/$name/hae" ] || die "the archive has no $name/hae; nothing was installed"

    mkdir -p "$INSTALL_DIR"
    # Copy next to the destination, then rename: an upgrade never leaves half a binary.
    cp "$TMP/$name/hae" "$INSTALL_DIR/.hae.tmp.$$"
    chmod 755 "$INSTALL_DIR/.hae.tmp.$$"
    mv -f "$INSTALL_DIR/.hae.tmp.$$" "$INSTALL_DIR/hae"
    licenses="$(data_dir)/licenses"
    mkdir -p "$licenses"
    for f in "$TMP/$name"/*; do
        [ "$(basename "$f")" = hae ] || cp "$f" "$licenses/"
    done
    say "installed $INSTALL_DIR/hae (licence files in $licenses)"

    case ":$PATH:" in
        *":$INSTALL_DIR:"*) ;;
        *)
            say "$INSTALL_DIR is not on your PATH. Add this line to your shell's startup file:"
            # shellcheck disable=SC2016 # the line is printed for the user, $PATH must stay literal
            printf '  export PATH="%s:$PATH"\n' "$INSTALL_DIR"
            ;;
    esac
    say "next: run \`hae doctor\`, then \`hae\` in a project folder"
}

main() {
    BASE="${HAE_DOWNLOAD_BASE:-$REPO_URL/releases}"
    case "$BASE" in
        https://*) ;;
        *) die "HAE_DOWNLOAD_BASE must be an https:// URL" ;;
    esac
    INSTALL_DIR="${HAE_INSTALL_DIR:-$HOME/.local/bin}"
    case "${1:-}" in
        "") install_hae ;;
        --uninstall) uninstall ;;
        -h | --help) usage ;;
        *)
            usage >&2
            exit 2
            ;;
    esac
}

main "$@"
