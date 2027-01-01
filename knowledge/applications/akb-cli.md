---
type: Application
id: akb-cli
title: akb command line
description: "The agentic-first akb CLI: JSON on stdout, error envelopes, stable exit codes and machine-readable self-description."
resource: https://github.com/machineink/akb
tags:
  - cli
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: part-of
    to: akb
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
| 5 | conflict: the target changed since it was read (if_match) |
| 6 | busy: another writer holds the bundle lock |
| 7 | auth: a registry or akb-server refused the credentials or the operation |

# Discovery

`akb schema` lists every command, flag, argument, output format and file side effect;
`akb schema rules` lists every rule ID with its severities.

## Related

- part-of: [akb](../components/akb.md)
- derived-from: [Open Knowledge Format v0.2](../specs/okf-v0-2.md)
