#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Build the akb-wasm web module (wasm-bindgen --target web) into target/wasm-pkg/akb-wasm/web,
# the directory scripts/wasm-package.sh also fills, where the viewer's server and build find it.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
cd "$ROOT"
cargo build -q -p akb-wasm --target wasm32-unknown-unknown --profile release-wasm --locked
version=$(grep -A1 'name = "wasm-bindgen"' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p')
command -v wasm-bindgen >/dev/null && [ "$(wasm-bindgen --version | cut -d' ' -f2)" = "$version" ] \
  || cargo install wasm-bindgen-cli --version "$version" --locked
out=target/wasm-pkg/akb-wasm/web
mkdir -p "$out"
wasm-bindgen --target web --out-dir "$out" target/wasm32-unknown-unknown/release-wasm/akb_wasm.wasm
rm -f "$out/.gitignore"
echo "$out"
