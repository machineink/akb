---
type: Term
id: federation
title: Federation
description: Several AI-XF bundles consumed together, each with a namespace, resolving references in one defined order.
tags:
  - glossary
  - ai-xf
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: describes
    to: ai-xf-v0-6-2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Definition

An unqualified id resolves in the containing bundle first; resolving it in another bundle always
warns. `namespace/id` and `ai-xf://namespace/id` name a bundle explicitly.

## Related

- describes: [AI-XF v0.6.2](../specs/ai-xf-v0-6-2.md)
