#!/usr/bin/env bash
# Run a command inside the sandbox, e.g.:
#   sandbox/run.sh hae models
#   sandbox/run.sh --workdir /sandbox/work --timeout 600 -- hae run --auto "fix the tests"
# The NVIDIA key is never passed here: the gateway holds it (set from the env file by up.sh) and the proxy injects
# it on requests to integrate.api.nvidia.com. Inside, NVIDIA_API_KEY is an opaque placeholder.
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
workdir=/sandbox; timeout=0
while [[ ${1:-} == --workdir || ${1:-} == --timeout ]]; do
  [[ $1 == --workdir ]] && workdir=$2 || timeout=$2; shift 2
done
[[ ${1:-} == -- ]] && shift
[[ $# -gt 0 ]] || die "usage: run.sh [--workdir DIR] [--timeout SECONDS] [--] command [args...]"
vm_running && gw_running || die "not up; run sandbox/up.sh"
args=(--workdir "$workdir")
[[ $timeout != 0 ]] && args+=(--timeout "$timeout")
exec openshell sandbox exec -n "$SANDBOX" "${args[@]}" -- "$@"
