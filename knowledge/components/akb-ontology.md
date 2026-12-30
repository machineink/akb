---
type: Software Component
id: akb-ontology
title: akb-ontology
description: "Ontology crate: registry, built-in vocabularies, type mapping, coverage checks, suggestions, SKOS/OWL export and diffs."
resource: https://github.com/machineink/akb/tree/main/crates/ontology
tags:
  - crate
  - ontology
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-rdf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

State lives in `.okf/ontology.yaml` and `.okf/ontologies/`. Built-ins: SKOS, DCTERMS, DCAT,
PROV, a schema.org subset, and OKF/AI-XF generated from LinkML.

## Related

- depends-on: [akb-rdf](akb-rdf.md)
- depends-on: [akb-linkml](akb-linkml.md)
