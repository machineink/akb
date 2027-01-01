---
type: Design Decision
id: sha512-for-akb-bundles
title: akb bundle artifacts are addressed by sha512
description: akb push uses sha512 digests for bundle layers and manifests, and akb-server requires them for AI-XF bundles by default.
tags:
  - decision
  - oci
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: relates-to
    to: akb-oci
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: akb-server
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: supports
    to: sha512-digest
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Decision

Bundles are long-lived knowledge pinned by digest in federation manifests, so akb uses the
stronger digest for them: the bundle layer and the manifest. The config is the OCI empty
descriptor, which the image spec defines with a sha256 digest, so it keeps that digest. The policy
applies only to AI-XF bundle artifacts (`--bundle-digest sha512` checks the manifest and layer
digests); other OCI artifacts keep sha256, so akb-server stays an ordinary,
fully conformant registry. `akb push --digest-algorithm sha256` covers registries without sha512.

# Not changed

The AI-XF canonical content hash stays `sha256:`, because it is normative in the AI-XF spec.

## Related

- relates-to: [akb-oci](../components/akb-oci.md)
- relates-to: [akb-server](../components/akb-server.md)
- supports: [sha512 digest](../concepts/sha512-digest.md)
