---
type: Term
id: trust-tier
title: Trust tier
description: A derived level — unverified, machine-confirmed or human-reviewed — computed from current verification events.
tags:
  - glossary
  - trust
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: describes
    to: okf-v0-3
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Definition

A verification is current when its `at` is at or after `generated.at`. Only a `human:<id>`
actor gives human-reviewed, so any later edit drops the tier until a person re-verifies.

## Related

- describes: [Open Knowledge Format v0.3](../specs/okf-v0-3.md)
