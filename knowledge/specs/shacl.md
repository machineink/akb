---
type: Specification
id: shacl
title: SHACL
description: The W3C Shapes Constraint Language, used to validate a bundle's RDF projection.
resource: https://www.w3.org/TR/shacl/
tags:
  - rdf
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

`akb shacl` and `akb validate --shacl` load the projection and the shapes generated from LinkML
into Grafeo, which implements SHACL Core. Results map back to concept IDs.
