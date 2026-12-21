#!/usr/bin/env bash
# Create or start everything: the `hae` Colima VM, its own OpenShell gateway (port 8181), the NVIDIA
# provider and the sandbox. Idempotent: re-running only fills in what is missing.
#   sandbox/up.sh            # VM + gateway + provider + sandbox (builds the image if it is missing)
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
for c in colima docker openshell openshell-gateway openssl; do command -v "$c" >/dev/null || die "$c not found on PATH"; done

# --- 1. VM ------------------------------------------------------------------------------------------------
mkdir -p "$SHARE/tls/client" "$SHARE/state" "$SHARE/share" "$GW_DIR/tls/server" "$GW_DIR/jwt" "$XDG_CONFIG_HOME"
chmod 700 "$STATE" "$GW_DIR" "$GW_DIR/jwt"
if vm_running; then
  say "Colima profile '$PROFILE' already running (to resize it: sandbox/down.sh, then sandbox/up.sh)"
elif vm_exists; then
  say "Starting existing Colima profile '$PROFILE' ($VM_CPUS CPU, $VM_MEM GB RAM, disk grown to $VM_DISK GB if smaller)"
  colima start "$PROFILE" --cpus "$VM_CPUS" --memory "$VM_MEM" --disk "$VM_DISK" --activate=false --ssh-config=false --mount "$SHARE"
else
  say "Creating Colima profile '$PROFILE' (aarch64, $VM_CPUS CPU, $VM_MEM GB RAM, $VM_DISK GB disk, read-only mount of $SHARE only)"
  colima start "$PROFILE" --vm-type vz --arch aarch64 --cpus "$VM_CPUS" --memory "$VM_MEM" --disk "$VM_DISK" --runtime docker \
    --activate=false --ssh-config=false --hostname "$PROFILE" --mount "$SHARE"
fi
docker info >/dev/null || die "docker daemon of profile '$PROFILE' not reachable at $DOCKER_HOST"
say "docker: $(docker info --format '{{.ServerVersion}}, kernel {{.KernelVersion}}, {{.NCPU}} CPU, {{.MemTotal}} bytes RAM')"

# --- 2. PKI (own CA; never shared with the owner's gateways) ------------------------------------------------
if [[ ! -f $GW_DIR/tls/ca.crt ]]; then
  say "Generating a private CA, server and client certificates in $GW_DIR/tls"
  umask 077
  openssl ecparam -name prime256v1 -genkey -noout -out "$GW_DIR/tls/ca.key"
  openssl req -x509 -new -key "$GW_DIR/tls/ca.key" -sha256 -days 3650 -subj "/CN=hae-ca/O=hae" \
    -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign" -out "$GW_DIR/tls/ca.crt"
  printf 'subjectAltName=DNS:localhost,DNS:host.openshell.internal,DNS:host.docker.internal,DNS:host.containers.internal,IP:127.0.0.1,IP:::1\nextendedKeyUsage=serverAuth\n' >"$GW_DIR/tls/server.ext"
  printf 'extendedKeyUsage=clientAuth\n' >"$GW_DIR/tls/client.ext"
  openssl ecparam -name prime256v1 -genkey -noout -out "$GW_DIR/tls/server/tls.key"
  openssl req -new -key "$GW_DIR/tls/server/tls.key" -subj "/CN=openshell-server" -out "$GW_DIR/tls/server.csr"
  openssl x509 -req -in "$GW_DIR/tls/server.csr" -CA "$GW_DIR/tls/ca.crt" -CAkey "$GW_DIR/tls/ca.key" -CAcreateserial \
    -days 3650 -sha256 -extfile "$GW_DIR/tls/server.ext" -out "$GW_DIR/tls/server/tls.crt" 2>/dev/null
  mkdir -p "$GW_DIR/tls/client"
  openssl ecparam -name prime256v1 -genkey -noout -out "$GW_DIR/tls/client/tls.key"
  openssl req -new -key "$GW_DIR/tls/client/tls.key" -subj "/CN=openshell-client/OU=openshell-user" -out "$GW_DIR/tls/client.csr"
  openssl x509 -req -in "$GW_DIR/tls/client.csr" -CA "$GW_DIR/tls/ca.crt" -CAkey "$GW_DIR/tls/ca.key" -CAcreateserial \
    -days 3650 -sha256 -extfile "$GW_DIR/tls/client.ext" -out "$GW_DIR/tls/client/tls.crt" 2>/dev/null
  rm -f "$GW_DIR"/tls/*.csr "$GW_DIR"/tls/*.ext
  openssl genpkey -algorithm ED25519 -out "$GW_DIR/jwt/signing.pem"
  openssl pkey -in "$GW_DIR/jwt/signing.pem" -pubout -out "$GW_DIR/jwt/public.pem"
  openssl rand -hex 16 >"$GW_DIR/jwt/kid"
fi
# The client material is what containers and the CLI present to the gateway; copy it to the shared dir.
umask 077
mkdir -p "$SHARE/tls/client"
cp "$GW_DIR/tls/ca.crt" "$SHARE/tls/ca.crt"
cp "$GW_DIR/tls/client/tls.crt" "$GW_DIR/tls/client/tls.key" "$SHARE/tls/client/"
CLI_GW=$XDG_CONFIG_HOME/openshell/gateways/$GW_NAME
mkdir -p "$CLI_GW/mtls"
cp "$GW_DIR/tls/ca.crt" "$GW_DIR/tls/client/tls.crt" "$GW_DIR/tls/client/tls.key" "$CLI_GW/mtls/"
printf '{\n  "name": "%s",\n  "gateway_endpoint": "https://127.0.0.1:%s",\n  "is_remote": false,\n  "gateway_port": 0,\n  "auth_mode": "mtls"\n}\n' \
  "$GW_NAME" "$GW_PORT" >"$CLI_GW/metadata.json"

# --- 3. gateway (own process, own state, bound to loopback) -------------------------------------------------
cat >"$GW_DIR/gateway.toml" <<TOML
[openshell]
version = 1

[openshell.gateway]
compute_drivers = ["docker"]
disable_tls = false

[openshell.gateway.tls]
cert_path = "$GW_DIR/tls/server/tls.crt"
key_path = "$GW_DIR/tls/server/tls.key"
client_ca_path = "$GW_DIR/tls/ca.crt"
require_client_auth = true

[openshell.gateway.mtls_auth]
enabled = true

[openshell.gateway.gateway_jwt]
signing_key_path = "$GW_DIR/jwt/signing.pem"
public_key_path = "$GW_DIR/jwt/public.pem"
kid_path = "$GW_DIR/jwt/kid"
gateway_id = "hae-gateway"
ttl_secs = 0

[openshell.gateway.auth]
allow_unauthenticated_users = false

[openshell.drivers.docker]
sandbox_namespace = "hae"
grpc_endpoint = "https://127.0.0.1:$GW_PORT"
network_name = "hae-net"
supervisor_image = "$SUPERVISOR_IMAGE"
guest_tls_ca = "$SHARE/tls/ca.crt"
guest_tls_cert = "$SHARE/tls/client/tls.crt"
guest_tls_key = "$SHARE/tls/client/tls.key"
TOML
if gw_running; then
  say "Gateway '$GW_NAME' already running (pid $(cat "$gw_pidfile"), port $GW_PORT)"
else
  docker image inspect "$SUPERVISOR_IMAGE" >/dev/null 2>&1 || { say "Pulling the OpenShell supervisor image into the VM"; docker pull -q "$SUPERVISOR_IMAGE" >/dev/null; }
  say "Starting gateway '$GW_NAME' on 127.0.0.1:$GW_PORT (log: $GW_DIR/gateway.log)"
  # Own XDG dirs: supervisor binary and sandbox tokens land under $SHARE, which the VM can read.
  env -i HOME="$HOME" PATH="$PATH" DOCKER_HOST="$DOCKER_HOST" XDG_STATE_HOME="$SHARE/state" XDG_DATA_HOME="$SHARE/share" \
    OPENSHELL_GATEWAY_NAME="$GW_NAME" OPENSHELL_GATEWAY_CONFIG="$GW_DIR/gateway.toml" OPENSHELL_BIND_ADDRESS=127.0.0.1 \
    OPENSHELL_SERVER_PORT="$GW_PORT" OPENSHELL_DB_URL="sqlite:$GW_DIR/openshell.db" OPENSHELL_DRIVERS=docker \
    nohup openshell-gateway >"$GW_DIR/gateway.log" 2>&1 &
  echo $! >"$gw_pidfile"
  for _ in $(seq 1 30); do openshell status >/dev/null 2>&1 && break; sleep 1; done
  gw_running || die "gateway exited; see $GW_DIR/gateway.log"
fi
openshell status 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | sed 's/^/    /'

# --- 4. image, provider, sandbox ----------------------------------------------------------------------------
docker image inspect "$IMAGE" >/dev/null 2>&1 || { say "Image $IMAGE missing: building it"; "$SB_DIR/build.sh"; }
load_key
if openshell provider get "$PROVIDER" >/dev/null 2>&1; then
  say "Provider '$PROVIDER' exists: refreshing its credential from the env file (value not printed)"
  openshell provider update "$PROVIDER" --from-existing >/dev/null
else
  say "Creating provider '$PROVIDER' (type nvidia; the key stays in the gateway, the sandbox gets a placeholder)"
  openshell provider create --name "$PROVIDER" --type nvidia --from-existing >/dev/null
fi
unset NVIDIA_API_KEY
if openshell sandbox get "$SANDBOX" >/dev/null 2>&1; then
  say "Sandbox '$SANDBOX' already exists"
  openshell sandbox start "$SANDBOX" >/dev/null 2>&1 || true
else
  say "Creating sandbox '$SANDBOX' from $IMAGE with policy sandbox/policy.yaml"
  openshell sandbox create --name "$SANDBOX" --from "$IMAGE" --provider "$PROVIDER" --policy "$SB_DIR/policy.yaml" \
    --no-auto-providers --detach -- sleep infinity
fi
say "Waiting for the sandbox to accept commands"
# Probe with a real shell: right after `create`, an exec has hung twice (see docs/sandbox/README.md, section 9).
for _ in $(seq 1 30); do [[ $(openshell sandbox exec -n "$SANDBOX" --timeout 10 -- bash -c 'echo ready' 2>/dev/null </dev/null) == ready ]] && break; sleep 2; done
[[ $(openshell sandbox exec -n "$SANDBOX" --timeout 10 -- bash -c 'echo ready' </dev/null) == ready ]] || die "sandbox '$SANDBOX' does not accept commands"
say "Ready. Try: sandbox/run.sh hae models"
