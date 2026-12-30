---
type: Specification
id: okf-v0-3
title: Open Knowledge Format v0.3
description: "The current OKF revision: markdown concepts with YAML frontmatter, provenance, trust, lifecycle and attested computations."
resource: https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md
tags:
  - okf
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
sources:
  - id: s1
    resource: https://github.com/machineink/akb/blob/main/docs/OKF-SPEC-v0.3.md
links:
  - rel: derived-from
    to: okf-v0-2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Summary

A bundle is a directory of markdown files. A `.md` file with frontmatter and a non-empty `type`
is a concept; `index.md` and `log.md` are reserved; other files are assets.

# What changed from v0.2

- Trust tiers count only verifications at or after `generated.at`.
- Paths without a leading `/` resolve from the file's own directory.
- A `.md` file without `type` is skipped, not rejected.
- A scalar `tags` value is one tag, never split at commas.
- New: `superseded_by`, bundle metadata in the root `index.md`, `x-` extension keys. [^s1]

[^s1]: https://github.com/machineink/akb/blob/main/docs/OKF-SPEC-v0.3.md

## Related

- derived-from: [Open Knowledge Format v0.2](okf-v0-2.md)
