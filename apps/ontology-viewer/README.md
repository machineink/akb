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
- **akb-wasm** (the web build of `crates/wasm`) runs in the browser for what the server does not
  precompute: it unpacks a bundle layer fetched through the proxy and computes neighbourhoods
  and the type hierarchy.

## Design

### Where each piece of data comes from

| View | Route | Data | Source |
|---|---|---|---|
| Federation | `#/` | held bundles: namespace, name, tags, digest, AI-XF level, findings | `GET /akb/v1/bundles` |
| Bundle | `#/b/:ns` | metadata, counts by type, tag, status and trust, concepts, referrers | `GET /akb/v1/bundles/:ns` (with `describe`) |
| Versions | `#/b/:ns/versions` | every tag of the bundle's repository: digest, created, pushed, held, level, report summary | `GET /akb/v1/bundles/:ns/versions` |
| Validation report | `#/b/:ns/reports/:digest` | the full report (OKF, AI-XF, LinkML, SHACL findings) | `GET /akb/v1/bundles/:ns/reports/:digest` |
| Concept | `#/c/:ns/:id` | frontmatter, body (sanitised Markdown), trust, freshness, successor chain, backlinks | `GET /akb/v1/concepts/:ns/:id` (extended with `backlinks`, `successors`) |
| Link graph | `#/b/:ns/graph` | nodes and typed edges (declared, inverse, body), tiers and states; unresolved targets drawn but not linked | `GET /akb/v1/bundles/:ns/graph`; neighbourhoods by akb-wasm |
| Ontology | `#/b/:ns/ontology` | registered ontologies, type→class mappings, coverage, OWL class and SKOS concept trees | `GET /akb/v1/bundles/:ns/ontology`; type hierarchy by akb-wasm |
| Search | `#/search?q=` | ranked hits across the federation | `GET /akb/v1/search` |

Rule of thumb: the server precomputes what it already holds in memory for every bundle (graph,
mappings, coverage, reports). The browser computes anything that depends on the reader's
focus (neighbourhood depth, filters, subtree expansion) from the bundle itself, pulled once
over OCI `/v2` through the proxy and cached.

### akb-server endpoints for the viewer (read-only, `--private` and tokens apply as for `/akb/v1`)

```
GET /akb/v1/bundles/:ns/graph
  { namespace, nodes: [{ id, ref, type, title, status, trust_tier }],
    edges: [{ from, to: { namespace?, id, unresolved? }, rel, origin: declared|inverse|body,
              tier?, state? }] }

GET /akb/v1/bundles/:ns/ontology
  { namespace, error?,                                    // error: unreadable registry
    ontologies: [{ prefix, iri, title, version, classes, properties, error? }],
    mappings:   [{ type, class, curie, label?, concepts }],
    coverage:   { coverage_pct, unmapped_count, types: [...], overrides: [...] } | null,  // null with error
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

### akb-wasm in the browser

The viewer serves the akb-wasm web module (`wasm-bindgen --target web`, built by `bun run wasm`
into `target/wasm-pkg/akb-wasm/web` and copied to `dist/public/akb-wasm/` by `bun run build`)
under `/akb-wasm/`. `src/app/wasm.ts` loads it on demand and builds one `Bundle` per bundle
layer, fetched once through `/oci`:

- `Bundle.fromLayer(bytes)`: the bundle from its OCI layer (`tar+gzip`), in memory.
- `bundle.neighborhood(id, depth)`: `{nodes: [{id, path, type, title, status, trustTier,
  depth}], edges}`. The link graph uses it for a focused concept while no edge filter is set;
  node keys are the nodes' ids plus the remote (`namespace/id`) and unresolved ends of their
  edges, which is what the TypeScript walk in `graph.ts` returns (the e2e test checks both agree).
- `bundle.typeHierarchy()`: `{types, skos, sources, truncated}`. The ontology view shows it as
  "Type hierarchy in the browser": each type's class and where the mapping comes from
  (`ontology-registry` or `type-vocabulary`), per-concept `x-okf-class` overrides, the Turtle
  files read and the `skos:broader` forest when the bundle has one.

Without the module (not built, or it fails to load) the graph falls back to TypeScript and the
ontology view omits that section; nothing else depends on it.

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
bun run wasm                                        # akb-wasm web module (needs the wasm32 target and wasm-bindgen)
AKB_REGISTRY_URL=http://127.0.0.1:5000 bun run dev   # hot reload
bun run typecheck
bun test                                            # unit tests (views, data layer, proxy)
bun run build                                       # production build in dist/
bun run start                                       # serves dist/ (NODE_ENV=production)
```

### End-to-end test

```sh
bun run wasm && bunx playwright install chromium    # once
bun run e2e
```

`scripts/e2e.ts` builds akb, akb-server and `dist/`, then runs two variants. Each starts
akb-server on a free port with temporary storage and `--attach-reports`, pushes `knowledge/` as
`ai-xf://akb:v1` and `:v2` (distinct manifests) and `testdata/aixf-examples`
(`example-payments`, with a `superseded_by` chain), `testdata/aixf-federation/data-eng` and
`household`, with `AKB_NOW` pinned; starts the production viewer; and drives Chromium with
Playwright through every view:

- federation (bundles, tags, levels, concept counts, reports);
- bundle (describe counts equal to `akb describe knowledge`);
- versions (v1 and v2, held state, created time, report summary) and a validation report, with
  findings linked to their concepts;
- concept (frontmatter, body, successor chain, backlinks);
- link graph (SVG nodes and edges equal to the server's graph, a relation filter, a node click
  to its concept, akb-wasm neighbourhoods at depth 1 and 2 equal to the TypeScript walk, the
  layer fetched through `/oci`);
- ontology (coverage, mappings, OWL and SKOS trees, the akb-wasm type hierarchy);
- search (a linked query, then the form with a namespace).

It also checks the security headers and CSP, that writes get `405` and `/api/token` is not
proxied, and that the browser logged no console errors and no failed requests. The `private`
variant runs akb-server with `--private --token` and the viewer with `AKB_REGISTRY_TOKEN`, and
asserts the token appears in no response, header or page the browser received. The server's own
clock (`pushed_at`, freshness) is not pinned, so nothing asserts on it.

`E2E_VARIANTS=public` runs one variant, `HEADED=1` shows the browser, `KEEP=1` keeps the work
directories (server and viewer logs). CI runs it in the `ontology-viewer` job.

## Deployment

- **Container image:** `Dockerfile` (build from the repository root:
  `docker buildx build --platform linux/amd64 -f apps/ontology-viewer/Dockerfile .`). It builds
  the akb-wasm web module and `dist/`, and runs `bun dist/server.js` on `oven/bun` slim as the
  non-root `bun` user, on port 8080. Configure it with the variables above.
- **Cloudflare:** [`deploy/cloudflare-viewer`](../../deploy/cloudflare-viewer/README.md), a
  Worker and Container in front of the image, in the pattern of the registry deployment. See
  [docs/DEPLOY-CLOUDFLARE.md](../../docs/DEPLOY-CLOUDFLARE.md#the-ontology-viewer).
- **Smoke check** of any running viewer: `scripts/viewer-smoke.sh <viewer-url>` from the
  repository root.
