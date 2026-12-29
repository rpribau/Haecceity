#!/bin/sh
# cargo's runner (.cargo/config.toml, T112): a test program gets an empty HOME of its own, so none
# reads or writes the person's config, sessions, keys, state or knowledge store. Anything else
# (`cargo run`) is started as it is. HAE_TEST_HOMES=<dir> keeps each program's HOME under <dir>.
case $1 in
# An example's test program has a hash in its name; `cargo run --example` starts it without (T117-001).
*/deps/* | */rustdoctest* | */examples/*-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]) ;;
*) exec "$@" ;;
esac

real=${HAE_TEST_REAL_HOME:-$HOME}
# The toolchain stays where it is, for a test that runs cargo or rustc.
[ -n "${CARGO_HOME:-}" ] || [ ! -d "$real/.cargo" ] || export CARGO_HOME="$real/.cargo"
[ -n "${RUSTUP_HOME:-}" ] || [ ! -d "$real/.rustup" ] || export RUSTUP_HOME="$real/.rustup"

if [ -n "${HAE_TEST_HOMES:-}" ]; then
    home="$HAE_TEST_HOMES/${1##*/}.$$"
    mkdir -p "$home" || exit 1
else
    tmp=${TMPDIR:-/tmp}
    home=$(mktemp -d "${tmp%/}/hae-test-home.XXXXXX") || exit 1
fi

# `hae_config` refuses the person's own folders while this is set (crates/hae-config/src/paths.rs).
export HAE_TEST_REAL_HOME="$real" HOME="$home"
# Unset, not moved: each follows HOME, also the one a test gives a program it starts.
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME
unset GIT_CONFIG_GLOBAL CLAUDE_CONFIG_DIR CLAUDE_SUBSCRIPTION_DIRECTSDK_CONFIG_DIR SSH_AUTH_SOCK
# A config file or text does not follow HOME (T117-002); the SENTINEL_ names are read as HAE_.
unset HAE_CONFIG HAE_CONFIG_CONTENT SENTINEL_CONFIG SENTINEL_CONFIG_CONTENT
# CS2: only a fake `claude` named by its absolute path is ever started (T112-003).
export HAE_NO_REAL_CLAUDE=1

"$@"
status=$?
[ -n "${HAE_TEST_HOMES:-}" ] || rm -rf "$home" 2>/dev/null
exit $status
