---
type: Specification
id: json-ld-1-1
title: JSON-LD 1.1
description: The W3C JSON-based serialisation of Linked Data, used for concept and bundle documents and the generated @context.
resource: https://www.w3.org/TR/json-ld11/
tags:
  - rdf
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

The `@context` is generated from the LinkML schemas with class-scoped terms. `akb show --format
jsonld`, `akb rdf export --format jsonld` and akb-server's `application/ld+json` responses use
it, and the output parses to the same triples as the Turtle projection.
