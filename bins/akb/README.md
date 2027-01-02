# akb

The agentic-first command line for [OKF](https://github.com/open-knowledge-format/open-knowledge-format) knowledge bundles: JSON on stdout, structured error envelopes, stable exit codes, and `akb schema` for machine-readable self-description.

- Validate, lint, inspect, search, graph and index bundles (OKF v0.3, with v0.2/v0.1 compatibility)
- AI-XF conformance, canonical hashes, typed links, federation resolution
- LinkML schemas, RDF/JSON-LD export, SPARQL, SHACL, ontology management
- Agent memory and an MCP server (`akb mcp`)
- OCI push/pull with sha512 digests, referrers (`akb attach`, `akb discover`) and `akb federation pull`

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. akb's code is licensed
under Apache-2.0. The binary embeds the built-in ontologies of
[akb-ontology](https://crates.io/crates/akb-ontology), which keep their own licences, so the crate's
`license` is `Apache-2.0 AND CC-BY-4.0 AND CC-BY-1.0 AND CC-BY-SA-3.0 AND MIT AND PDDL-1.0 AND
W3C-20150513 AND OGC-1.0 AND Community-Spec-1.0`. The akb binary also contains material under the
terms listed in [NOTICE](https://github.com/machineink/akb/blob/main/NOTICE), which have no SPDX
identifier.
