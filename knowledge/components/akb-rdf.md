---
type: Software Component
id: akb-rdf
title: akb-rdf
description: "RDF crate: projects bundles to RDF and runs SPARQL (Oxigraph, Grafeo) and SHACL (Grafeo)."
resource: https://github.com/machineink/akb/tree/main/crates/rdf
tags:
  - crate
  - rdf
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: sparql-1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: shacl
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

Concept IRIs, LinkML-driven frontmatter triples, derived facts (trust tier, status, staleness),
graph edges under `okf:linksTo` and typed links under `aixfrel:`.

## Related

- depends-on: [akb-okf](akb-okf.md)
- depends-on: [akb-linkml](akb-linkml.md)
- derived-from: [SPARQL 1.1](../specs/sparql-1-1.md)
- derived-from: [SHACL](../specs/shacl.md)
