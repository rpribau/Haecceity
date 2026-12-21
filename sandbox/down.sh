#!/usr/bin/env bash
# Stop (never delete): the sandbox, the gateway and the hae VM. `sandbox/up.sh` brings them back.
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
if vm_running && gw_running; then
  say "Stopping sandbox '$SANDBOX'"; openshell sandbox stop "$SANDBOX" >/dev/null 2>&1 || true
fi
if gw_running; then say "Stopping gateway '$GW_NAME' (pid $(cat "$gw_pidfile"))"; kill "$(cat "$gw_pidfile")"; rm -f "$gw_pidfile"
else say "Gateway '$GW_NAME' not running"; fi
if vm_running; then say "Stopping Colima profile '$PROFILE'"; colima stop "$PROFILE"; else say "Colima profile '$PROFILE' not running"; fi
