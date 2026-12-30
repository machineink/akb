---
type: Playbook
id: federate-bundles-from-a-registry
title: Federate bundles from a registry
description: Pull every bundle a registry holds as one AI-XF federation and resolve references offline.
tags:
  - federation
  - oci
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: references
    to: akb-registry
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: federation
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Steps

1. `curl https://kb.example.com/akb/v1/federation > federation.ai-xf.yaml`
2. `akb federation pull federation.ai-xf.yaml` pulls each `source: oci` entry and verifies its digest
   into `.akb/oci/`.
3. `akb aixf resolve federation.ai-xf.yaml --from <ns> <ref>` resolves offline in the §9.2 order,
   warning whenever a reference crosses a bundle boundary unqualified.
4. Online alternatives: `akb get ai-xf://<ns>/<id> --registry https://kb.example.com`, or
   `/akb/v1/search?q=` for federated search.

## Related

- references: [akb registry](../applications/akb-registry.md)
- references: [Federation](../concepts/federation.md)
