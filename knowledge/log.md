# Directory Update Log

## 2026-12-30
* **Initialization**: Created the bundle.
* **Creation**: [Machine Ink](organizations/machine-ink.md) by pi-agent/claude-opus-5-5
* **Creation**: [Open Knowledge Format v0.2](specs/okf-v0-2.md) by pi-agent/claude-opus-5-5
* **Creation**: [Open Knowledge Format v0.3](specs/okf-v0-3.md) by pi-agent/claude-opus-5-5
* **Creation**: [AI-XF v0.6.2](specs/ai-xf-v0-6-2.md) by pi-agent/claude-opus-5-5
* **Creation**: [LinkML](specs/linkml.md) by pi-agent/claude-opus-5-5
* **Creation**: [SHACL](specs/shacl.md) by pi-agent/claude-opus-5-5
* **Creation**: [SPARQL 1.1](specs/sparql-1-1.md) by pi-agent/claude-opus-5-5
* **Creation**: [Model Context Protocol](specs/mcp.md) by pi-agent/claude-opus-5-5
* **Creation**: [SARIF 2.1.0](specs/sarif-2-1-0.md) by pi-agent/claude-opus-5-5
* **Creation**: [OCI Distribution Specification v1.1](specs/oci-distribution-v1-1.md) by pi-agent/claude-opus-5-5
* **Creation**: [OCI Image Format Specification v1.1](specs/oci-image-v1-1.md) by pi-agent/claude-opus-5-5
* **Creation**: [JSON-LD 1.1](specs/json-ld-1-1.md) by pi-agent/claude-opus-5-5
* **Creation**: [Cloudflare Containers](platforms/cloudflare-containers.md) by pi-agent/claude-opus-5-5
* **Creation**: [Cloudflare R2](platforms/cloudflare-r2.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-okf](components/akb-okf.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-aixf](components/akb-aixf.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-linkml](components/akb-linkml.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-rdf](components/akb-rdf.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-ontology](components/akb-ontology.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-memory](components/akb-memory.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-mcp](components/akb-mcp.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-wasm](components/akb-wasm.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-oci](components/akb-oci.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb-server](components/akb-server.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb](components/akb.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb command line](applications/akb-cli.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb MCP server](applications/akb-mcp-server.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb registry](applications/akb-registry.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb ontology viewer](applications/akb-ontology-viewer.md) by pi-agent/claude-opus-5-5
* **Creation**: [Upstream OKF reference bundles](datasets/upstream-reference-bundles.md) by pi-agent/claude-opus-5-5
* **Creation**: [okfcli test data](datasets/okfcli-testdata.md) by pi-agent/claude-opus-5-5
* **Creation**: [AI-XF examples and fixtures](datasets/aixf-fixtures.md) by pi-agent/claude-opus-5-5
* **Creation**: [Concept](concepts/concept.md) by pi-agent/claude-opus-5-5
* **Creation**: [Trust tier](concepts/trust-tier.md) by pi-agent/claude-opus-5-5
* **Creation**: [Attested Computation](concepts/attested-computation.md) by pi-agent/claude-opus-5-5
* **Creation**: [Typed link](concepts/typed-link.md) by pi-agent/claude-opus-5-5
* **Creation**: [Tombstone](concepts/tombstone.md) by pi-agent/claude-opus-5-5
* **Creation**: [Federation](concepts/federation.md) by pi-agent/claude-opus-5-5
* **Creation**: [OCI artifact](concepts/oci-artifact.md) by pi-agent/claude-opus-5-5
* **Creation**: [sha512 digest](concepts/sha512-digest.md) by pi-agent/claude-opus-5-5
* **Creation**: [Referrer](concepts/referrer.md) by pi-agent/claude-opus-5-5
* **Creation**: [JSON-LD context](concepts/jsonld-context.md) by pi-agent/claude-opus-5-5
* **Creation**: [Knowledge bundle](concepts/knowledge-bundle.md) by pi-agent/claude-opus-5-5
* **Creation**: [Only conformance failures are errors under OKF v0.3](decisions/v03-conformance-severities.md) by pi-agent/claude-opus-5-5
* **Creation**: [LinkML is the single source of the frontmatter model](decisions/linkml-single-source.md) by pi-agent/claude-opus-5-5
* **Creation**: [Memories are retired as tombstones, never deleted](decisions/memory-never-deletes.md) by pi-agent/claude-opus-5-5
* **Creation**: [MCP tool calls cannot record human actors](decisions/no-agent-human-verification.md) by pi-agent/claude-opus-5-5
* **Creation**: [Core crates do no I/O so they compile to WASM](decisions/wasm-core-no-io.md) by pi-agent/claude-opus-5-5
* **Creation**: [Bundles ship as OCI artifacts referenced by digest](decisions/bundles-ship-as-oci-artifacts.md) by pi-agent/claude-opus-5-5
* **Creation**: [akb bundle artifacts are addressed by sha512](decisions/sha512-for-akb-bundles.md) by pi-agent/claude-opus-5-5
* **Creation**: [Memory is layered by scope and safe for concurrent writers](decisions/scoped-memory-and-concurrent-writers.md) by pi-agent/claude-opus-5-5
* **Creation**: [Validate a bundle in CI](playbooks/validate-in-ci.md) by pi-agent/claude-opus-5-5
* **Creation**: [Connect agent memory to a harness](playbooks/connect-agent-memory.md) by pi-agent/claude-opus-5-5
* **Creation**: [Map concept types to an ontology](playbooks/map-types-to-ontology.md) by pi-agent/claude-opus-5-5
* **Creation**: [Publish a bundle to a registry](playbooks/publish-bundle-to-registry.md) by pi-agent/claude-opus-5-5
* **Creation**: [Federate bundles from a registry](playbooks/federate-bundles-from-a-registry.md) by pi-agent/claude-opus-5-5
* **Creation**: [Deploy akb-server to Cloudflare](playbooks/deploy-to-cloudflare.md) by pi-agent/claude-opus-5-5
* **Creation**: [Rebuild this knowledge bundle](playbooks/rebuild-this-bundle.md) by pi-agent/claude-opus-5-5
* **Creation**: [Run an attested computation](playbooks/run-attested-computation.md) by pi-agent/claude-opus-5-5
* **Creation**: [Concepts by type](computations/concepts-by-type.md) by pi-agent/claude-opus-5-5
