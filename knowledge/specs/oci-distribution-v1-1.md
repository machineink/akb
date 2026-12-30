---
type: Specification
id: oci-distribution-v1-1
title: OCI Distribution Specification v1.1
description: The HTTP API for pushing and pulling content-addressed artifacts to and from registries.
resource: https://github.com/opencontainers/distribution-spec/blob/v1.1.1/spec.md
tags:
  - oci
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

akb-server implements every endpoint (end-1 to end-13) including the referrers API, and passes the
official conformance suite (pull, push, content discovery, content management). `akb push` and
`akb pull` speak it to any registry.
