---
type: Software Component
id: akb-mcp
title: akb-mcp
description: "MCP crate: a transport-agnostic tool registry and an rmcp stdio adapter."
resource: https://github.com/machineink/akb/tree/main/crates/mcp
tags:
  - crate
  - mcp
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
  - rel: derived-from
    to: mcp
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

34 tools across OKF, LinkML, AI-XF, RDF, ontology and memory, confined to the configured
bundles by default.

## Related

- depends-on: [akb-okf](akb-okf.md)
- depends-on: [akb-aixf](akb-aixf.md)
- depends-on: [akb-linkml](akb-linkml.md)
- depends-on: [akb-rdf](akb-rdf.md)
- depends-on: [akb-ontology](akb-ontology.md)
- depends-on: [akb-memory](akb-memory.md)
- derived-from: [Model Context Protocol](../specs/mcp.md)
