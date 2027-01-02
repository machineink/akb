---
type: Software Component
id: akb-server
title: akb-server
description: "The akb-server binary (bins/akb-server): an OCI Distribution v1.1 registry that also serves the bundles it holds as an AI-XF federation."
resource: https://github.com/machineink/akb/tree/main/bins/akb-server
tags:
  - binary
  - oci
  - federation
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-oci
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-aixf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: oci-distribution-v1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: ai-xf-v0-6-2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

- Every OCI Distribution v1.1 endpoint: blobs, chunked and monolithic uploads, cross-repo mount,
  manifests by tag or digest, tag pagination, the referrers API and the catalog. It passes the
  official distribution-spec conformance suite.
- On push of an AI-XF bundle: verify, stream the layer to disk (capped by
  `--max-bundle-size`), unpack, index, check the namespace matches the repository, and apply
  the conformance-level policy. A namespace held from one repository is only taken over from
  another by a pusher who may push to the holder or to `<prefix>/<namespace>`.
- The held version of a namespace is its newest push, not its highest version. Deleting it
  falls back to the best remaining tagged bundle of the namespace in that repository.
- Federation API under `/akb/v1/`: the federation manifest, §9.2 resolution,
  `ai-xf://namespace/id` concepts with provenance, backlinks and successor chains, and
  federated search; per bundle, the typed link graph, the ontology view (mappings, coverage,
  OWL and SKOS trees), its tagged versions and their validation reports.
- Storage on the filesystem, in memory, or S3-compatible object storage including Cloudflare R2;
  mark-and-sweep GC with a grace period, which also removes unpacked bundles no repository
  holds; upload-session expiry.
- Scoped push and pull tokens (file or inline JSON), the sha512 policy for bundles,
  validation-report referrers on push, JSON-LD responses and schema endpoints.
- tokio and axum; tracing with JSON logs, OpenTelemetry OTLP traces, Prometheus metrics at
  `/metrics`, health probes and graceful shutdown.

## Related

- depends-on: [akb-oci](akb-oci.md)
- depends-on: [akb-aixf](akb-aixf.md)
- depends-on: [akb-okf](akb-okf.md)
- derived-from: [OCI Distribution Specification v1.1](../specs/oci-distribution-v1-1.md)
- derived-from: [AI-XF v0.6.2](../specs/ai-xf-v0-6-2.md)
