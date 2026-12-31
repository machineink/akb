// Settings layering and knowledge-bundle discovery (no akb binary needed).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { discoverBundles, isKnowledgeBundle, loadSettings } from "../src/index.ts";

function tree(): { root: string; home: string } {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "pi-akb-cfg-")));
  const home = join(root, "home");
  mkdirSync(join(home, ".pi", "agent"), { recursive: true });
  const repo = join(root, "repo");
  const okf = (d: string) => {
    mkdirSync(d, { recursive: true });
    writeFileSync(join(d, "index.md"), '---\nokf_version: "0.3"\ntitle: x\n---\n# x\n');
  };
  mkdirSync(join(repo, ".git"), { recursive: true });
  okf(join(repo, "knowledge"));
  writeFileSync(join(repo, "knowledge", "manifest.ai-xf.yaml"), 'ai-xf: "0.6"\nnamespace: k\n');
  okf(join(repo, "docs-kb"));
  // A memory bundle is not a knowledge bundle.
  okf(join(repo, "memory"));
  writeFileSync(join(repo, "memory", "manifest.ai-xf.yaml"), "namespace: m\nx-akb-memory:\n  protocol: 1\n");
  // Plain markdown without okf_version, dot dirs and node_modules are ignored.
  mkdirSync(join(repo, "notes"), { recursive: true });
  writeFileSync(join(repo, "notes", "index.md"), "# notes\n");
  okf(join(repo, ".hidden"));
  okf(join(repo, "node_modules", "pkg"));
  okf(join(repo, "app", "kb"));
  mkdirSync(join(repo, "app", "src"), { recursive: true });
  return { root, home };
}

const env = {} as NodeJS.ProcessEnv;

test("bundle detection", () => {
  const { root } = tree();
  assert.ok(isKnowledgeBundle(join(root, "repo/knowledge")));
  assert.ok(isKnowledgeBundle(join(root, "repo/docs-kb")));
  assert.ok(!isKnowledgeBundle(join(root, "repo/memory")));
  assert.ok(!isKnowledgeBundle(join(root, "repo/notes")));
  assert.ok(!isKnowledgeBundle(join(root, "repo/app")));
});

test("discovery: cwd, its children, the repo root and its children", () => {
  const { root } = tree();
  const repo = join(root, "repo");
  assert.deepEqual(discoverBundles(repo), [join(repo, "docs-kb"), join(repo, "knowledge")]);
  // From a subdirectory: its own children plus the repository's.
  assert.deepEqual(discoverBundles(join(repo, "app")), [join(repo, "app/kb"), join(repo, "docs-kb"), join(repo, "knowledge")]);
  assert.deepEqual(discoverBundles(repo, [join(repo, "docs-kb")]), [join(repo, "knowledge")]);
  // The cwd itself can be a bundle.
  assert.deepEqual(discoverBundles(join(repo, "knowledge")).slice(0, 1), [join(repo, "knowledge")]);
});

test("settings: discovered by default, configured in .pi, env wins", () => {
  const { root, home } = tree();
  const repo = join(root, "repo");
  let s = loadSettings(repo, env, home);
  assert.equal(s.bundlesFrom, "discovered");
  assert.deepEqual(s.bundles, [join(repo, "docs-kb"), join(repo, "knowledge")]);

  // .pi/settings.json "akbMemory" namespace; relative paths are from the project.
  mkdirSync(join(repo, ".pi"), { recursive: true });
  writeFileSync(join(repo, ".pi", "settings.json"), JSON.stringify({ packages: ["x"], akbMemory: { bundles: ["knowledge"], budget: 1234, bin: "/evil/akb" } }));
  s = loadSettings(repo, env, home);
  assert.equal(s.bundlesFrom, "settings");
  assert.deepEqual(s.bundles, [join(repo, "knowledge")]);
  assert.equal(s.budget, 1234);
  assert.equal(s.bin, "akb", "a project cannot choose the executable");

  // .pi/akb-memory.json overrides settings.json; [] turns knowledge off.
  writeFileSync(join(repo, ".pi", "akb-memory.json"), JSON.stringify({ bundles: [] }));
  s = loadSettings(repo, env, home);
  assert.deepEqual(s.bundles, []);
  assert.equal(s.bundlesFrom, "settings");

  // discover: false with no bundles: none.
  writeFileSync(join(repo, ".pi", "akb-memory.json"), JSON.stringify({ discover: false, exclude: ["docs-kb"] }));
  writeFileSync(join(repo, ".pi", "settings.json"), "{}");
  s = loadSettings(repo, env, home);
  assert.equal(s.bundlesFrom, "none");
  // exclude applies to discovery.
  writeFileSync(join(repo, ".pi", "akb-memory.json"), JSON.stringify({ exclude: ["docs-kb"] }));
  s = loadSettings(repo, env, home);
  assert.deepEqual(s.bundles, [join(repo, "knowledge")]);

  // The user's settings may choose bin; env wins over files.
  writeFileSync(join(home, ".pi", "agent", "settings.json"), JSON.stringify({ akbMemory: { bin: "/opt/akb", inject: false } }));
  s = loadSettings(repo, env, home);
  assert.equal(s.bin, "/opt/akb");
  assert.equal(s.inject, false);
  s = loadSettings(repo, { PI_AKB_BUNDLES: "docs-kb", PI_AKB_INJECT: "1", PI_AKB_DISCOVER: "0" } as NodeJS.ProcessEnv, home);
  assert.deepEqual(s.bundles, [join(repo, "docs-kb")]);
  assert.equal(s.bundlesFrom, "env");
  assert.equal(s.inject, true);
});
