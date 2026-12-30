---
type: Design Decision
id: no-agent-human-verification
title: MCP tool calls cannot record human actors
description: "By default the MCP server rejects human: actors in tool calls, so an agent cannot mark its own work human-reviewed."
tags:
  - decision
  - trust
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: relates-to
    to: okf-mcp-server
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: supports
    to: trust-tier
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Decision

Only a person should produce a `human:` verification. People verify with
`okf memory verify --by human:<id>`; servers that need otherwise start with `--allow-human-actor`.

## Related

- relates-to: [okf MCP server](../applications/okf-mcp-server.md)
- supports: [Trust tier](../concepts/trust-tier.md)
