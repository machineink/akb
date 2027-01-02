# akb-server

An [OCI Distribution v1.1](https://github.com/opencontainers/distribution-spec) registry for
OKF/AI-XF knowledge bundles that also serves the bundles it holds as an AI-XF federation
(`/akb/v1/`). Every flag has an `AKB_SERVER_*` environment variable; `akb-server --help` lists
them all.

```bash
akb-server --storage ./registry                     # same as `akb-server serve --storage ./registry`
akb-server gc --storage ./registry --dry-run        # one garbage collection, JSON report
```

## Storage

| `--storage` (`AKB_SERVER_STORAGE`) | Backend |
|---|---|
| `<dir>` | local directory (atomic temp + rename writes) |
| `s3://<bucket>[/<prefix>]` | S3-compatible bucket |
| `r2://<bucket>[/<prefix>]` | Cloudflare R2 (endpoint `https://<account>.r2.cloudflarestorage.com`) |
| `--memory` (`AKB_SERVER_MEMORY`) | process memory (tests) |

S3 / R2 options:

| Flag | Environment | Default |
|---|---|---|
| `--s3-endpoint` | `AKB_SERVER_S3_ENDPOINT` | AWS for `s3://`; the R2 account endpoint for `r2://` |
| `--s3-region` | `AKB_SERVER_S3_REGION` | `auto` (AWS without an endpoint: `AWS_REGION`, else `us-east-1`) |
| `--s3-access-key-id` | `AKB_SERVER_S3_ACCESS_KEY_ID` | `AWS_ACCESS_KEY_ID` |
| `--s3-secret-access-key` | `AKB_SERVER_S3_SECRET_ACCESS_KEY` | `AWS_SECRET_ACCESS_KEY` |
| `--r2-account-id` | `AKB_SERVER_R2_ACCOUNT_ID` | required for `r2://` without `--s3-endpoint` |
| `--s3-allow-http` | `AKB_SERVER_S3_ALLOW_HTTP` | off (emulators need it) |
| `--s3-path-style[=BOOL]` | `AKB_SERVER_S3_PATH_STYLE` | true with a custom or R2 endpoint, false for AWS |
| `--s3-part-size` | `AKB_SERVER_S3_PART_SIZE` | 8 MiB (at least 5 MiB) |

The bucket holds the filesystem layout as keys under the prefix (`blobs/`, `repositories/`,
`uploads/`, `state/`). Only R2's S3 subset is used: PutObject, GetObject with Range,
HeadObject, DeleteObject(s), ListObjectsV2, CopyObject and multipart uploads. Uploads stream
into one multipart upload whose parts all have exactly `--s3-part-size` bytes except the last
(R2 requires equal parts); finalizing verifies the digest and copies the object to its content
address (CopyObject, so blobs up to 5 GiB). Every tag, manifest and blob link is its own
object, so concurrent writers never rewrite a shared index (a tag write is atomic; the last
writer wins, as pushing a tag means). The federation state document and upload sessions
assume one writing instance per prefix.

## Federation index

Every pushed AI-XF bundle is verified, unpacked under `akb-index/<alg>/<hex>/bundle` (in the
storage directory, or a temporary directory for `--memory` and S3), loaded and checked against
the push policy (`--namespace-policy`, `--require-level`, `--reject-invalid`,
`--bundle-digest`). The layer is streamed from storage into a spool file while it is hashed,
then unpacked from it, so memory use does not grow with the bundle; `--max-bundle-size`
(`AKB_SERVER_MAX_BUNDLE_SIZE`, default 256 MiB) caps it. A refused push answers
`400 MANIFEST_INVALID` and leaves neither its unpacked directory nor, when the repository holds
no manifest, the repository itself behind.

- **Held version:** the newest *push* of a namespace is held, not the highest version, so
  re-pushing an old tag makes it current again. Its `tags` are every tag of the repository that
  points at it.
- **Deleting the held manifest** falls back to the remaining bundle of that namespace tagged in
  the same repository (tagged `latest`, else the newest `org.opencontainers.image.created`),
  checked against the policy again; without one, the namespace is no longer held.
- **Ownership:** a namespace held from repository *R* is federated from another repository only
  when the pusher's credential may also push to *R* or to `<prefix>/<namespace>` (an issued
  token counts with the configured secret it was issued for). This matters under
  `--namespace-policy any`: without it, a token scoped to `team/*` could take over any
  namespace. Without tokens every pusher may push everywhere, so keep `match` for registries
  shared by teams.

## Garbage collection

`akb-server gc --storage … [--dry-run] [--grace 1h] [--upload-ttl 24h]` and, in a running server,
`--gc-interval <duration>` (`AKB_SERVER_GC_INTERVAL`) with `--gc-grace` (`AKB_SERVER_GC_GRACE`,
default `1h`). Mark and sweep: every manifest of every repository marks itself, its config,
layers, subject and index children (recursively); referrers are manifests and mark themselves.
Unreferenced blobs and repository blob links older than the grace period are deleted, so
uploads whose manifest is not pushed yet survive. Repositories left without any link leave
`_catalog`. Unpacked federation index entries (`akb-index/<alg>/<hex>/` of a directory storage,
the server's own index otherwise) whose manifest no repository holds are removed after the
grace period too. The one-off `gc` also deletes upload sessions idle for longer than
`--upload-ttl`; it refuses `--memory` (always empty) and a `--storage` directory that does not
exist (it never creates one). The report:

```json
{"dry_run": false, "grace_seconds": 3600, "repositories": 3, "manifests_scanned": 7,
 "blobs_scanned": 20, "blobs_kept": 18, "blobs_deleted": 2, "bytes_freed": 5120,
 "links_removed": 2, "deleted": ["sha256:…", "sha512:…"], "index_entries_removed": 1,
 "uploads_deleted": 0}
```

In a server, collection holds a write lock that manifest PUTs, upload finalizes and mounts
hold for reading, so it is safe while serving. A standalone `gc` against a storage that a server
is using relies on the grace period alone (a push that reuses an old unreferenced blob can then
fail with `MANIFEST_BLOB_UNKNOWN` and is retried by the client).

## Upload sessions

Sessions idle for longer than `--upload-ttl` (`AKB_SERVER_UPLOAD_TTL`, default `24h`) are
deleted by a background reaper; any request on an expired session gets
`404 BLOB_UPLOAD_UNKNOWN`. Durations: `ms`, `s`, `m`, `h`, `d` terms (`1h30m`), or seconds.

## Tokens and scopes

- `--token` / `AKB_SERVER_TOKENS` (comma-separated): a plain `<secret>` has full access;
  `<name>:<secret>:<scope>[,<scope>]` with scopes `pull:<pattern>` / `push:<pattern>`, e.g.
  `ci:s3cret:push:kb/*,pull:*`. A scope item extends the scoped token before it; one that
  follows no scoped token (`plain,pull:*`) is refused at startup instead of becoming a secret.
- `--tokens-file` / `AKB_SERVER_TOKENS_FILE`, or the same list inline in `--tokens-json` /
  `AKB_SERVER_TOKENS_JSON` (JSON or YAML): `[{token, name?, push: [patterns], pull: [patterns]}]`.
- Patterns: a repository, `<prefix>/*` (any depth below it) or `*`. Push implies pull.

Writes need push access to the repository; with `--private`, reads need pull access, the
catalog lists only pullable repositories and the federation API needs pull access to every
repository holding a federated bundle. `GET /akb/v1/token?service=akb-server&scope=repository:<name>:pull,push`
(Basic credentials, password = a secret) issues a one-hour token limited to the intersection
of the requested and allowed scopes (Docker token flow, used by oras and docker). `POST
/akb/v1/token` takes the OAuth2 form (`grant_type=password&username=…&password=<secret>&scope=…`,
or the request's credentials without `grant_type`; other grants get `400
unsupported_grant_type`). Secrets are compared in constant time. Refusals:
`401` with `WWW-Authenticate: Bearer realm=…,service="akb-server",scope=…` without credentials;
`401 … error="insufficient_scope"` for an issued token lacking the scope (the client exchanges
again); `403 DENIED … error="insufficient_scope"` for a configured secret lacking it. Token
values are never logged.

## Public URL behind a proxy

Federation refs, token realms (`WWW-Authenticate`) and `Location` headers name the public
base URL: `--public-url` (`AKB_SERVER_PUBLIC_URL`) when set. Otherwise
`--trust-forwarded-headers` (`AKB_SERVER_TRUST_FORWARDED_HEADERS`) takes the scheme from
`X-Forwarded-Proto` (`http` or `https`, else `http`) and the host from `X-Forwarded-Host`
(else `Host`); the first value of a comma-separated list is used, and `Location` headers
become absolute (`<scheme>://<host>/v2/…`). Without either, the base is `http://<Host>` and
`Location` headers are relative. A `Host` or `X-Forwarded-Host` that is not a plain
`host[:port]` is ignored (the listen address stands in), and `--public-url` must be an
`http(s)://` URL with a plain host, checked at startup. Set the flag only behind a proxy that overwrites these
headers (the Cloudflare Worker does).

## Metrics

`GET /metrics` serves Prometheus text. With `--metrics-token` (`AKB_SERVER_METRICS_TOKEN`) it
requires `Authorization: Bearer <token>` and answers `401` otherwise; unset, it is open. The
token is never logged or shown by `--help`. Besides the `/v2` request metrics
(`akb_http_requests_total`, `akb_http_request_duration_seconds`), `/akb/v1` requests are counted
and timed as `akb_api_requests_total` and `akb_api_request_duration_seconds` (labels: route
pattern, method, status), and `akb_bundles_held` gauges the federation index.

## Referrers and validation reports

`GET /v2/<name>/referrers/<digest>` (with the `artifactType` filter) lists every manifest
whose `subject` is the digest, and a push of such a manifest is answered with `OCI-Subject`.
`--disable-referrers-api` (`AKB_SERVER_DISABLE_REFERRERS_API`, for interoperability tests)
makes the server behave like a registry without the API: the endpoint answers `404` and
`OCI-Subject` is omitted, so clients (`akb attach`, `oras attach`) maintain the referrers tag
schema (`sha512-<first 64 hex>` tags holding an image index) and `akb discover` /
`oras discover` read it.

With `--attach-reports` (`AKB_SERVER_ATTACH_REPORTS`), every pushed AI-XF bundle gets a
validation report referrer (`application/vnd.akb.validation-report.v1+json`, sha512 like the
bundle) before the push is answered: OKF, AI-XF, LinkML and SHACL findings, the conformance
level, the bundle digest, evaluated at the bundle's `generated` (the same document
`akb push --attach-report` attaches). Its annotations are `vnd.akb.report.producer:
akb-server`, `vnd.akb.report.errors`, `vnd.akb.report.warnings`, `vnd.akb.report.aixf-level`
and `org.opencontainers.image.created`. A bundle that already has a server report is not
reported again. Under `--disable-referrers-api` the server also updates the referrers tag.

`GET /akb/v1/bundles` and `/akb/v1/bundles/<namespace>` list, per held bundle:

- `referrers`: `[{digest, artifactType, annotations}]` (reports, signatures, SBOMs, …);
- `report`: the validation report referrer's summary `{digest, producer, created, errors,
  warnings, aixf_level}` (the server's own when there are several), or `null`.

On `/akb/v1/bundles/<namespace>`, the server's own OKF + AI-XF findings, which were
previously returned as `report`, are now returned as `validation`:
`{findings, errors, warnings, infos, spec_version}`.

## Bundle views

Read-only views of one held bundle for browsers such as the
[ontology viewer](../../apps/ontology-viewer/README.md). They are JSON only, answer `404` with
the `validation` envelope for a namespace that is not held, and need pull access under
`--private` like the rest of `/akb/v1`. The graph and the ontology view are computed when the
bundle is loaded into the index, so requests only serialise them.

- `GET /akb/v1/bundles/<namespace>` adds `describe: {by_type, by_tag, by_status, by_trust}`
  (concept counts).
- `GET /akb/v1/bundles/<namespace>/graph`: `{namespace, nodes, edges}`. A node is
  `{id, ref, type, title, status, trust_tier}`; an edge of
  `akb_aixf::links::typed_graph` is `{from, to, rel, origin, tier?, state?}` with `origin`
  `declared`, `inverse` or `body`, and `to` `{id}` in the bundle, `{namespace, id}` in another
  bundle or `{id, unresolved: true}` (the value as written).
- `GET /akb/v1/bundles/<namespace>/ontology`: from the layer's `.okf/ontology.yaml`,
  `ontologies` (`{prefix, iri, title, version, classes, properties, error?}`), `mappings` (one
  per mapped type of the bundle: `{type, class, curie, label?, concepts}`, `class` expanded to
  an IRI), `coverage` (`{coverage_pct, unmapped_count, types, overrides}`), and `trees.owl` and
  `trees.skos` of nodes `{iri, curie, label?, children, repeated?}`. The OWL tree is the
  `rdfs:subClassOf` hierarchy of the classes in use (type mappings and `x-okf-class`
  overrides) and their ancestors that a registered ontology defines as classes. The SKOS tree
  holds the `skos:Concept`s of the registered ontologies and the bundle's own RDF files
  (`.ttl`, `.nt`, `.rdf`, `.owl`) by `skos:broader`/`skos:narrower`; concept schemes are roots,
  and a concept without a broader concept sits under the schemes it is a top concept of or,
  failing that, in. A node with several parents appears under each, with its children at the
  first occurrence only (later ones carry `repeated: true`). An unreadable registry gives
  `error` and empty lists.
- `GET /akb/v1/bundles/<namespace>/versions`: `{namespace, repository, versions}`, one entry
  per tag of the held bundle's repository that names an AI-XF bundle of the namespace, newest
  `org.opencontainers.image.created` first: `{tag, digest, created?, pushed_at?, held, level?,
  report?}`. `pushed_at` is known for the held version only; `level` is the held version's
  conformance level, else its report's; `report` is the summary described above.
- `GET /akb/v1/bundles/<namespace>/reports/<digest>`: the validation report referrer of that
  bundle manifest (the server's own when there are several) as stored, with
  `Content-Type: application/vnd.akb.validation-report.v1+json`. `400` for a malformed digest,
  `404` when the digest is not a bundle manifest of the namespace or has no report.
- `GET /akb/v1/concepts/<namespace>/<id>` adds `backlinks`, the concepts of every held bundle
  that link to it by a declared or body edge or name it in `superseded_by`
  (`[{from, ref, rel, title}]`, sorted by `ref` and `rel`), and `successors`, the refs of its
  successor chain when it is deprecated (cut at a cycle; a qualified successor in another
  bundle ends it).

## JSON-LD and schemas

`GET /akb/v1/concepts/<namespace>/<id>` and `GET /akb/v1/bundles/<namespace>` answer with
JSON-LD (`Content-Type: application/ld+json`) when the request's `Accept` prefers
`application/ld+json`: it is listed with `q > 0` and a higher `q` than `application/json`, or
the same `q` and listed first (`*/*` counts for neither). Otherwise, as without `Accept`, they
answer with the JSON documents described above, unchanged. Both send `Vary: accept`; errors
stay JSON envelopes.

- A concept is one node with an embedded `@context` (the LinkML JSON-LD context's terms for
  the classes it uses): `@id` (`bundle:<concept id>`, `bundle:` = `urn:okf:<namespace>/`),
  `@type` (its LinkML class, the rest of the `is_a` chain, and the ontology class its
  `x-okf-class` override or type maps to when the pushed layer carries `.okf/ontology.yaml`),
  its frontmatter properties, body, derived facts (`okf:trustTier`, `okf:effectiveStatus`,
  `okf:stale`) and outgoing links as `{"@id": …}` references.
- A bundle is its `okf:Bundle` node: title, description, license, OKF version and
  `okf:hasConcept` listing every concept with its `@type`, `okf:conceptId`, `title` and `type`.

The embedded LinkML schemas and their generated artifacts are served under
`/akb/v1/schemas/` (public, also under `--private`: they are the same for every server):

| Route | Content | `Content-Type` |
|---|---|---|
| `/akb/v1/schemas/okf`, `/akb/v1/schemas/aixf` | LinkML YAML | `application/yaml` |
| `/akb/v1/schemas/{okf,aixf}.jsonld` | JSON-LD context | `application/ld+json` |
| `/akb/v1/schemas/{okf,aixf}.json` | JSON Schema (2020-12) | `application/schema+json` |
| `/akb/v1/schemas/{okf,aixf}.shacl.ttl` | SHACL shapes | `text/turtle` |

Any other name answers `404` with a JSON error envelope.

## Manifest content negotiation

Manifests are served as pushed. When the request's `Accept` excludes the stored media type
(the most specific matching range, exact over `<type>/*` over `*/*`, has `q = 0`, or none
matches; the `q` name is case-insensitive), the answer is `404 MANIFEST_UNKNOWN`: the
registry does not convert formats, the distribution-spec has no `406` error code, and the
reference registry answers the same way. Without `Accept`, the stored bytes are returned.

## Bundle digests

`--bundle-digest sha512|any` (`AKB_SERVER_BUNDLE_DIGEST`, default `sha512`) applies to AI-XF
bundle manifests only: under `sha512`, the manifest and its bundle layer must be sha512 digests
(the config is the OCI empty descriptor, whose digest stays sha256)
(`akb push` produces them by default; `akb push --digest-algorithm sha256` is the opt-out for
registries that only take sha256). A bundle manifest pushed by tag is addressed with its layer's
algorithm, so `oras copy` keeps the sha512 digest. Federation pins are then sha512 and
`akb federation pull` caches them under `.akb/oci/sha512/<hex>/`. The AI-XF canonical content
hash stays sha256. Uploads honour `POST …/blobs/uploads/?digest-algorithm=sha512`.

## Testing

```bash
cargo test -p akb-server                          # S3 variants skip without an endpoint
eval "$(scripts/s3-emulator.sh start)"            # moto on a free port; exports AKB_TEST_S3_*
cargo test -p akb-server                          # now also against S3
scripts/s3-emulator.sh stop
scripts/oci-conformance.sh                        # distribution-spec suite, filesystem storage
AKB_CONFORMANCE_STORAGE=s3 scripts/oci-conformance.sh   # the same on the S3 emulator
scripts/oras-interop.sh                           # oras <-> akb, sha512 bundles, referrers (API and tag schema), scoped tokens
```
