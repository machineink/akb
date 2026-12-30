# akb-okf

Core of akb: a WASM-safe implementation of the [Open Knowledge Format](https://github.com/open-knowledge-format/open-knowledge-format) v0.3 (with v0.2/v0.1 compatibility).

- YAML 1.2 core-schema frontmatter reader (duplicate keys, custom tags, alias-expansion cap)
- Concept discovery (§3.2), reserved files, assets, link and path resolution (§6)
- Trust tiers from current verifications (§5.3), freshness (§5.5), lifecycle (§5.4)
- Validation with stable rule IDs and spec-version-aware severities; SARIF 2.1.0
- Bundle graph, backlinks, filters and BM25 search, `index.md` generation, minimal-diff editing

Disable the default `fs` feature for `wasm32-unknown-unknown`.

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. Licensed under Apache-2.0.
