// Knowledge-bundle discovery: when no `bundles` are configured, search the OKF/AI-XF bundles
// in the working directory, its subdirectories and the repository root.

import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const SKIP = new Set(["node_modules", "target", "dist", "build", "vendor"]);

function read(path: string): string | undefined {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return undefined;
  }
}

/**
 * Is `dir` a knowledge bundle? It has an AI-XF manifest, or a root `index.md` whose frontmatter
 * declares `okf_version`. akb memory bundles (manifest `x-akb-memory`) are not knowledge bundles:
 * the memory tools search them.
 */
export function isKnowledgeBundle(dir: string): boolean {
  const manifest = read(join(dir, "manifest.ai-xf.yaml"));
  if (manifest !== undefined) return !/^x-akb-memory\s*:/m.test(manifest);
  const index = read(join(dir, "index.md"));
  if (index === undefined || !index.startsWith("---")) return false;
  const end = index.indexOf("\n---", 3);
  return end > 0 && /^okf_version\s*:/m.test(index.slice(3, end));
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
 * Bundles at `cwd`, its direct subdirectories, the repository root and the root's direct
 * subdirectories (dot directories, node_modules, target, dist, build and vendor are skipped).
 * Paths under any of `exclude` are left out. Results are real paths, without duplicates.
 */
export function discoverBundles(cwd: string, exclude: string[] = []): string[] {
  const roots = [resolve(cwd)];
  const root = repoRoot(cwd);
  if (root && root !== roots[0]) roots.push(root);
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
