# Machine Ink Homebrew tap

Homebrew formulae for [Machine Ink](https://github.com/machineink) tools.

```bash
brew install machineink/tap/akb
# or
brew tap machineink/tap
brew install akb
```

| Formula | What |
|---|---|
| [`akb`](Formula/akb.rb) | [akb](https://github.com/machineink/akb), the agentic knowledge base: the `akb` CLI for Open Knowledge Format (OKF v0.3) and AI-XF bundles (validate, search, graph, LinkML, SPARQL/SHACL, ontologies, agent memory, MCP server, OCI push/pull) and `akb-server`, an OCI registry for knowledge bundles with an AI-XF federation API |

The formulae install the prebuilt release archives from GitHub Releases (macOS Intel and Apple
silicon; Linux x86_64 and arm64, statically linked), verified by SHA-256.

```bash
akb version
akb init ./kb --title "My knowledge base" && akb validate ./kb
akb-server --memory          # throwaway registry on 127.0.0.1:5000
```

`Formula/akb.rb` is generated: the akb release workflow renders
[packaging/homebrew/akb.rb.template](https://github.com/machineink/akb/blob/main/packaging/homebrew/akb.rb.template)
with the release's SHA256SUMS and commits it here as `akb <version>` on every release. Do not edit
it by hand; change the template in machineink/akb instead.

Upgrading: `brew update && brew upgrade akb`. Uninstalling: `brew uninstall akb && brew untap machineink/tap`.

Licensed under Apache-2.0 (the formulae and akb itself).
