---
type: Software Component
id: akb-cli
title: akb-cli
description: The crate that builds the okf binary.
resource: https://github.com/machineink/akb/tree/main/crates/cli
tags:
  - crate
  - cli
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-aixf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-rdf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-ontology
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-memory
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-mcp
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

Command definitions (clap), JSON envelopes and exit codes, and `okf schema`, which is generated
from the command definitions.

## Related

- depends-on: [akb-okf](akb-okf.md)
- depends-on: [akb-aixf](akb-aixf.md)
- depends-on: [akb-linkml](akb-linkml.md)
- depends-on: [akb-rdf](akb-rdf.md)
- depends-on: [akb-ontology](akb-ontology.md)
- depends-on: [akb-memory](akb-memory.md)
- depends-on: [akb-mcp](akb-mcp.md)
