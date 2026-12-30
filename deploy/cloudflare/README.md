# akb-registry on Cloudflare

A Worker (`src/index.ts`) that routes every request to one Cloudflare Container running
`akb-server` (built from the repository's `Dockerfile`), with all registry storage in R2.

```bash
npm ci
npm run check                    # wrangler types + tsc --noEmit
npm run build                    # wrangler deploy --dry-run --outdir dist (no Docker needed)
npx wrangler deploy --var AKB_SERVER_R2_ACCOUNT_ID:<account-id>   # needs Docker for the image
../../scripts/smoke-test.sh https://akb-registry.<subdomain>.workers.dev "$TOKEN"
```

The full guide covers the architecture, prerequisites, secrets, configuration, observability,
limits, GC, backups, rollback and security: [docs/DEPLOY-CLOUDFLARE.md](../../docs/DEPLOY-CLOUDFLARE.md).
CI deploys with [.github/workflows/deploy-cloudflare.yml](../../.github/workflows/deploy-cloudflare.yml).
