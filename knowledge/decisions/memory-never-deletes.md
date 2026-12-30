---
type: Design Decision
id: memory-never-deletes
title: Memories are retired as tombstones, never deleted
description: akb memory forget marks a memory deprecated with a successor and logs it; no file is ever removed.
tags:
  - decision
  - memory
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: relates-to
    to: akb-memory
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: supports
    to: tombstone
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Decision

Deleting a memory makes it indistinguishable from one never written, and links to it look like
unwritten knowledge. A tombstone says what replaced it (AI-XF §6.6).

## Related

- relates-to: [akb-memory](../components/akb-memory.md)
- supports: [Tombstone](../concepts/tombstone.md)
