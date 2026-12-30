Directory: `specs/`

# Specification

* [AI-XF v0.6.2](ai-xf-v0-6-2.md) - AI eXchange Format: a strict superset of OKF v0.3 adding stable ids, typed links, contradictions, federation and a canonical form.
* [JSON-LD 1.1](json-ld-1-1.md) - The W3C JSON-based serialisation of Linked Data, used for concept and bundle documents and the generated @context.
* [LinkML](linkml.md) - The Linked Data Modeling Language, used for the OKF and AI-XF frontmatter schemas.
* [Model Context Protocol](mcp.md) - The protocol agents use to call tools; akb mcp serves OKF, memory, RDF and ontology tools over stdio.
* [OCI Distribution Specification v1.1](oci-distribution-v1-1.md) - The HTTP API for pushing and pulling content-addressed artifacts to and from registries.
* [OCI Image Format Specification v1.1](oci-image-v1-1.md) - Manifests, descriptors and media types; v1.1 adds artifactType for non-image artifacts.
* [Open Knowledge Format v0.2](okf-v0-2.md) - The previous OKF revision, implemented by the okfcli Go reference CLI.
* [Open Knowledge Format v0.3](okf-v0-3.md) - The current OKF revision: markdown concepts with YAML frontmatter, provenance, trust, lifecycle and attested computations.
* [SARIF 2.1.0](sarif-2-1-0.md) - The OASIS Static Analysis Results Interchange Format, emitted by akb validate --format sarif.
* [SHACL](shacl.md) - The W3C Shapes Constraint Language, used to validate a bundle's RDF projection.
* [SPARQL 1.1](sparql-1-1.md) - The W3C query language for RDF, used by akb sparql over Oxigraph or Grafeo.
