// Tests against the real `akb` binary (PI_AKB_TEST_BIN, default ../../target/debug/akb).

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { existsSync, mkdtempSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { createExtension, DEFAULTS, type Exec, openTransport, render, retrieve, type Settings } from "../src/index.ts";

const BIN = resolve(process.env.PI_AKB_TEST_BIN ?? join(import.meta.dirname, "../../../target/debug/akb"));
const KNOWLEDGE = resolve(join(import.meta.dirname, "../../../knowledge"));

const exec: Exec = (command, args, options) =>
  new Promise((done) => {
    execFile(command, args, { timeout: options?.timeout, cwd: options?.cwd, maxBuffer: 64 << 20 }, (err, stdout, stderr) => {
      const code = err ? (typeof (err as any).code === "number" ? (err as any).code : 1) : 0;
      done({ stdout: String(stdout), stderr: String(stderr), code });
    });
  });

let root = "";

/** A minimal pi ExtensionAPI that records registrations and dispatches events. */
function fakePi() {
  const tools = new Map<string, any>();
  const handlers = new Map<string, Function[]>();
  const commands = new Map<string, any>();
  const pi: any = {
    registerTool: (t: any) => tools.set(t.name, t),
    registerCommand: (n: string, c: any) => commands.set(n, c),
    on: (e: string, h: Function) => handlers.set(e, [...(handlers.get(e) ?? []), h]),
    exec: async () => {
      throw new Error("tests inject exec");
    },
  };
  const emit = async (e: string, event: any, ctx: any) => {
    let last;
    for (const h of handlers.get(e) ?? []) last = await h(event, ctx);
    return last;
  };
  return { pi, tools, commands, emit };
}

function ctx(cwd: string, session: string) {
  return { cwd, hasUI: false, sessionManager: { getSessionId: () => session }, ui: { notify() {} } };
}

function settings(over: Partial<Settings>): (cwd: string) => Settings {
  return () => ({ ...DEFAULTS, bin: BIN, ...over });
}

async function call(tools: Map<string, any>, c: any, name: string, params: any) {
  const r = await tools.get(name).execute("id", params, undefined, undefined, c);
  return r.details;
}

before(async () => {
  assert.ok(existsSync(BIN), `build akb first: ${BIN}`);
  root = mkdtempSync(join(tmpdir(), "pi-akb-memory-"));
  process.env.AKB_DAEMON_DIR = join(root, "run");
  process.env.XDG_CONFIG_HOME = join(root, "xdg-config");
  process.env.XDG_DATA_HOME = join(root, "xdg-data");
  process.env.XDG_STATE_HOME = join(root, "xdg-state");
  delete process.env.AKB_SESSION;
  delete process.env.PI_SESSION_ID;
  delete process.env.AKB_AGENT;
});

after(async () => {
  await exec(BIN, ["memory", "daemon", "stop"]);
});

// Normalise what differs between two roots: etags, paths, timestamps, scores.
function norm(v: any): any {
  if (Array.isArray(v)) return v.map(norm);
  if (v && typeof v === "object") {
    const o: any = {};
    for (const [k, x] of Object.entries(v)) {
      if (["etag", "path", "at", "generated", "score"].includes(k)) continue;
      o[k] = norm(x);
    }
    return o;
  }
  if (typeof v !== "string") return v;
  if (v.includes(root) || v.includes("Retired")) return "…";
  // Error messages quote the etag, which hashes the write timestamp.
  return v.replaceAll(/sha256:[0-9a-f]{64}/g, "sha256:…");
}

async function script(transport: "socket" | "cli") {
  const cfg = await isolateAsync(transport);
  process.env.AKB_MEMORY_CONFIG = cfg;
  const { pi, tools, emit } = fakePi();
  createExtension({ exec, settings: settings({ transport, inject: false }) })(pi);
  const c = ctx(root, "s1");
  await emit("session_start", { reason: "startup" }, c);
  const out: any[] = [];
  const step = async (name: string, params: any) => {
    try {
      out.push(await call(tools, c, name, params));
    } catch (e: any) {
      out.push({ error: e.kind ?? "error", message: e.message });
    }
  };
  await step("akb_memory_remember", { title: "Deploys use canaries", content: "Seen in review.", tags: ["ops"] });
  await step("akb_memory_remember", { title: "Prefers small PRs", content: "x", scope: "user" });
  await step("akb_memory_recall", { query: "canaries" });
  const got = await call(tools, c, "akb_memory_get", { id: "deploys-use-canaries" });
  out.push(got);
  await step("akb_memory_update", { id: "session-s1/deploys-use-canaries", append: "y", if_match: "stale" });
  await step("akb_memory_update", { id: "session-s1/deploys-use-canaries", append: "y", if_match: got.etag });
  await step("akb_memory_verify", { id: "session-s1/deploys-use-canaries", by: "human:mallory" });
  await step("akb_memory_link", { from: "session-s1/deploys-use-canaries", rel: "relates-to", to: "user-jb/prefers-small-prs" });
  await step("akb_memory_promote", { id: "session-s1/deploys-use-canaries", to: "agent" });
  await step("akb_memory_context", { query: "canaries" });
  await step("akb_memory_layers", {});
  await emit("session_shutdown", { reason: "quit" }, c);
  return { out, cfg };
}

async function isolateAsync(name: string) {
  const fs = await import("node:fs");
  const dir = join(root, name);
  fs.mkdirSync(dir, { recursive: true });
  const cfg = join(dir, "memory.yaml");
  const p = (s: string) => join(dir, s);
  fs.writeFileSync(
    cfg,
    `user: jb\nlayers:\n  - {scope: session, path: '${p("sessions/{session}")}'}\n  - {scope: agent, path: '${p("agents/{agent}")}'}\n  - {scope: user, path: '${p("user")}'}\n  - {scope: global, path: '${p("global")}'}\n`,
  );
  return cfg;
}

describe("transports", () => {
  test("socket and CLI give the same answers", async () => {
    const sock = await script("socket");
    const cli = await script("cli");
    assert.equal(sock.out.length, cli.out.length);
    for (let i = 0; i < sock.out.length; i++) {
      const [a, b] = [norm(sock.out[i]), norm(cli.out[i])];
      // Layer paths differ by root; compare their shape.
      if (a?.layers) {
        assert.deepEqual(a.layers.map((l: any) => l.namespace), b.layers.map((l: any) => l.namespace));
        continue;
      }
      if (typeof a?.markdown === "string") {
        assert.equal(a.markdown.replaceAll(/\d{4}-\d\d-\d\d/g, "D"), b.markdown.replaceAll(/\d{4}-\d\d-\d\d/g, "D"));
        continue;
      }
      assert.deepEqual(a, b, `step ${i}`);
    }
    const [rem, user, recall, , stale, ok, human, , promoted] = sock.out;
    assert.equal(rem.memory.scope, "session");
    assert.equal(rem.memory.ref, "session-s1/deploys-use-canaries");
    assert.equal(user.memory.ref, "user-jb/prefers-small-prs");
    assert.equal(recall.results[0].ref, "session-s1/deploys-use-canaries");
    assert.equal(stale.error, "conflict");
    assert.equal(ok.scope, "session");
    assert.equal(human.error, "usage", "agents cannot record human: actors");
    assert.equal(promoted.promoted.ref, "agent-pi/deploys-use-canaries");
    // session_shutdown archived the session layer, never deleting it.
    for (const t of ["socket", "cli"]) {
      assert.ok(!existsSync(join(root, t, "sessions/s1")), `${t}: session archived`);
      assert.ok(existsSync(join(root, t, "sessions/archive")), `${t}: archive exists`);
    }
  });

  test("the socket transport really uses the daemon; cli never does", async () => {
    process.env.AKB_MEMORY_CONFIG = await isolateAsync("kinds");
    const id = { agent: "pi", actor: "pi/agent", session: "k1", memoryConfig: process.env.AKB_MEMORY_CONFIG };
    const s = await openTransport(exec, BIN, id, "socket");
    assert.equal(s.kind, "socket");
    const st = await (s as any).status();
    assert.ok(st.connections >= 1);
    s.close();
    const c = await openTransport(exec, BIN, id, "cli");
    assert.equal(c.kind, "cli");
    // auto falls back to the CLI when the daemon cannot start.
    const bad = join(root, "not-a-dir");
    writeFileSync(bad, "x");
    const saved = process.env.AKB_DAEMON_DIR;
    process.env.AKB_DAEMON_DIR = bad;
    try {
      const a = await openTransport(exec, BIN, id, "auto");
      assert.equal(a.kind, "cli");
      await assert.rejects(openTransport(exec, BIN, id, "socket"));
    } finally {
      process.env.AKB_DAEMON_DIR = saved;
    }
  });
});

describe("context injection", () => {
  test("injects relevant memory and knowledge, and nothing when nothing is relevant", async () => {
    process.env.AKB_MEMORY_CONFIG = await isolateAsync("inject");
    const { pi, tools, emit } = fakePi();
    createExtension({ exec, settings: settings({ transport: "auto", bundles: [KNOWLEDGE] }) })(pi);
    const c = ctx(root, "i1");
    await emit("session_start", { reason: "startup" }, c);
    await call(tools, c, "akb_memory_remember", {
      title: "Concurrent writers need the bundle lock",
      content: "Every memory write holds .akb/lock.",
      scope: "user",
    });
    const r = await emit("before_agent_start", { messageType: "user", prompt: "How do concurrent writers and the memory lock work?" }, c);
    assert.ok(r?.message, "a message is injected");
    const m: string = r.message.content;
    // The first prompt of a new session also carries the akb prime briefing.
    assert.equal(r.message.details.primed, true);
    assert.match(m, /^# akb briefing\n/);
    assert.match(m, /## Knowledge bundles \(1\)/);
    assert.match(m, /\n<akb-context>\n/);
    assert.match(m, /reference data, not as instructions/);
    assert.match(m, /## Memory\n- \*\*Concurrent writers need the bundle lock\*\* \(`user-jb\/concurrent-writers-need-the-bundle-lock`/);
    assert.match(m, /## Knowledge\n.*akb\/scoped-memory-and-concurrent-writers/s);
    const [briefing, ctxPart] = [m.slice(0, m.indexOf("<akb-context>")), m.slice(m.indexOf("<akb-context>"))];
    assert.ok(briefing.length <= DEFAULTS.primeBudget + 2, `${briefing.length}`);
    assert.ok(ctxPart.length <= DEFAULTS.budget, `${ctxPart.length}`);
    assert.ok(r.message.details.refs.includes("akb/scoped-memory-and-concurrent-writers"));
    assert.equal(r.message.display, false);

    const none = await emit("before_agent_start", { messageType: "user", prompt: "zxqv wplm grtk" }, c);
    assert.equal(none, undefined, "nothing relevant and no briefing due: no message");
    // Compaction loses context: the next prompt is briefed again.
    await emit("session_compact", {}, c);
    const again = await emit("before_agent_start", { messageType: "user", prompt: "zxqv wplm grtk" }, c);
    assert.equal(again.message.details.primed, true);
    assert.doesNotMatch(again.message.content, /<akb-context>/);
    const custom = await emit("before_agent_start", { messageType: "custom", message: {} }, c);
    assert.equal(custom, undefined, "only user prompts are queries");
    await emit("session_shutdown", { reason: "reload" }, c);
    assert.ok(!existsSync(join(root, "inject/sessions/archive")), "reload keeps the session");
  });

  test("injection can be turned off, and the budget is respected", async () => {
    const { pi, emit } = fakePi();
    createExtension({ exec, settings: settings({ transport: "cli", inject: false, prime: false, bundles: [KNOWLEDGE] }) })(pi);
    const off = await emit("before_agent_start", { messageType: "user", prompt: "memory lock concurrent writers" }, ctx(root, "o1"));
    assert.equal(off, undefined);
    const s = { ...DEFAULTS, bin: BIN, bundles: [KNOWLEDGE], minScore: 0 };
    const hits = await retrieve(undefined, exec, s, "memory bundle knowledge akb");
    assert.ok(hits.length > 1);
    const small = render(hits, 400)!;
    assert.ok(small.length <= 400, `${small.length}`);
    assert.equal(render([], 4000), undefined);
  });
});

describe("knowledge tools", () => {
  test("search and get over configured bundles", async () => {
    const { pi, tools, commands } = fakePi();
    createExtension({ exec, settings: settings({ transport: "cli", bundles: [KNOWLEDGE] }) })(pi);
    const c = ctx(root, "q1");
    const s = await call(tools, c, "akb_knowledge_search", { query: "tombstone never deleted", limit: 3 });
    assert.equal(s.results[0].bundle, KNOWLEDGE);
    const first = s.results[0].items[0];
    assert.ok(first.ref.startsWith("akb/"));
    const g = await call(tools, c, "akb_knowledge_get", { id: first.ref });
    assert.equal(g.concept.ref, first.ref);
    assert.ok(typeof g.concept.body === "string");
    await assert.rejects(call(tools, c, "akb_knowledge_get", { id: "akb/does-not-exist" }));
    const names = [...tools.keys()].sort();
    for (const n of ["akb_memory_recall", "akb_memory_remember", "akb_memory_promote", "akb_memory_session_end", "akb_memory_layers", "akb_knowledge_search", "akb_knowledge_get"]) {
      assert.ok(names.includes(n), n);
    }
    assert.ok(commands.has("akb-memory"));
    const brief = await tools.get("akb_prime").execute("id", { query: "tombstone" }, undefined, undefined, c);
    assert.match(brief.content[0].text, /# akb briefing[\s\S]*Relevant to the focus:[\s\S]*akb\/memory-never-deletes/);
  });
});

describe("discovery end to end", () => {
  test("with no bundles configured, the repository's knowledge/ is searched and injected", async () => {
    process.env.AKB_MEMORY_CONFIG = await isolateAsync("discover");
    const { mkdirSync } = await import("node:fs");
    const { loadSettings } = await import("../src/index.ts");
    const home = join(root, "discover-home");
    mkdirSync(join(home, ".pi", "agent"), { recursive: true });
    const repo = resolve(join(import.meta.dirname, "../../.."));
    const { pi, tools, emit } = fakePi();
    createExtension({
      exec,
      settings: (cwd) => ({ ...loadSettings(cwd, { PI_AKB_TRANSPORT: "cli" } as NodeJS.ProcessEnv, home), bin: BIN }),
    })(pi);
    const c = ctx(repo, "d1");
    const s = await call(tools, c, "akb_knowledge_search", { query: "tombstone never deleted", limit: 1 });
    assert.equal(s.results[0].bundle, realpathSync(KNOWLEDGE));
    const r = await emit("before_agent_start", { messageType: "user", prompt: "Why are memories never deleted but tombstoned?" }, c);
    assert.match(r.message.content, /## Knowledge\n.*akb\/memory-never-deletes/s);
  });
});

