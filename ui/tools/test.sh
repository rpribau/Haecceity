#!/usr/bin/env bash
# Type-check and run the unit tests (vitest, jsdom). Offline.
set -euo pipefail
exec "$(dirname "${BASH_SOURCE[0]}")/node.sh" npm run --silent test
