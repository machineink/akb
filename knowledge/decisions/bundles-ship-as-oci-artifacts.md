---
type: Design Decision
id: bundles-ship-as-oci-artifacts
title: Bundles ship as OCI artifacts referenced by digest
description: akb distributes bundles through OCI registries and federations pin each bundle by manifest digest, not by tag.
tags:
  - decision
  - oci
  - federation
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: relates-to
    to: akb-server
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: supports
    to: oci-artifact
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: ai-xf-v0-6-2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Decision

OCI registries are everywhere, already handle auth, mirroring and signing, and store content by
digest. AI-XF experiment E6 showed a tampered re-push to the same tag fails verification while
the original stays retrievable by digest. So akb-server is a standard registry first, and the
federation manifest it serves names each bundle by `ref` and `digest` (§9.5).

# Consequences

- Any OCI client (oras, crane, regctl) can push and pull bundles.
- `akb federation pull` verifies digests and works offline afterwards.

## Related

- relates-to: [akb-server](../components/akb-server.md)
- supports: [OCI artifact](../concepts/oci-artifact.md)
- derived-from: [AI-XF v0.6.2](../specs/ai-xf-v0-6-2.md)
