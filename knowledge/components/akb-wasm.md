---
type: Software Component
id: akb-wasm
title: akb-wasm
description: WebAssembly bindings for parsing, validation, graph, search, LinkML and AI-XF.
resource: https://github.com/machineink/akb/tree/main/crates/wasm
tags:
  - crate
  - wasm
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-aixf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

Bundles are passed in as `{path: text}` objects; the current time comes from `Date.now()`.
`scripts/wasm-test.sh` builds the package and runs a Node smoke test.

## Related

- depends-on: [akb-okf](akb-okf.md)
- depends-on: [akb-aixf](akb-aixf.md)
- depends-on: [akb-linkml](akb-linkml.md)
