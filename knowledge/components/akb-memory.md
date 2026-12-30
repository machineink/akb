---
type: Software Component
id: akb-memory
title: akb-memory
description: "Agent memory crate: remember, recall, verify, link, contradict, resolve and forget memories stored as OKF concepts."
resource: https://github.com/machineink/akb/tree/main/crates/memory
tags:
  - crate
  - memory
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

Memories carry provenance and typed links, conflicts stay open until resolved, and forgetting
writes a tombstone. Harness snippets wire it into Claude Code, Codex, Cursor, Gemini CLI and pi.

## Related

- depends-on: [akb-okf](akb-okf.md)
