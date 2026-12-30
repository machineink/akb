---
type: Dataset
id: upstream-reference-bundles
title: Upstream OKF reference bundles
description: The four reference bundles from the OKF project (acme_retail, crypto_bitcoin, ga4, stackoverflow), vendored under testdata/upstream.
resource: https://github.com/machineink/akb/tree/main/testdata/upstream
tags:
  - testdata
  - okf
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
sources:
  - id: s1
    resource: https://github.com/open-knowledge-format/open-knowledge-format/tree/main/bundles
links:
  - rel: references
    to: okf-v0-3
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Use

Every bundle validates with zero errors and conforms to the generated SHACL shapes. Licensed
Apache-2.0. [^s1]

[^s1]: https://github.com/open-knowledge-format/open-knowledge-format/tree/main/bundles

## Related

- references: [Open Knowledge Format v0.3](../specs/okf-v0-3.md)
