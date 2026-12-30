---
type: Specification
id: sarif-2-1-0
title: SARIF 2.1.0
description: The OASIS Static Analysis Results Interchange Format, emitted by akb validate --format sarif.
resource: https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html
tags:
  - ci
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

Findings become SARIF results with rule IDs, levels and line regions, so GitHub code scanning
shows them as pull-request annotations.
