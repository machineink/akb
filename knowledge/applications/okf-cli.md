---
type: Application
id: okf-cli
title: okf command line
description: "The agentic-first okf CLI: JSON on stdout, error envelopes, stable exit codes and machine-readable self-description."
resource: https://github.com/machineink/akb
tags:
  - cli
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: part-of
    to: akb-cli
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: derived-from
    to: okf-v0-2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | validation error or promoted warning |
| 2 | filesystem or I/O error |
| 3 | internal error |
| 4 | usage error |

# Discovery

`okf schema` lists every command, flag, argument, output format and file side effect;
`okf schema rules` lists every rule ID with its severities.

## Related

- part-of: [akb-cli](../components/akb-cli.md)
- derived-from: [Open Knowledge Format v0.2](../specs/okf-v0-2.md)
