---
type: Playbook
id: rebuild-this-bundle
title: Rebuild this knowledge bundle
description: Regenerate knowledge/ from scripts/build-knowledge.sh and confirm it reaches AI-XF Level 3 with full ontology coverage.
tags:
  - maintenance
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: references
    to: akb-cli
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: knowledge-bundle
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Steps

1. `rm -rf knowledge && scripts/build-knowledge.sh`
2. `akb validate knowledge --aixf --linkml aixf --shacl`
3. `akb aixf level knowledge` reports level 3.
4. `akb ontology check knowledge` reports 100% coverage.

## Related

- references: [akb command line](../applications/akb-cli.md)
- references: [Knowledge bundle](../concepts/knowledge-bundle.md)
