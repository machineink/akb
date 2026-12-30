---
type: Software Component
id: akb-oci
title: akb-oci
description: "OCI artifacts for bundles: deterministic tar+gzip layers, manifests with pinned annotations, references including ai-xf://namespace, an async registry client and a pull cache."
resource: https://github.com/machineink/akb/tree/main/crates/oci
tags:
  - crate
  - oci
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: oci-distribution-v1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: oci-image-v1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: ai-xf-v0-6-2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

- Pack a bundle as one tar+gzip layer with sorted entries, mtime 0 and uid/gid 0, so the layer
  digest depends only on content (AI-XF Appendix C).
- Build the manifest: `artifactType: application/vnd.ai-xf.bundle.v1`, layer
  `application/vnd.ai-xf.bundle.layer.v1+tar+gzip`, empty config, and
  `org.opencontainers.image.created` pinned to the bundle's `generated` so re-pushing
  identical content gives the same manifest digest.
- Parse `registry/repo:tag@digest` and federation-style `ai-xf://namespace:tag` references.
- Push and pull with Basic or Bearer auth, verify every digest, unpack safely.
- sha512 digests by default for bundles; attach and discover referrers, with the referrers-tag
  fallback; build and verify akb validation reports.

## Related

- depends-on: [akb-okf](akb-okf.md)
- derived-from: [OCI Distribution Specification v1.1](../specs/oci-distribution-v1-1.md)
- derived-from: [OCI Image Format Specification v1.1](../specs/oci-image-v1-1.md)
- derived-from: [AI-XF v0.6.2](../specs/ai-xf-v0-6-2.md)
