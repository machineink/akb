---
type: Design Decision
id: v03-conformance-severities
title: Only conformance failures are errors under OKF v0.3
description: Under v0.3 akb reports guidance departures as warnings; only unparseable frontmatter and reserved-file structure fail validation.
tags:
  - decision
  - validation
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: derived-from
    to: okf-v0-3
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: akb-okf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Decision

Rule severities depend on the spec generation the bundle declares. Under v0.2 the okfcli
severities apply; under v0.3 only conformance failures (§11.1) are errors.

# Why

OKF v0.3 §11.2 says consumers keep values outside a vocabulary and that the bundle stays
conformant. `--promote <rule-id>` turns any warning into a CI failure when a team wants one.

## Related

- derived-from: [Open Knowledge Format v0.3](../specs/okf-v0-3.md)
- relates-to: [akb-okf](../components/akb-okf.md)
