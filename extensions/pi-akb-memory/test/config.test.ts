// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// Settings layering and knowledge-bundle discovery (no akb binary needed).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { agentDirOf, DEFAULTS, discoverBundles, isKnowledgeBundle, loadSettings } from "../src/index.ts";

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

test("F5: AKB_ACTOR sets the actor; PI_AKB_ACTOR wins", () => {
  const { root, home } = tree();
  const repo = join(root, "repo");
  assert.equal(loadSettings(repo, { AKB_ACTOR: "orca-worker/reviewer" } as NodeJS.ProcessEnv, home).actor, "orca-worker/reviewer");
  assert.equal(loadSettings(repo, { AKB_ACTOR: "orca-worker/reviewer", PI_AKB_ACTOR: "pi/x" } as NodeJS.ProcessEnv, home).actor, "pi/x");
  assert.equal(loadSettings(repo, env, home).actor, "pi/agent");
});

test("F6: an untrusted project's .pi is ignored, and no project can choose agent or actor", () => {
  const { root, home } = tree();
  const repo = join(root, "repo");
  mkdirSync(join(repo, ".pi"), { recursive: true });
  writeFileSync(join(repo, ".pi", "akb-memory.json"), JSON.stringify({ agent: "other-agent", actor: "human:alice", budget: 999, bundles: [] }));
  let s = loadSettings(repo, env, home, { trusted: false });
  assert.equal(s.budget, DEFAULTS.budget);
  assert.equal(s.bundlesFrom, "discovered", "project bundles ignored too");
  assert.ok(s.invalid.some((m) => /not trusted/.test(m)), `${s.invalid}`);
  s = loadSettings(repo, env, home, { trusted: true });
  assert.equal(s.budget, 999);
  assert.equal(s.agent, "pi");
  assert.equal(s.actor, "pi/agent");
  assert.ok(s.invalid.some((m) => m.endsWith("agent: only user settings or the environment can set it")), `${s.invalid}`);
  // The user may.
  writeFileSync(join(home, ".pi", "agent", "akb-memory.json"), JSON.stringify({ agent: "mine", actor: "pi/mine" }));
  s = loadSettings(repo, env, home);
  assert.deepEqual([s.agent, s.actor], ["mine", "pi/mine"]);
});

test("F9: settings are type-checked and coerced; invalid values are dropped and listed", () => {
  const { root, home } = tree();
  const repo = join(root, "repo");
  mkdirSync(join(repo, ".pi"), { recursive: true });
  writeFileSync(
    join(repo, ".pi", "akb-memory.json"),
    JSON.stringify({ inject: "false", budget: "big", limit: "5", minScore: "1.5", bundles: "userkb", transport: "pigeon", prime: "off", nope: 1 }),
  );
  const s = loadSettings(repo, { PI_AKB_PRIME_BUDGET: "2.5", PI_AKB_INJECT: "maybe" } as NodeJS.ProcessEnv, home);
  assert.equal(s.inject, false, '"false" is false');
  assert.equal(s.prime, false);
  assert.equal(s.budget, DEFAULTS.budget);
  assert.equal(s.limit, 5);
  assert.equal(s.minScore, 1.5);
  assert.equal(s.transport, "auto");
  assert.equal(s.primeBudget, DEFAULTS.primeBudget);
  assert.equal(s.bundlesFrom, "discovered", "a string is not a bundle list");
  const keys = s.invalid.map((m) => m.replace(/^.*?: (\w+): .*$/, "$1")).sort();
  assert.deepEqual(keys, ["budget", "bundles", "inject", "nope", "primeBudget", "transport"], `${s.invalid}`);
});

test("F14: the agent dir follows PI_CODING_AGENT_DIR (and getAgentDir())", () => {
  const { root, home } = tree();
  const repo = join(root, "repo");
  const alt = join(root, "altagent");
  mkdirSync(alt, { recursive: true });
  writeFileSync(join(alt, "akb-memory.json"), JSON.stringify({ budget: 777 }));
  assert.equal(loadSettings(repo, { PI_CODING_AGENT_DIR: alt } as NodeJS.ProcessEnv, home).budget, 777);
  assert.equal(loadSettings(repo, env, home, { agentDir: alt }).budget, 777);
  assert.equal(loadSettings(repo, env, home).budget, DEFAULTS.budget);
  assert.equal(agentDirOf({ PI_CODING_AGENT_DIR: "~/x" } as NodeJS.ProcessEnv, "/h"), "/h/x");
});

test("F15: relative bundles in user settings resolve from the project", () => {
  const { root, home } = tree();
  const repo = join(root, "repo");
  writeFileSync(join(home, ".pi", "agent", "settings.json"), JSON.stringify({ akbMemory: { bundles: ["knowledge"], exclude: ["docs-kb"] } }));
  const s = loadSettings(repo, env, home);
  assert.deepEqual(s.bundles, [join(repo, "knowledge")]);
  assert.deepEqual(s.exclude, [join(repo, "docs-kb")]);
});

test("F22: discovery edge cases: empty or quoted manifests, BOMs, bundles beside ancestors", () => {
  const { root } = tree();
  const repo = join(root, "repo");
  const d = (p: string) => (mkdirSync(join(repo, p), { recursive: true }), join(repo, p));
  writeFileSync(join(d("empty"), "manifest.ai-xf.yaml"), "\n");
  assert.ok(!isKnowledgeBundle(join(repo, "empty")));
  writeFileSync(join(d("quoted"), "manifest.ai-xf.yaml"), 'namespace: m\n"x-akb-memory":\n  protocol: 1\n');
  assert.ok(!isKnowledgeBundle(join(repo, "quoted")));
  writeFileSync(join(d("bom"), "index.md"), '\uFEFF---\nokf_version: "0.3"\n---\n# x\n');
  assert.ok(isKnowledgeBundle(join(repo, "bom")));
  writeFileSync(join(d("a/kb"), "index.md"), '---\nokf_version: "0.3"\n---\n# x\n');
  d("a/b");
  const found = discoverBundles(join(repo, "a/b"));
  assert.ok(found.includes(join(repo, "a/kb")), `${found}`);
  assert.ok(found.includes(join(repo, "bom")), `${found}`);
});

test("F23: PI_AKB_BUNDLES=- or none means no bundles; PI_AKB_EXCLUDE excludes", () => {
  const { root, home } = tree();
  const repo = join(root, "repo");
  for (const v of ["-", "none"]) {
    const s = loadSettings(repo, { PI_AKB_BUNDLES: v } as NodeJS.ProcessEnv, home);
    assert.deepEqual([s.bundles, s.bundlesFrom], [[], "env"], v);
  }
  const s = loadSettings(repo, { PI_AKB_EXCLUDE: "docs-kb" } as NodeJS.ProcessEnv, home);
  assert.deepEqual(s.bundles, [join(repo, "knowledge")]);
});
