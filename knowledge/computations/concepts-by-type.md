---
type: Attested Computation
id: concepts-by-type
title: Concepts by type
description: Counts the concepts of a given type in this bundle with SPARQL over its RDF projection.
tags:
  - computation
  - rdf
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: derived-from
    to: sparql-1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: run-attested-computation
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
attester:
  resource: /computations/attest-count.sh
executor:
  receipt:
    - query
    - result
  resource: /playbooks/run-attested-computation.md
parameters:
  - name: type
    required: true
    type: string
runtime: sparql
---

# Computation

```sparql
SELECT (COUNT(?c) AS ?n) WHERE { ?c okf:conceptType ?type . FILTER(?type = $type) }
```

# Use

Bind `$type` to a declared parameter value only, run it with `akb sparql`, and check the receipt
with the attester, which re-runs the bound query and compares counts.

## Related

- derived-from: [SPARQL 1.1](../specs/sparql-1-1.md)
- references: [Run an attested computation](../playbooks/run-attested-computation.md)
