// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// Test doubles shared by the test files: a minimal pi ExtensionAPI and tool context.

import { createServer, type Server, type Socket } from "node:net";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

/** A minimal pi ExtensionAPI that records registrations and dispatches events. */
export function fakePi() {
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

/** A tool/event context. `notes` collects ui.notify messages (hasUI when given). */
export function ctx(cwd: string, session: string, notes?: string[], extra: Record<string, unknown> = {}) {
  return {
    cwd,
    hasUI: notes !== undefined,
    sessionManager: { getSessionId: () => session },
    ui: { notify: (m: string) => notes?.push(m) },
    ...extra,
  };
}

/** Run a tool; its `details`, or `{thrown}` with the error. */
export async function run(tools: Map<string, any>, c: any, name: string, params: any, signal?: AbortSignal) {
  try {
    return await tools.get(name).execute("id", params, signal, undefined, c);
  } catch (e: any) {
    return { thrown: e };
  }
}

/** A fake akb daemon on a Unix socket: answers hello, then calls with `answer` (or not at all). */
export async function fakeDaemon(answer?: (tool: string, args: any) => any) {
  const dir = mkdtempSync(join(tmpdir(), "pi-akb-fake-daemon-"));
  writeFileSync(join(dir, "token"), "tok\n");
  const endpoint = join(dir, "sock");
  const sockets = new Set<Socket>();
  const calls: string[] = [];
  let hellos = 0;
  const server: Server = createServer((s) => {
    sockets.add(s);
    s.on("close", () => sockets.delete(s));
    s.setEncoding("utf8");
    let buf = "";
    s.on("data", (d: string) => {
      buf += d;
      let i: number;
      while ((i = buf.indexOf("\n")) >= 0) {
        const m = JSON.parse(buf.slice(0, i));
        buf = buf.slice(i + 1);
        if (m.method === "hello") {
          hellos++;
          s.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: { ok: true } }) + "\n");
        } else if (m.method === "call") {
          calls.push(m.params.tool);
          if (answer) s.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: answer(m.params.tool, m.params.args) }) + "\n");
        }
      }
    });
  });
  await new Promise<void>((r) => server.listen(endpoint, r));
  return {
    dir,
    endpoint,
    calls,
    get hellos() {
      return hellos;
    },
    /** Drop every connection, as a daemon that died would. */
    kill() {
      for (const s of sockets) s.destroy();
    },
    close: () => new Promise<void>((r) => server.close(() => r())),
  };
}
