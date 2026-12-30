---
type: Term
id: referrer
title: Referrer
description: An OCI artifact whose subject field names another manifest, such as a validation report, signature or SBOM about a bundle.
tags:
  - glossary
  - oci
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: describes
    to: oci-distribution-v1-1
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: relates-to
    to: oci-artifact
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Definition

Registries list referrers through `GET /v2/<name>/referrers/<digest>`; registries without that API
use an index tag named after the subject digest. akb attaches validation reports
(`application/vnd.akb.validation-report.v1+json`) as referrers, and consumers can require them.

## Related

- describes: [OCI Distribution Specification v1.1](../specs/oci-distribution-v1-1.md)
- relates-to: [OCI artifact](oci-artifact.md)
