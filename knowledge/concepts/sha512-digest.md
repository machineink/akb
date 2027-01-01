---
type: Term
id: sha512-digest
title: sha512 digest
description: "The content address akb uses for bundle artifacts: sha512 over the exact bytes of a bundle layer or manifest."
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
    to: oci-artifact
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Definition

Written `sha512:<128 hex>`. akb push addresses a bundle's layer and manifest with it (the config
stays the OCI empty descriptor, whose digest is sha256), akb-server requires it for the manifest and
layer of AI-XF bundles by default, and federation manifests pin bundles by it. Distinct from
the AI-XF canonical content hash (`sha256:`), which identifies one concept's canonical text.

## Related

- describes: [OCI Image Format Specification v1.1](../specs/oci-image-v1-1.md)
- relates-to: [OCI artifact](oci-artifact.md)
