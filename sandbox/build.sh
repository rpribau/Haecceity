#!/usr/bin/env bash
# Build the image inside the hae VM from the current working tree (no key is read or passed).
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
vm_running || die "VM '$PROFILE' is not running; run sandbox/up.sh"
say "docker build -> $IMAGE (context: $REPO)"
cd "$REPO" && docker build -f sandbox/Dockerfile -t "$IMAGE" "$@" .
