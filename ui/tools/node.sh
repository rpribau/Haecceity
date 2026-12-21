#!/usr/bin/env bash
# Run a command of the web toolchain in ui/ (UI.md §6.3).
#
# Canonical path (the release rebuild): the pinned Playwright image (image.lock) on the dedicated Colima profile of
# sandbox/lib.sh; node_modules lives in a named volume, the network is off unless HAE_UI_NETWORK=1.
# Host path (HAE_UI_HOST_NODE=1, the owner's decision of 2026-12-12): the host's own node and npm and the
# installed Google Chrome. Nothing is installed on the host: npm writes only ui/node_modules (gitignored) and never
# runs package scripts; Playwright never downloads a browser.
set -euo pipefail
UI=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
REPO=$(dirname "$UI")
[ $# -gt 0 ] || { echo "usage: ui/tools/node.sh <command…>" >&2; exit 2; }

export PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1
export npm_config_ignore_scripts=true

if [ "${HAE_UI_HOST_NODE:-}" = "1" ]; then
  command -v node >/dev/null && command -v npm >/dev/null || {
    echo "HAE_UI_HOST_NODE=1 needs node and npm on PATH (nothing is installed for you)" >&2; exit 1; }
  version=$(node -p 'process.versions.node')
  major=${version%%.*}
  rest=${version#*.}; minor=${rest%%.*}
  if [ "$major" -lt 22 ] || { [ "$major" -eq 22 ] && [ "$minor" -lt 22 ]; }; then
    echo "node $version is too old: 22.22 or later" >&2; exit 1
  fi
  cd "$UI"
  exec "$@"
fi

# shellcheck source=../../sandbox/lib.sh
source "$REPO/sandbox/lib.sh"
IMAGE=$(tr -d '[:space:]' < "$UI/tools/image.lock")
IMAGE="mcr.microsoft.com/playwright:${IMAGE}"
if ! vm_running; then
  echo "the Colima profile $PROFILE is not running: run sandbox/up.sh, or use HAE_UI_HOST_NODE=1" >&2
  exit 1
fi
network=none
[ "${HAE_UI_NETWORK:-}" = "1" ] && network=bridge
exec docker run --rm --init \
  -e PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 -e npm_config_ignore_scripts=true \
  -v "$UI:/work/ui" \
  -v "$REPO/crates/hae-serve/web:/work/crates/hae-serve/web" \
  -v hae-ui-node-modules:/work/ui/node_modules \
  -w /work/ui --network "$network" "$IMAGE" "$@"
