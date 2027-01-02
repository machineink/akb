# syntax=docker/dockerfile:1.7
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
#
# Release images for GitHub Packages (ghcr.io/machineink/akb, ghcr.io/machineink/akb-server).
# They are built from the statically linked musl release binaries, so nothing is compiled here
# and every platform builds without emulation:
#
#   ctx/bin/amd64/{akb,akb-server}   from akb-<version>-x86_64-unknown-linux-musl.tar.gz
#   ctx/bin/arm64/{akb,akb-server}   from akb-<version>-aarch64-unknown-linux-musl.tar.gz
#   docker buildx build --platform linux/amd64,linux/arm64 --target akb -f packaging/docker/Dockerfile ctx
#
# The repository Dockerfile builds akb-server from source (Cloudflare Containers).

ARG BASE=gcr.io/distroless/static-debian13:nonroot

FROM ${BASE} AS akb
ARG TARGETARCH
COPY --chmod=0755 bin/${TARGETARCH}/akb /usr/local/bin/akb
# Mount the bundles to work on at /work: docker run --rm -v "$PWD:/work" ghcr.io/machineink/akb validate .
WORKDIR /work
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/akb"]

FROM ${BASE} AS akb-server
ARG TARGETARCH
COPY --chmod=0755 bin/${TARGETARCH}/akb-server /usr/local/bin/akb-server
ENV AKB_SERVER_LISTEN=0.0.0.0:8080 \
    AKB_SERVER_LOG_FORMAT=json
EXPOSE 8080
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/akb-server"]
