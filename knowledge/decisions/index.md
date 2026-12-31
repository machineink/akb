Directory: `decisions/`

# Design Decision

* [akb bundle artifacts are addressed by sha512](sha512-for-akb-bundles.md) - akb push uses sha512 digests for bundle layers, configs and manifests, and akb-server requires them for AI-XF bundles by default.
* [Bundles ship as OCI artifacts referenced by digest](bundles-ship-as-oci-artifacts.md) - akb distributes bundles through OCI registries and federations pin each bundle by manifest digest, not by tag.
* [Core crates do no I/O so they compile to WASM](wasm-core-no-io.md) - akb-okf, akb-aixf and akb-linkml keep filesystem access behind a feature and take the current time as a parameter.
* [LinkML is the single source of the frontmatter model](linkml-single-source.md) - JSON Schema, SHACL shapes, OWL, docs and the RDF projection are all generated from the LinkML schemas.
* [MCP tool calls cannot record human actors](no-agent-human-verification.md) - By default the MCP server rejects human: actors in tool calls, so an agent cannot mark its own work human-reviewed.
* [Memories are retired as tombstones, never deleted](memory-never-deletes.md) - akb memory forget marks a memory deprecated with a successor and logs it; no file is ever removed.
* [Memory is layered by scope and safe for concurrent writers](scoped-memory-and-concurrent-writers.md) - Agent memory is split into global, user, agent and session bundles; every writer follows a per-bundle lock protocol, and an optional per-user daemon serves MCP over a local socket.
* [Only conformance failures are errors under OKF v0.3](v03-conformance-severities.md) - Under v0.3 akb reports guidance departures as warnings; only unparseable frontmatter and reserved-file structure fail validation.
