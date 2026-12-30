---
type: Platform
id: cloudflare-containers
title: Cloudflare Containers
description: Cloudflare's container runtime, driven by a Durable Object from a Worker; akb-server's deployment target.
resource: https://developers.cloudflare.com/containers/
tags:
  - cloudflare
  - deployment
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
---

# Use in akb

A routing Worker forwards every request to one named Durable Object, which starts the akb-server
image (linux/amd64) with configuration passed as environment variables. Disk is ephemeral, so all
registry state lives in R2.
