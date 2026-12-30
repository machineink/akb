# akb (.NET tool)

[akb](https://github.com/machineink/akb) is an agentic knowledge base toolkit for the
[Open Knowledge Format](https://github.com/open-knowledge-format/open-knowledge-format) (OKF v0.3)
and AI-XF v0.6.2: an agentic-first CLI to validate, inspect and author knowledge bundles,
LinkML, SPARQL/SHACL, ontologies, agent memory, an MCP server, and OCI push/pull of bundles.

This package installs the **native** `akb` executable as a .NET tool. Nothing runs on the .NET
runtime: the tool package for your platform carries the Rust binary and the `akb` command runs it
directly.

```bash
dotnet tool install --global akb        # requires the .NET 10 SDK or later
akb version
akb init ./kb --title "Acme analytics"
akb validate ./kb
```

Supported runtime identifiers: `linux-x64`, `linux-arm64` (statically linked, any distribution,
including musl), `osx-x64`, `osx-arm64`, `win-x64`, `win-arm64`.

## How the packages fit together

- `akb` is a .NET 10 *RID-specific tool* pointer package. Its `DotnetToolSettings.xml` maps each
  runtime identifier to a package `akb.<rid>`, and `dotnet tool install` downloads only the one
  for the current machine.
- `akb.<rid>` holds the native executable in `tools/net10.0/<rid>/` with `Runner="executable"`.
- [`Akb.Native`](https://www.nuget.org/packages/Akb.Native) carries `akb` and `akb-server` for
  every RID as native runtime assets, for .NET applications that launch them.

Older SDKs (.NET 9 and earlier) do not understand RID-specific tool packages; install the .NET 10
SDK, or download a release archive from
[GitHub Releases](https://github.com/machineink/akb/releases).

Licensed under Apache-2.0. Source, documentation and other install channels (Homebrew, release
archives, `cargo install`): https://github.com/machineink/akb
