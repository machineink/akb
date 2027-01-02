# akb ontology viewer on Cloudflare

A Worker (`src/index.ts`) that routes every request to one Cloudflare Container running the
[ontology viewer](../../apps/ontology-viewer/README.md) (built from
`apps/ontology-viewer/Dockerfile`). The viewer reads an akb-server registry, typically the
[akb-registry](../cloudflare/README.md) deployment, at `AKB_REGISTRY_URL`.

```bash
npm ci
npm run check                    # wrangler types + tsc --noEmit
npm run build                    # wrangler deploy --dry-run --outdir dist (no Docker needed)
npx wrangler secret put AKB_REGISTRY_TOKEN     # only for a private registry
npx wrangler deploy --var AKB_REGISTRY_URL:https://akb-registry.<subdomain>.workers.dev   # needs Docker
../../scripts/viewer-smoke.sh https://akb-ontology-viewer.<subdomain>.workers.dev
```

The guide (variables, secrets, why no Service Binding, smoke check) is the "The ontology viewer"
section of [docs/DEPLOY-CLOUDFLARE.md](../../docs/DEPLOY-CLOUDFLARE.md#the-ontology-viewer).
