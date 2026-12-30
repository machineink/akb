---
type: Playbook
id: publish-bundle-to-registry
title: Publish a bundle to a registry
description: Push a bundle as an OCI artifact with akb push, and pull it back by digest.
tags:
  - oci
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: references
    to: akb-cli
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: akb-registry
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Steps

1. Run a registry: `akb-server --storage ./registry --public-url https://kb.example.com`
   (any OCI registry works for push and pull; the federation API needs akb-server).
2. `akb push ./bundle ai-xf://<namespace>:<version>` with `AKB_REGISTRY=kb.example.com`
   (or a full `host/kb/<namespace>:<version>` reference). It prints the manifest digest.
3. Consumers pin the digest: `akb pull host/kb/<namespace>@sha512:... ./dir`.
4. Attach evidence: `akb push ... --attach-report` stores a validation report referrer;
   `akb discover` lists it and `akb federation pull --require-report` enforces it.
5. Optional: sign the digest with cosign; consumers verify by digest, not by tag.

## Related

- references: [akb command line](../applications/akb-cli.md)
- references: [akb registry](../applications/akb-registry.md)
