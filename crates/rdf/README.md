# akb-rdf

RDF projection of OKF/AI-XF bundles with SPARQL and SHACL.

- Concepts, LinkML-driven frontmatter triples, derived trust/status/staleness, graph edges, typed links
- JSON-LD 1.1 output (whole projection, one concept, bundle summary) with an embedded `@context`
- SPARQL 1.1 via Oxigraph or Grafeo (`oxigraph` and `grafeo` features)
- SHACL Core validation via Grafeo, with results mapped back to concept IDs

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. Licensed under Apache-2.0.
