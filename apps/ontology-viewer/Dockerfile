# syntax=docker/dockerfile:1.7
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
#
# akb ontology viewer: the Bun server and single-page app, with the akb-wasm web module.
# Build from the repository root (the wasm stage compiles crates/wasm):
#
#   docker buildx build --platform linux/amd64 -f apps/ontology-viewer/Dockerfile -t akb-ontology-viewer .
#   docker run --rm -p 8080:8080 -e AKB_REGISTRY_URL=https://registry.example.com akb-ontology-viewer
#
# Dockerfile.dockerignore (next to this file) limits the context to the Cargo workspace and this
# app. The runtime is oven/bun slim running dist/server.js (every dependency is bundled into it)
# as the image's non-root `bun` user (1000). Cloudflare Containers require linux/amd64 images.
# deploy/cloudflare-viewer/wrangler.jsonc builds this file on `wrangler deploy`.

ARG RUST_VERSION=1.101
ARG BUN_VERSION=1.5.0

# akb-wasm for browsers: wasm-bindgen --target web (apps/ontology-viewer/scripts/wasm-web.sh).
FROM rust:${RUST_VERSION}-trixie AS wasm
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    rustup target add wasm32-unknown-unknown \
 && bash apps/ontology-viewer/scripts/wasm-web.sh \
 && mkdir -p /out \
 && cp -r target/wasm-pkg/akb-wasm/web /out/akb-wasm

# The production build: dist/server.js, the app's assets and dist/public/akb-wasm/.
FROM oven/bun:${BUN_VERSION} AS app
WORKDIR /app
COPY apps/ontology-viewer/package.json apps/ontology-viewer/bun.lock ./
RUN bun install --frozen-lockfile --production --ignore-scripts
COPY apps/ontology-viewer/ ./
COPY --from=wasm /out/akb-wasm /akb-wasm
RUN AKB_WASM_DIR=/akb-wasm bun run build \
 && test -f dist/public/akb-wasm/akb_wasm_bg.wasm

FROM oven/bun:${BUN_VERSION}-slim AS runtime
ARG VERSION=0.1.0
ARG REVISION=unknown
ARG CREATED=1970-01-01T00:00:00Z
LABEL org.opencontainers.image.title="akb-ontology-viewer" \
      org.opencontainers.image.description="Read-only web viewer for an akb-server registry: federation, bundles, concepts, link graph, ontology and validation reports" \
      org.opencontainers.image.source="https://github.com/machineink/akb" \
      org.opencontainers.image.url="https://github.com/machineink/akb" \
      org.opencontainers.image.documentation="https://github.com/machineink/akb/blob/main/apps/ontology-viewer/README.md" \
      org.opencontainers.image.vendor="Machine Ink" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.created="${CREATED}"
WORKDIR /app
COPY --from=app /app/dist ./dist
# The registry (AKB_REGISTRY_URL) and its credential (AKB_REGISTRY_TOKEN) come from the
# environment; see apps/ontology-viewer/README.md.
ENV NODE_ENV=production \
    HOST=0.0.0.0 \
    PORT=8080
EXPOSE 8080
USER 1000:1000
# No HEALTHCHECK: Cloudflare Containers ignore it (the Worker's Durable Object polls GET /readyz).
# Orchestrators should probe /healthz (liveness) and /readyz (the registry answers).
ENTRYPOINT ["bun", "dist/server.js"]
