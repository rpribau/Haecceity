#!/bin/sh
# Install Haecceity (the `hae` command and its desktop app) from a GitHub release.
#
#   curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh
#
# Options: --uninstall, --help. Environment: HAE_VERSION (default: the latest release),
# HAE_INSTALL_DIR (default: ~/.local/bin), HAE_NO_APP=1 (no desktop app). Never uses sudo, never edits shell profiles.
# Everything is inside main(), called on the last line: a truncated download runs nothing.

set -eu

REPO_URL="https://github.com/rpribau/Haecceity"
APP_ID="app.haecceity.desktop" # packaging/macos/Info.plist: how the script knows its own Haecceity.app
# T140-001: the only folders a tool is taken from. A command of an agent can write the folder this script installs into,
# and others of the person's PATH; it cannot write these (the second line's last one is NixOS, root's).
SYSTEM_PATH=/usr/bin:/bin:/usr/sbin:/sbin:/run/current-system/sw/bin

say() { printf 'hae-install: %s\n' "$*"; }
die() {
    printf 'hae-install: error: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Install Haecceity (the `hae` command and its desktop app) from a GitHub release.

Usage: install.sh [--uninstall | --help]

  (no option)   download, verify (SHA-256) and install `hae`, and the desktop app where the release has it
  --uninstall   remove the installed `hae`, its desktop app and its licence files
  --help        show this text

Environment:
  HAE_VERSION       version to install, e.g. 0.3.0 (default: the latest release)
  HAE_INSTALL_DIR   where to put `hae` (default: ~/.local/bin)
  HAE_NO_APP=1      leave the desktop app out (and remove the one this script installed), for servers

Supported: macOS (arm64, x86_64) and Linux with glibc (x86_64, aarch64).
The desktop app is ~/Applications/Haecceity.app on macOS and on Linux (a preview, not tried by a person) an entry of the
applications menu.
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

# -q, first: no ~/.curlrc, which a command of an agent can write and which could name another server.
fetch() { # url, output file
    curl -q --proto '=https' --tlsv1.2 -fsSL --retry 2 -o "$2" "$1"
}

# Prints the version of the latest published release, from the redirect of /releases/latest (no API call).
latest_version() {
    url=$(curl -q --proto '=https' --tlsv1.2 -fsSLI -o /dev/null -w '%{url_effective}' "$BASE/latest") ||
        die "could not reach $BASE/latest"
    tag=${url##*/}
    case "$tag" in
        v[0-9]*) echo "${tag#v}" ;;
        *) die "no published release found at $BASE (got: $url)" ;;
    esac
}

sha256_of() { # read as input: GNU marks the sum of a file with a backslash in its name
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum <"$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 <"$1" | cut -d ' ' -f 1
    else
        die "neither sha256sum nor shasum is installed: cannot verify the download, so nothing was installed"
    fi
}

data_dir() { echo "${XDG_DATA_HOME:-$HOME/.local/share}/hae"; }

# The first program of a new version runs here: macOS checks each new program at its first start, for seconds.
# Not with our input, which is this script when it comes through a pipe.
runs() { "$1" --version </dev/null >/dev/null 2>&1; }

# macOS blocks a program that a browser, or a terminal that marks its downloads, wrote. curl marks nothing.
marked() { [ "$OS" = Darwin ] && xattr -p com.apple.quarantine "$1" >/dev/null 2>&1; }

tell_if_marked() { # program, what to name when it is the program of an app
    if marked "$1"; then
        say "macOS marked ${2:-$1} as downloaded and may refuse to open it. If you trust this release, remove the mark:"
        printf '  xattr -dr com.apple.quarantine "%s"\n' "${2:-$1}"
    fi
}

mac_app() { echo "$HOME/Applications/Haecceity.app"; }
menu_entry() { echo "${XDG_DATA_HOME:-$HOME/.local/share}/applications/haecceity.desktop"; }
menu_icon() { echo "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/512x512/apps/haecceity.png"; }

# Whether this script wrote $1: anything else of that name is the person's own and stays as it is.
our_mac_app() {
    [ ! -L "$1" ] && [ -f "$1/Contents/Resources/engine-path" ] &&
        grep -qF "<string>$APP_ID</string>" "$1/Contents/Info.plist" 2>/dev/null
}
our_menu_entry() { [ ! -L "$1" ] && grep -q '^Exec=".*/hae-app"$' "$1" 2>/dev/null; }

# Removes the desktop app of this install folder; one of another folder stays.
remove_app() {
    if [ -e "$INSTALL_DIR/hae-app" ]; then
        rm -f "$INSTALL_DIR/hae-app"
        say "removed $INSTALL_DIR/hae-app"
    fi
    app=$(mac_app)
    if [ "$OS" = Darwin ] && our_mac_app "$app" &&
        [ "$(cat "$app/Contents/Resources/engine-path")" = "$INSTALL_DIR/hae" ]; then
        if rm -rf "$app"; then say "removed $app"; else say "could not remove $app: move it to the Trash yourself"; fi
    fi
    entry=$(menu_entry)
    if [ "$OS" = Linux ] && our_menu_entry "$entry" && grep -qxF "Exec=\"$INSTALL_DIR/hae-app\"" "$entry"; then
        rm -f "$entry" "$(menu_icon)"
        say "removed $entry"
    fi
}

# Writes ~/Applications/Haecceity.app from the archive's files ($1): built and signed beside its place, then renamed.
# On a failure it says so and fails; `hae` and `hae app` are installed already.
install_mac_app() {
    app=$(mac_app)
    if { [ -e "$app" ] || [ -L "$app" ]; } && ! our_mac_app "$app"; then
        say "$app is not from this script, so it was left alone. The desktop app opens with \`hae app\`"
        return 0
    fi
    mkdir -p "$HOME/Applications" && stage "$HOME/Applications" || return 1
    new="$WORK/Haecceity.app/Contents"
    mkdir -p "$new/MacOS" "$new/Resources" &&
        cp "$1/hae-app" "$new/MacOS/hae-app" && chmod 755 "$new/MacOS/hae-app" &&
        cp "$1/Haecceity.icns" "$new/Resources/Haecceity.icns" &&
        sed -e "s/@VERSION@/$version/" -e "s/@NUMBER@/${version%%[!0-9.]*}/" "$1/Info.plist" >"$new/Info.plist" &&
        # A plain file, not a link: a link out of the bundle breaks its signature.
        printf '%s\n' "$INSTALL_DIR/hae" >"$new/Resources/engine-path" &&
        codesign --force --sign - "$WORK/Haecceity.app" 2>"$TMP/codesign" &&
        codesign --verify --strict "$WORK/Haecceity.app" 2>"$TMP/codesign" || {
        [ ! -s "$TMP/codesign" ] || cat "$TMP/codesign" >&2
        return 1
    }
    marked "$new/MacOS/hae-app" || runs "$new/MacOS/hae-app" || say "$app does not start on this Mac"
    if [ -e "$app" ]; then mv "$app" "$WORK/old" || return 1; fi
    if ! move "$WORK/Haecceity.app" "$app"; then
        [ ! -e "$WORK/old" ] || mv "$WORK/old" "$app"
        return 1
    fi
    unstage
    say "installed $app"
    tell_if_marked "$app/Contents/MacOS/hae-app" "$app"
}

# The menu entry and its icon, from the archive's files ($1).
install_menu_entry() {
    entry=$(menu_entry)
    icon=$(menu_icon)
    if { [ -e "$entry" ] || [ -L "$entry" ]; } && ! our_menu_entry "$entry"; then
        say "$entry is not from this script, so it was left alone. The desktop app opens with \`hae app\`"
        return 0
    fi
    case "$INSTALL_DIR" in
        # shellcheck disable=SC1003 # one backslash
        *[\"\`\$%\\]* | *'
'*)
            say "no menu entry: $INSTALL_DIR has a character that a menu entry cannot hold"
            return 0
            ;;
    esac
    mkdir -p "$(dirname "$entry")" "$(dirname "$icon")" || return 1
    # A link at the icon's place is left alone: the entry is written without a new icon.
    place "$1/haecceity.png" "$icon" 644 || say "could not write $icon (a link there is left alone)"
    while IFS= read -r line; do
        case "$line" in
            Exec=*) printf 'Exec="%s"\n' "$INSTALL_DIR/hae-app" ;;
            *) printf '%s\n' "$line" ;;
        esac
    done <"$1/haecceity.desktop" >"$TMP/entry" && place "$TMP/entry" "$entry" 644 || return 1
    say "installed $entry"
    say "the desktop app on Linux is a preview: built and smoke-tested on CI under X11 only, Wayland untested, not yet tried by a person"
}

uninstall() {
    bin="$INSTALL_DIR/hae"
    if [ -e "$bin" ]; then
        rm -f "$bin"
        say "removed $bin"
    else
        say "no binary at $bin (set HAE_INSTALL_DIR if you installed elsewhere)"
    fi
    remove_app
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

# T131-001: a command of the agent may have left a link at a place this script writes. Never write through one.
refuse_link() {
    [ ! -L "$1" ] || die "$1 is a link, so nothing was installed: remove it and run the install line again"
}

# T134-006: a job of the agent may watch the install folder, so nothing is made there. Every file is made, checked and
# started once in a private folder a command of the agent cannot write, then renamed to its place.

# The disk and the number of the file $1 itself, not of what a link names (GNU, else BSD).
ident() { stat -c '%d %i' "$1" 2>/dev/null || stat -f '%d %i' "$1" 2>/dev/null; }

# Sets WORK to a private folder on the disk of the folder $1, since a rename needs one disk: $TMP, in the data folder,
# else `.hae-install` there. `hae` keeps the agent's commands from writing either (crates/hae-core/src/isolation.rs).
stage() {
    unstage # of a file that failed
    WORK=$TMP
    disk=$(ident "$1/.") && ours=$(ident "$TMP/.") || return 1
    [ "${disk%% *}" = "${ours%% *}" ] || beside "$1"
}
beside() {
    WORK="$1/.hae-install"
    rm -rf "$WORK" && mkdir -m 700 "$WORK" || return 1
    STAGE=$WORK
}
unstage() {
    [ -z "$STAGE" ] || rm -rf "$STAGE"
    STAGE=""
}

changing() {
    say "another program is changing $1 while it is installed. Stop it (a command an agent left running?) and try again"
}

# Renames $1 to $2: a link there is replaced, not followed. Then what is at $2 must be the file just made and no other,
# or this fails with 2. The caller holds $1 open (9<"$1"): Linux gives the number of a removed file to the next one made,
# so without that a link put there after the rename can have the same number.
renamed() {
    made=$(ident "$1") || return 1
    # GNU, then BSD, then a system with neither option.
    mv -fT "$1" "$2" 2>/dev/null || mv -fh "$1" "$2" 2>/dev/null ||
        { [ ! -L "$2" ] && [ ! -d "$2" ] && mv -f "$1" "$2"; } || return 1
    if [ -L "$2" ]; then
        rm -f "$2"
        return 2
    fi
    [ "$(ident "$2")" = "$made" ] || return 2
}

# The same, and says so when another program is at $2.
move() {
    moved=0
    renamed "$1" "$2" 9<"$1" || moved=$?
    [ "$moved" != 2 ] || changing "$2"
    return "$moved"
}

# Copies $1, a file in $TMP, to $2 with mode $3. A link or a folder at $2 is refused.
place() {
    [ ! -L "$2" ] && [ ! -d "$2" ] && stage "${2%/*}" || return 1
    cp "$1" "$TMP/new" && chmod "$3" "$TMP/new" || return 1
    [ "$3" != 755 ] || starts "$TMP/new" "$2"
    # Two mounts of one disk (a bind mount) have one disk number, and `mv` copies between them: another file, so not
    # accepted. Then, too, the file is made beside its place.
    if [ -n "$STAGE" ] || ! renamed "$TMP/new" "$2" 9<"$TMP/new"; then
        [ -n "$STAGE" ] || beside "${2%/*}" || return 1
        cp "$1" "$WORK/new" && chmod "$3" "$WORK/new" && move "$WORK/new" "$2" || return 1
        # A job of an older `hae` may write in that folder: the bytes must be those of the private copy.
        [ "$(sha256_of "$2")" = "$(sha256_of "$1")" ] || {
            rm -f "$2"
            changing "$2"
            return 1
        }
    fi
    unstage
}

starts() { # the program, its place
    marked "$1" || runs "$1" || case "$OS-${2##*/}" in
        Linux-hae-app) say "the desktop app needs WebKitGTK 4.1 (libwebkit2gtk-4.1-0 on Ubuntu and Debian); \`hae\` does not" ;;
        *) say "warning: $2 does not start on this system" ;;
    esac
}

# Puts the program $1 in the install folder.
put() {
    place "$1" "$INSTALL_DIR/${1##*/}" 755 || die "could not write $INSTALL_DIR/${1##*/}"
}

install_hae() {
    for tool in curl tar; do
        command -v "$tool" >/dev/null 2>&1 ||
            die "$tool is needed and was not found in the system folders (/usr/bin, /bin): install it with your system's package manager (on Ubuntu and Debian: sudo apt install $tool). A $tool from snap, Homebrew or your own folders is not used"
    done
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

    # Not the system's temporary folder, which a command of the agent can write (T134-006). mktemp makes it mode 700.
    private=$(data_dir)
    mkdir -p "$private" && TMP=$(mktemp -d "$private/.install.XXXXXX") || die "could not make a folder in $private"
    STAGE=""
    trap 'rm -rf "$TMP" ${STAGE:+"$STAGE"}' EXIT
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
    # Both checked before either is written.
    refuse_link "$INSTALL_DIR/hae"
    if [ -z "${HAE_NO_APP:-}" ] && [ -f "$TMP/$name/hae-app" ]; then refuse_link "$INSTALL_DIR/hae-app"; fi
    # Renamed into place whole: an upgrade never leaves half a binary.
    put "$TMP/$name/hae"
    say "installed $INSTALL_DIR/hae"
    licenses="$(data_dir)/licenses"
    if [ -L "$licenses" ]; then
        say "$licenses is a link, so the licence files were not written"
    else
        mkdir -p "$licenses"
        for f in "$TMP/$name"/*; do
            case "${f##*/}" in
                hae | hae-app | Info.plist | Haecceity.icns | haecceity.desktop | haecceity.png) ;;
                *) place "$f" "$licenses/${f##*/}" 644 || say "could not write $licenses/${f##*/}" ;;
            esac
        done
        say "licence files in $licenses"
    fi

    # The window and its engine must be of one version, so an app this release does not renew is removed.
    if [ -n "${HAE_NO_APP:-}" ] || [ ! -f "$TMP/$name/hae-app" ]; then
        remove_app
    else
        [ ! -e "$INSTALL_DIR/hae-app" ] || say "if the desktop app is open, quit it and open it again"
        put "$TMP/$name/hae-app"
        if [ "$OS" = Darwin ]; then
            install_mac_app "$TMP/$name" || say "could not write $(mac_app). The desktop app opens with \`hae app\`"
        else
            install_menu_entry "$TMP/$name" || say "could not write the menu entry. The desktop app opens with \`hae app\`"
        fi
        tell_if_marked "$INSTALL_DIR/hae-app"
    fi
    tell_if_marked "$INSTALL_DIR/hae"

    case ":$USER_PATH:" in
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
    USER_PATH=$PATH
    PATH=$SYSTEM_PATH
    export PATH
    BASE="${HAE_DOWNLOAD_BASE:-$REPO_URL/releases}"
    case "$BASE" in
        https://*) ;;
        *) die "HAE_DOWNLOAD_BASE must be an https:// URL" ;;
    esac
    OS=$(uname -s)
    INSTALL_DIR="${HAE_INSTALL_DIR:-$HOME/.local/bin}"
    # Written into the app, so in full.
    case "$INSTALL_DIR" in /*) ;; *) INSTALL_DIR="$PWD/$INSTALL_DIR" ;; esac
    INSTALL_DIR=${INSTALL_DIR%/}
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
