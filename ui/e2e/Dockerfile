# The canonical path of `ui/tools/e2e.sh real` (UI11, UI.md §9.1): the pinned Playwright image (Chromium, Firefox and
# WebKit, ui/tools/image.lock) with a Linux `hae` built from this repository. NOT RUN YET: the sandbox VM was off
# when UI11 was built (docs/design/notes/UI11.md); pin the Rust image by digest on the first run.
# Built by ui/tools/e2e.sh (outside the sandbox VM it refuses); context: the repository root.
ARG PLAYWRIGHT=mcr.microsoft.com/playwright:v1.65.2-noble@sha256:d25b33f3d4d72b7cdc149823ebe8ced8df5d9cd2ceb543cfc92e1bfac071d2e5

FROM rust:1.99.1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --locked -p hae && cp target/debug/hae /hae

FROM ${PLAYWRIGHT}
COPY --from=build /hae /usr/local/bin/hae
ENV HAE_BIN=/usr/local/bin/hae PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 npm_config_ignore_scripts=true
WORKDIR /work/ui
