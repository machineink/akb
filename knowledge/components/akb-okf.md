---
type: Software Component
id: akb-okf
title: akb-okf
description: "Core OKF crate: YAML 1.2 reader, bundle discovery, link resolution, trust and freshness, validation rules, graph, search and index generation."
resource: https://github.com/machineink/akb/tree/main/crates/okf
tags:
  - crate
  - wasm
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: derived-from
    to: okf-v0-3
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: okf-v0-2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: sarif-2-1-0
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

- YAML 1.2 core schema with duplicate-key detection and an alias-expansion cap.
- Concept discovery (OKF §3.2), reserved files, assets, symlink handling.
- Link and path resolution (§6), trust tiers (§5.3), freshness (§5.5).
- Stable rule IDs with per-spec-version severities; SARIF output.
- Minimal-diff frontmatter editing and safe, atomic writes.

Compiles for `wasm32-unknown-unknown` without the `fs` feature.

## Related

- derived-from: [Open Knowledge Format v0.3](../specs/okf-v0-3.md)
- derived-from: [Open Knowledge Format v0.2](../specs/okf-v0-2.md)
- derived-from: [SARIF 2.1.0](../specs/sarif-2-1-0.md)
