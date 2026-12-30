---
type: Specification
id: okf-v0-2
title: Open Knowledge Format v0.2
description: The previous OKF revision, implemented by the okfcli Go reference CLI.
resource: https://github.com/GoogleCloudPlatform/knowledge-catalog/blob/main/okf/SPEC.md
tags:
  - okf
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
sources:
  - id: s1
    resource: https://github.com/okfcli/okf
---

# Summary

OKF v0.2 introduced the provenance (`sources`), trust (`generated`, `verified`), lifecycle
(`status`, `stale_after`) and Attested Computation families.

akb still reads v0.2 bundles: with `okf_version: "0.2"` (or `--okf-version 0.2`) it applies the
okfcli severities and the root-relative path fallback. [^s1]

[^s1]: https://github.com/okfcli/okf
