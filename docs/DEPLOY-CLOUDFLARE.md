# Deploying akb-server on Cloudflare

This guide runs `akb-server` on Cloudflare with three pieces:

- a **Worker**, which receives every request;
- a **Container** running the `akb-server` image, which the Worker controls through a Durable Object;
- an **R2 bucket**, which holds all registry state: blobs, manifests, tags and upload sessions.

Cloudflare terminates TLS. The container is disposable: it goes to sleep when idle, and on the next request it starts again and reloads its federation index from R2.

The files:

| Path | What it is |
|---|---|
| [`Dockerfile`](../Dockerfile) | Multi-stage build. The runtime is `gcr.io/distroless/cc-debian13:nonroot`, which provides glibc and CA certificates and runs as a non-root user. The image is `linux/amd64` and listens on `0.0.0.0:8080`. |
| [`deploy/cloudflare/wrangler.jsonc`](../deploy/cloudflare/wrangler.jsonc) | Worker, Container, Durable Object, vars and required secrets. |
| [`deploy/cloudflare/src/index.ts`](../deploy/cloudflare/src/index.ts) | The Worker and the `AkbRegistry` Durable Object that starts, readies, routes to and upgrades the container. |
| [`.github/workflows/deploy-cloudflare.yml`](../.github/workflows/deploy-cloudflare.yml) | CI deploy, run by hand (`workflow_dispatch`); release tags never deploy. It skips cleanly when no Cloudflare secrets are set. |
| [`scripts/smoke-test.sh`](../scripts/smoke-test.sh) | End-to-end check of any akb-server URL, local or deployed. |
| [`deploy/cloudflare-viewer/`](../deploy/cloudflare-viewer/), [`apps/ontology-viewer/Dockerfile`](../apps/ontology-viewer/Dockerfile), [`scripts/viewer-smoke.sh`](../scripts/viewer-smoke.sh) | The optional [ontology viewer](#the-ontology-viewer) in front of the registry. |

## Architecture

```
  akb / oras / crane / curl
          │  HTTPS (TLS terminated by Cloudflare; custom domain or *.workers.dev)
          ▼
 ┌──────────────────────────┐
 │ Worker  akb-registry     │  adds X-Forwarded-Host/-Proto/-For, streams the body,
 │ (src/index.ts)           │  routes *every* request to one Durable Object
 └────────────┬─────────────┘
              │ env.AKB_REGISTRY.getByName("registry").fetch(request)
              ▼
 ┌──────────────────────────┐
 │ Durable Object           │  ctx.container.start({ image, instance, env, enableInternet })
 │ AkbRegistry "registry"   │  waits for GET /readyz, sets the inactivity timeout,
 │                          │  drains (SIGTERM) and replaces the container on image change
 └────────────┬─────────────┘
              │ ctx.container.getTcpPort(8080).fetch(...)   (plain HTTP, Host preserved)
              ▼
 ┌──────────────────────────┐
 │ Container  akb-server    │  OCI Distribution v1.1 (/v2/), AI-XF federation (/akb/v1/),
 │ (Dockerfile, amd64)      │  /healthz, /readyz, /metrics; JSON logs; OTLP traces
 └────────────┬─────────────┘
              │ S3 API over HTTPS (AKB_SERVER_STORAGE=r2://<bucket>[/<prefix>])
              ▼
 ┌──────────────────────────┐            ┌────────────────────────┐
 │ R2 bucket  akb-registry  │            │ OTLP collector (opt.)  │◀── traces
 └──────────────────────────┘            └────────────────────────┘
```

### Why one container

Every request goes to one named instance, `registry`. Several instances over one bucket would cause two problems:

- **Racing writes.** Tag updates, chunked upload sessions and garbage collection assume a single writer.
- **Stale federation views.** Each instance keeps an in-memory federation index that only sees the pushes it handled itself.

R2 holds the state, so one instance loses nothing when it sleeps or moves. A knowledge registry gets modest traffic, and one `standard-1` instance serves it comfortably.

**Scaling path.** Keep all writes (`POST`, `PUT`, `PATCH` and `DELETE` on `/v2/`) on the `registry` instance. Route `GET` and `HEAD` across a small fixed pool of read-only instances, named `reader-0…n`, started with `AKB_SERVER_READ_ONLY=true`. This is the fixed-pool pattern from [Scaling and Routing](https://developers.cloudflare.com/containers/configuration/scaling-and-routing/). Readers only see new pushes after they reload their federation index, which happens when they start. Restart them after each push, or give them a short inactivity timeout. The Worker does not do this today.

### Durable Object Container API and the `durable_object` scheduling policy (beta)

The Worker uses the Durable Object Container API directly: `ctx.container.start()`, `getTcpPort()`, `setInactivityTimeout()`, `inspect()`, `signal()` and `destroy()`.

- **No `@cloudflare/containers`.** That package and its `Container` class are deprecated. See [Migrate from the Container class to the Durable Object Container API](https://developers.cloudflare.com/containers/guides/migrate-to-durable-object-container-api/) (dateModified 2026-12-03).
- **`durable_object` policy.** The container application sets `"scheduling_policy": "durable_object"`. This policy is in **public beta**. The `default` policy, which you also get by omitting the field, is **deprecated**. See [Scheduling Policies](https://developers.cloudflare.com/containers/configuration/scheduling-policy/) (dateModified 2026-12-08) and the [Wrangler `containers` reference](https://developers.cloudflare.com/workers/wrangler/configuration/#containers) (dateModified 2026-12-29).

What the policy changes:

- **Image and instance size are chosen in code.** The Durable Object passes them to `start()`. Wrangler builds `../../Dockerfile` and exposes the digest-pinned reference as `ctx.container.images.akb_server`.
- **No `instance_type`, `max_instances` or rollout settings.** Wrangler rejects these fields for this policy. Running instances count against account limits only.
- **Upgrades run in application code.** A deploy restarts the Durable Object but not its container. On its first request the Durable Object compares `inspect().image` with the configured image. If they differ, it sends `SIGTERM`: akb-server shuts down gracefully and finishes in-flight requests within 30 s, then is destroyed if it has not exited. The container then starts on the new image.
- **The policy is immutable for the application.** See the fallback subsection below before you deploy.
- **The Durable Object class uses top-level `exports` with SQLite storage,** not the legacy `migrations` array. The [configuration docs](https://developers.cloudflare.com/containers/configuration/wrangler/) (dateModified 2026-12-03) say not to mix `exports` and `migrations`.

#### Fallback: default scheduling policy (deprecated)

Some accounts may not have the beta `durable_object` policy. On those, the same Worker can run under the deprecated `default` policy, which uses the `@cloudflare/containers` `Container` class. This configuration is not shipped. It is a sketch:

```jsonc
// wrangler.jsonc
"containers": [{
  "class_name": "AkbRegistry",
  "image": "../../Dockerfile",
  "image_build_context": "../..",
  "instance_type": "standard-1",
  "max_instances": 1
}],
"durable_objects": { "bindings": [{ "name": "AKB_REGISTRY", "class_name": "AkbRegistry" }] },
"migrations": [{ "tag": "v1", "new_sqlite_classes": ["AkbRegistry"] }]   // instead of "exports"
```

```ts
// src/index.ts  (npm i @cloudflare/containers)
import { Container, getContainer } from "@cloudflare/containers";
export class AkbRegistry extends Container<Env> {
  defaultPort = 8080;
  sleepAfter = "15m";
  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.envVars = { /* same AKB_SERVER_* / OTEL_* map as containerEnv() */ };
  }
}
export default {
  fetch: (request: Request, env: Env) => getContainer(env.AKB_REGISTRY, "registry").fetch(request),
};
```

Under this policy, `wrangler deploy` rolls out image changes. Tune the rollout with `--containers-rollout=immediate|gradual` (see [Rollouts](https://developers.cloudflare.com/containers/configuration/rollouts/)). The class has no `/readyz` gate, so the first requests after a cold start can see an empty federation until the index is loaded.

The scheduling policy cannot be changed on an existing application. Moving between policies means a new container application, and therefore a new Durable Object class name and migration.

## Prerequisites

1. **A Cloudflare account on the Workers Paid plan.** Containers require it.
2. **An R2 bucket:**

   ```bash
   npx wrangler r2 bucket create akb-registry
   ```

   You can add `--location <hint>` or `--jurisdiction eu`. Keep the bucket private, with no public `r2.dev` access.
3. **An R2 API token** with **Object Read & Write**, scoped to that bucket only. Create it under R2 → Manage API tokens. Record the **Access Key ID** and **Secret Access Key** ([R2 API tokens](https://developers.cloudflare.com/r2/api/tokens/), dateModified 2026-12-23). If you create the token through the API, the Secret Access Key is the SHA-256 hex digest of the token value, not the raw value.
4. **Node.js 22.19 or later, plus Docker or another Docker-compatible engine** on the machine that deploys. `wrangler deploy` builds the image with `docker build --platform linux/amd64`.
5. **A logged-in Wrangler:** `npx wrangler login`, or set `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`.

Cloudflare now recommends its `cf` CLI for new projects. This deployment uses Wrangler and `wrangler.jsonc`, which remain supported.

## Deploy step by step

```bash
cd deploy/cloudflare
npm ci
npm run check            # wrangler types + tsc --noEmit
npm run build            # offline: wrangler deploy --dry-run --outdir dist --containers-rollout=none
```

1. **Configure.** Edit `wrangler.jsonc`:
   - `vars.AKB_SERVER_STORAGE`: `r2://<bucket>[/<prefix>]`.
   - `vars.AKB_SERVER_PUBLIC_URL`: the URL clients will use.
   - Optionally a custom domain (see below).

   Or pass any var at deploy time with `--var KEY:VALUE`.
2. **Set the secrets.** The R2 keys are required, and `wrangler deploy` refuses to deploy without them (`secrets.required`). Without a push token, the Worker refuses to start the container.

   For the first deploy, upload them together with the Worker from an uncommitted JSON file. Secrets missing from the file keep their current values. CI uses this method.

   ```bash
   umask 077; cat > /tmp/akb-secrets.json <<'EOF'
   { "AKB_SERVER_S3_ACCESS_KEY_ID": "…", "AKB_SERVER_S3_SECRET_ACCESS_KEY": "…",
     "AKB_SERVER_TOKENS": "…" }
   EOF
   ```

   Later, change single secrets on the deployed Worker. Each `secret put` deploys a new version:

   ```bash
   npx wrangler secret put AKB_SERVER_TOKENS_JSON
   ```
3. **Deploy:**

   ```bash
   npx wrangler deploy --var AKB_SERVER_R2_ACCOUNT_ID:<account-id> --secrets-file /tmp/akb-secrets.json
   rm /tmp/akb-secrets.json
   ```

   Wrangler builds the image, pushes it to the Cloudflare registry, which is backed by R2, and uploads the Worker. The first deploy can take several minutes while the image is provisioned. During that time the Worker URL can answer before container routes do ([Deploy Containers](https://developers.cloudflare.com/containers/guides/deploy/), dateModified 2026-12-03).
4. **Verify:**

   ```bash
   ../../scripts/smoke-test.sh https://akb-registry.<subdomain>.workers.dev "$TOKEN"
   npx wrangler containers list
   npx wrangler containers images list
   ```

### CI (GitHub Actions)

`.github/workflows/deploy-cloudflare.yml` runs only on `workflow_dispatch`, so a deploy is always a deliberate action; pushing a `v*` tag builds release binaries and packages but does not deploy. To deploy a specific release, choose its tag as the ref when you run the workflow.

The `gate` job checks for the `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` repository secrets. If either is missing, it ends successfully with a notice. Otherwise the `deploy` job:

1. builds the image with `docker buildx --platform linux/amd64` into the runner's Docker engine, so Wrangler reuses the layers;
2. smoke-tests the image locally with `--memory`;
3. runs `npm ci` and `npm run check`;
4. writes the provided secrets to a temporary JSON file and runs `wrangler deploy --secrets-file …` with `AKB_SERVER_R2_ACCOUNT_ID` set (and `AKB_SERVER_PUBLIC_URL`/`AKB_SERVER_STORAGE` when those variables are defined);
5. runs `scripts/smoke-test.sh` against the deployed URL.

The deployed URL is the `AKB_PUBLIC_URL` variable, or the `*.workers.dev` URL that Wrangler prints.

| GitHub secret / variable | Use |
|---|---|
| `CLOUDFLARE_API_TOKEN` (secret) | Account permissions: Workers Scripts Edit, Containers Edit, Account Settings Read. Zone permission: Workers Routes Edit, only for a custom domain. |
| `CLOUDFLARE_ACCOUNT_ID` (secret) | Target account. Also the default R2 account. |
| `AKB_SERVER_S3_ACCESS_KEY_ID`, `AKB_SERVER_S3_SECRET_ACCESS_KEY` (secrets) | R2 credentials. Uploaded as Worker secrets when set. |
| `AKB_SERVER_TOKENS`, `AKB_SERVER_TOKENS_JSON`, `OTEL_EXPORTER_OTLP_HEADERS` (secrets) | Uploaded when set. |
| `AKB_SMOKE_TOKEN` (secret) | Push token for the smoke test. Default: the first entry of `AKB_SERVER_TOKENS`. Required when only `AKB_SERVER_TOKENS_JSON` is used. |
| `AKB_PUBLIC_URL`, `AKB_SERVER_STORAGE`, `AKB_R2_ACCOUNT_ID` (variables) | Optional overrides. |

## Configuration reference

The Worker forwards every non-empty string binding named `AKB_SERVER_*` or `OTEL_*`, plus `RUST_LOG`, into the container's environment through `ctx.container.start({ env })`. Vars and secrets are forwarded the same way. It always sets `AKB_SERVER_LISTEN=0.0.0.0:8080`.

A running container keeps the environment it started with. After you change a var or secret, the new value applies on the container's next start. A deploy triggers one: the image check replaces the container when the image changed, and in any case the container restarts after it sleeps. To force a restart, redeploy with a changed image.

| Name | Kind | Default here | Meaning |
|---|---|---|---|
| `AKB_SERVER_STORAGE` | var | `r2://akb-registry` | `r2://<bucket>[/<prefix>]`. Everything the registry stores lives here. |
| `AKB_SERVER_R2_ACCOUNT_ID` | var | (set at deploy) | Account that owns the bucket. The endpoint is `https://<account>.r2.cloudflarestorage.com`. |
| `AKB_SERVER_S3_ACCESS_KEY_ID`, `AKB_SERVER_S3_SECRET_ACCESS_KEY` | **secret** (required) | none | R2 API token with Object Read & Write on the bucket. |
| `AKB_SERVER_S3_REGION` | var | `auto` (akb-server) | Rarely needed for R2. |
| `AKB_SERVER_PUBLIC_URL` | var | empty | Public base URL, for example `https://registry.example.com` (must be `http(s)://` with a plain host; checked at startup). Federation `ref`s and the `WWW-Authenticate` token realm use it. When it is empty, akb-server falls back to `http://<Host>` (a `Host` that is not a plain `host[:port]` is ignored). The Worker preserves the `Host` header, but the scheme is `http`, so set this for HTTPS clients. |
| `AKB_SERVER_TOKENS` | **secret** | none | Comma-separated bearer tokens with full push (and, with `--private`, pull) rights, or `<name>:<secret>:<scope>` entries. A `pull:`/`push:` item that follows no scoped entry is refused at startup (it would otherwise be a guessable secret). |
| `AKB_SERVER_TOKENS_JSON` | **secret** | none | Scoped tokens, inline, using the `--tokens-file` schema: `[{"token": "…", "push": ["kb/team-*"], "pull": ["kb/*"]}]`. `AKB_SERVER_TOKENS_FILE` (the path form) is not used on Cloudflare because the container disk is ephemeral. Size limits: a Worker secret holds at most **5 KB** ([Workers limits](https://developers.cloudflare.com/workers/platform/limits/#environment-variables), dateModified 2026-12-22), and a container environment variable at most 16,000 bytes (name plus value; 640,000 bytes in total, per [Containers limits](https://developers.cloudflare.com/containers/platform/limits/#environment-variable-limits)). The 5 KB Worker limit is the one that binds. |
| `AKB_ALLOW_ANONYMOUS_PUSH` | var (Worker only) | `false` | The Worker refuses to start the container without `AKB_SERVER_TOKENS`/`AKB_SERVER_TOKENS_JSON` unless this is `true` or `AKB_SERVER_READ_ONLY` is set. |
| `AKB_SERVER_PRIVATE` | var | unset | `true` requires a token for pulls and the federation API too. |
| `AKB_SERVER_READ_ONLY` | var | unset | `true` refuses all writes. Use it for read replicas or a backup window. |
| `AKB_SERVER_NAMESPACE_POLICY` | var | `match` | `match`: `kb/<ns>` must declare namespace `<ns>` (AI-XF §9.1). `any`: any repository is accepted, but a namespace already held from one repository is only taken over by a pusher that may also push to the holding repository or to `kb/<ns>`. Keep `match` when teams share the registry. |
| `AKB_SERVER_BUNDLE_DIGEST` | var | `sha512` | `sha512`: the manifest and the bundle layer of AI-XF bundles must use `sha512:` digests (what `akb push` produces by default; the config stays the OCI empty descriptor, whose digest is sha256); other OCI artifacts may use sha256. `any`: accept sha256 bundles too (for `akb push --digest-algorithm sha256` or third-party tools). Federation manifests pin bundles by `sha512:` digests. |
| `AKB_SERVER_ATTACH_REPORTS` | var | `true` | Generate a validation report (OKF, AI-XF level, LinkML, SHACL findings) for each pushed AI-XF bundle and store it as an OCI referrer (`application/vnd.akb.validation-report.v1+json`). Consumers check it with `akb discover` or `akb federation pull --require-report`. |
| `AKB_SERVER_TRUST_FORWARDED_HEADERS` | var | `true` | Derive the public scheme and host from the Worker's `X-Forwarded-Proto`/`X-Forwarded-Host` when `AKB_SERVER_PUBLIC_URL` is empty, so token realms and `Location` headers use `https://`. |
| `AKB_SERVER_METRICS_TOKEN` | secret | (unset) | When set, `/metrics` requires `Authorization: Bearer <token>`; otherwise it is public. |
| `AKB_SERVER_REQUIRE_LEVEL` | var | unset | Reject AI-XF bundles below conformance level 0–3. |
| `AKB_SERVER_REJECT_INVALID` | var | unset | `true` rejects bundles with OKF/AI-XF validation errors. |
| `AKB_SERVER_MAX_BLOB_SIZE` | var | 1 GiB | Largest accepted blob. |
| `AKB_SERVER_MAX_BUNDLE_SIZE` | var | 256 MiB | Largest AI-XF bundle layer the federation index unpacks (bigger bundle pushes are refused). Layers are streamed to the container disk, so memory use does not grow with the bundle. |
| `AKB_SERVER_REPO_PREFIX`, `AKB_SERVER_FEDERATION`, `AKB_SERVER_PRECEDENCE`, `AKB_SERVER_VOCAB_TYPES`, `AKB_SERVER_VOCAB_RELS`, `AKB_SERVER_API_TIMEOUT` | var | akb-server defaults | Federation settings; see `akb-server --help`. |
| `AKB_SERVER_GC_INTERVAL` | var | `6h` | Background garbage collection while the container is running (see GC below). |
| `AKB_SERVER_UPLOAD_TTL` | var | `24h` | Abandoned upload sessions idle for longer than this are removed (by the running server, and by the one-off `akb-server gc`). |
| `AKB_SERVER_LOG_FORMAT` | var | `json` | `json` (one object per line; best for Cloudflare logs) or `pretty`. |
| `RUST_LOG` | var | `info` | tracing filter, for example `info,akb_server=debug`. |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | var | empty | OTLP/HTTP collector base URL. akb-server appends `/v1/traces`. Empty: no trace export. |
| `OTEL_EXPORTER_OTLP_HEADERS` | **secret** | none | Collector auth, for example `authorization=Basic …` or `x-honeycomb-team=…`. |
| `AKB_CONTAINER_INSTANCE_TYPE` | var (Worker only) | `standard-1` | `lite`, `basic`, `standard-1`, `standard-2`, `standard-3` or `standard-4`. |
| `AKB_CONTAINER_SLEEP_AFTER_MINUTES` | var (Worker only) | `15` | Inactivity timeout, from 1 to 360 minutes (the `setInactivityTimeout` maximum is 6 h). |

### Custom domain

1. Uncomment `routes` in `wrangler.jsonc`: `[{ "pattern": "registry.example.com", "custom_domain": true }]`. The zone must be on Cloudflare. Cloudflare creates the DNS record and certificate ([Custom Domains](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/), dateModified 2026-12-22).
2. Set `AKB_SERVER_PUBLIC_URL` to `https://registry.example.com`.
3. Optionally set `"workers_dev": false` so that only the custom domain serves the registry.
4. Redeploy. Clients then use `AKB_REGISTRY=registry.example.com` or `--registry https://registry.example.com`.

## Observability

- **Worker and container logs.** With `observability.enabled`, the dashboard shows Worker logs and the container's stdout/stderr (akb-server's JSON lines) under Workers → Observability and under Containers. Logs are kept for 7 days and can be exported with Logpush ([Containers FAQ](https://developers.cloudflare.com/containers/faq/), dateModified 2026-12-03). From December 1, 2026, Container logs are billed at Cloudflare Observability pricing. Use `npx wrangler tail` for a live tail. The Durable Object logs readiness failures and image upgrades.
- **Traces.** Set `OTEL_EXPORTER_OTLP_ENDPOINT` (var) and, if needed, `OTEL_EXPORTER_OTLP_HEADERS` (secret). akb-server exports OTLP/HTTP spans (`service.name=akb-server`) to any collector: an OpenTelemetry Collector, Grafana Cloud, Honeycomb and so on.
- **Prometheus.** `/metrics` is served through the Worker URL. Two things to plan for:
  - **Access.** akb-server authenticates `/metrics` only when `AKB_SERVER_METRICS_TOKEN` is set. Protect the path with a WAF custom rule, or with Cloudflare Access and a service token for the scraper.
  - **Cost.** Every scrape is a request, so it keeps the container awake. A scrape interval shorter than `AKB_CONTAINER_SLEEP_AFTER_MINUTES` means the container never sleeps (see cost below). Prefer a long interval, an on-demand scrape, or OTLP traces plus Workers analytics.

  Each cold start resets the counters.
- **Health.** `/healthz` reports liveness. `/readyz` reports that the federation index is loaded. The Durable Object gates traffic on `/readyz` for up to 120 s after each start. A Docker `HEALTHCHECK` is not used: the image has no shell, and Cloudflare does not run it.

## Cost and limits

Sources: [Containers pricing](https://developers.cloudflare.com/containers/platform/pricing/) (dateModified 2026-12-07), [Containers limits](https://developers.cloudflare.com/containers/platform/limits/) (2026-12-21), [Workers limits](https://developers.cloudflare.com/workers/platform/limits/) (2026-12-22) and [R2 pricing](https://developers.cloudflare.com/r2/pricing/) (2026-12-30).

- **Instance types.** All types have ephemeral disk.

  | Type | vCPU | Memory | Disk |
  |---|---|---|---|
  | `lite` | 1/16 | 256 MiB | 2 GB |
  | `basic` | 1/4 | 1 GiB | 4 GB |
  | `standard-1` | 1/2 | 4 GiB | 8 GB |
  | `standard-2` | 1 | 6 GiB | 12 GB |
  | `standard-3` | 2 | 8 GiB | 16 GB |
  | `standard-4` | 4 | 12 GiB | 20 GB |

  Memory and disk are billed on what you provision; CPU is billed on active use. Rates are per 10 ms while the instance runs, and the Workers Paid plan includes 25 GiB-h of memory, 375 vCPU-min and 200 GB-h of disk per month.
  - **Always-on estimates** at these rates: `standard-1` costs roughly $26/month for memory plus about $1.40 for disk, plus CPU. `basic` costs roughly $6.25 plus about $0.70.
  - **Sleeping cuts this.** A container that sleeps most of the day costs a fraction of that.
  - **Sizing.** akb-server keeps the federation index in memory. `basic` suits small registries; move up if memory grows with the number of bundles.
- **`AKB_CONTAINER_SLEEP_AFTER_MINUTES` and cold starts.** A stopped container starts in roughly 1–3 s ([Lifecycle](https://developers.cloudflare.com/containers/concepts/architecture/), dateModified 2026-12-16). Add to that the federation index reload from R2, which grows with the number of bundles held. Shorter timeouts cost less but add more cold starts. Clients see a delayed first response, not an error. If startup exceeds 120 s, the client gets a `503` with `Retry-After`.
- **Request body size versus blob size.** Requests to a Worker on your domain are limited by the zone's plan: 100 MB on Free and Pro, 200 MB on Business, up to 5 GB on Enterprise. Larger requests get `413`. Responses (pulls) have no enforced limit. How clients fit under the limit:
  - **`akb push`** uploads any blob of 8 MiB or more as **chunked `PATCH` requests of 8 MiB**, so bundles far above 100 MB push fine.
  - **Other OCI clients** that use a single monolithic `PUT` (some `oras` and `crane` modes) fail with `413` on blobs above the plan limit. Use chunked uploads with those clients.
  - **`AKB_SERVER_MAX_BLOB_SIZE`** (1 GiB by default) still caps the total size of a blob.
- **Container disk** is ephemeral and starts fresh on every start. That is why all state is in R2. The image is about 40 MB (distroless base plus a 13 MB binary), well under any instance's disk.
- **Egress.** R2 charges no egress. Container egress is billed beyond the included allotment: $0.025/GB in North America and Europe after 1 TB. The pricing page states that "any egress to an R2 bucket is billed" at those rates, so blob pushes (container → R2) count. Pulls stream R2 → container → Worker → client.
- **R2 operations.**
  - **Class A** ($4.50 per million): `PutObject`, `ListObjects`, `CreateMultipartUpload`, `UploadPart` and others. Pushes, tag writes, GC listings and index reloads use these.
  - **Class B** ($0.36 per million): `GetObject` and `HeadObject`, used by pulls and existence checks.
  - **Deletes are free.**
  - **Storage** is $0.0185 per GB-month for Standard. The free tier is 10 GB-month, 1M Class A and 10M Class B operations.
- **Workers and Durable Objects** bill per request and duration in addition to the container.

## Garbage collection

Deleting manifests or moving tags leaves unreferenced blobs, and abandoned uploads leave partial sessions. There are two ways to collect them:

- **Periodic, in process.** Set `AKB_SERVER_GC_INTERVAL` (`6h` here) and `AKB_SERVER_UPLOAD_TTL` (`24h`), which apply the default grace period. The timer only runs while the container is awake. With a 15-minute inactivity timeout and light traffic, a 6 h interval may never fire, so also run GC one-off.
- **One-off, from anywhere with the R2 credentials.** Use the same image and the same environment:

  ```bash
  docker run --rm --platform linux/amd64 \
    -e AKB_SERVER_STORAGE=r2://akb-registry \
    -e AKB_SERVER_R2_ACCOUNT_ID=<account-id> \
    -e AKB_SERVER_S3_ACCESS_KEY_ID=… -e AKB_SERVER_S3_SECRET_ACCESS_KEY=… \
    akb-server gc          # see `akb-server gc --help`
  ```

  The one-off run deletes unreferenced blobs and links older than `--grace` (1h), and upload sessions idle for longer than `--upload-ttl` (`AKB_SERVER_UPLOAD_TTL`, 24h). It refuses `--memory`, and a `--storage` directory that does not exist.

  Run it at a quiet time. The grace period protects blobs uploaded moments ago that are not yet referenced by a manifest. You can schedule this as a cron job, for example a scheduled GitHub Actions workflow.

## Backup and restore

R2 does **not** support S3 object versioning (`PutBucketVersioning` is unsupported; see the [R2 S3 API compatibility](https://developers.cloudflare.com/r2/api/s3/api/) page, dateModified 2026-11-10). Back up by copying the bucket:

- **rclone** (≥ 1.59) with `provider = Cloudflare` and `endpoint = https://<account>.r2.cloudflarestorage.com`. Add `no_check_bucket = true` for bucket-scoped tokens ([rclone with R2](https://developers.cloudflare.com/r2/examples/rclone/)).

  ```bash
  rclone sync r2:akb-registry r2:akb-registry-backup --checksum   # or to another provider / local disk
  ```

- **Any S3 tool** (`aws s3 sync --endpoint-url https://<account>.r2.cloudflarestorage.com`, `s5cmd`) works the same way. `npx wrangler r2 object get/put` is fine for single objects.

**Consistency.** Blobs and manifests are content-addressed and immutable. Only tags and upload sessions change. A backup taken during pushes can capture a tag whose manifest or blobs were copied in a later pass. Either set `AKB_SERVER_READ_ONLY=true` for the backup window, or run the sync twice. **Bucket locks** ([R2 bucket locks](https://developers.cloudflare.com/r2/buckets/bucket-locks/)) can make the *backup* bucket tamper-proof. Do not put locks on the live bucket's blob paths, because GC must be able to delete.

**Restore.**

1. Sync the backup into the (empty) live bucket and prefix.
2. Restart the container so that it reloads the federation index. Any deploy that changes the image does this, or wait for it to sleep.
3. Run `scripts/smoke-test.sh`.

## Rollback

- **Worker and image together.** Under the `durable_object` policy, the image map is uploaded with each Worker version. `npx wrangler rollback [<version-id>]` therefore restores both the previous Worker code and the previous image reference. On its first request, the Durable Object sees the image mismatch and drains and replaces the container. See [Rollbacks](https://developers.cloudflare.com/workers/versions-and-deployments/rollbacks/) (dateModified 2026-11-19). Limits:
  - Rollback reaches only the last 100 versions, and versions older than 30 days may be deleted.
  - Rollback is blocked across a Durable Object class lifecycle change.
  - It fails if the image was deleted with `wrangler containers images delete`.
- **Redeploy a tag.** Run the `deploy-cloudflare` workflow with the previous `v*` tag as the ref, or check it out and run `wrangler deploy`.
- **Data is not rolled back.** R2 contents are untouched by either method. A newer akb-server must not write data that an older one cannot read; if it does, restore from backup.

## Security

- **TLS** terminates at Cloudflare's edge. The Worker → Durable Object → container hops stay inside Cloudflare, and the container speaks plain HTTP on port 8080. The Worker adds `X-Forwarded-Host`, `X-Forwarded-Proto` and `X-Forwarded-For` (from `CF-Connecting-IP`). With `AKB_SERVER_TRUST_FORWARDED_HEADERS=true` (the default in `wrangler.jsonc`), akb-server uses them when `AKB_SERVER_PUBLIC_URL` is empty. Setting `AKB_SERVER_PUBLIC_URL` explicitly is still recommended for custom domains.
- **Metrics**: set the `AKB_SERVER_METRICS_TOKEN` secret to require a bearer token on `/metrics`, or block the path with a WAF rule or Cloudflare Access.
- **Tokens.**
  - Keep tokens in Worker secrets, never in `vars`.
  - Prefer scoped `AKB_SERVER_TOKENS_JSON` (push limited to the namespaces a team owns) over unscoped `AKB_SERVER_TOKENS`.
  - Without any token, the Worker refuses to start the container, unless `AKB_ALLOW_ANONYMOUS_PUSH=true` or the registry is read-only.
  - Rotate a token by adding the new one, deploying, moving clients over, and then removing the old one. The container picks up secret changes on its next start.
- **Private mode.** `AKB_SERVER_PRIVATE=true` also requires a token for pulls and `/akb/v1/`. `/healthz` and `/readyz` stay open; `/metrics` stays open unless `AKB_SERVER_METRICS_TOKEN` is set (see Observability). For organisation-only access, put Cloudflare Access in front of the custom domain and give CI clients service tokens.
- **R2.** Scope the token to Object Read & Write on the single bucket. Keep the bucket private, with no public `r2.dev` URL. Rotate the token without downtime: create a second token, update the secrets, redeploy, then revoke the first.
- **Container.** The image is distroless (no shell or package manager) and runs as `nonroot`. Under the `durable_object` policy, Cloudflare documents that every process has root-equivalent capabilities whatever the user, so the non-root user is defence in depth only.
  - **Internet access.** The container starts with `enableInternet: true`, because it must reach R2 and an optional OTLP collector.
  - **Hardening.** Start it with `enableInternet: false` and route only the R2 endpoint and the collector through `interceptOutboundHttps` handlers ([Handle outbound traffic](https://developers.cloudflare.com/containers/configuration/outbound-traffic/)). The container must then trust Cloudflare's interception CA, which needs CA configuration in the image.
- **Image provenance.** Every image carries `org.opencontainers.image.*` labels. CI sets `version` and `revision` from the tag and commit.

## Smoke test

```bash
scripts/smoke-test.sh <base-url> [token]

# against a local server
cargo run -q -p akb-server -- --memory --listen 127.0.0.1:5099 --public-url http://127.0.0.1:5099 &
scripts/smoke-test.sh http://127.0.0.1:5099

# against Cloudflare
scripts/smoke-test.sh https://registry.example.com "$AKB_TOKEN"
```

The script uses the `akb` CLI. It picks `$AKB` if set, else `akb` on `PATH`, else `target/{release,debug}/akb`, else it builds one. It runs these checks:

1. Waits for `/readyz` (`SMOKE_READY_TIMEOUT`, default 180 s, which covers a cold start), then checks `/healthz` and `/v2/`.
2. Pushes `knowledge/` as `ai-xf://akb:<SMOKE_TAG>` (default tag `smoke`), pulls it back and diffs the result against the source.
3. Fetches `/akb/v1/federation` and checks that the `akb` bundle is listed with the pushed digest.
4. Runs `akb federation pull`, then an offline `akb aixf resolve … --from akb trust-tier`.
5. Runs `akb get ai-xf://akb/trust-tier`.
6. Checks that `/metrics` counts the push.

It exits non-zero if any check fails. Plain-`http://` URLs automatically get `--insecure`.

The test writes `kb/akb:smoke` into the target registry. Re-pushing identical content produces the same digest, so repeated runs add no data.

## The ontology viewer

Machine Ink's deployment: the viewer at <https://akb.machineink.dev> reads the registry at <https://registry.machineink.dev>. After changing a var, redeploy; a container that is already running keeps its old environment until it sleeps or the image changes, so check with the smoke test after the next cold start.

The [ontology viewer](../apps/ontology-viewer/README.md) is a read-only web frontend to the registry: federation, bundles and versions, concepts, the link graph, ontology mappings and class trees, search and validation reports. It deploys as a second, independent Worker with its own Container, in the same pattern as the registry:

```
 browser ──HTTPS──▶ Worker akb-ontology-viewer ──▶ Durable Object AkbViewer "viewer"
                                                     │ ctx.container.getTcpPort(8080)
                                                     ▼
                                   Container: bun dist/server.js (apps/ontology-viewer/Dockerfile)
                                                     │ HTTPS, AKB_REGISTRY_TOKEN added here
                                                     ▼
                                   akb-registry (AKB_REGISTRY_URL): /akb/v1/*, /v2/*/blobs/*
```

| Path | What it is |
|---|---|
| [`apps/ontology-viewer/Dockerfile`](../apps/ontology-viewer/Dockerfile) | Multi-stage build from the repository root: the akb-wasm web module (Rust, `wasm-bindgen --target web`), the Bun production build, and an `oven/bun` slim runtime running `dist/server.js` as the non-root `bun` user on port 8080. `Dockerfile.dockerignore` next to it limits the context to the Cargo workspace and the app. |
| [`deploy/cloudflare-viewer/wrangler.jsonc`](../deploy/cloudflare-viewer/wrangler.jsonc) | Worker `akb-ontology-viewer`, Container (`durable_object` scheduling policy, `linux/amd64`), Durable Object, vars. |
| [`deploy/cloudflare-viewer/src/index.ts`](../deploy/cloudflare-viewer/src/index.ts) | The Worker and the `AkbViewer` Durable Object: starts the container with the registry settings, waits for `/healthz`, drains and replaces it on an image change, refuses writes before waking it. |
| [`scripts/viewer-smoke.sh`](../scripts/viewer-smoke.sh) | Read-only check of a running viewer, local or deployed. |

**Registry access: public URL, not a Service Binding.** The viewer process inside the container calls the registry, not the Worker, and it follows the registry's Bearer challenge, whose token realm is the registry's public URL. A [Service Binding](https://developers.cloudflare.com/workers/runtime-apis/bindings/service-bindings/) to the `akb-registry` Worker would only help if the container's egress were routed through an outbound handler and the realm rewritten. The container therefore starts with `enableInternet: true` and reaches the registry over HTTPS, like any other client.

**Stateless.** The viewer keeps only caches (registry responses for `AKB_VIEWER_CACHE_SECONDS`, blobs by digest), so the container can sleep and restart freely, and the Worker gates traffic on `/healthz` rather than `/readyz`: a registry that is still cold-starting does not keep the viewer's pages from loading (they report the registry's errors themselves).

### Configuration

| Name | Kind | Default here | Meaning |
|---|---|---|---|
| `AKB_REGISTRY_URL` | var | `https://registry.machineink.dev` (Machine Ink's deployment) | The registry's base URL: the `akb-registry` Worker URL or its custom domain. Forks override it with `--var AKB_REGISTRY_URL:https://…`. The Worker refuses to start the container (`503`) while it is not an `http(s)://` URL. |
| `AKB_REGISTRY_TOKEN` | **secret** (optional) | none | Credential for a registry with `AKB_SERVER_PRIVATE=true`: a bearer token, or `user:secret` for Basic. A pull-only scoped token (`AKB_SERVER_TOKENS_JSON` entry with `"pull": ["kb/*"]` and no push) is enough. It is used inside the container only; browsers never receive it. |
| `AKB_VIEWER_CACHE_SECONDS` | var | `30` | How long the viewer reuses a registry API response. Every `AKB_VIEWER_*` var is passed to the container. |
| `AKB_CONTAINER_INSTANCE_TYPE` | var (Worker only) | `basic` | Named instance type. `basic` (1 GiB) covers the viewer's blob cache (at most 256 MiB). |
| `AKB_CONTAINER_SLEEP_AFTER_MINUTES` | var (Worker only) | `15` | Inactivity timeout, 1 to 360 minutes. |

As for the registry, a running container keeps the environment it started with; new values apply on its next start.

### Deploy

Prerequisites are those of the registry (Workers Paid plan, Node.js 22.19+, Docker, a logged-in Wrangler), plus a deployed registry that holds at least one bundle.

```bash
cd deploy/cloudflare-viewer
npm ci
npm run check            # wrangler types + tsc --noEmit
npm run build            # offline: wrangler deploy --dry-run --outdir dist --containers-rollout=none

# Only for a private registry: a pull-only token, kept as a Worker secret.
npx wrangler secret put AKB_REGISTRY_TOKEN

npx wrangler deploy --var AKB_REGISTRY_URL:https://akb-registry.<subdomain>.workers.dev
```

Wrangler builds `apps/ontology-viewer/Dockerfile` from the repository root for `linux/amd64` (the wasm stage compiles `crates/wasm`, so the first build takes several minutes), pushes the image and uploads the Worker. For a custom domain, uncomment `routes` in `wrangler.jsonc`. To protect the viewer of a private registry, put [Cloudflare Access](https://developers.cloudflare.com/cloudflare-one/applications/) in front of it: anyone who can reach the viewer can read what its token can read.

### Deploy from CI

The `deploy-cloudflare` workflow deploys the viewer after the registry. Its `target` input is `both` (the default), `registry` or `viewer`:

```bash
gh workflow run deploy-cloudflare -f target=both     # registry, push knowledge/, then the viewer
gh workflow run deploy-cloudflare -f target=viewer   # only the viewer, against AKB_VIEWER_REGISTRY_URL
```

The `deploy-viewer` job:
1. builds `apps/ontology-viewer/Dockerfile`;
2. pushes `knowledge/` to the registry as `ai-xf://akb:latest` when a push token (`AKB_SMOKE_TOKEN`, or the first of `AKB_SERVER_TOKENS`) is set;
3. deploys `deploy/cloudflare-viewer` with `AKB_REGISTRY_URL` set to the registry it just deployed (or the `AKB_VIEWER_REGISTRY_URL` variable), uploading the `AKB_VIEWER_REGISTRY_TOKEN` secret as `AKB_REGISTRY_TOKEN` when it is set;
4. runs `scripts/viewer-smoke.sh` against the deployed URL (the `AKB_VIEWER_PUBLIC_URL` variable, or the `workers.dev` URL Wrangler prints).

### Smoke check

```bash
scripts/viewer-smoke.sh https://akb.machineink.dev
```

Through the viewer it checks `/healthz`, waits for `/readyz` (the viewer reaches its registry; `SMOKE_READY_TIMEOUT`, default 180 s), the index HTML and its `Content-Security-Policy`, `/api/bundles`, the first bundle and its first concept, that bundle's graph and ontology, its layer through `/oci` (digest verified), `/akb-wasm/akb_wasm.js`, that no response carries a registry challenge, and that writes get `405`. It pushes nothing. Locally, run the viewer (`bun run build && bun run start` in `apps/ontology-viewer`) against an akb-server that holds a bundle and point the script at it.

CI checks the configuration (`cloudflare-viewer-config`: type check and `wrangler deploy --dry-run`), builds and runs the image (`ontology-viewer-image`), and runs the viewer's end-to-end test against a real akb-server (`ontology-viewer`). No workflow deploys the viewer.

## Cloudflare documentation used

The pages below were current as of the listed `dateModified`:

- Containers overview: <https://developers.cloudflare.com/containers/> (2026-12-03)
- Durable Object Container API: <https://developers.cloudflare.com/containers/api/durable-object-container/> (2026-12-22)
- Scheduling Policies (durable_object beta, default deprecated): <https://developers.cloudflare.com/containers/configuration/scheduling-policy/> (2026-12-08)
- Migrate from the Container class: <https://developers.cloudflare.com/containers/guides/migrate-to-durable-object-container-api/> (2026-12-03)
- Configure Containers: <https://developers.cloudflare.com/containers/configuration/wrangler/> (2026-12-03)
- Wrangler configuration (`containers`, `exports`, `secrets`): <https://developers.cloudflare.com/workers/wrangler/configuration/> (2026-12-29)
- Wrangler commands (`deploy --dry-run`, `--secrets-file`, `--var`, `--containers-rollout`): <https://developers.cloudflare.com/workers/wrangler/commands/workers/> (2026-11-30)
- Environment variables and secrets example: <https://developers.cloudflare.com/containers/examples/env-vars-and-secrets/> (2026-12-03)
- Stateless instances / readiness pattern: <https://developers.cloudflare.com/containers/examples/stateless/> (2026-12-03)
- Scaling and Routing: <https://developers.cloudflare.com/containers/configuration/scaling-and-routing/> (2026-11-09)
- Image Management (named images, replace after draining): <https://developers.cloudflare.com/containers/guides/image-management/> (2026-12-22)
- Lifecycle of a Container (linux/amd64, cold starts, SIGTERM): <https://developers.cloudflare.com/containers/concepts/architecture/> (2026-12-16)
- Deploy Containers: <https://developers.cloudflare.com/containers/guides/deploy/> (2026-12-03)
- Rollouts: <https://developers.cloudflare.com/containers/configuration/rollouts/> (2026-12-03)
- Limits and Instance Types: <https://developers.cloudflare.com/containers/platform/limits/> (2026-12-21)
- Containers pricing: <https://developers.cloudflare.com/containers/platform/pricing/> (2026-12-07)
- Containers FAQ (logs, disk, scaling): <https://developers.cloudflare.com/containers/faq/> (2026-12-03)
- Handle outbound traffic: <https://developers.cloudflare.com/containers/configuration/outbound-traffic/> (2026-12-22)
- Workers limits (request body, variable size): <https://developers.cloudflare.com/workers/platform/limits/> (2026-12-22)
- Workers secrets: <https://developers.cloudflare.com/workers/configuration/secrets/> (2026-12-22)
- Custom Domains: <https://developers.cloudflare.com/workers/configuration/routing/custom-domains/> (2026-12-22)
- Rollbacks: <https://developers.cloudflare.com/workers/versions-and-deployments/rollbacks/> (2026-11-19)
- R2 API tokens: <https://developers.cloudflare.com/r2/api/tokens/> (2026-12-23)
- R2 pricing: <https://developers.cloudflare.com/r2/pricing/> (2026-12-30)
- R2 S3 API compatibility: <https://developers.cloudflare.com/r2/api/s3/api/> (2026-11-10)
- rclone with R2: <https://developers.cloudflare.com/r2/examples/rclone/> (2026-04-21)
- R2 bucket locks: <https://developers.cloudflare.com/r2/buckets/bucket-locks/> (2026-12-08)

## Deploying without Docker (`cf` + `crane`)

`wrangler deploy` and `cf deploy` build the `dockerfile` images with a local Docker engine. On a machine without one, build the images yourself, push them to the Cloudflare managed registry, and pin them by digest (`image` in `wrangler.jsonc`, `reference` in `cloudflare.config.ts`); then no build runs at deploy time.

```bash
# Registry credentials for crane (push + pull, 2 h)
bunx cf containers registries credentials generate registry.cloudflare.com \
  --expiration-minutes 120 --permissions push --permissions pull      # → username, password
crane auth login registry.cloudflare.com -u <username> --password-stdin

# akb-server: a static musl binary (a static glibc build crashes in NSS DNS lookups),
# appended to distroless/static. cargo-zigbuild supplies the musl C toolchain for aws-lc/ring.
cargo zigbuild --release -p akb-server --target x86_64-unknown-linux-musl
tar -C <root-with-usr/local/bin/akb-server> -czf layer.tgz usr
crane append --platform linux/amd64 -b gcr.io/distroless/static-debian13:nonroot -f layer.tgz \
  -t registry.cloudflare.com/<account>/akb-server:<rev>
crane mutate registry.cloudflare.com/<account>/akb-server:<rev> \
  --entrypoint /usr/local/bin/akb-server --user 65532:65532 \
  --env AKB_SERVER_LISTEN=0.0.0.0:8080 --env AKB_SERVER_LOG_FORMAT=json --exposed-ports 8080 \
  -t registry.cloudflare.com/<account>/akb-server:<rev>   # prints …@sha256:<digest>: pin THIS one

# The viewer: `bun run wasm && bun run build` in apps/ontology-viewer, then append dist/ to
# oven/bun:<version>-slim under /app and mutate --workdir /app --entrypoint bun,dist/server.js
# --user 1000:1000 --env NODE_ENV=production --env HOST=0.0.0.0 --env PORT=8080.
```

Pin the digest that `crane mutate` prints, not the one from `crane append`: the appended image has no entrypoint, and the container fails with "No entrypoint was provided". `cf deploy` also wants a `cloudflare.config.ts`; `cf migrate wrangler.jsonc` writes one, except for the container, which you add with `defineContainer({ schedulingPolicy: "durable-object", images: { akb_server: { reference } } })` and `container:` on the Durable Object export. Pass the secrets with `cf deploy --secrets-file <json>`.
