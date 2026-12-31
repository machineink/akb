---
type: Playbook
id: connect-agent-memory
title: Connect agent memory to a harness
description: Give Claude Code, Codex, Cursor, Gemini CLI or pi a persistent, scoped OKF memory that many sessions can share safely.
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
    to: akb-mcp-server
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: scoped-memory-and-concurrent-writers
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Steps

1. `akb memory install @ --harness claude-code` prints the MCP entry (`akb mcp --scoped` with
   `AKB_AGENT`), session-start and session-end hooks and agent instructions. Use a bundle
   path instead of `@` for a single memory bundle.
2. Add the snippets to the files it names; nothing is written for you. For pi, add the
   `extensions/pi-akb-memory` package, which also injects memory and knowledge relevant to
   each prompt.
3. `akb memory doctor` checks session and agent ids, layers, protocol markers, locks and the
   daemon.
4. Agents write to the session layer and promote lasting memories with `memory_promote`.
   People review memories with `akb memory verify @ <ref> --by human:<id>`.
5. The optional per-user daemon starts on demand (`akb memory daemon status`). Without it,
   writes stay safe through the bundle lock.

## Related

- references: [akb-memory](../components/akb-memory.md)
- references: [akb MCP server](../applications/akb-mcp-server.md)
- references: [Memory is layered by scope and safe for concurrent writers](../decisions/scoped-memory-and-concurrent-writers.md)
