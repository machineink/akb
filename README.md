# akb — agentic knowledge base

A Rust implementation of the [Open Knowledge Format](https://github.com/open-knowledge-format/open-knowledge-format) (**OKF v0.3**, with v0.2/v0.1 compatibility): a WASM-compliant parser and validator, an agentic-first `akb` command line, and an MCP server. It also covers:

- **AI-XF v0.6.2** extensions ([AI eXchange Format](https://github.com/DavidROliverBA/ai-xf-format)): stable ids, typed relationships, contradictions, federation and canonical form.
- **LinkML** schemas for OKF and AI-XF. JSON Schema, SHACL and OWL are generated from them.
- **RDF**: SPARQL through [Oxigraph](https://github.com/oxigraph/oxigraph) and [Grafeo](https://grafeo.dev), and SHACL Core through Grafeo.
- **Ontology tooling**: a registry, imports, type mapping, coverage checks, SKOS/OWL export and diffs.
- **Agent memory**: a memory interface for agent harnesses (Claude Code, Codex, Cursor, Gemini CLI, pi) that stores memories as an OKF bundle.

Command coverage is based on the Go reference CLI [okfcli/okf](https://github.com/okfcli/okf). Every okfcli command, flag, rule ID, exit code and JSON envelope is kept. Behaviour moves forward to OKF v0.3 where the spec changed.

## Binaries

| Binary | What |
|---|---|
| `akb` (`bins/akb`) | The agentic-first CLI: validate, inspect, author, AI-XF, LinkML, RDF/SPARQL/SHACL, ontology, memory, MCP, OCI push/pull |
| `akb-server` (`bins/akb-server`) | OCI Distribution v1.1 registry for knowledge bundles, with AI-XF federation (federation manifest, §9.2 resolution, `ai-xf://namespace/id` concepts, search); tokio, axum, tracing, OpenTelemetry, Prometheus |

## Crates

| Crate | What | WASM |
|---|---|---|
| `akb-okf` (`crates/okf`) | Core: YAML 1.2 core-schema reader, bundle discovery, link resolution, trust and freshness, validation rules, graph, search, index generation, minimal-diff editing, SARIF | ✅ (`--no-default-features`) |
| `akb-aixf` (`crates/aixf`) | AI-XF v0.6.2: ids, aliases, typed links and inverses, contradictions, tombstones, federation resolution, canonical form and `sha256:` hash, conformance levels 0–3, curation stats | ✅ |
| `akb-linkml` (`crates/linkml`) | LinkML metamodel subset, `crates/linkml/schemas/okf.linkml.yaml` and `crates/linkml/schemas/aixf.linkml.yaml`, instance validation, JSON Schema / SHACL / OWL / Markdown generators, RDF projection | ✅ |
| `akb-rdf` (`crates/rdf`) | Bundle → RDF projection, SPARQL (Oxigraph, Grafeo), SHACL Core (Grafeo) | native |
| `akb-ontology` (`crates/ontology`) | Ontology registry (`.okf/ontology.yaml`), built-in vocabularies (SKOS, DCTERMS, DCAT, PROV, schema.org subset, OKF, AI-XF), type mapping, coverage, SKOS/OWL export, diff | native |
| `akb-memory` (`crates/memory`) | Agent memory: remember / recall / verify / link / contradict / resolve / forget-as-tombstone, context digests, harness install snippets | native |
| `akb-mcp` (`crates/mcp`) | MCP server: a transport-agnostic toolbox and an `rmcp` stdio adapter | native |
| `akb-oci` (`crates/oci`) | OCI artifacts for bundles: deterministic tar+gzip layers, manifests with pinned annotations, references (incl. `ai-xf://namespace`), async registry client, pull cache | native |
| `akb-wasm` (`crates/wasm`) | `wasm-bindgen` bindings for the parser, validator, graph, search and LinkML | wasm32 |

## Quick start

```bash
cargo install --path bins/akb           # installs `akb`
cargo install --path bins/akb-server    # installs `akb-server`

akb init ./kb --title "Acme analytics" --log
akb template --type Table                 # draft concept in JSON, writes nothing
akb validate ./kb                         # JSON report; exit 1 on errors
akb validate ./kb --format sarif --exit-zero > akb.sarif
akb index ./kb --dry-run                  # preview index.md regeneration
akb search ./kb -q "gross margin"         # ranked, trust- and lifecycle-aware
akb graph ./kb --format mermaid
akb schema                                # machine-readable CLI surface
```

## The `knowledge/` bundle

`knowledge/` is a knowledge bundle about akb itself. It is built entirely with the `akb` CLI by `scripts/build-knowledge.sh`, and the build is reproducible byte for byte.

- **Contents:** 50 concepts covering:
  - specifications (OKF v0.3/v0.2, AI-XF, LinkML, SHACL, SPARQL, MCP, SARIF, OCI Distribution and Image);
  - the crates and both binaries;
  - the CLI, the MCP server and the registry;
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
- **Zero findings:** `akb validate knowledge --aixf --linkml aixf --shacl` reports 0 errors and 0 warnings. CI checks this, and checks that a rebuild is identical.

```bash
akb search knowledge -q "trust tier"
akb sparql knowledge 'SELECT ?crate ?spec WHERE { ?crate a schema:SoftwareSourceCode ; aixfrel:derived-from ?spec }'
akb graph knowledge --typed --format mermaid
```

Authoring commands used by the build:

- `akb new <bundle> <path> --type T [--title --description --tag --id --link rel:id --source --set key=<yaml> --body]` writes a concept in AI-XF canonical form, mirrors typed links in the body, logs a `Creation` entry and reports findings.
- `akb init --bundle-version X.Y.Z` records the bundle's release version.
- `akb aixf vocab --write` generates the type and rel vocabularies from the bundle and its ontology mappings.
- `akb aixf level --write-manifest` records the achieved conformance level.

## Agentic-first CLI

These conventions come from okfcli:

- **JSON on stdout by default.** Diagnostics go to stderr.
- **Error envelopes.** Errors print `{"error": {"kind", "code", "reason", "message", "hint?"}}` with a stable exit code:
  - `0` ok
  - `1` validation error or promoted warning
  - `2` I/O error
  - `3` internal error
  - `4` usage error
- **Self-description.** `akb schema` describes every command, flag, argument, output format, file side effect and exit code. It is generated from the clap definition, so it cannot drift. `akb schema concept` gives the authoring conventions and `akb schema rules` the rule catalog.
- **Stable rule IDs.** Every finding carries an ID of the form `okf/<family>/<check>`.
  - `--promote <rule-id>` makes a warning fail CI without changing the report.
  - `--exit-zero` and `--format sarif` support code-scanning uploads.
- **Deterministic time.** `--now` (or `AKB_NOW`) evaluates staleness at a fixed instant.

| Command | Description |
|---|---|
| `akb schema [command\|concept\|rules]` | Machine-readable CLI metadata, authoring fields, rule catalog |
| `akb describe <bundle>` | Counts by type, tag, status and trust tier, plus bundle metadata |
| `akb template [--type T]` | Draft concept returned in JSON; writes nothing |
| `akb init <bundle> [--title --description --license --dir --log --aixf NS --bundle-version X.Y.Z]` | New bundle with `okf_version: "0.3"` |
| `akb new <bundle> <path> --type T [--title --description --tag --id --link rel:id --source --set k=v --body]` | New concept in AI-XF canonical form, validated |
| `akb validate <bundle> [--strict-citations] [--promote ID]… [--format json\|sarif] [--exit-zero] [--okf-version 0.2\|0.3] [--aixf] [--linkml SCHEMA] [--shacl [SHAPES]]` | Spec validation |
| `akb lint <bundle> …` | Warnings only |
| `akb index <bundle> [--dry-run]` | Generate index.md files (§8); root frontmatter is kept byte for byte |
| `akb list` / `show` / `search` / `backlinks` / `graph` | Inspect concepts, trust, freshness, provenance, the attestation contract, and the graph |
| `akb aixf level\|validate\|canon\|hash\|resolve\|federation\|contradictions\|vocab\|stats` | AI-XF |
| `akb linkml schema\|classes\|validate` | LinkML schemas, generators, validation |
| `akb rdf export [--format turtle\|ntriples\|jsonld]`, `akb sparql`, `akb shacl` | RDF and JSON-LD (extension keys under `okfx:`), SPARQL (`--engine oxigraph\|grafeo`), SHACL |
| `akb ontology list\|import\|remove\|show\|terms\|map\|unmap\|suggest\|check\|export\|diff` | Ontology management |
| `akb memory init\|remember\|recall\|get\|update\|verify\|link\|contradict\|resolve\|forget\|context\|stats\|install` | Agent memory |
| `akb mcp [--bundle B] [--memory M] [--read-only]` | MCP server on stdio |
| `akb push <bundle> <ref> [--attach-report]` / `akb pull <ref> <dir> [--force]` | OCI push/pull of bundles with sha512 digests (`host/repo:tag[@digest]` or `ai-xf://namespace:tag`); `--force` mirrors exactly |
| `akb attach <ref> --artifact-type T <file>…` / `akb discover <ref>` | OCI referrers (reports, signatures, SBOMs), with referrers-tag fallback |
| `akb federation pull <federation.ai-xf.yaml\|URL> [--require-report]` | Pull every `source: oci` bundle of a federation, verifying digests (and optionally validation reports), for offline resolution |
| `akb get ai-xf://<ns>/<id> --registry URL` | Fetch a concept from an akb-server federation |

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

## Registry: `akb-server`

`akb-server` is an [OCI Distribution v1.1](https://github.com/opencontainers/distribution-spec) registry, so any OCI client (`oras`, `crane`, `regctl`, `akb`) can push and pull bundles. It also serves the bundles it holds as one AI-XF federation.

```bash
akb-server --storage ./registry --public-url http://localhost:5000      # listens on 127.0.0.1:5000

export AKB_REGISTRY=localhost:5000
akb push knowledge ai-xf://akb:0.1.0 --insecure --attach-report   # → localhost:5000/kb/akb:0.1.0@sha512:…
akb pull ai-xf://akb:0.1.0 ./copy --insecure         # digest-verified, byte-identical files

curl localhost:5000/akb/v1/federation > federation.ai-xf.yaml
akb federation pull federation.ai-xf.yaml --insecure # pulls every source: oci entry into .akb/oci/
akb aixf resolve federation.ai-xf.yaml --from akb orders-table   # offline, §9.2 order + warnings
akb get ai-xf://akb/trust-tier --registry http://localhost:5000
akb discover ai-xf://akb:0.1.0 --insecure            # referrers: validation reports, signatures, SBOMs
akb federation pull federation.ai-xf.yaml --insecure --require-report --max-errors 0
curl -H 'Accept: application/ld+json' localhost:5000/akb/v1/concepts/akb/trust-tier
```

**Bundles as OCI artifacts** (AI-XF Appendix C):
- **Layout:** `artifactType: application/vnd.ai-xf.bundle.v1`, the empty config, and one deterministic `application/vnd.ai-xf.bundle.layer.v1+tar+gzip` layer (sorted entries, mtime 0, uid/gid 0).
- **Annotations:** title, namespace, `ai-xf`/`okf_version`, bundle version, and `org.opencontainers.image.created` pinned to the bundle's `generated` timestamp. Re-pushing identical content therefore gives the same digest.
- **Federation-style references:** `ai-xf://<namespace>[:tag|@digest]` maps to `<registry>/kb/<namespace>`. Both the registry (`AKB_REGISTRY`) and the prefix (`--repo-prefix`) are configurable.
- **sha512 digests:** `akb push` addresses the layer, config and manifest by `sha512:` digest by default. akb-server requires sha512 for AI-XF bundles (`--bundle-digest sha512`, the default; `any` to accept sha256), while generic OCI artifacts can still use sha256. Federation manifests pin bundles by `sha512:`, and the pull cache lives in `.akb/oci/sha512/`. `akb push --digest-algorithm sha256` is there for registries that lack sha512. The AI-XF canonical content hash remains `sha256:`, as the AI-XF spec requires.

**Referrers** (OCI v1.1):
- **Commands:** `akb attach <ref> --artifact-type T <file>…` and `akb discover <ref> [--artifact-type T]`. When a registry lacks the referrers API, both fall back to the referrers tag schema (`<alg>-<hex>` index tags).
- **Validation reports:** `akb push --attach-report`, or `akb-server --attach-reports`, stores an `application/vnd.akb.validation-report.v1+json` referrer holding the OKF, AI-XF, LinkML and SHACL findings and the AI-XF level. The report is evaluated at the bundle's `generated` timestamp, so the same bundle always gives the same report.
- **Gating:** `akb federation pull --require-report [--max-errors N] [--min-level N]` refuses bundles without a passing, digest-verified report.

**JSON-LD and schemas:**
- `/akb/v1/concepts/<ns>/<id>` and `/akb/v1/bundles/<ns>` return `application/ld+json` when `Accept` asks for it. `@type` includes the ontology-mapped classes, e.g. `schema:SoftwareSourceCode`.
- `/akb/v1/schemas/{okf,aixf}` serves the LinkML YAML, with suffix variants `.jsonld` (`@context`), `.json` (JSON Schema) and `.shacl.ttl`.
- The CLI has the same: `akb show --format jsonld`, `akb rdf export --format jsonld` and `akb linkml schema --format jsonld-context`.
- JSON-LD output round-trips to exactly the same triples as Turtle.

**Routes:**

| Route | Purpose |
|---|---|
| `/v2/…` | OCI Distribution v1.1: blobs, monolithic/chunked/mount uploads, manifests by tag or digest, tags with pagination, referrers, catalog |
| `/akb/v1/federation` | `federation.ai-xf.yaml` (§9.5) of held bundles: `source: oci`, `ref`, `digest`, `precedence` |
| `/akb/v1/bundles[/<ns>]` | held bundles with conformance level, counts and digests |
| `/akb/v1/resolve?from=&ref=` | resolution in the exact §9.2 order, with the explain trace |
| `/akb/v1/concepts/<ns>/<id>` | the `ai-xf://ns/id` concept (frontmatter verbatim) with OCI provenance (§9.8) |
| `/akb/v1/search?q=&namespace=` | BM25 across bundles; hits carry `namespace`, `id`, `ref` (§9.7) |
| `/akb/v1/schemas/{okf,aixf}[.jsonld\|.json\|.shacl.ttl]` | LinkML schema, JSON-LD context, JSON Schema, SHACL shapes |
| `/akb/v1/token` | Docker/oras token exchange, scoped per repository |
| `/metrics`, `/healthz`, `/readyz` | Prometheus metrics and probes |

**Push-time policy** for AI-XF bundles:
- `--namespace-policy match` (the default) requires `kb/<ns>` to declare namespace `<ns>`.
- `--require-level N` and `--reject-invalid` gate pushes on conformance and validation.
- `--bundle-digest sha512|any` sets the digest policy for AI-XF bundles.
- Push tokens:
  - `--token` (or `AKB_SERVER_TOKENS`) protects writes.
  - Scoped tokens come from `--tokens-file`, or `--tokens-json`/`AKB_SERVER_TOKENS_JSON`, as `[{token, push: [patterns], pull: [patterns]}]`. The token flow issues tokens limited to the requested scopes.
  - `--private` also protects reads.
- `--read-only` refuses all writes.

**Operations:**
- Built on tokio and axum.
- tracing with `--log-format json|pretty`.
- OpenTelemetry traces over OTLP when `OTEL_EXPORTER_OTLP_ENDPOINT` (or `--otlp-endpoint`) is set.
- Prometheus metrics (optionally behind `--metrics-token`), graceful shutdown.
- **Storage:** filesystem (`--storage <dir>`), in-memory (`--memory`), or S3-compatible object storage (`--storage s3://bucket[/prefix]` or `r2://bucket[/prefix]` for Cloudflare R2, via `object_store`).
- **Garbage collection:** `akb-server gc [--dry-run] [--grace 1h]`, or periodically with `--gc-interval`. A grace period protects blobs uploaded but not yet referenced by a manifest. Abandoned upload sessions expire after `--upload-ttl` (default 24h).
- **Content negotiation:** `Accept` is honoured for manifests; a stored type the client won't accept returns 404 `MANIFEST_UNKNOWN`.
- **Proxies:** `--trust-forwarded-headers` derives public URLs from `X-Forwarded-*` behind a proxy such as the Cloudflare Worker.

**Deploying:** see [docs/DEPLOY-CLOUDFLARE.md](docs/DEPLOY-CLOUDFLARE.md) for Cloudflare Containers with R2 storage. It covers the Dockerfile, the Worker, wrangler config, a secrets-gated deploy workflow, and `scripts/smoke-test.sh` for checking any deployment.

**Compliance:**
- `scripts/oci-conformance.sh` runs the official distribution-spec conformance suite: pull, push, content discovery and content management all pass, including sha512 digests. It runs against filesystem storage, and against S3 with `AKB_CONFORMANCE_STORAGE=s3` using `scripts/s3-emulator.sh` (moto).
- `scripts/oras-interop.sh` checks push, pull, copy, attach and discover in both directions with `oras`, including referrers-tag mode.
- Both run in CI.

## MCP server

```bash
akb mcp --bundle ./kb --memory ./memory
akb mcp --list-tools        # tool catalog as JSON
```

The server exposes these tools:

- **OKF:** `okf_describe`, `okf_list`, `okf_search`, `okf_get`, `okf_backlinks`, `okf_graph`, `okf_validate`, `okf_template`, `okf_schema`, `okf_write_concept`.
- **LinkML:** `linkml_validate`, `linkml_schema`.
- **RDF, AI-XF, ontology:** SPARQL/SHACL, AI-XF and ontology tools.
- **Memory:** `memory_recall`, `memory_get`, `memory_context`, `memory_stats`, `memory_remember`, `memory_update`, `memory_verify`, `memory_link`, `memory_contradict`, `memory_resolve`, `memory_forget`.

As AI-XF §9.8 recommends, every item carries `namespace`, `id` and `ref` (`namespace/id`), and `okf_get` returns frontmatter verbatim.

Safety defaults:

- **Confined to the configured bundles.** When `--bundle` or `--memory` is set, tool arguments that name other paths are rejected. `--unrestricted` lifts this.
- **No self-certification.** Tool calls cannot record `human:` actors, so an agent cannot mark its own work human-reviewed. A person runs `akb memory verify --by human:<id>`, or you can start the server with `--allow-human-actor`.
- **No back-dating.** Write tools always use the server clock.
- **Safe writes.** Every write goes through `okf::fs::safe_path`: no symlinks, nothing outside the root, and temp file plus rename.
- **Read-only mode.** `--read-only` hides the tools that write.

## Agent memory

```bash
akb memory init ./memory --namespace team
akb memory remember ./memory --title "Deploys on Fridays fail more often" \
    --content "Observed in the Q2 incident review." --source https://wiki/q2 --tag ops
akb memory recall ./memory "friday deploys"
akb memory verify ./memory deploys-on-fridays-fail-more-often --by human:jane
akb memory contradict ./memory friday-deploys-are-safe deploys-on-fridays-fail-more-often
akb memory forget ./memory deploys-on-fridays-fail-more-often --successor friday-deploys-are-safe
akb memory context ./memory --raw          # digest for a SessionStart hook
akb memory install ./memory --harness claude-code
```

The memory bundle is an ordinary OKF v0.3 bundle with an AI-XF manifest:

- **Memories** are concepts in `memories/`. Each carries `generated` provenance, `sources` with footnotes, an AI-XF `id`, `provenance` and typed `links` with body mirrors.
- **Disagreements** are open `contradicts` edges. The conflicting memories are not rewritten.
- **Forgetting** writes a tombstone: `status: deprecated`, plus `superseded_by` and a `superseded-by` or `merged-into` edge. Files are never deleted.
- **Every change** is logged in `log.md` with the AI-XF vocabulary.
- **Edits reset trust.** Editing a memory moves `generated.at`, so an earlier human review stops counting.

`akb memory install --harness …` prints the MCP server entry, a session-start hook and agent instructions for each harness. It writes nothing.

## WASM

```bash
scripts/wasm-test.sh                       # builds, runs wasm-bindgen and a Node smoke test
```

```js
const akb = require('./akb_wasm.js');
const b = new akb.Bundle({ 'index.md': '---\nokf_version: "0.3"\n---\n', 'tables/orders.md': '---\ntype: Table\n---\n# Schema\n' });
b.validate({ nowMillis: Date.now() });     // findings with rule IDs and lines
b.graph(); b.rank('orders'); b.linkmlValidate('okf'); akb.linkmlGenerate('shacl');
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
