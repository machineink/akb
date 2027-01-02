---
type: Application
id: akb-ontology-viewer
title: akb ontology viewer
description: "A read-only web frontend to an akb registry: federation, bundles and versions, concepts, the link graph, ontology mappings and class trees, search and validation reports."
resource: https://github.com/machineink/akb/tree/main/apps/ontology-viewer
tags:
  - ontology
  - wasm
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-registry
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-wasm
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: cloudflare-containers
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Pieces

- A Bun server (`apps/ontology-viewer/src/server.ts`) serves the React app and proxies the
  registry read-only: `/api/*` to `/akb/v1/*` and `/oci/<repository>/blobs/<digest>` to
  `/v2`. It follows the registry's Bearer challenge with `AKB_REGISTRY_TOKEN`, so the token never
  reaches the browser, and sends a strict Content-Security-Policy.
- The registry precomputes what every reader needs: `/akb/v1/bundles/<namespace>/{graph,ontology,versions}`,
  validation reports, and backlinks and successor chains on concepts.
- akb-wasm computes what depends on the reader's focus: `Bundle.fromLayer` reads the bundle
  layer in the browser, `neighborhood(id, depth)` draws the link graph around a concept and
  `typeHierarchy()` lists each type's class.

# Checks and deployment

`bun run e2e` drives every view in Chromium against a real akb-server, open and `--private`.
The image is `apps/ontology-viewer/Dockerfile`; `deploy/cloudflare-viewer` runs it as a
Cloudflare Container next to the registry, and `scripts/viewer-smoke.sh` checks a deployment.

## Related

- depends-on: [akb registry](akb-registry.md)
- depends-on: [akb-wasm](../components/akb-wasm.md)
- depends-on: [Cloudflare Containers](../platforms/cloudflare-containers.md)
