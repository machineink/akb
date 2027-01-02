// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// Knowledge-bundle discovery: when no `bundles` are configured, search the OKF/AI-XF bundles
// in the working directory, its subdirectories and the repository root.

import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";

const SKIP = new Set(["node_modules", "target", "dist", "build", "vendor"]);

function read(path: string): string | undefined {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return undefined;
  }
}

/**
 * Is `dir` a knowledge bundle? It has a non-empty AI-XF manifest, or a root `index.md` whose
 * frontmatter declares `okf_version`. akb memory bundles (manifest key `x-akb-memory`, quoted or
 * not) are not knowledge bundles: the memory tools search them. (Same rule as `akb prime`.)
 */
export function isKnowledgeBundle(dir: string): boolean {
  const manifest = read(join(dir, "manifest.ai-xf.yaml"))?.replace(/^\uFEFF/, "");
  if (manifest !== undefined && manifest.trim() !== "") return !/^["']?x-akb-memory["']?\s*:/m.test(manifest);
  const index = read(join(dir, "index.md"))?.replace(/^\uFEFF/, "");
  if (index === undefined || !index.startsWith("---")) return false;
  const end = index.indexOf("\n---", 3);
  return end > 0 && /^okf_version\s*:/m.test(index.slice(3, end));
}

/** A bundle's namespace: its manifest's `namespace`, else the directory name. */
export function bundleNamespace(dir: string): string {
  const m = read(join(dir, "manifest.ai-xf.yaml"))?.match(/^namespace\s*:\s*["']?([^"'\s#]+)/m);
  return m ? m[1] : basename(dir);
}

/** The repository root above `dir` (a directory containing `.git`). */
export function repoRoot(dir: string): string | undefined {
  let cur = resolve(dir);
  for (;;) {
    if (existsSync(join(cur, ".git"))) return cur;
    const up = dirname(cur);
    if (up === cur) return undefined;
    cur = up;
  }
}

function children(dir: string): string[] {
  try {
    return readdirSync(dir)
      .filter((n) => !n.startsWith(".") && !SKIP.has(n))
      .map((n) => join(dir, n))
      .filter((p) => {
        try {
          return statSync(p).isDirectory();
        } catch {
          return false;
        }
      })
      .sort();
  } catch {
    return [];
  }
}

/**
 * Bundles at `cwd`, its ancestors up to the repository root, and the direct subdirectories of
 * each (dot directories, node_modules, target, dist, build and vendor are skipped). Paths under
 * any of `exclude` are left out. Results are real paths, without duplicates.
 */
export function discoverBundles(cwd: string, exclude: string[] = []): string[] {
  const roots = [resolve(cwd)];
  const root = repoRoot(cwd);
  if (root && root !== roots[0]) {
    for (let d = dirname(roots[0]); d.startsWith(root); d = dirname(d)) {
      roots.push(d);
      if (d === root) break;
    }
  }
  const seen = new Set<string>();
  const out: string[] = [];
  const ex = exclude.map((e) => {
    try {
      return realpathSync(e);
    } catch {
      return resolve(e);
    }
  });
  for (const r of roots) {
    for (const d of [r, ...children(r)]) {
      let real: string;
      try {
        real = realpathSync(d);
      } catch {
        continue;
      }
      if (seen.has(real)) continue;
      seen.add(real);
      if (ex.some((e) => real === e || real.startsWith(e + "/"))) continue;
      if (isKnowledgeBundle(real)) out.push(real);
    }
  }
  return out;
}
