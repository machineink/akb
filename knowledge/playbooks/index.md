Directory: `playbooks/`

# Playbook

* [Connect agent memory to a harness](connect-agent-memory.md) - Give Claude Code, Codex, Cursor, Gemini CLI or pi a persistent, scoped OKF memory that many sessions can share safely.
* [Deploy akb-server to Cloudflare](deploy-to-cloudflare.md) - Run akb-server as a Cloudflare Container with R2 storage, then verify it with the smoke test.
* [Federate bundles from a registry](federate-bundles-from-a-registry.md) - Pull every bundle a registry holds as one AI-XF federation and resolve references offline.
* [Map concept types to an ontology](map-types-to-ontology.md) - Register vocabularies, map every concept type to a class and check coverage.
* [Publish a bundle to a registry](publish-bundle-to-registry.md) - Push a bundle as an OCI artifact with akb push, and pull it back by digest.
* [Rebuild this knowledge bundle](rebuild-this-bundle.md) - Regenerate knowledge/ from scripts/build-knowledge.sh and confirm it reaches AI-XF Level 3 with full ontology coverage.
* [Run an attested computation](run-attested-computation.md) - Execute a sanctioned SPARQL computation with declared parameters and return a receipt for its attester.
* [Validate a bundle in CI](validate-in-ci.md) - Fail pull requests on OKF errors and upload findings to GitHub code scanning.
