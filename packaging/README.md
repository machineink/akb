# Packaging and releases

akb ships two native binaries, `akb` (the CLI) and `akb-server` (the registry), for six targets,
plus a WASM package. Everything is built, tested and published by
[`.github/workflows/release.yml`](../.github/workflows/release.yml).

| Target | Runner | Build | Smoke test |
|---|---|---|---|
| `x86_64-unknown-linux-musl` | `ubuntu-24.04` | native, musl-gcc, statically linked | native |
| `aarch64-unknown-linux-musl` | `ubuntu-24.04-arm` | native, musl-gcc, statically linked | native |
| `x86_64-apple-darwin` | `macos-15-intel` | native | native |
| `aarch64-apple-darwin` | `macos-26` | native | native |
| `x86_64-pc-windows-msvc` | `windows-2025` | native, static CRT (`+crt-static`) | native (PowerShell) |
| `aarch64-pc-windows-msvc` | `windows-11-arm` | native, static CRT (`+crt-static`) | native (PowerShell) |

Every build is `cargo build --release --locked -p akb -p akb-server`. The Linux binaries are checked
with `file`/`ldd` to be statically linked, so they run on any distribution (glibc or musl). The
smoke test on each runner extracts the archive, checks `akb version`, runs `akb validate` on
`testdata/okfcli-valid` and `knowledge/`, and `akb-server --help`; then it starts
`akb-server --memory` and runs [`scripts/smoke-test.sh`](../scripts/smoke-test.sh) (Linux, macOS) or
the equivalent PowerShell push/pull round trip (Windows).

## Channels

### GitHub Releases

Each release `v<version>` carries:

| Asset | What |
|---|---|
| `akb-<version>-<target>.tar.gz` (Linux, macOS), `akb-<version>-<target>.zip` (Windows) | `akb-<version>-<target>/` with `akb[.exe]`, `akb-server[.exe]`, LICENSE, NOTICE, README.md |
| `akb-wasm-<version>.tgz` | npm package `@machineink/akb-wasm` |
| `akb.<version>.nupkg`, `akb.<rid>.<version>.nupkg`, `Akb.Native.<version>.nupkg` | NuGet packages (below) |
| `SHA256SUMS` | `sha256sum` format, every asset above |

```bash
v=0.1.0 t=aarch64-apple-darwin
curl -LO https://github.com/machineink/akb/releases/download/v$v/akb-$v-$t.tar.gz
curl -LO https://github.com/machineink/akb/releases/download/v$v/SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing        # macOS: shasum -a 256 -c SHA256SUMS --ignore-missing
tar -xzf akb-$v-$t.tar.gz && ./akb-$v-$t/akb version
```

Archives are reproducible from the same binaries: entries are sorted, owned by 0:0 and stamped
with the commit time, and the gzip header has no timestamp
([`scripts/package-release.py`](../scripts/package-release.py)).

The macOS binaries are not notarised: a browser download gets the quarantine attribute, which
`xattr -d com.apple.quarantine akb akb-server` removes (Homebrew and `curl` downloads are not
quarantined).

### Homebrew

```bash
brew install machineink/tap/akb
```

The tap is [machineink/homebrew-tap](https://github.com/machineink/homebrew-tap).
[`homebrew/akb.rb.template`](homebrew/akb.rb.template) is the formula (`on_macos`/`on_linux` ×
`on_arm`/`on_intel`, pointing at the release archives); its test runs `akb version`, `akb init`
plus `akb validate` in the test directory, and `akb-server --help`. Its `license` is
`all_of: ["Apache-2.0", "CC-BY-4.0", "CC-BY-1.0", "CC-BY-SA-3.0", "MIT", "PDDL-1.0",
"W3C-20150513", "OGC-1.0", "Community-Spec-1.0"]`, the akb crate's licence expression: Homebrew
takes identifiers from the SPDX License List and `all_of` for licences that all apply
([Licence Guidelines](https://docs.brew.sh/License-Guidelines)); all nine are in Homebrew's SPDX
data (3.29.0). The terms with no SPDX identifier are in NOTICE, which the archives carry.
[`homebrew/render.sh`](homebrew/render.sh) fills in the version and SHA-256 sums:

```bash
packaging/homebrew/render.sh 0.1.0 SHA256SUMS Formula/akb.rb             # release URLs
packaging/homebrew/render.sh --url-base file://$PWD/dist 0.1.0 dist akb.rb  # local archives
```

[`homebrew/TAP_README.md`](homebrew/TAP_README.md) is the tap's README (the release workflow
copies it into the tap when the tap has none).

### NuGet: the `akb` .NET tool and `Akb.Native`

```bash
dotnet tool install --global akb      # .NET 10 SDK or later
akb version
dotnet add package Akb.Native         # akb and akb-server for .NET apps that launch them
```

The tool carries the native Rust binary; it uses the .NET 10
[RID-specific tool packages](https://learn.microsoft.com/dotnet/core/tools/rid-specific-tools):

- `akb` is the pointer package: `tools/any/any/DotnetToolSettings.xml` maps each runtime
  identifier (`linux-x64`, `linux-arm64`, `osx-x64`, `osx-arm64`, `win-x64`, `win-arm64`) to a
  package `akb.<rid>`, and `dotnet tool install` downloads only that one.
- `akb.<rid>` (package type `DotnetToolRidPackage`) holds `tools/net10.0/<rid>/akb[.exe]` with
  `Runner="executable"`, so the SDK's shim (a symlink on Linux and macOS, a `.cmd` file on
  Windows) runs the native binary directly; no .NET runtime, no launcher. This is the layout
  `dotnet pack` produces for a RID-specific self-contained tool, except for the framework folder:
  `dotnet pack` uses `tools/any/<rid>/`, and for such a package `dotnet tool install` on macOS
  arm64 and Windows arm64 first fetches the x64 apphost package from the configured feeds
  (it fails on feeds without nuget.org). `pack.sh` builds the packages from the release
  archives instead of a .NET build.
- `Akb.Native` holds `runtimes/<rid>/native/akb[.exe]` and `akb-server[.exe]` for all six RIDs;
  see [`nuget/Akb.Native.README.md`](nuget/Akb.Native.README.md) for locating them at run time.

.NET 9 and older SDKs do not understand RID-specific tool packages and cannot install the tool;
use a release archive or Homebrew there.

The three nuspecs declare `<license type="file">LICENSE</license>`, and `pack.sh` writes that
LICENSE as akb's LICENSE followed by NOTICE (the packages also carry NOTICE and README.md). A
licence expression is not possible: nuget.org "only accepts license expressions that are approved
by the Open Source Initiative or the Free Software Foundation"
([nuspec reference](https://learn.microsoft.com/nuget/reference/nuspec#license)), and the akb
binary embeds ontologies under CC-BY-1.0, CC-BY-SA-3.0, PDDL-1.0, OGC-1.0 and Community-Spec-1.0
(neither OSI- nor FSF-approved in the SPDX License List 3.29.0) and under terms with no SPDX
identifier. `Akb.Native` ships the akb executable too, so it uses the same licence file. NuGet
accepts a licence file with no extension (as well as `.txt` and `.md`).

[`nuget/pack.sh`](nuget/pack.sh) builds all eight packages from a directory of release archives
(`dotnet pack` of [`nuget/Pack.csproj`](nuget/Pack.csproj) with the `.nuspec` files there, so it
needs the .NET 10 SDK, tar and unzip):

```bash
packaging/nuget/pack.sh dist 0.1.0 nupkg
dotnet tool install --tool-path ./tools --add-source ./nupkg akb --version 0.1.0 && ./tools/akb version
```

### Cargo

```bash
cargo install --git https://github.com/machineink/akb akb akb-server
cargo install --git https://github.com/machineink/akb --tag v0.1.0 akb akb-server   # a release
```

### WASM (`@machineink/akb-wasm`)

`akb-wasm-<version>.tgz` is an npm package with a CommonJS Node build (`node/`, the default) and
an ES module web build (`web/`, also `@machineink/akb-wasm/web`), from `wasm-bindgen --target
nodejs` and `--target web`:

```bash
npm install https://github.com/machineink/akb/releases/download/v0.1.0/akb-wasm-0.1.0.tgz
node -e 'console.log(require("@machineink/akb-wasm").okfVersion())'
```

[`scripts/wasm-package.sh`](../scripts/wasm-package.sh) `<version> [out-dir]` builds it, packs it
with `npm pack`, installs the tarball into a scratch project and runs the Node smoke test
(`crates/wasm/tests/smoke.cjs`) plus an ES module load of the web build.

### pi (`@machineink/pi-akb-memory`, pi.dev)

[`extensions/pi-akb-memory`](../extensions/pi-akb-memory) is a pi package. Its `package.json`
carries the `pi-package` keyword and a `pi.extensions` manifest, so once it is on npm the
[pi.dev package gallery](https://pi.dev/packages) lists it and pi installs it by name:

```bash
pi install npm:@machineink/pi-akb-memory
```

The **pi-package** release job sets the package version to the akb version, type-checks it, and
runs its tests against the x86_64 musl release binary. It then packs
`pi-akb-memory-<version>.tgz`, which includes LICENSE and NOTICE (copied in by `prepack`).

### Container images (GitHub Packages)

```bash
docker run --rm -v "$PWD:/work" ghcr.io/machineink/akb:0.1.0 validate .
docker run --rm -p 8080:8080 ghcr.io/machineink/akb-server:0.1.0 --memory
```

[`docker/Dockerfile`](docker/Dockerfile) packages the static musl release binaries on
`distroless/static` (non-root, for `linux/amd64` and `linux/arm64`), so the images run exactly
the released binaries. The **images** job builds and tests the amd64 images on every run and
pushes both platforms to `ghcr.io/<owner>/akb` and `ghcr.io/<owner>/akb-server` on releases,
tagged `<version>` and `latest` (except pre-releases). The repository's top-level `Dockerfile`
still builds akb-server from source for Cloudflare Containers.

### npm packages on GitHub Packages

**publish-github-packages** also publishes `@machineink/akb-wasm` and
`@machineink/pi-akb-memory` to `npm.pkg.github.com` with the workflow token:

```bash
echo "@machineink:registry=https://npm.pkg.github.com" >> .npmrc   # plus an auth token with read:packages
npm install @machineink/pi-akb-memory
```

### GitHub Action (`machineink/akb`)

The repository root holds [`action.yml`](../action.yml), a composite action that installs a
release with [`scripts/setup-akb.sh`](../scripts/setup-akb.sh). The script downloads the archive
for the runner, checks it against `SHA256SUMS`, and puts `akb` and `akb-server` on `PATH`; it works
on Linux, macOS and Windows runners, x64 and arm64. With `args`, the action also runs one akb
command:

```yaml
- uses: machineink/akb@main   # or a release tag v<version>, from the release after 0.1.0
  with:
    version: 0.1.0            # akb release to install, or latest (default)
    args: validate knowledge --aixf
- uses: machineink/akb@main
  with:
    args: validate kb --format sarif --exit-zero
    output-file: akb.sarif
- uses: github/codeql-action/upload-sarif@v4
  with: { sarif_file: akb.sarif }
```

Outputs: `version`, `path` and `exit-code`. The release tag `v<version>` is the action's version.
CI runs the action against the latest release on all three operating systems.

## Cutting a release

1. Bump `version` in `[workspace.package]` of the root `Cargo.toml` (and the internal
   `akb-* = { version = ... }` entries in `[workspace.dependencies]`), run `cargo build` to update
   `Cargo.lock`, and commit to `main`.
2. Optionally run a dry run first (below) on that commit.
3. Tag and push: `git tag -a v<version> -m "akb <version>" && git push origin v<version>`.

The tag push runs `release.yml`:

1. **meta** reads the workspace version and fails unless the tag is exactly `v<version>`.
2. **build** (six targets) builds, checks static linking on Linux, packages and smoke-tests each
   target on its native runner.
3. **wasm** builds and tests `akb-wasm-<version>.tgz`; **pi-package** builds and tests
   `pi-akb-memory-<version>.tgz`; **nuget-pack** builds the eight `.nupkg` files from the
   archives; **images** builds and tests the container images.
4. **nuget-test** installs the tool from a local feed (no nuget.org) with the .NET 10 SDK on
   Ubuntu, macOS and Windows, x64 and arm64 (every RID package), and checks
   `akb version`; **homebrew-test** renders the formula with `file://` URLs of the built archives
   and runs `brew style`, `brew audit --strict --new`, `brew install` and `brew test` on macOS and
   Linux.
5. **assemble** writes `SHA256SUMS` over all 16 assets, the release notes
   ([`scripts/release-notes.sh`](../scripts/release-notes.sh): README highlights and install
   commands, the asset list, and the commits since the previous tag grouped by area) and the
   rendered formula.
6. **release** creates the GitHub Release `v<version>` with every asset (versions with a
   `-suffix` are marked pre-release).
7. **publish-nuget** pushes the packages to nuget.org, **publish-homebrew** commits
   `Formula/akb.rb` as `akb <version>` to the tap, each only when its secret is set
   (otherwise a notice; re-run from the Actions UI after adding the secret).
   **publish-npm** publishes `@machineink/akb-wasm` and `@machineink/pi-akb-memory` to npm by
   trusted publishing (below), with provenance.
8. **images** pushes the ghcr.io images, and **publish-github-packages** publishes both npm
   packages to GitHub Packages. Both use the workflow token (`packages: write`) and need no
   secret.

### Secrets

| Secret | Enables | How to create |
|---|---|---|
| `NUGET_API_KEY` | `dotnet nuget push` of `akb`, `akb.<rid>` and `Akb.Native` to nuget.org | nuget.org → API keys: scope *Push new packages and package versions*, glob `akb*` and `Akb.Native` |
| `HOMEBREW_TAP_TOKEN` | the commit to machineink/homebrew-tap | a fine-grained personal access token with **Contents: read and write** on `machineink/homebrew-tap` only |

Add them under Settings → Secrets and variables → Actions of machineink/akb. The workflow itself
only has `contents: read`, plus `contents: write` in the release job, `packages: write` in the
images and GitHub Packages jobs, and `id-token: write` (npm trusted publishing) in publish-npm.

### npm trusted publishing

The npm packages are published without a token. Each package on npmjs.com trusts
`.github/workflows/release.yml` in `machineink/akb` with the GitHub environment `npm`. The
publish-npm job runs in that environment with `id-token: write`, and npm (11.5.1 or later)
exchanges the job's OIDC token for a short-lived publish token and attaches provenance.

- **GitHub:** the `npm` environment exists and only allows deployments from `v*` tags, so
  only release tags can publish. Add required reviewers to it for a manual approval step.
- **npm, once:** a trusted publisher can only be attached to an existing package, and an
  unused one expires after 2 days. Shortly before pushing the first release tag, an owner of
  the `@machineink` org runs:

  ```bash
  npm install -g npm@^11.15.0
  npm login
  scripts/npm-trusted-publishing.sh            # --dry-run to preview
  ```

  It publishes a deprecated placeholder `0.0.0` of each package that does not exist yet, then
  runs `npm trust github <pkg> --repo machineink/akb --file release.yml --env npm
  --allow-publish`.
- **After the first trusted publish:** on each package, Settings → Publishing access →
  *Require two-factor authentication and disallow tokens*.
- `package.json` `repository.url` must stay `git+https://github.com/machineink/akb.git`;
  npm checks it against the workflow's repository.

### Dry runs

```bash
gh workflow run release.yml -R machineink/akb --ref main -f dry_run=true
gh run watch -R machineink/akb --exit-status "$(gh run list -R machineink/akb -w release.yml -L 1 --json databaseId -q '.[0].databaseId')"
gh run download -R machineink/akb <run-id> -n release-assets -D dist
```

A manual run builds and tests everything exactly as a tag run does, then uploads the artifacts
(`archive-<target>`, `wasm`, `nupkg`, `release-assets` with `SHA256SUMS`, and `release-extras`
with the release notes and rendered formula) instead of releasing. It never creates a release
or publishes: the release and publish jobs run only for tag pushes, and `dry_run=false` on a
manual run is rejected.

## Future work

- **macOS**: Developer ID code signing and notarisation (`codesign`, `notarytool`), so browser
  downloads open without the quarantine workaround.
- **Windows**: Authenticode signing of `akb.exe` and `akb-server.exe`.
- **More channels**: winget and Scoop manifests, Debian/RPM packages and an apt repository,
  Homebrew bottles or homebrew-core.
- **Supply chain**: build provenance attestations and SBOMs for the release assets.
