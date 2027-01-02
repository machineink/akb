// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/**
 * Production build: `dist/server.js` (a standalone server with every dependency bundled) and
 * the app's assets next to it. When the akb-wasm web build exists (`AKB_WASM_DIR`, default
 * `target/wasm-pkg/akb-wasm/web` of the repository, made by `scripts/wasm-package.sh`), it is
 * copied to `dist/public/akb-wasm/`; without it the app computes in TypeScript.
 */
import { cp, rm } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const dist = join(root, "dist");
const wasmDir = process.env.AKB_WASM_DIR || resolve(root, "..", "..", "target", "wasm-pkg", "akb-wasm", "web");

await rm(dist, { recursive: true, force: true });
const result = await Bun.build({
  entrypoints: [join(root, "src", "server.ts")],
  target: "bun",
  outdir: dist,
  minify: true,
  publicPath: "/",
  define: { "process.env.NODE_ENV": JSON.stringify("production") },
});
if (!result.success) {
  for (const log of result.logs) console.error(log);
  process.exit(1);
}
for (const o of result.outputs) console.log(`${o.path.slice(root.length + 1)}\t${o.size} bytes`);

if (existsSync(join(wasmDir, "akb_wasm.js"))) {
  await cp(wasmDir, join(dist, "public", "akb-wasm"), {
    recursive: true,
    filter: (src) => !src.endsWith(".d.ts") && !src.endsWith("package.json") && !src.endsWith(".gitignore"),
  });
  console.log(`akb-wasm copied from ${wasmDir}`);
} else {
  console.log(`akb-wasm not found at ${wasmDir}; the app falls back to TypeScript`);
}
