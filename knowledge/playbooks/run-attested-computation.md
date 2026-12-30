---
type: Playbook
id: run-attested-computation
title: Run an attested computation
description: Execute a sanctioned SPARQL computation with declared parameters and return a receipt for its attester.
tags:
  - computation
  - rdf
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: references
    to: akb-cli
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: attested-computation
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Steps

1. Read the contract with `akb show knowledge <computation-id>`; note `runtime` and `parameters`.
2. Bind only the declared parameters into the computation; never edit the query.
3. Run it with `akb sparql knowledge "<bound query>"`.
4. Return the receipt fields named by `executor.receipt`: the bound `query` and the `result`.
5. Run the attester on the receipt and show the verdict next to the value.

## Related

- references: [akb command line](../applications/akb-cli.md)
- references: [Attested Computation](../concepts/attested-computation.md)
