---
type: Software Component
id: akb-linkml
title: akb-linkml
description: "LinkML crate: OKF and AI-XF schemas, schema views, instance validation and JSON Schema, SHACL, OWL and Markdown generators."
resource: https://github.com/machineink/akb/tree/main/crates/linkml
tags:
  - crate
  - wasm
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

Loads a subset of the LinkML metamodel, merges imports, computes induced slots, validates
frontmatter and projects it to RDF consistently with the generated SHACL shapes.

## Related

- depends-on: [akb-okf](akb-okf.md)
- derived-from: [LinkML](../specs/linkml.md)
