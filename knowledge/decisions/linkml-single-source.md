---
type: Design Decision
id: linkml-single-source
title: LinkML is the single source of the frontmatter model
description: JSON Schema, SHACL shapes, OWL, docs and the RDF projection are all generated from the LinkML schemas.
tags:
  - decision
  - linkml
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: relates-to
    to: akb-linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: supports
    to: linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Decision

Hand-written shapes and projections drift. Generating both from one schema keeps SHACL results
consistent with the projected data; every upstream bundle conforms.

## Related

- relates-to: [akb-linkml](../components/akb-linkml.md)
- supports: [LinkML](../specs/linkml.md)
