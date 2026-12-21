#!/usr/bin/env bash
# Interactive shell inside the sandbox.
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
vm_running && gw_running || die "not up; run sandbox/up.sh"
exec openshell sandbox connect "$SANDBOX"
