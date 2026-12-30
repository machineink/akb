---
type: Specification
id: oci-image-v1-1
title: OCI Image Format Specification v1.1
description: Manifests, descriptors and media types; v1.1 adds artifactType for non-image artifacts.
resource: https://github.com/opencontainers/image-spec/blob/v1.1.1/manifest.md
tags:
  - oci
  - spec
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

A bundle is an artifact manifest with `artifactType: application/vnd.ai-xf.bundle.v1`, the empty
config descriptor and one `application/vnd.ai-xf.bundle.layer.v1+tar+gzip` layer.
