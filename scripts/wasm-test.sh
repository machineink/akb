#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Build the WASM bindings and smoke-test them under Node.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -p akb-wasm --target wasm32-unknown-unknown --profile release-wasm
version=$(grep -A1 'name = "wasm-bindgen"' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p')
command -v wasm-bindgen >/dev/null && [ "$(wasm-bindgen --version | cut -d' ' -f2)" = "$version" ] || cargo install wasm-bindgen-cli --version "$version" --locked
out=target/wasm-pkg/node
mkdir -p "$out"
wasm-bindgen --target nodejs --out-dir "$out" target/wasm32-unknown-unknown/release-wasm/akb_wasm.wasm
node crates/wasm/tests/smoke.cjs "$out"
