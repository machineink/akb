---
type: Platform
id: cloudflare-r2
title: Cloudflare R2
description: S3-compatible object storage without egress fees; akb-server's storage backend on Cloudflare (r2://bucket).
resource: https://developers.cloudflare.com/r2/
tags:
  - cloudflare
  - storage
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

`akb-server --storage r2://<bucket>[/<prefix>]` stores blobs, manifests, tags, referrers and
upload sessions through the S3 API (equal-size multipart parts). The same backend runs against any
S3-compatible service and passes the OCI conformance suite against an emulator.
