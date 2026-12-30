# Architecture

```
                 ┌──────────────────────── akb (bins/akb) ──────────────────────────┐
                 │  clap commands · JSON envelopes · `akb schema` from clap          │
                 └───────┬───────────┬────────────┬────────────┬───────────┬────────┘
                         │           │            │            │           │
                 ┌───────▼──┐ ┌──────▼─────┐ ┌────▼─────┐ ┌────▼─────┐ ┌───▼────────┐
                 │ mcp      │ │ memory     │ │ ontology │ │ rdf      │ │ wasm       │
                 │ toolbox  │ │ store +    │ │ registry │ │ project  │ │ bindings   │
                 │ + rmcp   │ │ harnesses  │ │ map/diff │ │ sparql   │ │ (js)       │
                 └───┬──────┘ └────┬───────┘ └────┬─────┘ │ shacl    │ └──┬─────────┘
                     │             │              │       └────┬─────┘    │
                     │             │              └──────┬─────┘          │
                     │             │                ┌────▼─────┐          │
                     │             │                │ linkml   │◄─────────┤   WASM-safe
                     │             │                │ schemas  │          │   ───────────
                     │             │                └────┬─────┘          │
                     │             │   ┌──────────┐      │                │
                     └─────────────┴──►│  aixf    │◄─────┼────────────────┤
                                       └────┬─────┘      │                │
                                       ┌────▼────────────▼────────────────▼┐
                                       │            okf (core)             │
                                       │ yaml · bundle · paths · model ·   │
                                       │ validate/rules · graph · search · │
                                       │ index · edit · authoring · sarif  │
                                       └───────────────────────────────────┘
```

## Layering rules

- **`akb-okf` is the only crate that knows OKF.** Everything else consumes its `Bundle`, `Concept`, `Frontmatter`, `Report` and `Finding` types.
- **WASM-safe crates do no I/O.** These are `akb-okf`, `akb-aixf` and `akb-linkml`. Filesystem access sits behind the `fs` feature, and the clock is always passed in as `Instant`. CI builds them for `wasm32-unknown-unknown`.
- **Extensions register rules into the core catalog.** They do this with `rules::register_extension_rules`, under rule-ID families such as `aixf/…`, `okf/linkml/…`, `okf/shacl/…` and `okf/ontology/…`. The result:
  - `akb schema rules` lists every rule.
  - `--promote` accepts any of them.
  - Every finding uses the same `Finding` shape and SARIF mapping.
- **Severities depend on the spec version.** Each `RuleDef` carries a v0.2 severity (the okfcli reference) and a v0.3 severity, and the bundle's declared `okf_version` selects which applies.
- **LinkML is the single source of truth for the frontmatter model.** These all come from `crates/linkml/schemas/okf.linkml.yaml` and `crates/linkml/schemas/aixf.linkml.yaml`:
  - JSON Schema
  - SHACL shapes
  - OWL
  - Markdown docs
  - the RDF projection of frontmatter

  The SHACL shapes therefore always match the projected data.
- **The MCP toolbox is transport-agnostic.** Each tool is JSON in, JSON out, and errors are `OkfError` envelopes. `rmcp` is just one adapter; the CLI tests drive it over real stdio.

## Distribution: OCI and federation

```
akb push ──► akb-oci ── pack (deterministic tar+gzip) ── manifest (pinned annotations) ──► /v2/  akb-server
                                                                                          │
                     on PUT of an AI-XF bundle: verify · unpack · AixfBundle · policy ◄───┘
                                                                                          │
consumers ◄── /akb/v1/federation (source: oci, ref, digest) · /resolve (§9.2) · /concepts · /search
   │
akb federation pull ──► .akb/oci/sha256/<hex>/ ──► Federation::load treats the entry as held (offline)
```

- **`akb-server` is a standard OCI registry first.** The AI-XF layer runs only for manifests whose `artifactType` is `application/vnd.ai-xf.bundle.v1`; every other artifact is stored and served as-is.
- **Federations pin by digest.** The federation manifest names each bundle by `ref` *and* manifest `digest`, and `akb federation pull` refuses content whose digest differs. Tags are mutable; digests are not (AI-XF E6).
- **Digests:** sha512 for akb bundles, sha256 for everything else. `akb-oci` computes every digest with a selectable algorithm; akb bundles default to sha512 for the layer, config and manifest, and akb-server's `--bundle-digest` policy enforces it only for `artifactType: application/vnd.ai-xf.bundle.v1`. So generic OCI clients and the conformance suite keep working with sha256.
- **Referrers carry evidence about a bundle.** Validation reports (`application/vnd.akb.validation-report.v1+json`), signatures and SBOMs are OCI artifacts whose `subject` is the bundle manifest. Discovery uses the v1.1 referrers API, or the referrers tag schema on registries without it. `akb federation pull --require-report` turns that evidence into a gate.
- **Storage is a trait.** It has filesystem, in-memory and S3-compatible (`object_store`; Cloudflare R2 via `r2://`) backends. All three pass the same storage test suite and the full conformance suite. GC is mark-and-sweep over every manifest, including referrers and index children, with a grace period for blobs not yet referenced.
- **Resolution is the same code everywhere.** The server's `/akb/v1/resolve`, the offline `akb aixf resolve` and the library all call `akb_aixf::federation::Federation::resolve`.

## RDF, JSON-LD and schemas

- **One projection, several surfaces.** `akb-rdf` projects a bundle once, using the LinkML schema for frontmatter, `okf:linksTo` sub-properties for graph edges and `aixfrel:` for typed links. Extension keys (`x-*`, at any nesting level) become `okfx:` properties (`https://w3id.org/okf/ext#<percent-encoded key>`). Turtle, N-Triples, JSON-LD, SPARQL and SHACL all read that same projection.
- **The JSON-LD `@context` is generated from LinkML.** Terms are scoped to each class, because keys such as `type` mean different things per class. Tests require the JSON-LD output to parse (oxjsonld) to a graph isomorphic to the Turtle output.
- **Ontology mappings add classes.** `.okf/ontology.yaml` mappings add `rdf:type` and JSON-LD `@type` values such as `schema:SoftwareSourceCode` to the projection, the CLI's `show --format jsonld` and the server's `application/ld+json` responses.

## Deployment

`docs/DEPLOY-CLOUDFLARE.md` runs akb-server as a Cloudflare Container:

- **Layout:** a routing Worker fronts a single Durable Object container instance, with R2 as storage.
- **Configuration:** passed only through environment variables, including scoped tokens as `AKB_SERVER_TOKENS_JSON`.
- **Delivery:** the deploy workflow runs only when Cloudflare secrets exist, and `scripts/smoke-test.sh` verifies any deployment end to end.

## Data flow: `akb validate --aixf --linkml okf --shacl`

1. `fs::load` walks the bundle. It skips dot-paths and stops at symlinks that leave the root; with AI-XF it also stops at nested bundles.
2. `validate::validate` runs the OKF rules under the bundle's spec version.
3. `aixf::validate::validate` adds the `aixf/*` findings.
4. `linkml::validate_bundle` checks each concept's frontmatter against the schema class chosen by `type`.
5. `rdf::project_bundle` turns the bundle into RDF triples, and `ontology::enrich_projection` adds the mapped classes. `rdf::shacl::validate` then runs Grafeo with the shapes generated from LinkML. Results are mapped back to concept IDs through blank nodes.
6. Findings are merged and sorted. The output is a JSON report or SARIF, and the exit code follows the `--promote` and `--exit-zero` policy.

## Memory model

A memory is an OKF concept stored in `memories/<id>.md`:

| Frontmatter | Meaning |
|---|---|
| `type` (default `Memory`), `id`, `title`, `tags` | identity and classification (AI-XF §5.2) |
| `generated: {by: <agent actor>, at}` | provenance; moved on every content change |
| `verified: [{by, at}]` | appended by `verify`; only events after `generated.at` count |
| `sources` + `[^sN]` footnotes | per-claim attribution (OKF §5.1) |
| `provenance: {confidence, source}` | AI-XF §7.2 asserted signals |
| `links: [{rel, to, by, at, note, state?, resolved?}]` | typed edges with a body mirror under `## Related` (AI-XF §6.4) |
| `status`, `superseded_by`, `stale_after` | lifecycle; `forget` writes a tombstone and never deletes |

Writes are atomic: the store writes a temp file, then renames it. Edits to existing files are minimal-diff (`okf::edit`). Every move is logged in `log.md` with the AI-XF leading-word vocabulary, newest date first.
