---
type: Specification
id: ai-xf-v0-6-2
title: AI-XF v0.6.2
description: "AI eXchange Format: a strict superset of OKF v0.3 adding stable ids, typed links, contradictions, federation and a canonical form."
resource: https://github.com/DavidROliverBA/ai-xf-format/blob/main/SPEC.md
tags:
  - ai-xf
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
sources:
  - id: s1
    resource: https://github.com/machineink/akb/blob/main/docs/AI-XF-SPEC-v0.6.2.md
links:
  - rel: depends-on
    to: okf-v0-3
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Summary

Every AI-XF bundle is a valid OKF bundle. AI-XF adds:

- a stable `id` per concept and `aliases`;
- typed `links` (`depends-on`, `supports`, `contradicts`, …) mirrored by body links;
- a contradiction lifecycle, tombstones and successor redirects;
- federation with namespaces and qualified references;
- a canonical serialisation with a `sha256:` content hash;
- conformance levels 0–3. [^s1]

[^s1]: https://github.com/machineink/akb/blob/main/docs/AI-XF-SPEC-v0.6.2.md

## Related

- depends-on: [Open Knowledge Format v0.3](okf-v0-3.md)
