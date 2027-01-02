# akb ontology viewer

A read-only web frontend to an [akb-server](../../README.md#akb-server) registry: browse the
federation, its bundles and their versions, concepts, the typed-link graph, the ontology
mappings and class trees, search, and validation reports.

It is a [Bun](https://bun.sh) application:

- **Bun server** (`src/server.ts`, `Bun.serve`) serves the single-page app and proxies the
  registry. The registry token (`AKB_REGISTRY_TOKEN`) is added server-side and never reaches the
  browser.
- **Single-page app** (`src/app/`, React) is bundled by Bun itself (HTML imports in
  `Bun.serve`; `bun build` for production). There is no Vite.
- **akb-wasm** (`@machineink/akb-wasm`, built from `crates/wasm`) runs in the browser for what
  the server does not precompute: it unpacks a bundle layer fetched through the proxy and
  computes neighbourhoods, the type hierarchy and per-bundle search offline.

## Design

### Where each piece of data comes from

| View | Route | Data | Source |
|---|---|---|---|
| Federation | `#/` | held bundles: namespace, name, tags, digest, AI-XF level, findings | `GET /akb/v1/bundles` |
| Bundle | `#/b/:ns` | metadata, counts by type, tag, status and trust, concepts, referrers | `GET /akb/v1/bundles/:ns` (with `describe`) |
| Versions | `#/b/:ns/versions` | every tag of the bundle's repository: digest, level, report summary | `GET /akb/v1/bundles/:ns/versions` (new) |
| Validation report | `#/b/:ns/reports/:digest` | the full report (OKF, AI-XF, LinkML, SHACL findings) | `GET /akb/v1/bundles/:ns/reports/:digest` (new) |
| Concept | `#/c/:ns/:id` | frontmatter, body (sanitised Markdown), trust, freshness, successor chain, backlinks | `GET /akb/v1/concepts/:ns/:id` (extended with `backlinks`, `successors`) |
| Link graph | `#/b/:ns/graph` | nodes and typed edges (declared, inverse, body), tiers and states | `GET /akb/v1/bundles/:ns/graph` (new); neighbourhoods by akb-wasm |
| Ontology | `#/b/:ns/ontology` | registered ontologies, type→class mappings, coverage, OWL class and SKOS concept trees | `GET /akb/v1/bundles/:ns/ontology` (new); type hierarchy by akb-wasm |
| Search | `#/search?q=` | ranked hits across the federation | `GET /akb/v1/search` |

Rule of thumb: the server precomputes what it already holds in memory for every bundle (graph,
mappings, coverage, reports). The browser computes anything that depends on the reader's
focus (neighbourhood depth, filters, subtree expansion) from the bundle itself, pulled once
over OCI `/v2` through the proxy and cached.

### New akb-server endpoints (read-only, `--private` and tokens apply as for `/akb/v1`)

```
GET /akb/v1/bundles/:ns/graph
  { namespace, nodes: [{ id, ref, type, title, status, trust_tier }],
    edges: [{ from, to: { namespace?, id, unresolved? }, rel, origin: declared|inverse|body,
              tier?, state? }] }

GET /akb/v1/bundles/:ns/ontology
  { namespace, error?,                                    // error: unreadable registry
    ontologies: [{ prefix, iri, title, version, classes, properties, error? }],
    mappings:   [{ type, class, curie, label?, concepts }],
    coverage:   { coverage_pct, unmapped_count, types: [...], overrides: [...] },
    trees: {
      owl:  [{ iri, curie, label?, children: [...], repeated? }],  // rdfs:subClassOf over mapped classes
      skos: [{ iri, curie, label?, children: [...], repeated? }] }  // skos:broader/narrower
  }
  // repeated: a node with several parents lists its children at its first occurrence only

GET /akb/v1/bundles/:ns/versions
  { namespace, repository,
    versions: [{ tag, digest, created?, pushed_at?, held: bool, level?, report?: { digest,
                 producer, created, errors, warnings, aixf_level } }] }

GET /akb/v1/bundles/:ns/reports/:digest   (digest of a bundle manifest)
  the validation report JSON stored as its referrer (application/vnd.akb.validation-report.v1+json)

GET /akb/v1/bundles/:ns        adds  describe: { by_type, by_tag, by_status, by_trust }
GET /akb/v1/concepts/:ns/:id   adds  backlinks: [{ from, ref, rel, title }],
                                      successors: [ref, …]   // superseded_by chain
```

### akb-wasm additions

- `WasmBundle.fromLayer(bytes)`: build a bundle from an OCI bundle layer (`tar+gzip`).
- `bundle.neighborhood(id, depth)`: the subgraph within `depth` typed edges of `id`.
- `bundle.typeHierarchy()`: concept types with their mapped class (from `x-okf-class` and the
  type vocabulary) and SKOS `broader` structure found in the bundle's own concepts.
- existing: `typedGraph()`, `describe()`, `backlinks(id)`, `rank(query, …)`.

### Bun server routes

| Path | |
|---|---|
| `/` and `/*` | the SPA (`index.html`, client-side hash routing) |
| `/api/*` | proxied to `${AKB_REGISTRY_URL}/akb/v1/*`; `GET` and `HEAD` only |
| `/oci/:repo/blobs/:digest` | proxied `GET /v2/:repo/blobs/:digest` (bundle layers for akb-wasm); the registry's Bearer token flow is followed server-side |
| `/healthz` | liveness; `/readyz` also checks the registry |

Responses from the registry are cached in memory for `AKB_VIEWER_CACHE_SECONDS` (default 30)
keyed by path and `Accept`; blobs are immutable and cached by digest.

### Safety

Bundle content is data. Markdown is rendered without raw HTML, links are limited to `http(s)`,
`mailto` and in-app routes, and every attribute is escaped. The server sends a strict
`Content-Security-Policy` (no inline script, `wasm-unsafe-eval` only for akb-wasm).

## Configuration

| Variable | Default | |
|---|---|---|
| `AKB_REGISTRY_URL` | `http://127.0.0.1:5000` | akb-server base URL |
| `AKB_REGISTRY_TOKEN` | unset | Bearer token (or `user:secret` for Basic) used server-side |
| `PORT` / `HOST` | `3000` / `0.0.0.0` | where the viewer listens |
| `AKB_VIEWER_CACHE_SECONDS` | `30` | proxy cache lifetime for `/akb/v1` responses |

## Development

```sh
bun install
AKB_REGISTRY_URL=http://127.0.0.1:5000 bun run dev   # hot reload
bun test                                            # unit tests
bun run e2e                                         # starts akb-server, pushes knowledge/, checks every view
bun run build                                       # production bundle in dist/
```
