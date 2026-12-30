---
type: Specification
id: sparql-1-1
title: SPARQL 1.1
description: The W3C query language for RDF, used by okf sparql over Oxigraph or Grafeo.
resource: https://www.w3.org/TR/sparql11-query/
tags:
  - rdf
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

`okf sparql <bundle> <query> [--engine oxigraph|grafeo]` runs SELECT, ASK, CONSTRUCT and DESCRIBE
queries. Common prefixes and the prefixes of registered ontologies are declared automatically.
