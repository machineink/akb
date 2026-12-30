---
type: Playbook
id: deploy-to-cloudflare
title: Deploy akb-server to Cloudflare
description: Run akb-server as a Cloudflare Container with R2 storage, then verify it with the smoke test.
tags:
  - deployment
  - cloudflare
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: references
    to: akb-registry
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: cloudflare-containers
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: cloudflare-r2
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Steps

1. Create an R2 bucket and an R2 API token with Object Read & Write on that bucket.
2. In `deploy/cloudflare`: `npm ci`, then set secrets with `wrangler secret put` for
   `AKB_SERVER_S3_ACCESS_KEY_ID`, `AKB_SERVER_S3_SECRET_ACCESS_KEY` and the push tokens
   (`AKB_SERVER_TOKENS` or scoped `AKB_SERVER_TOKENS_JSON`).
3. Set `AKB_SERVER_STORAGE=r2://<bucket>`, `AKB_SERVER_R2_ACCOUNT_ID` and `AKB_SERVER_PUBLIC_URL`
   in `wrangler.jsonc`, then `npx wrangler deploy` (builds the linux/amd64 image).
4. Verify: `scripts/smoke-test.sh https://<host> <token>` pushes, pulls, federates, checks sha512
   digests, report referrers and JSON-LD.
5. Or let CI do it: add `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` repository secrets and run
   the `deploy-cloudflare` workflow. See docs/DEPLOY-CLOUDFLARE.md.

## Related

- references: [akb registry](../applications/akb-registry.md)
- references: [Cloudflare Containers](../platforms/cloudflare-containers.md)
- references: [Cloudflare R2](../platforms/cloudflare-r2.md)
