# Shared settings for the sandbox scripts. Sourced, never run.
# Everything here addresses the dedicated `hae` Colima profile and its own OpenShell gateway.
# It never touches the default profile, the default docker context or the gateway on port 8080.
set -euo pipefail

PROFILE=${HAE_PROFILE:-hae}
SB_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(dirname "$SB_DIR")
STATE=${HAE_STATE:-$HOME/.local/state/hae-sandbox}
GW_NAME=hae
GW_PORT=8181
GW_DIR=$STATE/gateway          # private to the host: CA key, server key, JWT key, db, log
SHARE=$STATE/vm-share         # the only host directory mounted (read-only) into the VM
# VM size (owner decision 2026-11-13: SWE-bench-Live style tasks need ~16 GB RAM each; host has 15 cores, 24 GB).
VM_CPUS=${HAE_CPUS:-8}
VM_MEM=${HAE_MEM_GB:-16}
VM_DISK=${HAE_DISK_GB:-200}
IMAGE=${HAE_IMAGE:-hae:local}
SANDBOX=${HAE_SANDBOX:-hae-box}
PROVIDER=hae-nvidia
# Same supervisor build the owner's 0.0.116 gateway uses.
SUPERVISOR_IMAGE=ghcr.io/nvidia/openshell/supervisor@sha256:c8c42aef16c200063e32cbf72e553e4ead027085427b555efafd95063ecead42

# Address the new profile explicitly, whatever the shell's docker context is.
unset DOCKER_CONTEXT DOCKER_CONFIG
export DOCKER_HOST=unix://$HOME/.colima/$PROFILE/docker.sock
# Private openshell CLI metadata, so ~/.config/openshell (the owner's gateways) is never read or written.
export XDG_CONFIG_HOME=$STATE/cli-config
unset OPENSHELL_GATEWAY_ENDPOINT OPENSHELL_GATEWAY_INSECURE
export OPENSHELL_GATEWAY=$GW_NAME

# colima also reads XDG_CONFIG_HOME; keep it on the owner's ~/.colima.
colima() { env -u XDG_CONFIG_HOME colima "$@"; }

say() { printf '==> %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

vm_running() { colima list 2>/dev/null | awk -v p="$PROFILE" '$1==p && $2=="Running"{f=1} END{exit !f}'; }
vm_exists() { colima list 2>/dev/null | awk -v p="$PROFILE" '$1==p{f=1} END{exit !f}'; }
gw_pidfile=$GW_DIR/gateway.pid
gw_running() { [[ -f $gw_pidfile ]] && kill -0 "$(cat "$gw_pidfile")" 2>/dev/null; }

# Locate the env file that holds the NVIDIA key in a variable named `key`. The value is never printed.
env_file() {
  local f
  for f in "${HAE_ENV_FILE:-}" "$REPO/.env" "$(cd "$REPO" && dirname "$(git rev-parse --path-format=absolute --git-common-dir)")/.env"; do
    [[ -n $f && -f $f ]] && { echo "$f"; return; }
  done
  die "no .env found (set HAE_ENV_FILE=/path/to/.env; it must define key=...)"
}
# Export NVIDIA_API_KEY from that file into this process only (no sourcing, no echo).
load_key() {
  local f v; f=$(env_file)
  v=$(sed -nE 's/^key[[:space:]]*=[[:space:]]*//p' "$f" | tail -n1 | sed -E -e "s/^[\"']//" -e "s/[\"'[:space:]]+\$//")
  [[ -n $v ]] || die "$f has no key=... line"
  export NVIDIA_API_KEY=$v
}
