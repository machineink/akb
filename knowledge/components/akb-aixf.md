---
type: Software Component
id: akb-aixf
title: akb-aixf
description: "AI-XF crate: ids, typed links, contradictions, lifecycle, federation resolution, canonical form and conformance levels."
resource: https://github.com/machineink/akb/tree/main/crates/aixf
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
  - rel: derived-from
    to: ai-xf-v0-6-2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

Implements AI-XF v0.6.2 on top of the OKF core. The canonical form matches the Python reference
byte for byte on 115 vectors, and federation resolution matches all 29 E15 cases.

## Related

- depends-on: [akb-okf](akb-okf.md)
- derived-from: [AI-XF v0.6.2](../specs/ai-xf-v0-6-2.md)
