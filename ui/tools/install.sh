#!/usr/bin/env bash
# Install the locked dependencies into ui/node_modules: npm ci, no package scripts, no browser download.
set -euo pipefail
HAE_UI_NETWORK=1 exec "$(dirname "${BASH_SOURCE[0]}")/node.sh" npm ci --ignore-scripts --no-audit --no-fund
