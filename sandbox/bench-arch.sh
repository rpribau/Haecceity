#!/usr/bin/env bash
# Rough cost of running linux/amd64 images in the (aarch64) hae VM through qemu-user binfmt emulation:
# the same workloads in a throw-away rust:1.99.1-bookworm container, native arm64 vs emulated amd64.
#   sandbox/bench-arch.sh [crate] [cargo-timeout-seconds]     # defaults: hae-core, 600
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
set +e
crate=${1:-hae-core}; cap=${2:-600}
vm_running || die "VM '$PROFILE' is not running; run sandbox/up.sh"
secs() { local s=$(date +%s); "$@" >/dev/null 2>&1; echo "$? $(( $(date +%s) - s ))"; }
for plat in linux/arm64 linux/amd64; do
  c=hae-bench-${plat#linux/}
  docker rm -f "$c" >/dev/null 2>&1
  say "[$plat] starting a throw-away container ($c)"
  docker run -d --name "$c" --platform "$plat" rust:1.99.1-bookworm sleep infinity >/dev/null
  docker exec "$c" mkdir -p /src /w
  for f in Cargo.toml Cargo.lock rust-toolchain.toml; do docker cp "$REPO/$f" "$c:/src/"; done
  docker cp "$REPO/crates" "$c:/src/crates"
  docker exec -w /src "$c" cargo fetch --locked >/dev/null 2>&1
  say "[$plat] uname -m: $(docker exec "$c" uname -m)"
  read -r rc t < <(secs docker exec "$c" python3 -c 'print(sum(i*i for i in range(3*10**7)))')
  say "[$plat] python3 loop of 3*10^7: rc=$rc ${t}s"
  docker exec "$c" sh -c 'for i in $(seq 1 1500); do echo "int f$i(int x){int s=0;for(int j=0;j<x;j++){s+=j*$i%7;}return s;}"; done > /w/big.c'
  read -r rc t < <(secs docker exec -w /w "$c" gcc -O2 -c big.c -o big.o)
  say "[$plat] gcc -O2 of a 1500-function C file: rc=$rc ${t}s"
  read -r rc t < <(secs docker exec -w /src "$c" timeout "$cap" cargo build --release --locked -p "$crate")
  if [[ $rc == 124 ]]; then say "[$plat] cargo build --release -p $crate: TIMED OUT after ${cap}s (no progress)"; else say "[$plat] cargo build --release -p $crate: rc=$rc ${t}s"; fi
  docker rm -f "$c" >/dev/null
done
