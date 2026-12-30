---
type: Specification
id: mcp
title: Model Context Protocol
description: The protocol agents use to call tools; akb mcp serves OKF, memory, RDF and ontology tools over stdio.
resource: https://modelcontextprotocol.io/specification
tags:
  - mcp
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

The server is built on the official Rust SDK (`rmcp`). Every item carries `namespace`, `id`
and `ref` as AI-XF §9.8 recommends.
