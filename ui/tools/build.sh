#!/usr/bin/env bash
# Type-check and build ui/ into crates/hae-serve/web/ (with BUILD.json and the licence files). Offline.
set -euo pipefail
exec "$(dirname "${BASH_SOURCE[0]}")/node.sh" npm run --silent build
