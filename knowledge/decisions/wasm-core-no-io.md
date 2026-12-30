---
type: Design Decision
id: wasm-core-no-io
title: Core crates do no I/O so they compile to WASM
description: akb-okf, akb-aixf and akb-linkml keep filesystem access behind a feature and take the current time as a parameter.
tags:
  - decision
  - wasm
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: relates-to
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: akb-wasm
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Decision

`std::time::SystemTime::now` panics on `wasm32-unknown-unknown`, so every API takes an
`Instant`. Bundles can be built from in-memory files with `Bundle::from_files`.

## Related

- relates-to: [akb-okf](../components/akb-okf.md)
- relates-to: [akb-wasm](../components/akb-wasm.md)
