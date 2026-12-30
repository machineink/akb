Directory: `components/`

# Software Component

* [akb](akb.md) - The akb binary (bins/akb): the agentic-first CLI for bundles, AI-XF, LinkML, RDF, ontologies, memory, MCP and OCI push/pull.
* [akb-aixf](akb-aixf.md) - AI-XF crate: ids, typed links, contradictions, lifecycle, federation resolution, canonical form and conformance levels.
* [akb-linkml](akb-linkml.md) - LinkML crate: OKF and AI-XF schemas, schema views, instance validation and JSON Schema, SHACL, OWL and Markdown generators.
* [akb-mcp](akb-mcp.md) - MCP crate: a transport-agnostic tool registry and an rmcp stdio adapter.
* [akb-memory](akb-memory.md) - Agent memory crate: remember, recall, verify, link, contradict, resolve and forget memories stored as OKF concepts.
* [akb-oci](akb-oci.md) - OCI artifacts for bundles: deterministic tar+gzip layers, manifests with pinned annotations, references including ai-xf://namespace, an async registry client and a pull cache.
* [akb-okf](akb-okf.md) - Core OKF crate: YAML 1.2 reader, bundle discovery, link resolution, trust and freshness, validation rules, graph, search and index generation.
* [akb-ontology](akb-ontology.md) - Ontology crate: registry, built-in vocabularies, type mapping, coverage checks, suggestions, SKOS/OWL export and diffs.
* [akb-rdf](akb-rdf.md) - RDF crate: projects bundles to RDF and runs SPARQL (Oxigraph, Grafeo) and SHACL (Grafeo).
* [akb-server](akb-server.md) - The akb-server binary (bins/akb-server): an OCI Distribution v1.1 registry that also serves the bundles it holds as an AI-XF federation.
* [akb-wasm](akb-wasm.md) - WebAssembly bindings for parsing, validation, graph, search, LinkML and AI-XF.
