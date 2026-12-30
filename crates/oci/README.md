# akb-oci

OCI artifacts for OKF/AI-XF knowledge bundles (AI-XF Appendix C).

- Deterministic tar+gzip bundle layers (sorted entries, mtime 0, uid/gid 0) and safe unpacking
- Artifact manifests: `artifactType: application/vnd.ai-xf.bundle.v1`, pinned annotations, sha512 digests by default
- References: `registry/repository:tag@digest` and federation-style `ai-xf://namespace[:tag|@digest]`
- Async registry client (Basic/Bearer auth, chunked uploads, mounts), pull cache for federations
- Referrers: attach/discover with the referrers API and the referrers-tag fallback; akb validation-report referrers

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. Licensed under Apache-2.0.
