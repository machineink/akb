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

- Tool arguments are confined to `--bundle`, `--memory` and the memory layers (even before
  they exist) unless `--unrestricted`; a server with no root refuses every path.
- Tool calls cannot record `human:` actors unless `--allow-human-actor`, including in the
  frontmatter that `okf_write_concept` writes.
- `okf_write_concept` refuses memory layers; memories are written with the `memory_*` tools,
  which apply each layer's rules.
- Arguments must match each tool's input schema; unknown or mistyped arguments are refused.
- The clock is the server's (`--now`/`AKB_NOW` pins it), never a tool argument.
- `--read-only` hides every tool that writes.

## Related

- part-of: [akb-mcp](../components/akb-mcp.md)
- derived-from: [Model Context Protocol](../specs/mcp.md)
