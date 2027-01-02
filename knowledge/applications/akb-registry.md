---
type: Application
id: akb-registry
title: akb registry
description: "A running akb-server: push and pull bundles with any OCI client, and query them as one AI-XF federation."
tags:
  - oci
  - federation
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: part-of
    to: akb-server
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: oci-distribution-v1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: cloudflare-r2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Endpoints

| Route | Purpose |
|---|---|
| `/v2/...` | OCI Distribution v1.1 (oras, akb push/pull, any OCI client) |
| `/akb/v1/federation` | federation.ai-xf.yaml of held bundles: `source: oci`, `ref`, `digest` |
| `/akb/v1/resolve?from=&ref=` | resolution in the exact AI-XF §9.2 order, with warnings |
| `/akb/v1/concepts/<namespace>/<id>` | the `ai-xf://namespace/id` concept with its OCI provenance |
| `/akb/v1/bundles/<namespace>/{graph,ontology,versions}` | a held bundle's typed link graph, ontology view and tagged versions |
| `/akb/v1/search?q=` | BM25 across bundles; hits carry namespace, id and ref |
| `/metrics`, `/healthz`, `/readyz` | operations |

# Policy

Pushes to `kb/<namespace>` must declare that namespace in their manifest; `--require-level` and
`--reject-invalid` gate pushes on AI-XF conformance and validation; `--token` protects writes.

## Related

- part-of: [akb-server](../components/akb-server.md)
- derived-from: [OCI Distribution Specification v1.1](../specs/oci-distribution-v1-1.md)
- depends-on: [Cloudflare R2](../platforms/cloudflare-r2.md)
