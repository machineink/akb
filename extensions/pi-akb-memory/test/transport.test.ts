// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// The socket transport against a fake daemon: timeouts, cancellation and reconnecting.
// Test names carry the finding they cover (pi-ext F<n>).

import { test } from "node:test";
import assert from "node:assert/strict";

import { AkbError, createExtension, DEFAULTS, type Exec, type Settings, SocketTransport } from "../src/index.ts";
import { ctx, fakeDaemon, fakePi, run } from "./helpers.ts";

const id = { agent: "pi", actor: "pi/agent", session: "t1" };

/** An exec that starts the fake daemon (`memory daemon start`) and prints an empty config. */
function daemonExec(d: { dir: string; endpoint: string }, calls: string[] = []): Exec {
  return async (_command, args) => {
    calls.push(args.join(" "));
    if (args[0] === "memory" && args[1] === "daemon") return { stdout: JSON.stringify({ running: true, dir: d.dir, endpoint: d.endpoint }), stderr: "", code: 0 };
    if (args.includes("--print-config")) return { stdout: "{}", stderr: "", code: 0 };
    // The CLI fallback.
    return { stdout: JSON.stringify({ via: "cli" }), stderr: "", code: 0 };
  };
}

const settings = (over: Partial<Settings> = {}) => () => ({ ...DEFAULTS, bin: "/fake/akb", transport: "auto" as const, inject: false, prime: false, ...over });

test("F7: a call the daemon never answers times out and closes the connection", async () => {
  const d = await fakeDaemon();
  try {
    const t = await SocketTransport.open(d.endpoint, "tok", {}, id, 200);
    const started = Date.now();
    await assert.rejects(t.call("memory_recall", { query: "q" }), (e: AkbError) => e.kind === "timeout" && /did not answer call within 0.2s/.test(e.message));
    assert.ok(Date.now() - started < 2000);
    assert.equal(t.closed, true, "a stalled daemon is not used again");
    await assert.rejects(t.call("memory_recall", { query: "q" }), (e: AkbError) => e.kind === "io" && e.sent === false);
  } finally {
    await d.close();
  }
});

test("F7: the tool's signal cancels a pending socket call", async () => {
  const d = await fakeDaemon();
  try {
    const t = await SocketTransport.open(d.endpoint, "tok", {}, id, 10_000);
    const ac = new AbortController();
    const p = t.call("memory_recall", { query: "q" }, { signal: ac.signal });
    setTimeout(() => ac.abort(), 20);
    await assert.rejects(p, (e: AkbError) => e.kind === "aborted");
    assert.equal(t.closed, false, "cancelling one call keeps the connection");
    t.close();
  } finally {
    await d.close();
  }
});

test("F7: a stalled daemon does not block the prompt", async () => {
  const d = await fakeDaemon();
  try {
    const { pi, emit } = fakePi();
    createExtension({ exec: daemonExec(d), timeoutMs: 200, settings: settings({ inject: true, bundles: [] }) })(pi);
    const c = ctx("/tmp", "t7");
    await emit("session_start", { reason: "startup" }, c);
    const started = Date.now();
    assert.equal(await emit("before_agent_start", { messageType: "user", prompt: "deploy canary" }, c), undefined);
    assert.ok(Date.now() - started < 3000, `${Date.now() - started}ms`);
  } finally {
    await d.close();
  }
});

test("F2: after the daemon dies, reads reconnect, writes are not repeated, and session end still runs", async () => {
  const d = await fakeDaemon((tool) => (tool === "memory_scopes" ? { layers: [] } : { tool }));
  try {
    const calls: string[] = [];
    const { pi, tools, emit } = fakePi();
    createExtension({ exec: daemonExec(d, calls), settings: settings() })(pi);
    const c = ctx("/tmp", "t2");
    await emit("session_start", { reason: "startup" }, c);
    assert.deepEqual((await run(tools, c, "akb_memory_recall", { query: "q" })).details, { tool: "memory_recall" });
    assert.equal(d.hellos, 1);
    // The daemon dies between calls: the next call opens a new connection.
    d.kill();
    await new Promise((r) => setTimeout(r, 20));
    assert.deepEqual((await run(tools, c, "akb_memory_recall", { query: "q" })).details, { tool: "memory_recall" });
    assert.equal(d.hellos, 2, "reconnected");
    assert.equal(calls.filter((a) => a === "memory daemon start").length, 2, "auto mode restarts the daemon");
    // It dies again; session end reconnects and archives.
    d.kill();
    await new Promise((r) => setTimeout(r, 20));
    await emit("session_shutdown", { reason: "quit" }, c);
    assert.equal(d.calls.at(-1), "memory_session_end");
  } finally {
    await d.close();
  }
  // A write whose connection breaks mid-call is reported, not retried.
  const silent = await fakeDaemon();
  try {
    const { pi, tools } = fakePi();
    createExtension({ exec: daemonExec(silent), settings: settings() })(pi);
    const c = ctx("/tmp", "t2b");
    const p = run(tools, c, "akb_memory_remember", { title: "t", content: "c" });
    await new Promise((r) => setTimeout(r, 50));
    silent.kill();
    const r = await p;
    assert.equal(r.thrown.kind, "io");
    assert.match(r.thrown.message, /hint: the daemon connection broke during a write; recall before retrying/);
    assert.deepEqual(silent.calls, ["memory_remember"], "not sent twice");
  } finally {
    await silent.close();
  }
});
