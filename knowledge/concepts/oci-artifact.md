---
type: Term
id: oci-artifact
title: OCI artifact
description: Content distributed through an OCI registry and addressed by the digest of its manifest.
tags:
  - glossary
  - oci
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: describes
    to: oci-image-v1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: federation
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Definition

A tag can be moved; a digest cannot. A federation records each bundle's `ref` and manifest
`digest`, so a consumer gets exactly the content the federation names (AI-XF §9.5).

## Related

- describes: [OCI Image Format Specification v1.1](../specs/oci-image-v1-1.md)
- relates-to: [Federation](federation.md)
