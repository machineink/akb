# akb — agentic knowledge base

A Rust implementation of the [Open Knowledge Format](https://github.com/open-knowledge-format/open-knowledge-format) (**OKF v0.3**, with v0.2/v0.1 compatibility): a WASM-compliant parser and validator, an agentic-first `okf` command line, and an MCP server. It also covers:

- **AI-XF v0.6.2** extensions ([AI eXchange Format](https://github.com/DavidROliverBA/ai-xf-format)): stable ids, typed relationships, contradictions, federation and canonical form.
- **LinkML** schemas for OKF and AI-XF. JSON Schema, SHACL and OWL are generated from them.
- **RDF**: SPARQL through [Oxigraph](https://github.com/oxigraph/oxigraph) and [Grafeo](https://grafeo.dev), and SHACL Core through Grafeo.
- **Ontology tooling**: a registry, imports, type mapping, coverage checks, SKOS/OWL export and diffs.
- **Agent memory**: a memory interface for agent harnesses (Claude Code, Codex, Cursor, Gemini CLI, pi) that stores memories as an OKF bundle.

Command coverage is based on the Go reference CLI [okfcli/okf](https://github.com/okfcli/okf). Every okfcli command, flag, rule ID, exit code and JSON envelope is kept. Behaviour moves forward to OKF v0.3 where the spec changed.

## Crates

| Crate | What | WASM |
|---|---|---|
| `akb-okf` (`crates/okf`) | Core: YAML 1.2 core-schema reader, bundle discovery, link resolution, trust and freshness, validation rules, graph, search, index generation, minimal-diff editing, SARIF | ✅ (`--no-default-features`) |
| `akb-aixf` (`crates/aixf`) | AI-XF v0.6.2: ids, aliases, typed links and inverses, contradictions, tombstones, federation resolution, canonical form and `sha256:` hash, conformance levels 0–3, curation stats | ✅ |
| `akb-linkml` (`crates/linkml`) | LinkML metamodel subset, `schemas/okf.linkml.yaml` and `schemas/aixf.linkml.yaml`, instance validation, JSON Schema / SHACL / OWL / Markdown generators, RDF projection | ✅ |
| `akb-rdf` (`crates/rdf`) | Bundle → RDF projection, SPARQL (Oxigraph, Grafeo), SHACL Core (Grafeo) | native |
| `akb-ontology` (`crates/ontology`) | Ontology registry (`.okf/ontology.yaml`), built-in vocabularies (SKOS, DCTERMS, DCAT, PROV, schema.org subset, OKF, AI-XF), type mapping, coverage, SKOS/OWL export, diff | native |
| `akb-memory` (`crates/memory`) | Agent memory: remember / recall / verify / link / contradict / resolve / forget-as-tombstone, context digests, harness install snippets | native |
| `akb-mcp` (`crates/mcp`) | MCP server: a transport-agnostic toolbox and an `rmcp` stdio adapter | native |
| `akb-cli` (`crates/cli`) | The `okf` binary | native |
| `akb-wasm` (`crates/wasm`) | `wasm-bindgen` bindings for the parser, validator, graph, search and LinkML | wasm32 |

## Quick start

```bash
cargo install --path crates/cli          # installs `okf`

okf init ./kb --title "Acme analytics" --log
okf template --type Table                 # draft concept in JSON, writes nothing
okf validate ./kb                         # JSON report; exit 1 on errors
okf validate ./kb --format sarif --exit-zero > okf.sarif
okf index ./kb --dry-run                  # preview index.md regeneration
okf search ./kb -q "gross margin"         # ranked, trust- and lifecycle-aware
okf graph ./kb --format mermaid
okf schema                                # machine-readable CLI surface
```

## The `knowledge/` bundle

`knowledge/` is a knowledge bundle about akb itself. It is built entirely with the `okf` CLI by `scripts/build-knowledge.sh`, and the build is reproducible byte for byte.

- **Contents:** 41 concepts covering:
  - specifications (OKF v0.3/v0.2, AI-XF, LinkML, SHACL, SPARQL, MCP, SARIF);
  - the nine crates;
  - the CLI and the MCP server;
  - test datasets;
  - glossary terms;
  - design decisions, phrased as claims;
  - playbooks;
  - one Attested Computation, with a SPARQL runtime and a shell attester.
- **Full ontology:**
  - SKOS, DCTERMS, DCAT, PROV, schema.org, OKF and AI-XF are all registered.
  - Every concept type is mapped to a class, so coverage is 100%.
  - The bundle's own taxonomy is exported to `knowledge/ontology/` as OWL and SKOS, alongside the AI-XF frontmatter OWL and SHACL.
- **AI-XF Level 3:** stable ids, typed links with body mirrors, provenance, a namespace (`akb`), and generated vocabularies in `vocab/`.
- **Version:** `x-akb-version: "0.1.0"` in the root `index.md` and the manifest.
- **Zero findings:** `okf validate knowledge --aixf --linkml aixf --shacl` reports 0 errors and 0 warnings. CI checks this, and checks that a rebuild is identical.

```bash
okf search knowledge -q "trust tier"
okf sparql knowledge 'SELECT ?crate ?spec WHERE { ?crate a schema:SoftwareSourceCode ; aixfrel:derived-from ?spec }'
okf graph knowledge --typed --format mermaid
```

Authoring commands used by the build:

- `okf new <bundle> <path> --type T [--title --description --tag --id --link rel:id --source --set key=<yaml> --body]` writes a concept in AI-XF canonical form, mirrors typed links in the body, logs a `Creation` entry and reports findings.
- `okf init --bundle-version X.Y.Z` records the bundle's release version.
- `okf aixf vocab --write` generates the type and rel vocabularies from the bundle and its ontology mappings.
- `okf aixf level --write-manifest` records the achieved conformance level.

## Agentic-first CLI

These conventions come from okfcli:

- **JSON on stdout by default.** Diagnostics go to stderr.
- **Error envelopes.** Errors print `{"error": {"kind", "code", "reason", "message", "hint?"}}` with a stable exit code:
  - `0` ok
  - `1` validation error or promoted warning
  - `2` I/O error
  - `3` internal error
  - `4` usage error
- **Self-description.** `okf schema` describes every command, flag, argument, output format, file side effect and exit code. It is generated from the clap definition, so it cannot drift. `okf schema concept` gives the authoring conventions and `okf schema rules` the rule catalog.
- **Stable rule IDs.** Every finding carries an ID of the form `okf/<family>/<check>`.
  - `--promote <rule-id>` makes a warning fail CI without changing the report.
  - `--exit-zero` and `--format sarif` support code-scanning uploads.
- **Deterministic time.** `--now` (or `OKF_NOW`) evaluates staleness at a fixed instant.

| Command | Description |
|---|---|
| `okf schema [command\|concept\|rules]` | Machine-readable CLI metadata, authoring fields, rule catalog |
| `okf describe <bundle>` | Counts by type, tag, status and trust tier, plus bundle metadata |
| `okf template [--type T]` | Draft concept returned in JSON; writes nothing |
| `okf init <bundle> [--title --description --license --dir --log --aixf NS --bundle-version X.Y.Z]` | New bundle with `okf_version: "0.3"` |
| `okf new <bundle> <path> --type T [--title --description --tag --id --link rel:id --source --set k=v --body]` | New concept in AI-XF canonical form, validated |
| `okf validate <bundle> [--strict-citations] [--promote ID]… [--format json\|sarif] [--exit-zero] [--okf-version 0.2\|0.3] [--aixf] [--linkml SCHEMA] [--shacl [SHAPES]]` | Spec validation |
| `okf lint <bundle> …` | Warnings only |
| `okf index <bundle> [--dry-run]` | Generate index.md files (§8); root frontmatter is kept byte for byte |
| `okf list` / `show` / `search` / `backlinks` / `graph` | Inspect concepts, trust, freshness, provenance, the attestation contract, and the graph |
| `okf aixf level\|validate\|canon\|hash\|resolve\|federation\|contradictions\|vocab\|stats` | AI-XF |
| `okf linkml schema\|classes\|validate` | LinkML schemas, generators, validation |
| `okf rdf export`, `okf sparql`, `okf shacl` | RDF, SPARQL (`--engine oxigraph\|grafeo`), SHACL |
| `okf ontology list\|import\|remove\|show\|terms\|map\|unmap\|suggest\|check\|export\|diff` | Ontology management |
| `okf memory init\|remember\|recall\|get\|update\|verify\|link\|contradict\|resolve\|forget\|context\|stats\|install` | Agent memory |
| `okf mcp [--bundle B] [--memory M] [--read-only]` | MCP server on stdio |

## OKF v0.3 behaviour (and where it differs from okfcli)

okfcli implements OKF v0.2. akb implements v0.3 and picks the spec generation per bundle: the declared `okf_version`, or `--okf-version`.

- **Concept discovery (§3.2).** A `.md` file without frontmatter or without `type` is not a concept. It is skipped with a warning, where okfcli fails the whole load. Non-`.md` files are assets, dot paths are ignored, and symlinks that leave the root are not followed.
- **Frontmatter (§4).** It is read as YAML 1.2 core schema: `yes` stays a string and timestamps stay strings. Duplicate keys and custom tags are reported. Unknown keys are kept, and edits are minimal-diff.
- **Trust tiers (§5.3).** Tiers come from *current* verifications only, meaning those at or after `generated.at`. `team:` and other schemes are non-human.
- **Timestamps (§5).** Two forms are valid: an RFC 3339 date-time with an offset, or a full date. A `stale_after` that does not parse is never fresh.
- **Lifecycle (§5.4).** Unknown `status` values are not current. `superseded_by` successor chains are followed, with a cycle guard.
- **Links and path fields (§6).** Relative paths resolve from the file's own directory. Values are percent-decoded, and anything outside the root is external. The root-relative fallback applies only to v0.2-or-earlier bundles. Links to assets and directories are valid.
- **Tags (§11.2).** A scalar `tags` value is one tag. It is never split at commas; a warning suggests a list.
- **Severities.** Under v0.3, only conformance failures are errors: unparseable frontmatter and reserved-file structure. Departures from guidance are warnings. Under v0.2 the okfcli severities apply, so `--okf-version 0.2` reproduces okfcli's pass/fail behaviour.
- **Bundles with no declared version.** These use v0.3 severities and also get the v0.2 path fallbacks (§12.1). Most okfcli-era bundles declare no version, so pass `--okf-version 0.2` to reproduce okfcli's exit codes exactly.
- **Reserved names are case-insensitive.** `Index.md` and `LOG.md` are treated as reserved, as okfcli does, even though OKF paths are otherwise case-sensitive. This is deliberate, to avoid a concept that shadows a reserved file on case-insensitive filesystems.
- **Index generation (§8).** Output uses the spec's `* [Title](path) - description` sections, grouped by type. Root `index.md` frontmatter (`okf_version`, `title`, `description`, `license`, extensions) is kept byte for byte.

All four upstream reference bundles (acme_retail, crypto_bitcoin, ga4, stackoverflow) and the okfcli testdata validate with zero errors (`crates/okf/tests/upstream.rs`).

## MCP server

```bash
okf mcp --bundle ./kb --memory ./memory
okf mcp --list-tools        # tool catalog as JSON
```

The server exposes these tools:

- **OKF:** `okf_describe`, `okf_list`, `okf_search`, `okf_get`, `okf_backlinks`, `okf_graph`, `okf_validate`, `okf_template`, `okf_schema`, `okf_write_concept`.
- **LinkML:** `linkml_validate`, `linkml_schema`.
- **RDF, AI-XF, ontology:** SPARQL/SHACL, AI-XF and ontology tools.
- **Memory:** `memory_recall`, `memory_get`, `memory_context`, `memory_stats`, `memory_remember`, `memory_update`, `memory_verify`, `memory_link`, `memory_contradict`, `memory_resolve`, `memory_forget`.

As AI-XF §9.8 recommends, every item carries `namespace`, `id` and `ref` (`namespace/id`), and `okf_get` returns frontmatter verbatim.

Safety defaults:

- **Confined to the configured bundles.** When `--bundle` or `--memory` is set, tool arguments that name other paths are rejected. `--unrestricted` lifts this.
- **No self-certification.** Tool calls cannot record `human:` actors, so an agent cannot mark its own work human-reviewed. A person runs `okf memory verify --by human:<id>`, or you can start the server with `--allow-human-actor`.
- **No back-dating.** Write tools always use the server clock.
- **Safe writes.** Every write goes through `okf::fs::safe_path`: no symlinks, nothing outside the root, and temp file plus rename.
- **Read-only mode.** `--read-only` hides the tools that write.

## Agent memory

```bash
okf memory init ./memory --namespace team
okf memory remember ./memory --title "Deploys on Fridays fail more often" \
    --content "Observed in the Q2 incident review." --source https://wiki/q2 --tag ops
okf memory recall ./memory "friday deploys"
okf memory verify ./memory deploys-on-fridays-fail-more-often --by human:jane
okf memory contradict ./memory friday-deploys-are-safe deploys-on-fridays-fail-more-often
okf memory forget ./memory deploys-on-fridays-fail-more-often --successor friday-deploys-are-safe
okf memory context ./memory --raw          # digest for a SessionStart hook
okf memory install ./memory --harness claude-code
```

The memory bundle is an ordinary OKF v0.3 bundle with an AI-XF manifest:

- **Memories** are concepts in `memories/`. Each carries `generated` provenance, `sources` with footnotes, an AI-XF `id`, `provenance` and typed `links` with body mirrors.
- **Disagreements** are open `contradicts` edges. The conflicting memories are not rewritten.
- **Forgetting** writes a tombstone: `status: deprecated`, plus `superseded_by` and a `superseded-by` or `merged-into` edge. Files are never deleted.
- **Every change** is logged in `log.md` with the AI-XF vocabulary.
- **Edits reset trust.** Editing a memory moves `generated.at`, so an earlier human review stops counting.

`okf memory install --harness …` prints the MCP server entry, a session-start hook and agent instructions for each harness. It writes nothing.

## WASM

```bash
scripts/wasm-test.sh                       # builds, runs wasm-bindgen and a Node smoke test
```

```js
const okf = require('./akb_wasm.js');
const b = new okf.Bundle({ 'index.md': '---\nokf_version: "0.3"\n---\n', 'tables/orders.md': '---\ntype: Table\n---\n# Schema\n' });
b.validate({ nowMillis: Date.now() });     // findings with rule IDs and lines
b.graph(); b.rank('orders'); b.linkmlValidate('okf'); okf.linkmlGenerate('shacl');
```

The core, AI-XF and LinkML crates do no filesystem or clock I/O unless their native `fs` feature is enabled.

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
scripts/wasm-test.sh
```

Test data:

- `testdata/upstream`: the upstream OKF reference bundles (Apache-2.0).
- `testdata/okfcli-valid`: the okfcli testdata (Apache-2.0).
- `testdata/aixf-*`: the AI-XF examples and federation fixtures (MIT).

The specs are vendored in `docs/`.

## License

Apache-2.0
