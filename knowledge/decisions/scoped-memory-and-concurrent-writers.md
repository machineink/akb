---
type: Design Decision
id: scoped-memory-and-concurrent-writers
title: Memory is layered by scope and safe for concurrent writers
description: Agent memory is split into global, user, agent and session bundles; every writer follows a per-bundle lock protocol, and an optional per-user daemon serves MCP over a local socket.
resource: https://github.com/machineink/akb/blob/main/docs/adr/0001-scoped-memory-and-concurrent-writers.md
tags:
  - decision
  - memory
  - concurrency
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
status: stable
links:
  - rel: relates-to
    to: akb-memory
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: akb-mcp
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: memory-never-deletes
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: no-agent-human-verification
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: supports
    to: federation
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Decision

Agent memory is split into four holder scopes, each its own bundle with a unique namespace:
`global` (organization policy; humans write through the CLI only), `user` (a person's
preferences), `agent` (lessons of a stable agent identity) and `session` (scratch notes of one
session). Project is not a scope: it is `applies-to` metadata that filters recall.

- Recall searches every layer, most specific first: session > agent > user > global. A narrower
  memory can supersede a broader one without editing it.
- Every write targets one bundle and defaults to `session`. Promotion is the only path upward;
  it copies with a `derived-from` link and tombstones the original.
- An ended session is archived, never deleted, and nothing is auto-promoted.

# Concurrent writers

Long-lived layers are written by every session of every harness, so concurrency has two levels:

1. **A lock protocol every writer follows** (CLI, MCP, daemon). A per-bundle `.akb/lock`
   (flock or LockFileEx) is held for each whole operation, and `.akb/generation` is bumped on
   every commit. Temp files are named per process and fsync'd. New memories are created with
   `create_new`. Records carry an `etag` (AI-XF content hash), and edits accept `if_match`.
2. **An optional per-user daemon** (`akb memory serve`) on a same-user Unix socket or named
   pipe. `akb mcp` stays the stdio entry point: it forwards calls to the daemon, or uses the
   files directly when no daemon is running. The daemon adds a per-layer cache, file watching,
   change notifications and a session registry, and still takes the file lock.

# Why

Scopes differ in owner, lifetime and write permission, which is what a bundle boundary
controls. Locks keep writes correct without a running service. The daemon makes recall across
layers fast and lets sessions see shared changes.

# Consequences

- Advisory locks are unreliable on network filesystems, and older akb binaries do not lock.
- Writable layers synced across machines need a later decision.

## Related

- relates-to: [akb-memory](../components/akb-memory.md)
- relates-to: [akb-mcp](../components/akb-mcp.md)
- relates-to: [akb-okf](../components/akb-okf.md)
- relates-to: [Memories are retired as tombstones, never deleted](memory-never-deletes.md)
- relates-to: [MCP tool calls cannot record human actors](no-agent-human-verification.md)
- supports: [Federation](../concepts/federation.md)
