# akb-linkml

LinkML schemas for OKF v0.3 and AI-XF v0.6.2, embedded in the crate (`schemas/`).

- LinkML metamodel subset, imports, induced slots (`SchemaView`)
- Frontmatter validation by concept `type`
- Generators: JSON Schema, SHACL (Turtle), OWL (Turtle), JSON-LD context, Markdown
- RDF projection of instances consistent with the generated SHACL shapes

WASM-safe.

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. Licensed under Apache-2.0.
