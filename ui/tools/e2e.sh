#!/usr/bin/env bash
# End-to-end tests. `mock` (default): Playwright against the built bundle and the mock wire (e2e/mock-wire.ts);
# on the host only the installed Google Chrome, in the container Chromium, Firefox and WebKit.
# `real` (UI11): Playwright against the `hae` binary of this repository (e2e/playwright.real.config.ts); on the
# host it is built first with cargo (HAE_BIN names another one); in the container it is the image's own
# (e2e/Dockerfile builds it). `all`: mock, then real.
set -euo pipefail
mode=${1:-mock}
case "$mode" in
  mock) exec "$(dirname "${BASH_SOURCE[0]}")/node.sh" npx playwright test --config e2e/playwright.config.ts ;;
  real)
    repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
    if [ "${HAE_UI_HOST_NODE:-}" = "1" ]; then
      if [ -z "${HAE_BIN:-}" ]; then
        (cd "$repo" && cargo build -p hae -p hae-fixture-forge --quiet && cargo build -p hae-fixture-web --example serve --quiet)
        export HAE_BIN="$repo/target/debug/hae"
      fi
      exec "$(dirname "${BASH_SOURCE[0]}")/node.sh" npx playwright test --config e2e/playwright.real.config.ts
    fi
    # Container (not run yet, see e2e/Dockerfile): the image with the Linux binary, node_modules in the named volume
    # install.sh filled, no network (the provider and every server are on the container's loopback).
    # shellcheck source=../../sandbox/lib.sh
    source "$repo/sandbox/lib.sh"
    vm_running || { echo "the Colima profile $PROFILE is not running: run sandbox/up.sh, or use HAE_UI_HOST_NODE=1" >&2; exit 1; }
    docker build -q -f "$repo/ui/e2e/Dockerfile" -t hae-ui-e2e-real "$repo" >/dev/null
    exec docker run --rm --init -v "$repo/ui:/work/ui" -v hae-ui-node-modules:/work/ui/node_modules \
      -v "$repo/crates/hae-serve/web:/work/crates/hae-serve/web" \
      -w /work/ui --network none hae-ui-e2e-real npx playwright test --config e2e/playwright.real.config.ts ;;
  all) "$0" mock && exec "$0" real ;;
  *) echo "usage: ui/tools/e2e.sh [mock|real|all]" >&2; exit 2 ;;
esac
