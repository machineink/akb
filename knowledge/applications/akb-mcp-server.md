---
type: Application
id: akb-mcp-server
title: akb MCP server
description: "akb mcp: serves OKF, memory, LinkML, AI-XF, SPARQL/SHACL and ontology tools to agents over stdio."
tags:
  - mcp
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: part-of
    to: akb-mcp
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: mcp
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Safety defaults

- Tool arguments are confined to `--bundle`/`--memory` unless `--unrestricted`.
- Tool calls cannot record `human:` actors unless `--allow-human-actor`.
- Write tools ignore caller-supplied timestamps.
- `--read-only` hides every tool that writes.

## Related

- part-of: [akb-mcp](../components/akb-mcp.md)
- derived-from: [Model Context Protocol](../specs/mcp.md)
