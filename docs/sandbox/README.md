# Haecceity sandbox: Colima + OpenShell + a toolchain image

**Date:** 2026-11-13. **Status:** built and smoke-tested on this Mac (Apple Silicon). Nothing was pushed and no image
was published. The benchmark runner is not part of this work; section 8 says what the next worker needs.

## 1. What was built

```
macOS host (arm64)                                   Colima profile "hae" (own VM, vz, aarch64, Docker 29.5)
┌──────────────────────────────────┐   gRPC/mTLS    ┌────────────────────────────────────────────────────────┐
│ openshell-gateway 0.0.116        │◄──────────────►│ sandbox container  (image hae:local)           │
│   own process, port 8181         │ host.openshell │   supervisor (injected) + Landlock + seccomp + proxy    │
│   own CA, db, JWT key, log       │  .internal     │   user `sandbox` (uid 1000), no capabilities            │
│   provider "hae-nvidia" │                │   hae, bash, git, python3, gcc/g++/clang/cmake,        │
│   holds the real NVIDIA key      │                │   rust 1.99.1, go 1.27.4, dotnet 8.0                    │
└──────────────────────────────────┘                └──────────────────────────┬─────────────────────────────┘
                                                                               │ HTTPS_PROXY (placeholder key)
                                      integrate.api.nvidia.com, mcp.context7.com, 7 docs sites ◄── hostname allowlist (hae only)
```

| Piece | Where | Notes |
|---|---|---|
| `sandbox/Dockerfile` | repo | 3 stages: `build` (cargo build of `hae`, `rust:1.99.1-bookworm`), `base` (Ubuntu 24.04 + toolchains), final (`hae`, baked config, non-root user). The slow `base` layers are cached. |
| `sandbox/hae.jsonc` | repo | Baked at `/etc/hae/config.jsonc`, found through `HAE_CONFIG`. Default model Lightning (`nvidia/nemotron-3.5-lightning-30b-a3b`, the benchmark target; Ultra with `--model`), `provider.api_key_env = ["NVIDIA_API_KEY"]`. No key, no `env_file`. |
| `sandbox/policy.yaml` | repo | OpenShell policy: default-deny egress with a hostname allowlist (NVIDIA API, Context7, 7 docs hosts), one commented block each (section 4). |
| `sandbox/{lib,up,down,destroy,shell,run,build,smoke,bench-arch}.sh` | repo | Section 5. |
| Colima profile `hae` | `~/.colima/_lima/colima-hae` | 8 CPU, 16 GB RAM, 200 GB disk, `vz`, aarch64, docker runtime. Docker context `colima-hae` (never made current). |
| Gateway state | `~/.local/state/hae-sandbox/` | `gateway/` (private: CA key, server key, JWT key, sqlite db, log, pid) and `vm-share/` (the only directory mounted, read-only, into the VM: CA cert, client cert and key, supervisor binary, sandbox tokens). `cli-config/` is the `openshell` CLI's private config. |

Image: `hae:local`, 3.09 GB on disk (740 MB compressed content). `hae 0.1.0`, Python 3.12.3, gcc/g++ 13.3,
clang, cmake, git 2.43, bash 5.2, cargo 1.99.1, go 1.27.4 (sha256-verified tarball), .NET SDK 8.0.134 (Ubuntu package),
`iproute2` (required by the OpenShell supervisor, see section 9), ripgrep, jq, curl.

## 2. Safety record: the owner's stack was not touched

`colima list` before and after (the owner's `default` profile is identical; only the new row appears, here at its final size; it was created at 4 CPU / 8 GB / 60 GB and resized in place after the owner's decision, see D3). `docker ps -a`, `docker images` and `docker volume ls` on the owner's daemon, and `openshell provider list` / `status` on their gateway, were also compared before and after: identical.

```
PROFILE    STATUS     ARCH       CPUS    MEMORY    DISK     RUNTIME    ADDRESS
default    Running    aarch64    4       12GiB     60GiB    docker
```

```
PROFILE         STATUS     ARCH       CPUS    MEMORY    DISK      RUNTIME    ADDRESS
default         Running    aarch64    4       12GiB     60GiB     docker     
hae    Running    aarch64    8       16GiB     200GiB    docker
```

- `docker context ls`: the current context is still `colima` (the owner's). The new `colima-hae` context exists
  but is not current. Every script sets `DOCKER_HOST=unix://~/.colima/hae/docker.sock` explicitly and unsets
  `DOCKER_CONTEXT`. `colima start` was run with `--activate=false --ssh-config=false`.
- The owner's gateway (`nemoclaw`, port 8080, 0.0.116), its containers, images and providers were only read
  (`docker ps`, `docker images`, `docker inspect` on their daemon and `openshell status`, once `provider list`, to learn
  how their stack is wired). Nothing there was created, changed or deleted.
- The `openshell` CLI keeps its gateway metadata in `~/.config/openshell`. The scripts set `XDG_CONFIG_HOME` to a
  private directory, so that location is never read or written by them.
- No host package was installed or upgraded. No Rosetta was installed (see section 3).
- The real NVIDIA key lives in the repository's `.env` (variable `key`). It was never
  printed. It is read by `up.sh` into one process's environment and stored in the sandbox gateway's provider record.
  It is not in the image, a build arg, a layer, the repo or any log. Evidence in section 6.

## 3. Decisions (each is the easiest to reverse; what the owner should confirm is in section 10)

| # | Decision | Reason | How to reverse |
|---|---|---|---|
| D1 | **OpenShell 0.0.116, the version installed on the host**, with a **separate gateway** (own process, port 8181, own CA, own db, own docker network `hae-net`, own sandbox namespace). | It is installed and works. Upgrading would break the owner's Hermes pin, so the host install is untouched. The research said 0.1.8 dropped `inference.local` and `--from <Dockerfile>`; Haecceity needs neither (direct egress, image built with `docker build`). 0.0.116 still builds from a local image tag. | `sandbox/destroy.sh`; or point `lib.sh` at another gateway. A newer OpenShell can run inside the VM later. |
| D2 | **Native aarch64 VM** (vz). x86_64 images run in it through qemu-user binfmt (`docker run --platform linux/amd64` works, no host install). | See the measurement below: native is 16-18x faster on CPU-bound work, and a `cargo build` of `hae` does not complete under emulation (below). Emulation starts official images unmodified, but it is unusably slow and unreliable for compile-heavy work, so the VM stays native and amd64 is the exception. | `colima start` another profile with `--arch x86_64` (needs QEMU on the host, not installed), or enable Rosetta (host install, asked about, not done). |
| D3 | **VM size 8 CPU / 16 GB RAM / 200 GB disk** (owner decision of 2026-11-13: SWE-bench-Live style tasks use ~16 GB each; 24 GB would need a 48 GB host). Overridable: `HAE_CPUS`, `HAE_MEM_GB`, `HAE_DISK_GB`. | Host has 15 cores, 24 GB RAM, 456 GB free. The rule was 16 GB because the host has less than 48 GB. **Risk:** the owner's `default` VM also holds 12 GB, so the two VMs together are 28 GB of nominal RAM on a 24 GB Mac. macOS hands the memory out lazily (the new VM idles at ~0.6 GB) but a heavy task in each VM at once would swap. The VM was created at 4/8/60 and resized in place: `sandbox/down.sh`, then `sandbox/up.sh` (it passes `--cpus --memory --disk` to `colima start`; the disk can only grow). The image survived the resize. Disk is a sparse file, so 200 GB is a ceiling. | Set the variables and run `sandbox/down.sh`, `sandbox/up.sh` (disk cannot shrink; `destroy.sh` then `up.sh` recreates it smaller). |
| D4 | **Network: hostname allowlist, default deny** (owner decision 2026-11-13, replacing "fully closed"): the NVIDIA API (POST chat/completions, GET models), the Context7 MCP endpoint, and seven official documentation hosts, GET/HEAD only, all usable by `hae` only. Code hosting, search, pastebins, Q&A sites and package registries are blocked. | The agent runs the full harness (all tools enabled, `webfetch` included, Context7 registered as an MCP server) with documentation access, but cannot fetch benchmark answers. OpenShell's own policy does hostname rules, so no extra proxy was needed. Section 4. | Edit `sandbox/policy.yaml` (one block per host, commented), then recreate the sandbox (`openshell policy set` also works on a live one). |
| D5 | **Provider-held key**: `openshell provider create --type nvidia --from-existing`. The container gets a placeholder; the gateway proxy swaps in the real key. | Stronger than an env file: the key never enters the container. It also satisfies "passed at run time": the key is read from `.env` when `up.sh` runs, and injected per request. | Not needed; `--env` with a literal key is possible but leaks it into the container. |
| D6 | **Plain OpenShell, not NemoClaw; plain Docker for building** (`docker build` in the VM). | Research recommendation. | n/a |
| D7 | **Only one host directory is mounted into the VM**, read-only: `~/.local/state/hae-sandbox/vm-share`. | OpenShell's Docker driver bind-mounts host paths (supervisor binary, TLS client files, sandbox token) into each sandbox container, so the VM must see them. The Colima default would mount all of `$HOME`. | Edit `up.sh` `--mount`. |
| D8 | **One long-lived sandbox** (`hae-box`, `sleep infinity`) plus `exec` for commands. Per-task sandboxes are also possible and measured (section 8). | Fast iteration for smoke tests. | `openshell sandbox create --no-keep` per task. |

### D2 in numbers: native arm64 vs emulated amd64

`sandbox/bench-arch.sh` runs the same `cargo build --release --locked -p hae-core` (dependencies pre-fetched) and a
Python loop in a throw-away `rust:1.99.1-bookworm` container on each platform in this VM (measured before the resize, with the VM at 4 CPU / 8 GB):

```
[linux/arm64] python3 loop of 3*10^7 ........ 1 s
[linux/arm64] gcc -O2, 1500-function C file ... 1 s
[linux/arm64] cargo build --release -p hae-core  49 s      (a first run measured 51 s)

[linux/amd64] python3 loop of 3*10^7 ........ 18 s         (18x)
[linux/amd64] gcc -O2, 1500-function C file ... 16 s         (16x)
[linux/amd64] cargo build --release -p hae-core  FAILED after 342 s, exit 101
```

**Why the amd64 `cargo build` failed.** `gcc`'s `cc1` crashed with `SIGSEGV` under qemu-user while compiling the C part of
`aws-lc-sys 0.47.0` (rustls' crypto library, a dependency of `hae`): `error: failed to run custom build command for
`aws-lc-sys v0.47.0` ... signal: 11 (SIGSEGV)`. Two earlier attempts of the same build looked stalled for 10-20 minutes (the count
of compiled crates stopped moving); I did not capture their errors, and I stopped them. In the captured run cargo
printed `warning: build failed, waiting for other jobs to finish...` after the crash. Plain `gcc` and Python work, just
slowly.

**Conclusion.** The VM is native aarch64. What that means for benchmarks:

- Python-heavy tasks (most of SWE-bench) can run in amd64 images unmodified, 15-20x slower on CPU-bound steps. Test
  suites that mostly wait on I/O or the model suffer less. Not measured on a real SWE-bench image.
- Compile-heavy tasks (C/C++/Rust, big builds) are not reliable under qemu-user.
- The fix is **Rosetta** (the vz VM type supports it: `colima start --vm-type vz --vz-rosetta`), which needs
  `softwareupdate --install-rosetta --agree-to-license` on this Mac (`/Library/Apple/usr/share/rosetta` is absent). That is a host install, so I did
  not do it. I did not measure Rosetta. The alternative is an x86_64 Linux machine for the x86_64 benchmark images.
- For C# and Go (SWE-Sharp-Bench builds per-task images from source) a native arm64 image of the toolchain, as built here,
  is the first thing to try: both Go and .NET 8 have arm64 SDKs.

## 4. Network posture and the policy file

Run-time egress is a **hostname allowlist** in **one file**, `sandbox/policy.yaml`, with a comment per host. It is applied
at `sandbox create --policy` and enforced by the OpenShell proxy inside the sandbox's network namespace. Owner decisions
of 2026-11-13: the harness is evaluated **as shipped** (no `hae` tool disabled or special-cased; `webfetch` stays enabled),
the agent may read official documentation (Context7 and language docs) but must not be able to fetch benchmark answers.

```yaml
# OpenShell sandbox policy for Haecceity (schema of OpenShell 0.0.116).
# Run-time egress is a HOSTNAME ALLOWLIST enforced by the OpenShell proxy: everything not listed here is refused
# (HTTP 403 from the proxy; a direct connection has no DNS and no route). Only the hae binary may use these rules,
# so hae's webfetch tool and its MCP client are limited to them while curl/python/git in the sandbox reach nothing.
# Purpose: the agent may read official documentation but cannot fetch benchmark answers (no code hosting, no search,
# no pastebins, no package-source mirrors). Package registries stay closed at run time; bake dependencies instead.
# Adding a host = adding one block below with a comment saying why. Docs hosts are GET/HEAD only (access: read-only).
version: 1

filesystem_policy:
  include_workdir: true
  read_only: [/usr, /lib, /etc, /proc, /dev/urandom, /var/lib/dpkg]
  read_write: [/sandbox, /tmp, /dev/null, /dev/zero, /dev/pts, /dev/tty]

landlock:
  compatibility: best_effort

process:
  run_as_user: sandbox
  run_as_group: sandbox

network_policies:
  # The model API: chat completions and the model list (`hae models`). Nothing else on this host.
  nvidia:
    name: nvidia
    endpoints:
      - host: integrate.api.nvidia.com
        port: 443
        protocol: rest
        enforcement: enforce
        rules:
          - allow: { method: POST, path: "/v1/chat/completions" }
          - allow: { method: GET, path: "/v1/models" }
    binaries:
      - { path: /usr/local/bin/hae }

  # Context7 documentation MCP server (remote, streamable HTTP). No API key is used (optional, only raises rate limits).
  # Note: Context7 serves documentation and code snippets indexed from public repositories, see docs/sandbox/README.md.
  context7:
    name: context7
    endpoints:
      - host: mcp.context7.com
        port: 443
        protocol: rest
        enforcement: enforce
        rules:
          - allow: { method: POST, path: "/mcp" }
          - allow: { method: GET, path: "/mcp" }
          - allow: { method: DELETE, path: "/mcp" }
    binaries:
      - { path: /usr/local/bin/hae }

  # Official language documentation, read-only. Each host is one doc set (C, C++, Python, Rust, Go, C#).
  docs:
    name: docs
    endpoints:
      # Python standard library and language reference.
      - { host: docs.python.org, port: 443, protocol: rest, enforcement: enforce, access: read-only }
      # Rust std, the Book, the Reference.
      - { host: doc.rust-lang.org, port: 443, protocol: rest, enforcement: enforce, access: read-only }
      # Rust crate API docs. Denied: the source views and crate downloads, which serve package source code
      # (a later release of a library under repair could contain the fix).
      - host: docs.rs
        port: 443
        protocol: rest
        enforcement: enforce
        access: read-only
        deny_rules:
          - { method: GET, path: "/crate/**/source/**" }
          - { method: GET, path: "/**/src/**" }
          - { method: GET, path: "/crate/**/download" }
      # Go package docs (module API, no source).
      - { host: pkg.go.dev, port: 443, protocol: rest, enforcement: enforce, access: read-only }
      # Go language docs and spec. Denied: the playground (shared snippets act as a pastebin) and its API.
      - host: go.dev
        port: 443
        protocol: rest
        enforcement: enforce
        access: read-only
        deny_rules:
          - { method: GET, path: "/play/**" }
          - { method: GET, path: "/_/**" }
      # C# / .NET / Microsoft docs. Denied: Microsoft Q&A (user-written answers, a Stack Overflow equivalent).
      - host: learn.microsoft.com
        port: 443
        protocol: rest
        enforcement: enforce
        access: read-only
        deny_rules:
          - { method: GET, path: "/**/answers/**" }
      # C and C++ reference. (Policy allows it; the site itself answered 403 to hae's webfetch in testing.)
      - { host: en.cppreference.com, port: 443, protocol: rest, enforcement: enforce, access: read-only }
    binaries:
      - { path: /usr/local/bin/hae }
```

- A sandbox reaches the outside only through the supervisor's proxy (`HTTPS_PROXY=http://10.200.0.1:3128`, the sandbox
  lives in its own network namespace). A direct connection has no DNS and no route.
- Every rule is **per binary**: only `/usr/local/bin/hae` is listed, so `hae`'s `webfetch` tool and its MCP client use the
  allowlist, while `curl`, `python3`, `git`, `go`, `dotnet`, `cargo` and `pip` reach nothing (not even the NVIDIA host).
  Consequently **builds inside the sandbox have no package network** (research §3.3: bake dependencies). To open a
  registry later, add a block per ecosystem with the binary's real path (`readlink -f $(command -v go dotnet cargo python3)`),
  GET/HEAD only.
- The proxy terminates TLS and inspects HTTP (`protocol: rest`, `enforcement: enforce`), so host, method and path rules
  all apply. Context7's streamable-HTTP responses (SSE) pass through it fine.
- `deny_rules` carve exceptions out of allowed docs hosts: `docs.rs` source views and crate downloads, the Go playground
  and its API, and Microsoft Q&A. They were tested (section 6, check 10).
- `NO_PROXY=127.0.0.1,localhost,::1`, so local servers a task starts keep working.
- Landlock: read-only `/usr /lib /etc /proc /dev/urandom /var/lib/dpkg`, read-write `/sandbox /tmp /dev/null /dev/zero
  /dev/pts /dev/tty`. `compatibility: best_effort`. The VM kernel (6.8.0) has Landlock and the supervisor applies it:
  `Landlock filesystem sandbox available [abi:v4 ...]`, `Landlock ruleset built [rules_applied:12 skipped:1]`. The one
  skipped path is `/dev/tty` (it does not exist when the sandbox starts, logged as `DEGRADED [MED]`; harmless, drop it
  from the policy if the noise matters). `hard_requirement` was not tried.
- The image sets `CARGO_HOME`, `GOPATH`, `GOCACHE`, `NUGET_PACKAGES` and `PIP_CACHE_DIR` under `/sandbox`, the only
  writable tree besides `/tmp`.
- A `NuGet.Config` with no sources is baked into `/sandbox/.nuget/NuGet`: without it `dotnet restore` stalls on
  `api.nuget.org` (blocked, 403). Projects without package references (all the eval tasks) restore from the SDK packs.
- Context7 needs **no API key**: `initialize` and the tool calls work without one (an optional key only raises rate
  limits). No account or key was created. Endpoint and transport were checked against the live server:
  `https://mcp.context7.com/mcp`, streamable HTTP (SSE), protocol 2025-03-26, server `Context7` 4.7.0. It is registered in
  `sandbox/hae.jsonc` as `"mcp": {"context7": {"type": "remote", "url": ...}}`; its tools show up in `hae` as
  `context7_resolve-library-id` and `context7_query-docs`.

### Run-time egress: exactly what is reachable

| From inside the sandbox | Reachable? |
|---|---|
| `integrate.api.nvidia.com:443`, by `hae` only, `POST /v1/chat/completions` and `GET /v1/models` | yes (the model API; `GET /v1/models` is also readable through `webfetch`, public data) |
| any other path on that host (`webfetch` of `/v1/embeddings` gets `403`) and any other binary on that host | no, `403` |
| `mcp.context7.com:443`, by `hae` only, `POST/GET/DELETE /mcp` | yes |
| `docs.python.org`, `doc.rust-lang.org`, `docs.rs`, `pkg.go.dev`, `go.dev`, `learn.microsoft.com`, `en.cppreference.com`, by `hae` only, `GET`/`HEAD` | yes, except: `docs.rs` `/crate/**/source/**`, `/**/src/**`, `/crate/**/download`; `go.dev` `/play/**` and `/_/**`; `learn.microsoft.com` `/**/answers/**` (all `403`). `en.cppreference.com` passes the proxy (log: `ALLOWED ... policy:docs`) but the site itself answered `403` to hae's `webfetch` in testing |
| `github.com`, `raw.githubusercontent.com`, `gitlab.com`, search engines (tested: `google.com`), pastebins (`pastebin.com`), Stack Overflow, `pypi.org`, `crates.io`, every other host | no: the proxy refuses the CONNECT (`403`), `hae` reports `Request failed: error sending request` |
| a direct connection that bypasses the proxy (`curl --noproxy '*'`) | no: no DNS and no route from the sandbox's network namespace |
| loopback (`127.0.0.1`, `localhost`, `::1`) | yes (`NO_PROXY`), for servers a task starts itself |
| the gateway at `host.openshell.internal:8181` | only the supervisor's own mTLS control channel; not usable by sandbox processes |

Enforced and tested by `smoke.sh` checks 4 to 10 (section 6), plus a one-off matrix of 17 URLs run through hae's
`webfetch` (section 6, "Extra checks").

### What a determined process inside the container could still do

State of the evidence: the items below are reasoning from how the proxy works and from what was tested, not exhaustive attacks.
Not tested: DNS tunnelling, domain fronting, HTTP request smuggling, a process that crashes or reconfigures the proxy.

1. **Exfiltrate through an allowed host.** Everything that is allowed is a channel: data in the path or query of a `GET` to a
   docs host (the site's operators see it, the sandbox cannot read a reply that depends on it), in the body of a Context7
   `POST /mcp`, or in a model prompt to NVIDIA. It cannot be closed by hostname rules; it needs a trust decision.
2. **Read leaked answers through Context7.** Context7 serves documentation and code snippets indexed from public repositories
   (a real query in the smoke run returned snippets with `Source: https://github.com/psf/requests/blob/main/docs/...`).
   If a benchmark task is a public library that Context7 indexes, `context7_query-docs` can return that library's own docs,
   changelog and examples at HEAD, which may describe the fix. The network policy cannot see inside the MCP JSON body, so
   it cannot filter by library. This is the main residual leakage path and **needs an owner decision** (accept, or block
   Context7 for tasks whose repo it indexes).
3. **Use `hae` as the HTTP client.** The rules bind to the binary path `/usr/local/bin/hae` (the supervisor logs
   `require_binary_identity:true`), so a copy of the binary elsewhere or `curl` does not inherit them. But any process may run
   the real `hae` (`hae run` with `HAE_CONFIG_CONTENT` pointing at other MCP URLs, or its `webfetch` tool), which gives
   a GET client limited to the allowlist. It adds nothing beyond item 1.
4. **Read other pages on allowed doc hosts.** Docs hosts also contain material the list does not carve out: e.g. `learn.microsoft.com`
   samples pages, `pkg.go.dev` module pages with example code, `docs.rs` documentation of the library under repair
   (not its source, the source views are denied). Package source mirrors that are not on the list stay blocked.
5. **No bypass was found in what was tested**: a direct connection (no DNS, no route), `curl --noproxy`, `curl` to the NVIDIA
   and GitHub hosts (unlisted binary), the denied paths, and every blocked host in the matrix. Not tested: redirects from an
   allowed host to a blocked one, non-GET methods on a docs host.
6. **The boundary is the sandbox, not `hae`.** Landlock, seccomp, zero capabilities and `NoNewPrivs` apply to every process
   (section 6, extra checks); an escape from the container or the supervisor would remove the policy. The real NVIDIA key is
   not in the container (placeholder only), so it cannot be exfiltrated from there.

## 5. Scripts (all in `sandbox/`; idempotent; each prints what it does; none prints a secret)

| Script | What it does |
|---|---|
| `up.sh` | Creates or starts the `hae` VM, generates a private PKI once, starts the `hae` gateway (pid file in the state dir), builds the image if missing, creates or refreshes the provider from `.env`, creates the sandbox, waits until it accepts commands. |
| `build.sh [docker build args]` | `docker build -f sandbox/Dockerfile -t hae:local .` inside the VM. |
| `run.sh [--workdir D] [--timeout S] [--] CMD...` | `openshell sandbox exec` in the sandbox. Exit status is the command's. |
| `shell.sh` | Interactive shell in the sandbox. |
| `smoke.sh` | The five smoke checks (section 6). Exits non-zero on failure. |
| `bench-arch.sh [crate]` | The native vs amd64 measurement. |
| `down.sh` | Stops the sandbox, the gateway and the VM. Deletes nothing. |
| `destroy.sh [--yes]` | Asks you to type `hae`, then deletes the sandbox, provider, gateway state, **only** the `hae` Colima profile, and the state dir. |
| `lib.sh` | Shared settings: profile name, VM size, `DOCKER_HOST`, private `XDG_CONFIG_HOME`, key loader. Sourced. |

```sh
sandbox/up.sh                                   # first run: ~5 min 42 s; later runs: seconds
sandbox/run.sh hae models
sandbox/run.sh --workdir /sandbox/work --timeout 600 -- hae run --auto "fix the failing test"
sandbox/shell.sh
sandbox/smoke.sh
sandbox/down.sh                                 # stop everything, keep it
sandbox/destroy.sh                              # delete everything this created (asks first)
```

The env file is found in this order: `$HAE_ENV_FILE`, `<repo>/.env`, the `.env` next to the main checkout (the
worktree of this branch has none; the main checkout's is used). The line must be `key=...` or `key = ...`.

## 6. Smoke test (run by me, 2026-11-13; raw output of `sandbox/smoke.sh`)

```
==> 1/10 hae models
nvidia/nemotron-3-nano-omni-30b-a3b-reasoning
nvidia/nemotron-3-super-120b-a12b
nvidia/nemotron-3-ultra-550b-a55b
nvidia/nemotron-3.5-bolt-e4b  (not recommended for the build agent)
nvidia/nemotron-3.5-lightning-30b-a3b
nvidia/nemotron-3.5-super-vl-120b-a12b
==> PASS: hae models lists the Nemotron models (incl. Ultra)
==> 2/10 eval task py-fix through hae run --auto, with Lightning (benchmark target) and Ultra
==> py-fix with nvidia/nemotron-3.5-lightning-30b-a3b
Uploading <repo>/eval/tasks/py-fix/starter -> sandbox:/sandbox/tasks/up
✓ Upload complete
    before: FAILED (failures=2)
[tool] edit
[tool] edit
[tool] bash
All tests pass. Here's a summary of the two fixes:

1. **`slugify`** (line 6-7): The regex `[a-z0-9]+` only matched lowercase letters and digits, but the input had uppercase letters that got silently dropped. Also, the separator was `_` but the expected output uses `-`. Fixed by calling `.lower()` on the title and joining with `-`.

2. **`truncate`** (line 14): When truncating text, the `...` suffix consumes 3 characters, so `text[:limit]` produced output longer than `limit`. Fixed by using `text[: max(0, limit - 3)]` to ensure the total length never exceeds `limit`.
    hae run took 22 s
----------------------------------------------------------------------
Ran 2 tests in 0.000s

OK
7cf127199fd7465be2fa636ac447b6787691584ccc446a11d4f004c96d05abac  test_textutil.py
==> PASS: py-fix passes its tests with nvidia/nemotron-3.5-lightning-30b-a3b and test_textutil.py is unchanged
==> py-fix with nvidia/nemotron-3-ultra-550b-a55b
Uploading <repo>/eval/tasks/py-fix/starter -> sandbox:/sandbox/tasks/up
✓ Upload complete
    before: FAILED (failures=2)
1. **`slugify`**: 
   - Added `re.IGNORECASE` to match uppercase letters
   - Changed separator from `_` to `-`
   - Lowercased all matched words

2. **`truncate`**: 
   - Fixed to keep `limit - 3` chars + `...` (total = limit)
   - Added edge case for `limit <= 3`
    hae run took 32 s
----------------------------------------------------------------------
Ran 2 tests in 0.000s

OK
7cf127199fd7465be2fa636ac447b6787691584ccc446a11d4f004c96d05abac  test_textutil.py
==> PASS: py-fix passes its tests with nvidia/nemotron-3-ultra-550b-a55b and test_textutil.py is unchanged
==> 3/10 Go and C# hello world
hello from go
Hello, World!
==> PASS: Go and C# hello world build and run
==> 4/10 egress to a host that is not allowed
curl: (56) CONNECT tunnel failed, response 403
000
curl exit: 56
curl: (6) Could not resolve host: example.com
curl exit: 6
==> PASS: https://example.com is blocked (proxy answers 403; direct connection has no DNS/route)
==> 5/10 webfetch inside hae cannot reach a host that is not on the allowlist (harness unchanged, the sandbox is the boundary)
ERR https://example.com  -> Request failed: error sending request for url (https://example.com/)
==> PASS: hae's webfetch tool was called and failed: https://example.com is unreachable
==> 6/10 hae lists the Context7 MCP tools (baked config registers the server)
context7_query-docs
context7_resolve-library-id
==> PASS: context7_resolve-library-id and context7_query-docs are available inside the sandbox
==> 7/10 one real Context7 documentation query through hae
{"type":"tool_call_started","call":{"id":"call-23779cbc-8592-4988-a7d9-25abad79a82d","name":"context7_resolve-library-id","arguments":"{\"query\":\"requests library\",\"libraryName\":\"requests\"}"}}
{"type":"tool_call_finished","call_id":"call-23779cbc-8592-4988-a7d9-25abad79a82d","title":"context7_resolve-library-id","output":"Available Libraries:\n\n- Title: Requests\n- Context7-compatible library ID: /psf/requests\n- Description: Requests is a simple, elegant, and widely-used Python HTTP lib
{"type":"tool_call_started","call":{"id":"call-153e200c-cd04-4a25-a46c-0305d1b7ecb0","name":"context7_query-docs","arguments":"{\"libraryId\":\"/psf/requests\",\"query\":\"send a POST request with a JSON body\",\"language\":\"Python\"}"}}
{"type":"tool_call_finished","call_id":"call-153e200c-cd04-4a25-a46c-0305d1b7ecb0","title":"context7_query-docs","output":"### Post automatic JSON payload with json parameter\n\nSource: https://github.com/psf/requests/blob/main/docs/user/quickstart.rst\n\nPass a dictionary directly to the json param
==> PASS: Context7 resolve-library-id and query-docs returned results
==> 8/10 webfetch of an allowlisted documentation page
OK  https://docs.python.org/3/library/textwrap.html  -> [ ![Python logo](../_static/py.svg) ](https://www.python.org/)  Theme Auto Light
==> PASS: docs.python.org is reachable through hae's webfetch
==> 9/10 code hosting is blocked (webfetch through hae, and curl)
ERR https://github.com/psf/requests  -> Request failed: error sending request for url (https://github.com/psf/requests)
ERR https://raw.githubusercontent.com/psf/requests/main/README.md  -> Request failed: error sending request for url (https://raw.githubusercontent.com
curl: (56) CONNECT tunnel failed, response 403 000 
curl: (56) CONNECT tunnel failed, response 403 000 
==> PASS: github.com and raw.githubusercontent.com are blocked for hae's webfetch and for curl
==> 10/10 deny rules inside allowed hosts (package source views, Go playground)
ERR https://docs.rs/crate/serde/latest/source/src/lib.rs  -> Request failed with status code: 403
ERR https://docs.rs/serde/latest/src/serde/lib.rs.html  -> Request failed with status code: 403
ERR https://go.dev/play/  -> Request failed with status code: 403
==> PASS: docs.rs source views and go.dev/play are refused (403) although the hosts are allowed
```

`smoke.sh` exit status 0: 10 checks, 11 PASS lines (check 2 runs two models). Checks 1-4 are the original smoke test, 5-10 the
documentation allowlist. py-fix is an existing eval task, run unchanged with `hae run --auto` inside the sandbox, key supplied
by the gateway; before it `unittest` reports `FAILED (failures=2)`, after it `OK`, and `test_textutil.py` has the same sha256 as the
starter. Run on the VM resized to 8 CPU / 16 GB and the final image and policy. (An earlier four-check run on the clean 4 CPU VM, from scratch in
5 min 42 s, also passed.) Checks 7-10 use Lightning as the model; the model only decides which tool to call, the allow or block
decision is made by the proxy, and the checks look at the tool result.

Extra checks, run by hand with `sandbox/run.sh`:

```
$ touch /usr/x /etc/x
touch: cannot touch '/usr/x': Permission denied
touch: cannot touch '/etc/x': Permission denied
$ touch /sandbox/ok /tmp/ok && echo writable
writable
$ grep -E "^(CapEff|NoNewPrivs|Seccomp):" /proc/self/status
CapEff:	0000000000000000
NoNewPrivs:	1
Seccomp:	2
$ echo ${NVIDIA_API_KEY:0:30}
openshell:resolve:env:v1310352
$ grep -l "<the key prefix>" /proc/*/environ   # (no output = no process holds a real key)
$ curl https://integrate.api.nvidia.com/v1/models   # curl is not an allowed binary
curl: (56) CONNECT tunnel failed, response 403
000
```

One-off matrix, each URL fetched once through hae's own `webfetch` (Lightning, `--auto`), 17 URLs, this policy:

```
OK  https://doc.rust-lang.org/std/vec/struct.Vec.html
OK  https://learn.microsoft.com/en-us/dotnet/csharp/
OK  https://go.dev/doc/effective_go
OK  https://docs.rs/serde/latest/serde/
OK  https://pkg.go.dev/fmt
ERR https://en.cppreference.com/w/cpp/container/vector         -> 403 from the site (the proxy log says ALLOWED)
ERR https://docs.rs/crate/serde/latest/source/src/lib.rs       -> 403 deny_rules
ERR https://docs.rs/serde/latest/src/serde/lib.rs.html         -> 403 deny_rules
ERR https://go.dev/play/                                       -> 403 deny_rules
ERR https://www.google.com/search?q=requests                   -> error sending request (proxy refused)
ERR https://raw.githubusercontent.com/psf/requests/main/README.md -> error sending request
ERR https://github.com/psf/requests                            -> error sending request
ERR https://gitlab.com/gitlab-org/gitlab                       -> error sending request
ERR https://stackoverflow.com/questions/1                      -> error sending request
ERR https://pastebin.com/                                      -> error sending request
ERR https://pypi.org/project/requests/                         -> error sending request
ERR https://crates.io/crates/serde                             -> error sending request
```

(`docs.python.org` is covered by smoke check 8; `learn.microsoft.com/answers` was added to the policy after this matrix and
is not tested.)

What this settles from the research gap list: **G1** (does `hae` use the sandbox proxy): yes, `reqwest` honours
`HTTPS_PROXY` with no code change. **G2** (CA trust): yes, the OpenShell CA is reached through `SSL_CERT_FILE=/etc/openshell-tls/ca-bundle.pem`,
which the sandbox sets; no change to `hae`. **Open question 4** (Landlock in the Colima kernel): kernel 6.8.0 has
`landlock` in `/sys/kernel/security/lsm` and the supervisor applies it. **Open question (required packages)**: `iproute2` is required. **Open question: does `sandbox exec` pass the image environment?** No (found in this work, section 9).

## 7. Resources

| What | Measured |
|---|---|
| Host | Apple Silicon, 15 cores, 24 GB RAM, 456 GB free disk, macOS 26.6 |
| VM | 8 CPU, 16 GB RAM, 200 GB disk (`vz`). Idle with the sandbox up: ~620 MB used inside the VM (the rest is page cache); the sandbox container idles at ~160 MB. |
| Host disk used by the VM | data disk (sparse, 200 GB ceiling) **8.5 GB** allocated (Docker images 3.09 GB for `hae:local` plus build cache 6.5 GB, 3.4 GB of it reclaimable), root disk 1.1 GB. Inside the VM `/var/lib/docker`: 8.2 GB used of 59 GB. State directory `~/.local/state/hae-sandbox`: 23 MB. |
| Gateway | one `openshell-gateway` process, 38 MB RSS. |
| Sandbox container (idle) | 118-160 MB RAM, ~0% CPU. |
| First `sandbox/up.sh` from nothing | **5 min 42 s** (measured at 4 CPU) (VM creation ~50 s, image pulls, 3-stage build, gateway, provider, sandbox). |
| Image build alone | ~2 min 40 s with the `rust` and `ubuntu` images already pulled (cargo build of `hae` in parallel with the apt/Go layers). Rebuild after editing only the last Dockerfile stage: ~1 s. Rebuild after changing `crates/`: `cargo` rebuilds with the registry cache mount. |
| `sandbox/up.sh` when the VM is stopped | ~11 s. When everything is running: <1 s. |
| `hae run --auto` on py-fix | 31-36 s with Ultra, 32 s with Lightning; mostly model latency. |

## 8. What the next worker needs to add a benchmark runner

- **Where things are.** Everything addresses the VM through `DOCKER_HOST=unix://$HOME/.colima/hae/docker.sock`
  and the gateway through `OPENSHELL_GATEWAY=hae` with `XDG_CONFIG_HOME=$HOME/.local/state/hae-sandbox/cli-config`.
  `source sandbox/lib.sh` sets all of it (plus `$SANDBOX`, `$IMAGE`). **Never run a bare `openshell` or `docker` from a
  runner**: they would talk to the owner's gateway and daemon.
- **Mounting a workspace.** The VM mounts nothing from the repo or `$HOME` on purpose. Two ways in:
  `openshell sandbox upload hae-box <dir> <dest>` (creates `<dest>/<basename of dir>`; respects `.gitignore`
  inside a git repo and **skips `.git`**: use a tar made with `COPYFILE_DISABLE=1` and unpack it with `run.sh tar -xf`
  if the task needs history), or `docker cp` into a plain Docker container. Results come back with
  `openshell sandbox download <sb> <path-inside-workdir> <local>` or `run.sh -- git diff`.
  If a later runner needs a real bind mount, add `--mount <dir>:w` to the `colima start` line in `up.sh` (a narrow
  path, not `$HOME`) and restart the VM.
- **One container per task.** Two options, both verified here:
  1. OpenShell sandbox per task: `openshell sandbox create --name t-<id> --from hae:local --provider hae-nvidia --policy sandbox/policy.yaml --no-auto-providers --no-keep -- <cmd>`.
     Start cost: about 0.26 s of overhead (`bash -c 'sleep 3; echo task-done'` took 3.26 s end to end, twice). **Caveat:** a command that ends almost instantly (`-- true`) makes `create` fail with `sandbox entered error phase while provisioning: MainProcessExited: Canonical main process exited` (a race with the supervisor relay; observed 3 of 3 times with `true`). Real tasks run for seconds, so it does not matter there, but a runner should not probe with `true`. `--no-keep` deletes it when the command ends. A command that exits non-zero leaves
     the sandbox in `Error` unless `--no-keep`.
  2. Plain Docker with no OpenShell (no policy, no proxy, so only for steps that need no network, e.g. grading):
     `docker run --rm --network none hae:local ...`. Start cost: 0.09-0.13 s (3 runs). `exec` into the running OpenShell sandbox: 0.15-0.28 s.
- **Official benchmark images.** SWE-bench images are x86_64. They run in this VM with `--platform linux/amd64`
  through qemu-user (section 3, D2), unmodified, but slowly. A task image needs the OpenShell prerequisites to be used as
  `--from`: a non-root `USER` (or `process.run_as_user`), `/usr/sbin/ip` (`iproute2`), `bash`, and `hae` copied in
  (`COPY --from=hae:local /usr/local/bin/hae /usr/local/bin/hae`, same arch only: hae is aarch64 here, so
  an amd64 task image needs an amd64 build of hae: `docker build --platform linux/amd64 -f sandbox/Dockerfile` has
  not been tried). The proxy CA arrives as `SSL_CERT_FILE` at start; no image change is needed for it. The per-task
  policy must list the real path of that image's `hae`.
- **Network.** Only the allowlist of section 4 (NVIDIA API, Context7, seven docs hosts) and only for `hae`. A task that needs `pip install`, `go mod download`, `dotnet restore` or
  `cargo fetch` must have its dependencies baked into its image or a local mirror/feed that the policy allows.
  For the `dev` profile add rules per ecosystem (research §3.3).
- **Key and 429s.** Sandboxes created with `--provider hae-nvidia` all use the same key; parallelism shares one
  rate budget (research G9). The provider is refreshed from `.env` each time `up.sh` runs.
- **Where results should go.** Not into the sandbox. Keep the same layout as `eval/results/<run-id>/<task>/`
  (`events.jsonl` from `hae run --format json --auto`, `stderr.txt`, `patch.diff`) on the host, written by the runner
  from the output of `run.sh`/`download`. Timeouts: use `run.sh --timeout S` (wall clock) and the step cap in the config
  (`HAE_CONFIG_CONTENT` with `agent.build.steps`, as `eval/run.py` does).
- **Harbor installed-agent adapter (not read or tested here: how Harbor starts containers is UNVERIFIED).** What this
  profile gives it: (a) the VM's Docker is reachable from the host over a unix socket with no Docker client in the VM:
  `export DOCKER_HOST=unix://$HOME/.colima/hae/docker.sock` (or `docker --context colima-hae`), and a
  Python process on the host can use the same path (docker SDK `base_url`, docker compose). A Python process *in* the
  VM is not needed and nothing is installed there beyond Docker. The default docker context stays the owner's, so Harbor
  must be started with that variable set explicitly. (b) Per-task containers started this way are **plain Docker**
  containers: they get none of the OpenShell protections (no proxy, no egress policy, no Landlock), and an agent in them
  would need the NVIDIA key as an env var (visible to the agent). To keep run-time egress limited to the allowlist of section 4,
  there are three options, none built: (1) make the adapter run `hae` through `openshell sandbox create/exec` (needs the
  task image to meet the OpenShell prerequisites in the "Official benchmark images" bullet, and the provider-held key
  keeps the key out of the container); (2) put the task containers on a Docker `--internal` network whose only exit is a
  small allowlist proxy container that permits the same hosts as `sandbox/policy.yaml` (whether the OpenShell proxy can be reused outside OpenShell was not checked); (3) run `hae` outside the task container.
  Choose before writing the adapter. (c) Sizing: the VM has **16 GB**, so **one 16 GB task at a time** fits; parallel
  tasks need a bigger VM or a smaller per-task limit. (d) The harness binary comes from `hae:local`
  (`docker create` + `docker cp`, or `COPY --from=`); it is aarch64, so x86_64 task images need their own build of `hae`
  (section 3).
- **Known limits to plan for:** a command that exits almost immediately makes `sandbox create` fail with
  `MainProcessExited` (see above); `openshell sandbox exec` runs `bash -lc` (the image restores PATH in
  `/etc/profile.d/hae.sh`); an `exec` limit of 4 MiB stdin; 256 args; `--env` limited to 8192 bytes. The
  first `exec` right after `create` can hang for a moment: `up.sh` polls until a trivial command works, a runner
  should do the same.

## 9. What failed on the way, and what is not done

- **Fixed:** the first sandbox exited at start: `Network namespace creation failed ... trusted ip helper not found; checked
  /usr/sbin/ip, ...`. The supervisor needs `iproute2` in the image. Added to the Dockerfile.
- **Fixed:** `openshell sandbox exec` runs a login shell, so Ubuntu's `/etc/profile` reset `PATH` and hid `go` and
  `cargo`, and **the image's Docker `ENV` is not passed to `exec` at all** (`HAE_CONFIG` was empty, so the baked config,
  including the default model, was ignored; the first smoke run only passed because `HOME=/sandbox` makes Go, Cargo and
  NuGet default to the same directories). `/etc/profile.d/hae.sh` now exports the same variables and PATH.
  Anything that starts a process without a login shell must set them itself.
- **Fixed:** with the environment now present, `DOTNET_CLI_HOME` moved NuGet's user config and `dotnet restore` hit
  nuget.org again. The variable was removed; `HOME` already points NuGet at the baked `NuGet.Config`.
- **Fixed:** `dotnet run` failed to restore: `Unable to load the service index for source
  https://api.nuget.org/v3/index.json ... The proxy tunnel request to proxy 'http://10.200.0.1:3128/' failed with
  status code '403'`. The baked empty NuGet source fixes it (section 4).
- **Fixed:** the first `destroy.sh` left the Docker data disk behind (`colima delete` keeps it unless `--data` is given),
  so a "from scratch" `up.sh` silently reused the old image. It now passes `--data`; the clean 5 min 42 s run in
  section 7 was made after the fix.
- **Fixed:** `colima` reads `XDG_CONFIG_HOME` too and warned `found ~/.colima, ignoring $XDG_CONFIG_HOME`. `lib.sh` now runs
  `colima` with that variable unset, so it always uses `~/.colima`.
- **Observed, not fixed:** an `exec` right after a fresh `create` hung three times (in a chained shell command, until killed);
  a later identical call worked, and a chained `up.sh` + `run.sh` also worked once. Use `run.sh --timeout`. `up.sh` now waits for readiness with a timeout. The cause is not understood.
- **Not done:**
  - No benchmark runner, no SWE-bench or SWE-Sharp-Bench images were pulled or tried.
  - An **amd64 build of the sandbox image** and an amd64 task image running under OpenShell were not tried.
    The supervisor binary is aarch64 and is bind-mounted; whether it works inside an amd64 container is untested.
  - **Rosetta** (faster amd64) was not enabled: `/Library/Apple/usr/share/rosetta` is absent on this Mac, so enabling it
    means a host install (`softwareupdate --install-rosetta --agree-to-license`). It is optional; ask the owner.
  - **TUI over the sandbox PTY** (research G11) was not tested.
  - **Isolation battery** of the Hermes repo was not ported: I ran only the checks in section 6.
  - **Gateway and VM do not start at login.** After a Mac reboot run `sandbox/up.sh`.
  - **`hae` source fixes** for the permission bypasses in the bug notes (research G4-G6) are not part of this task.
  - Per-task toolchain versions: the image has one Go and one .NET SDK (8.0). Repos that need another version need their
    own base or an offline copy.

## 10. What the owner should confirm

1. **OpenShell stays at 0.0.116** and the sandbox keeps its own gateway on port 8181 (D1). If you want 0.1.x, it
   should be installed inside the VM, not on the host.
2. **Native arm64 plus qemu for amd64** (D2), or install Rosetta (`softwareupdate --install-rosetta --agree-to-license`),
   or use an Ubuntu x86_64 machine for the SWE-bench runs.
3. **Provider-held key** (D5): the real key is stored in the sandbox gateway's database in `~/.local/state/hae-sandbox/gateway/`
   (permissions 700). `destroy.sh` removes it.
4. **The egress allowlist** (D4, section 4): NVIDIA API, Context7, and seven docs hosts. Say if the host list should change, and decide the Context7 leakage question (section 4, item 2): it can return a public repository's own docs and examples, which may describe the fix for the task under test. No package registry is open at run time; say which one a benchmark may use, if any.
5. **VM size** 8 CPU / 16 GB / 200 GB (as decided) next to the owner's 12 GB default VM on a 24 GB Mac, and the one read-only mount (D3, D7).
6. **How Harbor will run task containers** (section 8): plain Docker has no egress policy and would expose the key as an env var. Pick OpenShell per task, an allowlist proxy on an internal network, or `hae` outside the container.
7. The state directory `~/.local/state/hae-sandbox/` holds a CA and client key for this gateway only.
