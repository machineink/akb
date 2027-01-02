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
              /bundles/<ns>[/graph|/ontology|/versions|/reports/<digest>]
   │
akb federation pull ──► .akb/oci/sha512/<hex>/ ──► Federation::load treats the entry as held (offline)
```

- **`akb-server` is a standard OCI registry first.** The AI-XF layer runs only for manifests whose `artifactType` is `application/vnd.ai-xf.bundle.v1`; every other artifact is stored and served as-is.
- **Federations pin by digest.** The federation manifest names each bundle by `ref` *and* manifest `digest`, and `akb federation pull` refuses content whose digest differs. Tags are mutable; digests are not (AI-XF E6).
- **Digests:** sha512 for akb bundles, sha256 for everything else. `akb-oci` computes every digest with a selectable algorithm; akb bundles default to sha512 for the layer and the manifest, while the config stays the OCI empty descriptor (sha256, as the image spec defines it). akb-server's `--bundle-digest` policy checks the manifest and bundle layer digests, and only for `artifactType: application/vnd.ai-xf.bundle.v1`. So generic OCI clients and the conformance suite keep working with sha256.
- **The federation index holds the newest push per namespace.** A pushed bundle layer is streamed into a hashed spool file (capped by `--max-bundle-size`), unpacked under `akb-index/<alg>/<hex>/`, loaded and checked against the push policy; refused pushes leave neither the unpacked directory nor an empty repository behind. A namespace held from one repository cannot be taken over from another unless the pusher may push to the holder or to `<prefix>/<namespace>`. Deleting the held manifest falls back to the best remaining tagged bundle of the namespace, and GC removes index entries whose manifest no repository holds.
- **Referrers carry evidence about a bundle.** Validation reports (`application/vnd.akb.validation-report.v1+json`), signatures and SBOMs are OCI artifacts whose `subject` is the bundle manifest. Discovery uses the v1.1 referrers API, or the referrers tag schema on registries without it. `akb federation pull --require-report` turns that evidence into a gate.
- **Storage is a trait.** It has filesystem, in-memory and S3-compatible (`object_store`; Cloudflare R2 via `r2://`) backends. All three pass the same storage test suite and the full conformance suite. GC is mark-and-sweep over every manifest, including referrers and index children, with a grace period for blobs not yet referenced.
- **Held bundles are precomputed once.** Loading a bundle into the index computes its level, findings, typed link graph (`akb_aixf::links::typed_graph`) and ontology view (registered ontologies, mappings, coverage, OWL and SKOS trees; `bins/akb-server/src/ontology.rs`), so `/akb/v1/bundles/<ns>/graph` and `/ontology` only serialise. `/versions` and `/reports/<digest>` read tags and referrers from storage per request.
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

### Scoped layers (ADR 0001)

Memory is split across several bundles, one per **holder scope**: `session` (one
conversation), `agent` (a stable agent identity), `user` (one person) and `global`
(organization policy, read-only to agents). A repository may also ship a read-only `repo`
layer in `<repo>/.akb/memory`. `akb_memory::federation::MemoryFederation` resolves the
layers from `memory.yaml`, the XDG directories and the environment (`AKB_SESSION`, the
harness variable named by `AKB_SESSION_ENV`, or `PI_SESSION_ID`; and `AKB_AGENT`). A
repository's own `.akb/memory.yaml` may only add the `repo` layer and `applies_to` unless
`AKB_TRUST_REPO_CONFIG=1`.

- **Reads** search every layer and merge the results, most specific first. Refs are qualified
  (`namespace/id`). A `supersedes` edge from a narrower layer hides the broader memory.
  `x-akb-applies-to` limits a memory to the callers whose applicability overlaps it; the
  default applicability is the project detected from the git `origin` remote.
- **Writes** go to exactly one bundle. `remember` takes a `scope` (default `session`), and
  edits route by namespace. `promote` copies a memory to a broader layer with `derived-from`
  and tombstones the original. `session end` moves the session bundle to
  `sessions/archive/<yyyy-mm>/`.

### Concurrent writers

Every writer follows one lock protocol, so correctness never depends on a daemon:

| Mechanism | Where |
|---|---|
| `<bundle>/.akb/lock` (`flock` / `LockFileEx`), held for a whole operation; `busy` (exit 6) on timeout | `okf::fs::BundleLock` |
| `<bundle>/.akb/generation`, bumped after each committed write | `BundleLock::bump` |
| unique, fsync'd temp files; `create_file` for exclusive, never-partial creation | `okf::fs` |
| `etag` (AI-XF content hash) on every record; `if_match` → `conflict` (exit 5) | `akb-memory` |
| `x-akb-memory.protocol` in the manifest; newer protocols are refused, older bundles upgraded | `akb-memory` |

The optional **per-user daemon** (`akb memory serve`, in `akb_mcp::daemon`) listens on a
same-user Unix socket (named pipe on Windows) in `$XDG_RUNTIME_DIR/akb`. Clients authenticate
with the peer's uid and a per-start token, and speak newline-delimited JSON-RPC (`hello`, then
`call`).

- `akb mcp` stays the stdio entry point. It forwards `memory_*` calls to the daemon,
  starting it if needed under a spawn lock, and falls back to running the same `Toolbox` in
  its own process.
- The daemon caches bundles by fingerprint. It polls the layers for changes, including edits
  made outside it, and pushes `memory/changed`, which MCP clients receive as
  `notifications/resources/updated` for `akb-memory://<namespace>`. The server lists those
  resources (`resources/list`, one per existing layer) and reads them (`resources/read`, the
  layer's `memory_context` digest), so a client can re-read what changed.
- It archives a session after that session's last connection closes and a grace period, and
  it exits when idle.

```
 pi ext ─┐ socket                         ┌─► session-<id>/  ┐
 akb mcp ┼──────────► akb memory serve ───┼─► agent-<name>/  ├ bundles (each with .akb/lock)
 akb mcp ┘ (JSON-RPC)  cache · watch ·    ├─► user-<name>/   │
                       sessions · queue   └─► global/        ┘
 akb memory … (CLI) ── direct, same lock protocol ──────────────┘
```

The pi extension `extensions/pi-akb-memory` reaches the daemon over the same socket, or runs
`akb mcp --call` when no daemon is available. It also injects memory and knowledge-bundle hits
relevant to each prompt.
