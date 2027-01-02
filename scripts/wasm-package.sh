#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Build the npm-style WASM package @machineink/akb-wasm and smoke-test it under Node.
#
#   scripts/wasm-package.sh <version> [out-dir]      # default out-dir: target/dist
#
# Runs wasm-bindgen for the `nodejs` and `web` targets, assembles target/wasm-pkg/akb-wasm/
# (package.json, node/, web/, README.md, LICENSE, NOTICE), packs it with `npm pack` into
# <out-dir>/akb-wasm-<version>.tgz, then runs crates/wasm/tests/smoke.cjs against the package
# installed from that tarball.
set -euo pipefail
[ $# -ge 1 ] && [ $# -le 2 ] || { echo "usage: $0 <version> [out-dir]" >&2; exit 2; }
VERSION=$1
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT=$(mkdir -p "${2:-$ROOT/target/dist}" && cd "${2:-$ROOT/target/dist}" && pwd)
cd "$ROOT"

cargo build -p akb-wasm --target wasm32-unknown-unknown --profile release-wasm --locked
bindgen_version=$(grep -A1 'name = "wasm-bindgen"' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p')
command -v wasm-bindgen >/dev/null && [ "$(wasm-bindgen --version | cut -d' ' -f2)" = "$bindgen_version" ] \
  || cargo install wasm-bindgen-cli --version "$bindgen_version" --locked
wasm=target/wasm32-unknown-unknown/release-wasm/akb_wasm.wasm

PKG=target/wasm-pkg/akb-wasm
rm -rf "$PKG"
mkdir -p "$PKG"
wasm-bindgen --target nodejs --out-dir "$PKG/node" "$wasm"
wasm-bindgen --target web --out-dir "$PKG/web" "$wasm"
cp LICENSE NOTICE "$PKG/"
cp crates/wasm/README.md "$PKG/README.md"
cat >>"$PKG/README.md" <<EOF

## Package layout

- \`node/\`: CommonJS build for Node (\`wasm-bindgen --target nodejs\`), the default for \`require\`.
- \`web/\`: ES module build for browsers and bundlers (\`wasm-bindgen --target web\`); call the
  default export \`init()\` before using the bindings.

\`\`\`js
const akb = require('@machineink/akb-wasm');
akb.okfVersion(); // "0.3"
\`\`\`
EOF
cat >"$PKG/package.json" <<EOF
{
  "name": "@machineink/akb-wasm",
  "version": "$VERSION",
  "description": "WebAssembly bindings for the akb OKF/AI-XF parser, validator, graph, search and LinkML.",
  "license": "Apache-2.0",
  "author": "Machine Ink <hello@machineink.dev>",
  "homepage": "https://github.com/machineink/akb",
  "repository": { "type": "git", "url": "git+https://github.com/machineink/akb.git", "directory": "crates/wasm" },
  "keywords": ["okf", "ai-xf", "knowledge", "linkml", "wasm"],
  "main": "./node/akb_wasm.js",
  "types": "./node/akb_wasm.d.ts",
  "browser": "./web/akb_wasm.js",
  "exports": {
    ".": {
      "node": { "types": "./node/akb_wasm.d.ts", "default": "./node/akb_wasm.js" },
      "default": { "types": "./web/akb_wasm.d.ts", "default": "./web/akb_wasm.js" }
    },
    "./web": { "types": "./web/akb_wasm.d.ts", "default": "./web/akb_wasm.js" },
    "./web/akb_wasm_bg.wasm": "./web/akb_wasm_bg.wasm",
    "./package.json": "./package.json"
  },
  "files": ["node/", "web/", "README.md", "LICENSE", "NOTICE"],
  "sideEffects": ["./web/akb_wasm.js"]
}
EOF
# wasm-bindgen writes a .gitignore into each out-dir; npm pack would honour it and drop the files.
rm -f "$PKG/node/.gitignore" "$PKG/web/.gitignore"
# The web build is an ES module; mark it so Node (and tools that follow Node rules) load it as one.
echo '{ "type": "module" }' >"$PKG/web/package.json"

tgz=$(cd "$PKG" && npm pack --silent --pack-destination "$OUT")
mv "$OUT/$tgz" "$OUT/akb-wasm-$VERSION.tgz"
tar tzf "$OUT/akb-wasm-$VERSION.tgz" | sort

# Smoke test: install the tarball into a scratch project and require it by package name.
scratch=$(mktemp -d "${TMPDIR:-/tmp}/akb-wasm.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
(cd "$scratch" && npm init -y >/dev/null && npm install --silent --no-audit --no-fund "$OUT/akb-wasm-$VERSION.tgz")
node crates/wasm/tests/smoke.cjs "$scratch/node_modules/@machineink/akb-wasm/node"
node -e '
  const akb = require(require.resolve("@machineink/akb-wasm", { paths: [process.argv[1]] }));
  if (akb.okfVersion() !== "0.3") throw new Error("okfVersion");
  const pkg = require(require.resolve("@machineink/akb-wasm/package.json", { paths: [process.argv[1]] }));
  if (pkg.version !== process.argv[2]) throw new Error(`version ${pkg.version}`);
  console.log(`@machineink/akb-wasm ${pkg.version}: require ok`);
' "$scratch" "$VERSION"
# The web build loads as an ES module and initialises from the bundled .wasm bytes.
(cd "$scratch" && node --input-type=module -e '
  import { readFileSync } from "node:fs";
  import { createRequire } from "node:module";
  import { initSync, okfVersion } from "@machineink/akb-wasm/web";
  const wasm = createRequire(import.meta.url).resolve("@machineink/akb-wasm/web/akb_wasm_bg.wasm");
  initSync({ module: readFileSync(wasm) });
  if (okfVersion() !== "0.3") throw new Error("okfVersion");
  console.log("@machineink/akb-wasm/web: ES module ok");
')
echo "$OUT/akb-wasm-$VERSION.tgz"
