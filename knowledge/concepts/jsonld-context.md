---
type: Term
id: jsonld-context
title: JSON-LD context
description: The @context that maps frontmatter keys to the OKF, AI-XF and extension IRIs, generated from the LinkML schemas.
tags:
  - glossary
  - rdf
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: describes
    to: json-ld-1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Definition

Served at `/akb/v1/schemas/okf.jsonld` and `/akb/v1/schemas/aixf.jsonld`, and printed by
`akb linkml schema --format jsonld-context`. Terms are scoped to each class; unknown keys fall back
to the `okfx:` extension namespace.

## Related

- describes: [JSON-LD 1.1](../specs/json-ld-1-1.md)
- derived-from: [LinkML](../specs/linkml.md)
