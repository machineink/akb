---
type: Playbook
id: connect-agent-memory
title: Connect agent memory to a harness
description: Give Claude Code, Codex, Cursor, Gemini CLI or pi a persistent OKF memory over MCP.
tags:
  - memory
  - mcp
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: references
    to: akb-memory
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: okf-mcp-server
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Steps

1. `okf memory init ./memory --namespace team`
2. `okf memory install ./memory --harness claude-code` prints the MCP entry, a session-start
   hook (`okf memory context ./memory --raw`) and agent instructions.
3. Add the snippets to the files it names; nothing is written for you.
4. People review memories with `okf memory verify ./memory <id> --by human:<id>`.

## Related

- references: [akb-memory](../components/akb-memory.md)
- references: [okf MCP server](../applications/okf-mcp-server.md)
