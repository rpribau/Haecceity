# Haecceity sandbox image: `hae` plus the toolchains the eval tasks and benchmarks need.
# Build (from the repo root, against the hae Colima profile only): sandbox/build.sh
#   docker build -f sandbox/Dockerfile -t hae:local .
# No secret is read here: the API key reaches the sandbox only at run time (see sandbox/README in docs/sandbox).

# ---- stage 1: build hae (rust-toolchain.toml pins 1.99.1; the official image ships it) ----
FROM rust:1.99.1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p hae && cp target/release/hae /hae

# ---- stage 2: work environment (slow, cached; independent of the hae sources) ----
FROM ubuntu:24.04 AS base
ARG DEBIAN_FRONTEND=noninteractive
ARG TARGETARCH
# GO_SHA256_* are the checksums published on go.dev/dl for the archives below.
ARG GO_VERSION=1.27.4
ARG GO_SHA256_amd64=7226736c2339719cda28fbf3a54d71aa63bcefe376e98cef00034268dab24840
ARG GO_SHA256_arm64=3392582988a273a87ab5043ee1b2c9c17a2c3c00580bf9326c47a2e0aaaeac92
# bash is mandatory (hae's bash tool). iproute2: the OpenShell supervisor needs `ip` for the sandbox network namespace.
RUN apt-get update && apt-get install -y --no-install-recommends \
      bash ca-certificates curl git ripgrep jq unzip xz-utils patch diffutils less file \
      iproute2 \
      build-essential clang cmake make pkg-config \
      python3 python3-pip python3-venv python3-dev \
      dotnet-sdk-8.0 \
    && rm -rf /var/lib/apt/lists/*
RUN set -eu; \
    eval "sum=\$GO_SHA256_${TARGETARCH}"; \
    curl -fsSL "https://go.dev/dl/go${GO_VERSION}.linux-${TARGETARCH}.tar.gz" -o /tmp/go.tgz; \
    echo "${sum}  /tmp/go.tgz" | sha256sum -c -; \
    tar -C /usr/local -xzf /tmp/go.tgz; rm /tmp/go.tgz
# Rust for the *target* projects, copied from the official image (same paths, under /usr/local).
COPY --from=build /usr/local/rustup /usr/local/rustup
COPY --from=build /usr/local/cargo/bin /usr/local/cargo/bin
# Non-root user. Ubuntu 24.04 ships `ubuntu` as uid 1000, so drop it first.
RUN userdel -r ubuntu \
    && useradd -m -d /sandbox -u 1000 -s /bin/bash sandbox \
    && chmod 755 /sandbox

# ---- stage 3: final ----
FROM base
COPY --from=build /hae /usr/local/bin/hae
COPY sandbox/hae.jsonc /etc/hae/config.jsonc
# Everything writable lives under /sandbox or /tmp; tool trees under /usr stay read-only in the policy.
ENV HOME=/sandbox \
    HAE_CONFIG=/etc/hae/config.jsonc \
    RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/sandbox/.cargo \
    GOPATH=/sandbox/go GOCACHE=/sandbox/.cache/go-build GOTOOLCHAIN=local \
    NUGET_PACKAGES=/sandbox/.nuget/packages \
    DOTNET_NOLOGO=1 DOTNET_CLI_TELEMETRY_OPTOUT=1 \
    PIP_CACHE_DIR=/sandbox/.cache/pip PYTHONDONTWRITEBYTECODE=1 \
    PATH=/usr/local/cargo/bin:/usr/local/go/bin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
# `openshell sandbox exec` runs under `bash -lc` and does NOT pass the image's ENV: Ubuntu's /etc/profile resets PATH
# and HAE_CONFIG, CARGO_HOME, ... would be empty. Write the same environment to a profile script the login shell reads.
RUN { for v in HAE_CONFIG RUSTUP_HOME CARGO_HOME GOPATH GOCACHE GOTOOLCHAIN NUGET_PACKAGES DOTNET_NOLOGO \
        DOTNET_CLI_TELEMETRY_OPTOUT PIP_CACHE_DIR PYTHONDONTWRITEBYTECODE; do printf 'export %s=%s\n' "$v" "$(printenv "$v")"; done; \
      echo 'export PATH=/usr/local/cargo/bin:/usr/local/go/bin:$PATH'; } >/etc/profile.d/hae.sh
# No NuGet source: the sandbox has no route to nuget.org. Projects without package references (the eval tasks)
# restore from the SDK packs; anything else needs a baked feed (see docs/sandbox/README.md).
RUN install -d -o sandbox -g sandbox /sandbox/.nuget/NuGet \
    && printf '<configuration><packageSources><clear /></packageSources></configuration>\n' >/sandbox/.nuget/NuGet/NuGet.Config \
    && chown sandbox:sandbox /sandbox/.nuget/NuGet/NuGet.Config
USER sandbox
WORKDIR /sandbox
# OpenShell replaces ENTRYPOINT/CMD with its supervisor; `docker run` gets a shell.
CMD ["/bin/bash"]
