# syntax=docker/dockerfile:1.7
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
#
# akb-server: OCI Distribution v1.1 registry for OKF/AI-XF knowledge bundles.
#
#   docker buildx build --platform linux/amd64 -t akb-server .
#   docker run --rm -p 8080:8080 akb-server --memory
#
# The runtime image is distroless (glibc, libgcc, CA certificates for TLS to R2/S3 and OTLP
# collectors; no shell) and runs as the distroless `nonroot` user (65532). Cloudflare Containers
# require linux/amd64 images; build with `--platform linux/amd64` on other hosts.
# deploy/cloudflare/wrangler.jsonc builds this file on `wrangler deploy`.

ARG RUST_VERSION=1.101

FROM rust:${RUST_VERSION}-trixie AS builder
WORKDIR /src
# Sources only; .dockerignore keeps target/, .git and the deploy tooling out of the context.
COPY . .
# BuildKit cache mounts keep the crates.io registry, git checkouts and incremental target/ across
# builds; the binary is copied out of the cached target/ because the mount is not part of the layer.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release -p akb-server --locked \
 && install -D -m 0755 target/release/akb-server /out/akb-server

FROM gcr.io/distroless/cc-debian13:nonroot AS runtime
ARG VERSION=0.1.0
ARG REVISION=unknown
ARG CREATED=1970-01-01T00:00:00Z
LABEL org.opencontainers.image.title="akb-server" \
      org.opencontainers.image.description="OCI Distribution v1.1 registry for OKF/AI-XF knowledge bundles, with an AI-XF federation API" \
      org.opencontainers.image.source="https://github.com/machineink/akb" \
      org.opencontainers.image.url="https://github.com/machineink/akb" \
      org.opencontainers.image.documentation="https://github.com/machineink/akb/blob/main/docs/DEPLOY-CLOUDFLARE.md" \
      org.opencontainers.image.vendor="Machine Ink" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.created="${CREATED}"
COPY --from=builder /out/akb-server /usr/local/bin/akb-server
# Listen on every interface inside the container; storage, tokens and the public URL come from
# the environment (AKB_SERVER_*), see `akb-server --help` and docs/DEPLOY-CLOUDFLARE.md.
ENV AKB_SERVER_LISTEN=0.0.0.0:8080 \
    AKB_SERVER_LOG_FORMAT=json
EXPOSE 8080
USER 65532:65532
# No HEALTHCHECK: the image has no shell or HTTP client to run one, and Cloudflare Containers
# ignore it (the Worker's Durable Object polls GET /readyz instead). Orchestrators that probe
# over HTTP should use /healthz (liveness) and /readyz (federation index loaded).
ENTRYPOINT ["/usr/local/bin/akb-server"]
