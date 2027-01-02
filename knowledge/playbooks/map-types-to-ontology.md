---
type: Playbook
id: map-types-to-ontology
title: Map concept types to an ontology
description: Register vocabularies, map every concept type to a class and check coverage.
tags:
  - ontology
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: references
    to: akb-ontology
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Steps

1. `akb ontology import <bundle> schema`: any name from `akb ontology builtins` (skos, prov,
   oslc_cm, cve, stix, org, …), or a Turtle, N-Triples or RDF/XML file.
2. `akb ontology suggest <bundle>` proposes classes for unmapped types.
3. `akb ontology map <bundle> "<Type>" <prefix:Class>`
4. `akb ontology check <bundle>` reports coverage; mapped classes appear as `rdf:type` in SPARQL.
5. `akb ontology export <bundle> --format owl` writes the bundle taxonomy as OWL.

## Related

- references: [akb-ontology](../components/akb-ontology.md)
