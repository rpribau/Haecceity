#!/usr/bin/env bash
# Delete only what this directory created: sandbox, provider, gateway state, the `hae` Colima profile
# (VM, images, volumes) and $STATE. Other Colima profiles, docker contexts and gateways are never touched.
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
[[ $PROFILE == hae ]] || die "refusing: PROFILE is '$PROFILE'"
say "This deletes: sandbox '$SANDBOX', provider '$PROVIDER', gateway state in $GW_DIR, Colima profile '$PROFILE' and $STATE"
if [[ ${1:-} != --yes ]]; then
  read -r -p "Type '$PROFILE' to confirm: " ans; [[ $ans == "$PROFILE" ]] || die "not confirmed"
fi
if vm_running && gw_running; then
  openshell sandbox delete "$SANDBOX" >/dev/null 2>&1 && say "Deleted sandbox" || true
  openshell provider delete "$PROVIDER" >/dev/null 2>&1 && say "Deleted provider" || true
fi
if gw_running; then say "Stopping gateway"; kill "$(cat "$gw_pidfile")"; fi
if vm_exists; then say "Deleting Colima profile '$PROFILE'"; colima delete "$PROFILE" --force --data; else say "No Colima profile '$PROFILE'"; fi
say "Removing $STATE"; rm -rf "$STATE"
