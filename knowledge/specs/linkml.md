---
type: Specification
id: linkml
title: LinkML
description: The Linked Data Modeling Language, used for the OKF and AI-XF frontmatter schemas.
resource: https://linkml.io/linkml-model/latest/docs/
tags:
  - linkml
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

`crates/linkml/schemas/okf.linkml.yaml` and `crates/linkml/schemas/aixf.linkml.yaml` are the single source of the
frontmatter model. JSON Schema, SHACL shapes, OWL, Markdown docs and the RDF projection are
generated from them.
