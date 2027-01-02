#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Build the akb knowledge bundle (knowledge/) with the akb CLI only.
#
# The bundle describes this project: the specifications it implements, its
# crates and applications, test data, glossary terms, design decisions,
# playbooks and one attested computation. Every concept type is mapped to a
# class in a registered ontology, so ontology coverage is 100%, and the
# bundle targets AI-XF conformance Level 3.
#
# AKB_NOW pins generated.at, so rebuilding gives byte-identical files.
set -euo pipefail
cd "$(dirname "$0")/.."

AKB=${AKB:-target/release/akb}
K=${K:-knowledge}
export AKB_NOW=${AKB_NOW:-2026-12-30T00:00:00Z}
export AKB_ACTOR=${AKB_ACTOR:-pi-agent/claude-opus-5-5}
REPO=https://github.com/machineink/akb

[ -x "$AKB" ] || cargo build --release -q -p akb
if [ -e "$K" ]; then
  echo "$K exists; remove it to rebuild" >&2
  exit 1
fi

q() { "$AKB" "$@" > /dev/null; }
new() { q new "$K" "$@"; }

# --- bundle -----------------------------------------------------------------
q init "$K" \
  --title "akb knowledge base" \
  --description "What akb is and how it is built: the specifications it implements, its crates and applications, test data, terms, design decisions and playbooks. Use it to learn or change akb." \
  --license Apache-2.0 \
  --dir organizations --dir specs --dir components --dir applications --dir datasets \
  --dir concepts --dir decisions --dir playbooks --dir computations --dir platforms \
  --log --aixf akb --bundle-version 0.2.0

# --- organizations ----------------------------------------------------------
new organizations/machine-ink.md --type Organization --title "Machine Ink" \
  --description "The organization that maintains akb." --tag org \
  --resource https://machineink.dev \
  --body "# Overview

Machine Ink maintains [akb](https://github.com/machineink/akb), the agentic knowledge base.

- Website: https://machineink.dev
- Contact: hello@machineink.dev"

# --- specifications ---------------------------------------------------------
new specs/okf-v0-2.md --type Specification --title "Open Knowledge Format v0.2" \
  --description "The previous OKF revision, implemented by the okfcli Go reference CLI." \
  --tag okf --tag spec --resource https://github.com/GoogleCloudPlatform/knowledge-catalog/blob/main/okf/SPEC.md \
  --source https://github.com/okfcli/okf \
  --body "# Summary

OKF v0.2 introduced the provenance (\`sources\`), trust (\`generated\`, \`verified\`), lifecycle
(\`status\`, \`stale_after\`) and Attested Computation families.

akb still reads v0.2 bundles: with \`okf_version: \"0.2\"\` (or \`--okf-version 0.2\`) it applies the
okfcli severities and the root-relative path fallback."

new specs/okf-v0-3.md --type Specification --title "Open Knowledge Format v0.3" \
  --description "The current OKF revision: markdown concepts with YAML frontmatter, provenance, trust, lifecycle and attested computations." \
  --tag okf --tag spec --resource https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md \
  --source "$REPO/blob/main/docs/OKF-SPEC-v0.3.md" \
  --link derived-from:okf-v0-2 \
  --body "# Summary

A bundle is a directory of markdown files. A \`.md\` file with frontmatter and a non-empty \`type\`
is a concept; \`index.md\` and \`log.md\` are reserved; other files are assets.

# What changed from v0.2

- Trust tiers count only verifications at or after \`generated.at\`.
- Paths without a leading \`/\` resolve from the file's own directory.
- A \`.md\` file without \`type\` is skipped, not rejected.
- A scalar \`tags\` value is one tag, never split at commas.
- New: \`superseded_by\`, bundle metadata in the root \`index.md\`, \`x-\` extension keys."

new specs/ai-xf-v0-6-2.md --type Specification --title "AI-XF v0.6.2" \
  --description "AI eXchange Format: a strict superset of OKF v0.3 adding stable ids, typed links, contradictions, federation and a canonical form." \
  --tag ai-xf --tag spec --resource https://github.com/DavidROliverBA/ai-xf-format/blob/main/SPEC.md \
  --source "$REPO/blob/main/docs/AI-XF-SPEC-v0.6.2.md" \
  --link depends-on:okf-v0-3 \
  --body "# Summary

Every AI-XF bundle is a valid OKF bundle. AI-XF adds:

- a stable \`id\` per concept and \`aliases\`;
- typed \`links\` (\`depends-on\`, \`supports\`, \`contradicts\`, …) mirrored by body links;
- a contradiction lifecycle, tombstones and successor redirects;
- federation with namespaces and qualified references;
- a canonical serialisation with a \`sha256:\` content hash;
- conformance levels 0–3."

new specs/linkml.md --type Specification --title "LinkML" \
  --description "The Linked Data Modeling Language, used for the OKF and AI-XF frontmatter schemas." \
  --tag linkml --tag spec --resource https://linkml.io/linkml-model/latest/docs/ \
  --body "# Use in akb

\`crates/linkml/schemas/okf.linkml.yaml\` and \`crates/linkml/schemas/aixf.linkml.yaml\` are the single source of the
frontmatter model. JSON Schema, SHACL shapes, OWL, Markdown docs and the RDF projection are
generated from them."

new specs/shacl.md --type Specification --title "SHACL" \
  --description "The W3C Shapes Constraint Language, used to validate a bundle's RDF projection." \
  --tag rdf --tag spec --resource https://www.w3.org/TR/shacl/ \
  --body "# Use in akb

\`akb shacl\` and \`akb validate --shacl\` load the projection and the shapes generated from LinkML
into Grafeo, which implements SHACL Core. Results map back to concept IDs."

new specs/sparql-1-1.md --type Specification --title "SPARQL 1.1" \
  --description "The W3C query language for RDF, used by akb sparql over Oxigraph or Grafeo." \
  --tag rdf --tag spec --resource https://www.w3.org/TR/sparql11-query/ \
  --body "# Use in akb

\`akb sparql <bundle> <query> [--engine oxigraph|grafeo]\` runs SELECT, ASK, CONSTRUCT and DESCRIBE
queries. Common prefixes and the prefixes of registered ontologies are declared automatically."

new specs/mcp.md --type Specification --title "Model Context Protocol" \
  --description "The protocol agents use to call tools; akb mcp serves OKF, memory, RDF and ontology tools over stdio." \
  --tag mcp --tag spec --resource https://modelcontextprotocol.io/specification \
  --body "# Use in akb

The server is built on the official Rust SDK (\`rmcp\`). Every item carries \`namespace\`, \`id\`
and \`ref\` as AI-XF §9.8 recommends."

new specs/sarif-2-1-0.md --type Specification --title "SARIF 2.1.0" \
  --description "The OASIS Static Analysis Results Interchange Format, emitted by akb validate --format sarif." \
  --tag ci --tag spec --resource https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html \
  --body "# Use in akb

Findings become SARIF results with rule IDs, levels and line regions, so GitHub code scanning
shows them as pull-request annotations."

new specs/oci-distribution-v1-1.md --type Specification --title "OCI Distribution Specification v1.1" \
  --description "The HTTP API for pushing and pulling content-addressed artifacts to and from registries." \
  --tag oci --tag spec --resource https://github.com/opencontainers/distribution-spec/blob/v1.1.1/spec.md \
  --body "# Use in akb

akb-server implements every endpoint (end-1 to end-13) including the referrers API, and passes the
official conformance suite (pull, push, content discovery, content management). \`akb push\` and
\`akb pull\` speak it to any registry."

new specs/oci-image-v1-1.md --type Specification --title "OCI Image Format Specification v1.1" \
  --description "Manifests, descriptors and media types; v1.1 adds artifactType for non-image artifacts." \
  --tag oci --tag spec --resource https://github.com/opencontainers/image-spec/blob/v1.1.1/manifest.md \
  --body "# Use in akb

A bundle is an artifact manifest with \`artifactType: application/vnd.ai-xf.bundle.v1\`, the empty
config descriptor and one \`application/vnd.ai-xf.bundle.layer.v1+tar+gzip\` layer."

new specs/json-ld-1-1.md --type Specification --title "JSON-LD 1.1" \
  --description "The W3C JSON-based serialisation of Linked Data, used for concept and bundle documents and the generated @context." \
  --tag rdf --tag spec --resource https://www.w3.org/TR/json-ld11/ \
  --body "# Use in akb

The \`@context\` is generated from the LinkML schemas with class-scoped terms. \`akb show --format
jsonld\`, \`akb rdf export --format jsonld\` and akb-server's \`application/ld+json\` responses use
it, and the output parses to the same triples as the Turtle projection."

new platforms/cloudflare-containers.md --type Platform --title "Cloudflare Containers" \
  --description "Cloudflare's container runtime, driven by a Durable Object from a Worker; akb-server's deployment target." \
  --tag cloudflare --tag deployment --resource https://developers.cloudflare.com/containers/ \
  --body "# Use in akb

A routing Worker forwards every request to one named Durable Object, which starts the akb-server
image (linux/amd64) with configuration passed as environment variables. Disk is ephemeral, so all
registry state lives in R2."

new platforms/cloudflare-r2.md --type Platform --title "Cloudflare R2" \
  --description "S3-compatible object storage without egress fees; akb-server's storage backend on Cloudflare (r2://bucket)." \
  --tag cloudflare --tag storage --resource https://developers.cloudflare.com/r2/ \
  --body "# Use in akb

\`akb-server --storage r2://<bucket>[/<prefix>]\` stores blobs, manifests, tags, referrers and
upload sessions through the S3 API (equal-size multipart parts). The same backend runs against any
S3-compatible service and passes the OCI conformance suite against an emulator."

# --- components (crates) ----------------------------------------------------
new components/akb-okf.md --type "Software Component" --title "akb-okf" \
  --description "Core OKF crate: YAML 1.2 reader, bundle discovery, link resolution, trust and freshness, validation rules, graph, search and index generation." \
  --tag crate --tag wasm --resource "$REPO/tree/main/crates/okf" \
  --link derived-from:okf-v0-3 --link derived-from:okf-v0-2 --link derived-from:sarif-2-1-0 \
  --body "# Responsibilities

- YAML 1.2 core schema with duplicate-key detection and an alias-expansion cap.
- Concept discovery (OKF §3.2), reserved files, assets, symlink handling.
- Link and path resolution (§6), trust tiers (§5.3), freshness (§5.5).
- Stable rule IDs with per-spec-version severities; SARIF output.
- Minimal-diff frontmatter editing and safe, atomic writes.

Compiles for \`wasm32-unknown-unknown\` without the \`fs\` feature."

new components/akb-aixf.md --type "Software Component" --title "akb-aixf" \
  --description "AI-XF crate: ids, typed links, contradictions, lifecycle, federation resolution, canonical form and conformance levels." \
  --tag crate --tag wasm --resource "$REPO/tree/main/crates/aixf" \
  --link depends-on:akb-okf --link derived-from:ai-xf-v0-6-2 \
  --body "# Responsibilities

Implements AI-XF v0.6.2 on top of the OKF core. The canonical form matches the Python reference
byte for byte on 115 vectors, and federation resolution matches all 29 E15 cases."

new components/akb-linkml.md --type "Software Component" --title "akb-linkml" \
  --description "LinkML crate: OKF and AI-XF schemas, schema views, instance validation and JSON Schema, SHACL, OWL and Markdown generators." \
  --tag crate --tag wasm --resource "$REPO/tree/main/crates/linkml" \
  --link depends-on:akb-okf --link derived-from:linkml \
  --body "# Responsibilities

Loads a subset of the LinkML metamodel, merges imports, computes induced slots, validates
frontmatter and projects it to RDF consistently with the generated SHACL shapes."

new components/akb-rdf.md --type "Software Component" --title "akb-rdf" \
  --description "RDF crate: projects bundles to RDF and runs SPARQL (Oxigraph, Grafeo) and SHACL (Grafeo)." \
  --tag crate --tag rdf --resource "$REPO/tree/main/crates/rdf" \
  --link depends-on:akb-okf --link depends-on:akb-linkml --link derived-from:sparql-1-1 --link derived-from:shacl \
  --body "# Responsibilities

Concept IRIs, LinkML-driven frontmatter triples, derived facts (trust tier, status, staleness),
graph edges under \`okf:linksTo\` and typed links under \`aixfrel:\`."

new components/akb-ontology.md --type "Software Component" --title "akb-ontology" \
  --description "Ontology crate: registry, built-in vocabularies, type mapping, coverage checks, suggestions, SKOS/OWL export and diffs." \
  --tag crate --tag ontology --resource "$REPO/tree/main/crates/ontology" \
  --link depends-on:akb-rdf --link depends-on:akb-linkml \
  --body "# Responsibilities

State lives in \`.okf/ontology.yaml\` and \`.okf/ontologies/\`.

# Built-in ontologies

\`akb ontology builtins\` lists 35, importable by name without a network:

- curated by akb: SKOS, DCTERMS, DCAT, PROV and a schema.org subset; OKF and AI-XF are generated
  from LinkML;
- security: SEPSES CWE, CAPEC, CVE, CVSS and ATT&CK (\`cwe\`, \`capec\`, \`cve\`, \`cvss\`,
  \`attack\`), UCO (\`uco\`), CASE (\`case\`), STIX 2.1 as OWL (\`stix\`, from STONES) and
  MITRE D3FEND (\`d3fend\`);
- IT service management: OSLC Core, Change, Quality, Requirements, Configuration, Architecture and
  Automation (\`oslc\`, \`oslc_cm\`, \`oslc_qm\`, \`oslc_rm\`, \`oslc_config\`, \`oslc_am\`,
  \`oslc_auto\`) and ITSMO (\`itsmo\`);
- software and cross-cutting: DOAP, ADMS, the Software Ontology (\`swo\`), SPDX 3.0.1 (\`spdx\`),
  OWL-Time, SOSA, ORG, FOAF, vCard, ODRL and DQV.

The third-party ones are vendored unmodified apart from a provenance header (and RDF/XML to
Turtle or module merges) by \`docs/ontologies/vendor.sh\`; \`docs/ontologies/ANALYSIS.md\` records
the selection, the ontologies left to import from a downloaded file (SPDX 3.1-RC1, gist, …) and
the gaps. D3FEND and SWO, above the ~1 MB guideline, are embedded gzip-compressed. No open ontology
defines an ITIL Incident or Problem.

# Suggestions

\`akb ontology suggest\` ranks classes by token similarity. For types the built-ins name
differently, a curated synonym table ranks a class first: Vulnerability → \`cve:CVE\`, Weakness →
\`cwe:CWE\`, AttackPattern → \`capec:CAPEC\`, Service → \`itsmo:ITService\`, Release →
\`doap:Version\`."

new components/akb-memory.md --type "Software Component" --title "akb-memory" \
  --description "Agent memory crate: remember, recall, verify, link, contradict, resolve and forget memories stored as OKF concepts." \
  --tag crate --tag memory --resource "$REPO/tree/main/crates/memory" \
  --link depends-on:akb-okf \
  --body "# Responsibilities

Memories carry provenance and typed links, conflicts stay open until resolved, and forgetting
writes a tombstone. Harness snippets wire it into Claude Code, Codex, Cursor, Gemini CLI and pi."

new components/akb-mcp.md --type "Software Component" --title "akb-mcp" \
  --description "MCP crate: a transport-agnostic tool registry and an rmcp stdio adapter." \
  --tag crate --tag mcp --resource "$REPO/tree/main/crates/mcp" \
  --link depends-on:akb-okf --link depends-on:akb-aixf --link depends-on:akb-linkml \
  --link depends-on:akb-rdf --link depends-on:akb-ontology --link depends-on:akb-memory --link derived-from:mcp \
  --body "# Responsibilities

34 tools across OKF, LinkML, AI-XF, RDF, ontology and memory, confined to the configured
bundles by default."

new components/akb-wasm.md --type "Software Component" --title "akb-wasm" \
  --description "WebAssembly bindings for parsing, validation, graph, search, LinkML and AI-XF." \
  --tag crate --tag wasm --resource "$REPO/tree/main/crates/wasm" \
  --link depends-on:akb-okf --link depends-on:akb-aixf --link depends-on:akb-linkml \
  --body "# Responsibilities

Bundles are passed in as \`{path: text}\` objects; the current time comes from \`Date.now()\`.
\`scripts/wasm-test.sh\` builds the package and runs a Node smoke test."

new components/akb-oci.md --type "Software Component" --title "akb-oci" \
  --description "OCI artifacts for bundles: deterministic tar+gzip layers, manifests with pinned annotations, references including ai-xf://namespace, an async registry client and a pull cache." \
  --tag crate --tag oci --resource "$REPO/tree/main/crates/oci" \
  --link depends-on:akb-okf --link derived-from:oci-distribution-v1-1 --link derived-from:oci-image-v1-1 --link derived-from:ai-xf-v0-6-2 \
  --body "# Responsibilities

- Pack a bundle as one tar+gzip layer with sorted entries, mtime 0 and uid/gid 0, so the layer
  digest depends only on content (AI-XF Appendix C).
- Build the manifest: \`artifactType: application/vnd.ai-xf.bundle.v1\`, layer
  \`application/vnd.ai-xf.bundle.layer.v1+tar+gzip\`, empty config, and
  \`org.opencontainers.image.created\` pinned to the bundle's \`generated\` so re-pushing
  identical content gives the same manifest digest.
- Parse \`registry/repo:tag@digest\` and federation-style \`ai-xf://namespace:tag\` references.
- Push and pull with Basic or Bearer auth, verify every digest, unpack safely.
- sha512 digests by default for bundles; attach and discover referrers, with the referrers-tag
  fallback; build and verify akb validation reports."

new components/akb-server.md --type "Software Component" --title "akb-server" \
  --description "The akb-server binary (bins/akb-server): an OCI Distribution v1.1 registry that also serves the bundles it holds as an AI-XF federation." \
  --tag binary --tag oci --tag federation --resource "$REPO/tree/main/bins/akb-server" \
  --link depends-on:akb-oci --link depends-on:akb-aixf --link depends-on:akb-okf \
  --link derived-from:oci-distribution-v1-1 --link derived-from:ai-xf-v0-6-2 \
  --body "# Responsibilities

- Every OCI Distribution v1.1 endpoint: blobs, chunked and monolithic uploads, cross-repo mount,
  manifests by tag or digest, tag pagination, the referrers API and the catalog. It passes the
  official distribution-spec conformance suite.
- On push of an AI-XF bundle: verify, stream the layer to disk (capped by
  \`--max-bundle-size\`), unpack, index, check the namespace matches the repository, and apply
  the conformance-level policy. A namespace held from one repository is only taken over from
  another by a pusher who may push to the holder or to \`<prefix>/<namespace>\`.
- The held version of a namespace is its newest push, not its highest version. Deleting it
  falls back to the best remaining tagged bundle of the namespace in that repository.
- Federation API under \`/akb/v1/\`: the federation manifest, §9.2 resolution,
  \`ai-xf://namespace/id\` concepts with provenance, backlinks and successor chains, and
  federated search; per bundle, the typed link graph, the ontology view (mappings, coverage,
  OWL and SKOS trees), its tagged versions and their validation reports.
- Storage on the filesystem, in memory, or S3-compatible object storage including Cloudflare R2;
  mark-and-sweep GC with a grace period, which also removes unpacked bundles no repository
  holds; upload-session expiry.
- Scoped push and pull tokens (file or inline JSON), the sha512 policy for bundles,
  validation-report referrers on push, JSON-LD responses and schema endpoints.
- tokio and axum; tracing with JSON logs, OpenTelemetry OTLP traces, Prometheus metrics at
  \`/metrics\`, health probes and graceful shutdown."

new components/akb.md --type "Software Component" --title "akb" \
  --description "The akb binary (bins/akb): the agentic-first CLI for bundles, AI-XF, LinkML, RDF, ontologies, memory, MCP and OCI push/pull." \
  --tag binary --tag cli --resource "$REPO/tree/main/bins/akb" \
  --link depends-on:akb-okf --link depends-on:akb-aixf --link depends-on:akb-linkml \
  --link depends-on:akb-rdf --link depends-on:akb-ontology --link depends-on:akb-memory --link depends-on:akb-mcp \
  --link depends-on:akb-oci \
  --body "# Responsibilities

Command definitions (clap), JSON envelopes and exit codes, and \`akb schema\`, which is generated
from the command definitions."

# --- applications -----------------------------------------------------------
new applications/akb-cli.md --type Application --title "akb command line" \
  --description "The agentic-first akb CLI: JSON on stdout, error envelopes, stable exit codes and machine-readable self-description." \
  --tag cli --resource "$REPO" \
  --link part-of:akb --link derived-from:okf-v0-2 \
  --body "# Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | validation error or promoted warning |
| 2 | filesystem or I/O error |
| 3 | internal error |
| 4 | usage error |
| 5 | conflict: the target changed since it was read (if_match) |
| 6 | busy: another writer holds the bundle lock |
| 7 | auth: a registry or akb-server refused the credentials or the operation |

# Discovery

\`akb schema\` lists every command, flag, argument, output format and file side effect;
\`akb schema rules\` lists every rule ID with its severities."

new applications/akb-mcp-server.md --type Application --title "akb MCP server" \
  --description "akb mcp: serves OKF, memory, LinkML, AI-XF, SPARQL/SHACL and ontology tools to agents over stdio." \
  --tag mcp \
  --link part-of:akb-mcp --link derived-from:mcp \
  --body "# Safety defaults

- Tool arguments are confined to \`--bundle\`, \`--memory\` and the memory layers (even before
  they exist) unless \`--unrestricted\`; a server with no root refuses every path.
- Tool calls cannot record \`human:\` actors unless \`--allow-human-actor\`, including in the
  frontmatter that \`okf_write_concept\` writes.
- \`okf_write_concept\` refuses memory layers; memories are written with the \`memory_*\` tools,
  which apply each layer's rules.
- Arguments must match each tool's input schema; unknown or mistyped arguments are refused.
- The clock is the server's (\`--now\`/\`AKB_NOW\` pins it), never a tool argument.
- \`--read-only\` hides every tool that writes."

new applications/akb-registry.md --type Application --title "akb registry" \
  --description "A running akb-server: push and pull bundles with any OCI client, and query them as one AI-XF federation." \
  --tag oci --tag federation \
  --link part-of:akb-server --link derived-from:oci-distribution-v1-1 --link depends-on:cloudflare-r2 \
  --body "# Endpoints

| Route | Purpose |
|---|---|
| \`/v2/...\` | OCI Distribution v1.1 (oras, akb push/pull, any OCI client) |
| \`/akb/v1/federation\` | federation.ai-xf.yaml of held bundles: \`source: oci\`, \`ref\`, \`digest\` |
| \`/akb/v1/resolve?from=&ref=\` | resolution in the exact AI-XF §9.2 order, with warnings |
| \`/akb/v1/concepts/<namespace>/<id>\` | the \`ai-xf://namespace/id\` concept with its OCI provenance |
| \`/akb/v1/bundles/<namespace>/{graph,ontology,versions}\` | a held bundle's typed link graph, ontology view and tagged versions |
| \`/akb/v1/search?q=\` | BM25 across bundles; hits carry namespace, id and ref |
| \`/metrics\`, \`/healthz\`, \`/readyz\` | operations |

# Policy

Pushes to \`kb/<namespace>\` must declare that namespace in their manifest; \`--require-level\` and
\`--reject-invalid\` gate pushes on AI-XF conformance and validation; \`--token\` protects writes."

new applications/akb-ontology-viewer.md --type Application --title "akb ontology viewer" \
  --description "A read-only web frontend to an akb registry: federation, bundles and versions, concepts, the link graph, ontology mappings and class trees, search and validation reports." \
  --tag ontology --tag wasm --resource "$REPO/tree/main/apps/ontology-viewer" \
  --link depends-on:akb-registry --link depends-on:akb-wasm --link depends-on:cloudflare-containers \
  --body "# Pieces

- A Bun server (\`apps/ontology-viewer/src/server.ts\`) serves the React app and proxies the
  registry read-only: \`/api/*\` to \`/akb/v1/*\` and \`/oci/<repository>/blobs/<digest>\` to
  \`/v2\`. It follows the registry's Bearer challenge with \`AKB_REGISTRY_TOKEN\`, so the token never
  reaches the browser, and sends a strict Content-Security-Policy.
- The registry precomputes what every reader needs: \`/akb/v1/bundles/<namespace>/{graph,ontology,versions}\`,
  validation reports, and backlinks and successor chains on concepts.
- akb-wasm computes what depends on the reader's focus: \`Bundle.fromLayer\` reads the bundle
  layer in the browser, \`neighborhood(id, depth)\` draws the link graph around a concept and
  \`typeHierarchy()\` lists each type's class.

# Checks and deployment

\`bun run e2e\` drives every view in Chromium against a real akb-server, open and \`--private\`.
The image is \`apps/ontology-viewer/Dockerfile\`; \`deploy/cloudflare-viewer\` runs it as a
Cloudflare Container next to the registry, and \`scripts/viewer-smoke.sh\` checks a deployment."

# --- datasets ---------------------------------------------------------------
new datasets/upstream-reference-bundles.md --type Dataset --title "Upstream OKF reference bundles" \
  --description "The four reference bundles from the OKF project (acme_retail, crypto_bitcoin, ga4, stackoverflow), vendored under testdata/upstream." \
  --tag testdata --tag okf --resource "$REPO/tree/main/testdata/upstream" \
  --source https://github.com/open-knowledge-format/open-knowledge-format/tree/main/bundles \
  --link references:okf-v0-3 \
  --body "# Use

Every bundle validates with zero errors and conforms to the generated SHACL shapes. Licensed
Apache-2.0."

new datasets/okfcli-testdata.md --type Dataset --title "okfcli test data" \
  --description "The valid test bundle from the okfcli Go reference CLI, vendored under testdata/okfcli-valid." \
  --tag testdata --tag okf --resource "$REPO/tree/main/testdata/okfcli-valid" \
  --source https://github.com/okfcli/okf/tree/main/testdata \
  --link references:okf-v0-2 \
  --body "# Use

Checks parity with the okfcli reference. Licensed Apache-2.0."

new datasets/aixf-fixtures.md --type Dataset --title "AI-XF examples and fixtures" \
  --description "The AI-XF worked example (Level 3) and federation fixtures, vendored under testdata/aixf-examples and testdata/aixf-federation." \
  --tag testdata --tag ai-xf --resource "$REPO/tree/main/testdata/aixf-examples" \
  --source https://github.com/DavidROliverBA/ai-xf-format \
  --link references:ai-xf-v0-6-2 \
  --body "# Use

Conformance-level, federation-resolution and canonical-form tests. Licensed MIT."

# --- glossary ---------------------------------------------------------------
new concepts/concept.md --type Term --title "Concept" \
  --description "One unit of knowledge in a bundle: a markdown file whose frontmatter has a non-empty type." \
  --tag glossary --link describes:okf-v0-3 \
  --body "# Definition

A concept's ID is its path without \`.md\`. In AI-XF it also has a stable \`id\` that survives
moves."

new concepts/trust-tier.md --type Term --title "Trust tier" \
  --description "A derived level — unverified, machine-confirmed or human-reviewed — computed from current verification events." \
  --tag glossary --tag trust --link describes:okf-v0-3 \
  --body "# Definition

A verification is current when its \`at\` is at or after \`generated.at\`. Only a \`human:<id>\`
actor gives human-reviewed, so any later edit drops the tier until a person re-verifies."

new concepts/attested-computation.md --type Term --title "Attested Computation" \
  --description "A concept carrying a sanctioned way to compute a value, so a consumer can confirm a value was produced by running it." \
  --tag glossary --link describes:okf-v0-3 \
  --body "# Definition

The contract is \`runtime\`, \`parameters\`, the computation (inline fenced block or a file),
\`executor\` and \`attester\`. Without a runtime and an attester nothing can be shown as attested."

new concepts/typed-link.md --type Term --title "Typed link" \
  --description "An AI-XF links entry with a rel and a target, mirrored by a plain markdown body link." \
  --tag glossary --tag ai-xf --link describes:ai-xf-v0-6-2 \
  --body "# Definition

Core rels have defined inverses (\`depends-on\`/\`depended-on-by\`, \`supports\`/\`supported-by\`, …);
consumers synthesize inverse edges. Unknown rels read as \`relates-to\`."

new concepts/tombstone.md --type Term --title "Tombstone" \
  --description "A retired concept kept as status deprecated with a pointer to its successor, instead of being deleted." \
  --tag glossary --tag lifecycle --link describes:ai-xf-v0-6-2 \
  --body "# Definition

A tombstone keeps links and stored references resolving, and records how the concept was
replaced: \`superseded-by\` or \`merged-into\`."

new concepts/federation.md --type Term --title "Federation" \
  --description "Several AI-XF bundles consumed together, each with a namespace, resolving references in one defined order." \
  --tag glossary --tag ai-xf --link describes:ai-xf-v0-6-2 \
  --body "# Definition

An unqualified id resolves in the containing bundle first; resolving it in another bundle always
warns. \`namespace/id\` and \`ai-xf://namespace/id\` name a bundle explicitly."

new concepts/oci-artifact.md --type Term --title "OCI artifact" \
  --description "Content distributed through an OCI registry and addressed by the digest of its manifest." \
  --tag glossary --tag oci --link describes:oci-image-v1-1 --link relates-to:federation \
  --body "# Definition

A tag can be moved; a digest cannot. A federation records each bundle's \`ref\` and manifest
\`digest\`, so a consumer gets exactly the content the federation names (AI-XF §9.5)."

new concepts/sha512-digest.md --type Term --title "sha512 digest" \
  --description "The content address akb uses for bundle artifacts: sha512 over the exact bytes of a bundle layer or manifest." \
  --tag glossary --tag oci --link describes:oci-image-v1-1 --link relates-to:oci-artifact \
  --body "# Definition

Written \`sha512:<128 hex>\`. akb push addresses a bundle's layer and manifest with it (the config
stays the OCI empty descriptor, whose digest is sha256), akb-server requires it for the manifest and
layer of AI-XF bundles by default, and federation manifests pin bundles by it. Distinct from
the AI-XF canonical content hash (\`sha256:\`), which identifies one concept's canonical text."

new concepts/referrer.md --type Term --title "Referrer" \
  --description "An OCI artifact whose subject field names another manifest, such as a validation report, signature or SBOM about a bundle." \
  --tag glossary --tag oci --link describes:oci-distribution-v1-1 --link relates-to:oci-artifact \
  --body "# Definition

Registries list referrers through \`GET /v2/<name>/referrers/<digest>\`; registries without that API
use an index tag named after the subject digest. akb attaches validation reports
(\`application/vnd.akb.validation-report.v1+json\`) as referrers, and consumers can require them."

new concepts/jsonld-context.md --type Term --title "JSON-LD context" \
  --description "The @context that maps frontmatter keys to the OKF, AI-XF and extension IRIs, generated from the LinkML schemas." \
  --tag glossary --tag rdf --link describes:json-ld-1-1 --link derived-from:linkml \
  --body "# Definition

Served at \`/akb/v1/schemas/okf.jsonld\` and \`/akb/v1/schemas/aixf.jsonld\`, and printed by
\`akb linkml schema --format jsonld-context\`. Terms are scoped to each class; unknown keys fall back
to the \`okfx:\` extension namespace."

new concepts/knowledge-bundle.md --type Term --title "Knowledge bundle" \
  --description "A self-contained directory of OKF concepts, reserved files and assets: the unit of distribution." \
  --tag glossary --link describes:okf-v0-3 --link relates-to:concept \
  --body "# Definition

A bundle-root \`index.md\` may declare \`okf_version\`, \`title\`, \`description\` and \`license\`.
This bundle also records its release version as \`x-akb-version\`."

# --- design decisions -------------------------------------------------------
new decisions/v03-conformance-severities.md --type "Design Decision" \
  --title "Only conformance failures are errors under OKF v0.3" \
  --description "Under v0.3 akb reports guidance departures as warnings; only unparseable frontmatter and reserved-file structure fail validation." \
  --tag decision --tag validation \
  --link derived-from:okf-v0-3 --link relates-to:akb-okf \
  --body "# Decision

Rule severities depend on the spec generation the bundle declares. Under v0.2 the okfcli
severities apply; under v0.3 only conformance failures (§11.1) are errors.

# Why

OKF v0.3 §11.2 says consumers keep values outside a vocabulary and that the bundle stays
conformant. \`--promote <rule-id>\` turns any warning into a CI failure when a team wants one."

new decisions/linkml-single-source.md --type "Design Decision" \
  --title "LinkML is the single source of the frontmatter model" \
  --description "JSON Schema, SHACL shapes, OWL, docs and the RDF projection are all generated from the LinkML schemas." \
  --tag decision --tag linkml \
  --link relates-to:akb-linkml --link supports:linkml \
  --body "# Decision

Hand-written shapes and projections drift. Generating both from one schema keeps SHACL results
consistent with the projected data; every upstream bundle conforms."

new decisions/memory-never-deletes.md --type "Design Decision" \
  --title "Memories are retired as tombstones, never deleted" \
  --description "akb memory forget marks a memory deprecated with a successor and logs it; no file is ever removed." \
  --tag decision --tag memory \
  --link relates-to:akb-memory --link supports:tombstone \
  --body "# Decision

Deleting a memory makes it indistinguishable from one never written, and links to it look like
unwritten knowledge. A tombstone says what replaced it (AI-XF §6.6)."

new decisions/no-agent-human-verification.md --type "Design Decision" \
  --title "MCP tool calls cannot record human actors" \
  --description "By default the MCP server rejects human: actors in tool calls, so an agent cannot mark its own work human-reviewed." \
  --tag decision --tag trust \
  --link relates-to:akb-mcp-server --link supports:trust-tier \
  --body "# Decision

Only a person should produce a \`human:\` verification. People verify with
\`akb memory verify --by human:<id>\`; servers that need otherwise start with \`--allow-human-actor\`."

new decisions/wasm-core-no-io.md --type "Design Decision" \
  --title "Core crates do no I/O so they compile to WASM" \
  --description "akb-okf, akb-aixf and akb-linkml keep filesystem access behind a feature and take the current time as a parameter." \
  --tag decision --tag wasm \
  --link relates-to:akb-okf --link relates-to:akb-wasm \
  --body "# Decision

\`std::time::SystemTime::now\` panics on \`wasm32-unknown-unknown\`, so every API takes an
\`Instant\`. Bundles can be built from in-memory files with \`Bundle::from_files\`."

new decisions/bundles-ship-as-oci-artifacts.md --type "Design Decision" \
  --title "Bundles ship as OCI artifacts referenced by digest" \
  --description "akb distributes bundles through OCI registries and federations pin each bundle by manifest digest, not by tag." \
  --tag decision --tag oci --tag federation \
  --link relates-to:akb-server --link supports:oci-artifact --link derived-from:ai-xf-v0-6-2 \
  --body "# Decision

OCI registries are everywhere, already handle auth, mirroring and signing, and store content by
digest. AI-XF experiment E6 showed a tampered re-push to the same tag fails verification while
the original stays retrievable by digest. So akb-server is a standard registry first, and the
federation manifest it serves names each bundle by \`ref\` and \`digest\` (§9.5).

# Consequences

- Any OCI client (oras, crane, regctl) can push and pull bundles.
- \`akb federation pull\` verifies digests and works offline afterwards."

new decisions/sha512-for-akb-bundles.md --type "Design Decision" \
  --title "akb bundle artifacts are addressed by sha512" \
  --description "akb push uses sha512 digests for bundle layers and manifests, and akb-server requires them for AI-XF bundles by default." \
  --tag decision --tag oci \
  --link relates-to:akb-oci --link relates-to:akb-server --link supports:sha512-digest \
  --body "# Decision

Bundles are long-lived knowledge pinned by digest in federation manifests, so akb uses the
stronger digest for them: the bundle layer and the manifest. The config is the OCI empty
descriptor, which the image spec defines with a sha256 digest, so it keeps that digest. The policy
applies only to AI-XF bundle artifacts (\`--bundle-digest sha512\` checks the manifest and layer
digests); other OCI artifacts keep sha256, so akb-server stays an ordinary,
fully conformant registry. \`akb push --digest-algorithm sha256\` covers registries without sha512.

# Not changed

The AI-XF canonical content hash stays \`sha256:\`, because it is normative in the AI-XF spec."

new decisions/scoped-memory-and-concurrent-writers.md --type "Design Decision" \
  --title "Memory is layered by scope and safe for concurrent writers" \
  --description "Agent memory is split into global, user, agent and session bundles; every writer follows a per-bundle lock protocol, and an optional per-user daemon serves MCP over a local socket." \
  --status stable \
  --tag decision --tag memory --tag concurrency \
  --resource "$REPO/blob/main/docs/adr/0001-scoped-memory-and-concurrent-writers.md" \
  --link relates-to:akb-memory --link relates-to:akb-mcp --link relates-to:akb-okf \
  --link relates-to:memory-never-deletes --link relates-to:no-agent-human-verification \
  --link supports:federation \
  --body "# Decision

Agent memory is split into four holder scopes, each its own bundle with a unique namespace:
\`global\` (organization policy; humans write through the CLI only), \`user\` (a person's
preferences), \`agent\` (lessons of a stable agent identity) and \`session\` (scratch notes of one
session). Project is not a scope: it is \`applies-to\` metadata that filters recall.

- Recall searches every layer, most specific first: session > agent > user > global. A narrower
  memory can supersede a broader one without editing it.
- Every write targets one bundle and defaults to \`session\`. Promotion is the only path upward;
  it copies with a \`derived-from\` link and tombstones the original.
- An ended session is archived, never deleted, and nothing is auto-promoted.

# Concurrent writers

Long-lived layers are written by every session of every harness, so concurrency has two levels:

1. **A lock protocol every writer follows** (CLI, MCP, daemon). A per-bundle \`.akb/lock\`
   (flock or LockFileEx) is held for each whole operation, and \`.akb/generation\` is bumped on
   every commit. Temp files are named per process and fsync'd. New memories are created with
   \`create_new\`. Records carry an \`etag\` (AI-XF content hash), and edits accept \`if_match\`.
2. **An optional per-user daemon** (\`akb memory serve\`) on a same-user Unix socket or named
   pipe. \`akb mcp\` stays the stdio entry point: it forwards calls to the daemon, or uses the
   files directly when no daemon is running. The daemon adds a per-layer cache, file watching,
   change notifications and a session registry, and still takes the file lock.

# Why

Scopes differ in owner, lifetime and write permission, which is what a bundle boundary
controls. Locks keep writes correct without a running service. The daemon makes recall across
layers fast and lets sessions see shared changes.

# Consequences

- Advisory locks are unreliable on network filesystems, and older akb binaries do not lock.
- Writable layers synced across machines need a later decision."

# --- playbooks --------------------------------------------------------------
new playbooks/validate-in-ci.md --type Playbook --title "Validate a bundle in CI" \
  --description "Fail pull requests on OKF errors and upload findings to GitHub code scanning." \
  --tag ci --tag validation \
  --link references:akb-cli --link references:sarif-2-1-0 \
  --body '# Trigger

A pull request changes files under a bundle.

# Steps

1. Run `akb validate <bundle>`; exit code 1 fails the job.
2. Add `--promote <rule-id>` for warnings that should also fail.
3. For annotations: `akb validate <bundle> --format sarif --exit-zero > akb.sarif` and upload it
   with `github/codeql-action/upload-sarif`.'

new playbooks/connect-agent-memory.md --type Playbook --title "Connect agent memory to a harness" \
  --description "Give Claude Code, Codex, Cursor, Gemini CLI or pi a persistent, scoped OKF memory that many sessions can share safely." \
  --tag memory --tag mcp \
  --link references:akb-memory --link references:akb-mcp-server \
  --link references:scoped-memory-and-concurrent-writers \
  --body '# Steps

1. `akb memory install @ --harness claude-code` prints the MCP entry (`akb mcp --scoped` with
   `AKB_AGENT`), session-start and session-end hooks and agent instructions. Use a bundle
   path instead of `@` for a single memory bundle.
2. Add the snippets to the files it names; nothing is written for you. For pi, add the
   `extensions/pi-akb-memory` package, which also injects memory and knowledge relevant to
   each prompt.
3. `akb memory doctor` checks session and agent ids, layers, protocol markers, locks and the
   daemon.
4. Agents write to the session layer and promote lasting memories with `memory_promote`.
   People review memories with `akb memory verify @ <ref> --by human:<id>`.
5. The optional per-user daemon starts on demand (`akb memory daemon status`). Without it,
   writes stay safe through the bundle lock.'

new playbooks/map-types-to-ontology.md --type Playbook --title "Map concept types to an ontology" \
  --description "Register vocabularies, map every concept type to a class and check coverage." \
  --tag ontology \
  --link references:akb-ontology \
  --body '# Steps

1. `akb ontology import <bundle> schema`: any name from `akb ontology builtins` (skos, prov,
   oslc_cm, cve, stix, org, …), or a Turtle, N-Triples or RDF/XML file.
2. `akb ontology suggest <bundle>` proposes classes for unmapped types.
3. `akb ontology map <bundle> "<Type>" <prefix:Class>`
4. `akb ontology check <bundle>` reports coverage; mapped classes appear as `rdf:type` in SPARQL.
5. `akb ontology export <bundle> --format owl` writes the bundle taxonomy as OWL.'

new playbooks/publish-bundle-to-registry.md --type Playbook --title "Publish a bundle to a registry" \
  --description "Push a bundle as an OCI artifact with akb push, and pull it back by digest." \
  --tag oci \
  --link references:akb-cli --link references:akb-registry \
  --body '# Steps

1. Run a registry: `akb-server --storage ./registry --public-url https://kb.example.com`
   (any OCI registry works for push and pull; the federation API needs akb-server).
2. `akb push ./bundle ai-xf://<namespace>:<version>` with `AKB_REGISTRY=kb.example.com`
   (or a full `host/kb/<namespace>:<version>` reference). It prints the manifest digest.
3. Consumers pin the digest: `akb pull host/kb/<namespace>@sha512:... ./dir`.
4. Attach evidence: `akb push ... --attach-report` stores a validation report referrer;
   `akb discover` lists it and `akb federation pull --require-report` enforces it.
5. Optional: sign the digest with cosign; consumers verify by digest, not by tag.'

new playbooks/federate-bundles-from-a-registry.md --type Playbook --title "Federate bundles from a registry" \
  --description "Pull every bundle a registry holds as one AI-XF federation and resolve references offline." \
  --tag federation --tag oci \
  --link references:akb-registry --link references:federation \
  --body '# Steps

1. `curl https://kb.example.com/akb/v1/federation > federation.ai-xf.yaml`
2. `akb federation pull federation.ai-xf.yaml` pulls each `source: oci` entry and verifies its digest
   into `.akb/oci/`.
3. `akb aixf resolve federation.ai-xf.yaml --from <ns> <ref>` resolves offline in the §9.2 order,
   warning whenever a reference crosses a bundle boundary unqualified.
4. Online alternatives: `akb get ai-xf://<ns>/<id> --registry https://kb.example.com`, or
   `/akb/v1/search?q=` for federated search.'

new playbooks/deploy-to-cloudflare.md --type Playbook --title "Deploy akb-server to Cloudflare" \
  --description "Run akb-server as a Cloudflare Container with R2 storage, then verify it with the smoke test." \
  --tag deployment --tag cloudflare \
  --link references:akb-registry --link references:cloudflare-containers --link references:cloudflare-r2 \
  --body '# Steps

1. Create an R2 bucket and an R2 API token with Object Read & Write on that bucket.
2. In `deploy/cloudflare`: `npm ci`, then set secrets with `wrangler secret put` for
   `AKB_SERVER_S3_ACCESS_KEY_ID`, `AKB_SERVER_S3_SECRET_ACCESS_KEY` and the push tokens
   (`AKB_SERVER_TOKENS` or scoped `AKB_SERVER_TOKENS_JSON`).
3. Set `AKB_SERVER_STORAGE=r2://<bucket>`, `AKB_SERVER_R2_ACCOUNT_ID` and `AKB_SERVER_PUBLIC_URL`
   in `wrangler.jsonc`, then `npx wrangler deploy` (builds the linux/amd64 image).
4. Verify: `scripts/smoke-test.sh https://<host> <token>` pushes, pulls, federates, checks sha512
   digests, report referrers and JSON-LD.
5. Or let CI do it: add `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` repository secrets and run
   the `deploy-cloudflare` workflow. See docs/DEPLOY-CLOUDFLARE.md.'

new playbooks/rebuild-this-bundle.md --type Playbook --title "Rebuild this knowledge bundle" \
  --description "Regenerate knowledge/ from scripts/build-knowledge.sh and confirm it reaches AI-XF Level 3 with full ontology coverage." \
  --tag maintenance \
  --link references:akb-cli --link references:knowledge-bundle \
  --body '# Steps

1. `rm -rf knowledge && scripts/build-knowledge.sh`
2. `akb validate knowledge --aixf --linkml aixf --shacl`
3. `akb aixf level knowledge` reports level 3.
4. `akb ontology check knowledge` reports 100% coverage.'

# --- attested computation ---------------------------------------------------
# The attester is an asset (OKF §3.2): deterministic code, no LLM (§10.2).
cat > "$K/computations/attest-count.sh" <<'SH'
#!/usr/bin/env sh
# Attester for computations/concepts-by-type.md: re-run the sanctioned query bound to the
# claimed type and compare with the receipt's result. Prints {"ok": bool, "reason": ...}.
set -eu
bundle=$1 type=$2 claimed=$3
q="SELECT (COUNT(?c) AS ?n) WHERE { ?c okf:conceptType ?t . FILTER(?t = \"$type\") }"
n=$(akb sparql "$bundle" "$q" | sed -n 's/.*"value": "\([0-9]*\)".*/\1/p' | head -n1)
if [ "$n" = "$claimed" ]; then echo '{"ok": true}'; else echo "{\"ok\": false, \"reason\": \"expected $n, receipt says $claimed\"}"; fi
SH
chmod +x "$K/computations/attest-count.sh"

new playbooks/run-attested-computation.md --type Playbook --title "Run an attested computation" \
  --description "Execute a sanctioned SPARQL computation with declared parameters and return a receipt for its attester." \
  --tag computation --tag rdf \
  --link references:akb-cli --link references:attested-computation \
  --body '# Steps

1. Read the contract with `akb show knowledge <computation-id>`; note `runtime` and `parameters`.
2. Bind only the declared parameters into the computation; never edit the query.
3. Run it with `akb sparql knowledge "<bound query>"`.
4. Return the receipt fields named by `executor.receipt`: the bound `query` and the `result`.
5. Run the attester on the receipt and show the verdict next to the value.'

new computations/concepts-by-type.md --type "Attested Computation" --title "Concepts by type" \
  --description "Counts the concepts of a given type in this bundle with SPARQL over its RDF projection." \
  --tag computation --tag rdf \
  --set runtime=sparql \
  --set 'parameters=[{name: type, type: string, required: true}]' \
  --set 'executor={resource: /playbooks/run-attested-computation.md, receipt: [query, result]}' \
  --set 'attester={resource: /computations/attest-count.sh}' \
  --link derived-from:sparql-1-1 --link references:run-attested-computation \
  --body '# Computation

```sparql
SELECT (COUNT(?c) AS ?n) WHERE { ?c okf:conceptType ?type . FILTER(?type = $type) }
```

# Use

Bind `$type` to a declared parameter value only, run it with `akb sparql`, and check the receipt
with the attester, which re-runs the bound query and compares counts.'

# --- full ontology ----------------------------------------------------------
for o in skos dcterms dcat prov schema okf aixf; do q ontology import "$K" "$o"; done
q ontology map "$K" "Organization" schema:Organization
q ontology map "$K" "Specification" dcterms:Standard
q ontology map "$K" "Software Component" schema:SoftwareSourceCode
q ontology map "$K" "Application" schema:SoftwareApplication
q ontology map "$K" "Dataset" dcat:Dataset
q ontology map "$K" "Term" skos:Concept
q ontology map "$K" "Design Decision" schema:Claim
q ontology map "$K" "Playbook" schema:HowTo
q ontology map "$K" "Attested Computation" okf:AttestedComputation
q ontology map "$K" "Platform" schema:Service

mkdir -p "$K/ontology"
"$AKB" ontology export "$K" --format owl > "$K/ontology/akb-types.owl.ttl"
"$AKB" ontology export "$K" --format skos > "$K/ontology/akb-taxonomy.skos.ttl"
"$AKB" linkml schema aixf --format owl > "$K/ontology/aixf-frontmatter.owl.ttl"
"$AKB" linkml schema aixf --format shacl > "$K/ontology/aixf-frontmatter.shacl.ttl"

# --- vocabularies, navigation, conformance claim ------------------------------
q aixf vocab "$K" --write
q index "$K"
"$AKB" aixf level "$K" --write-manifest
