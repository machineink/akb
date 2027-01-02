// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// Transports to akb memory: the daemon's socket (JSON-RPC, ADR 0001 §7) or the `akb` CLI.
// Both run the same Toolbox code in akb, so results are the same; the socket adds the daemon's
// cache, change notifications and session registry.

import { readFileSync } from "node:fs";
import { connect, type Socket } from "node:net";
import { join } from "node:path";

/** Run a program without a shell (pi.exec in the extension, child_process in tests). */
export type Exec = (
  command: string,
  args: string[],
  options?: { timeout?: number; cwd?: string; signal?: AbortSignal },
) => Promise<{ stdout: string; stderr: string; code: number }>;

/** An akb error envelope (`{kind, message, hint}`). */
export class AkbError extends Error {
  kind: string;
  hint?: string;
  /**
   * False when the request never reached akb (the connection was already closed), so retrying
   * it cannot repeat a write.
   */
  sent: boolean;
  constructor(kind: string, message: string, hint?: string, sent = true) {
    super(message);
    this.kind = kind;
    this.hint = hint;
    this.sent = sent;
  }
}

/** Options for one call. */
export interface CallOptions {
  /** Abort the call (the tool's signal). */
  signal?: AbortSignal;
}

/** Who is calling: the stable agent name and pi's session id. */
export interface Identity {
  agent: string;
  session?: string;
  /** Optional memory.yaml overlay. */
  memoryConfig?: string;
  /** Actor recorded on writes. */
  actor: string;
  /** The session this one was forked from: readable, and the target of promote --to parent. */
  parentSession?: string;
}

export interface Transport {
  readonly kind: "socket" | "cli";
  /** The transport can no longer make calls (the daemon connection closed); open a new one. */
  readonly closed: boolean;
  call(tool: string, args: Record<string, unknown>, options?: CallOptions): Promise<any>;
  close(): void;
}

function scopeFlags(id: Identity): string[] {
  const f = ["--agent", id.agent, "--actor", id.actor];
  if (id.session) f.push("--session", id.session);
  if (id.parentSession) f.push("--parent-session", id.parentSession);
  if (id.memoryConfig) f.push("--memory-config", id.memoryConfig);
  return f;
}

/** `text` as JSON, or undefined. */
export function parseJson(text: string): any {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

/** The error in an akb envelope (`{"error": {...}}`), else `fallback` as an internal error. */
export function fromEnvelope(v: any, fallback: string): AkbError {
  const e = v?.error;
  if (e && typeof e === "object" && typeof e.message === "string") {
    return new AkbError(String(e.kind ?? "internal"), e.message, e.hint);
  }
  return new AkbError("internal", fallback);
}

/** Runs each call as `akb mcp --scoped --call <tool>` in a new process. */
export class CliTransport implements Transport {
  readonly kind = "cli" as const;
  readonly closed = false;
  private exec: Exec;
  private bin: string;
  private id: Identity;
  private cwd?: string;
  constructor(exec: Exec, bin: string, id: Identity, cwd?: string) {
    this.exec = exec;
    this.bin = bin;
    this.id = id;
    this.cwd = cwd;
  }

  async call(tool: string, args: Record<string, unknown>, options: CallOptions = {}): Promise<any> {
    const r = await this.exec(
      this.bin,
      ["mcp", "--scoped", ...scopeFlags(this.id), "--call", tool, "--args", JSON.stringify(args)],
      { timeout: REQUEST_TIMEOUT_MS, cwd: this.cwd, signal: options.signal },
    );
    if (options.signal?.aborted) throw new AkbError("aborted", `${tool} was cancelled`);
    const v = parseJson(r.stdout);
    if (r.code !== 0 || v === undefined || v?.error) {
      const missing = /ENOENT/.test(r.stderr) ? `akb not found at \`${this.bin}\`; install it or set PI_AKB_BIN` : "";
      throw fromEnvelope(v, missing || r.stderr.trim() || `akb exited with ${r.code}`);
    }
    return v;
  }

  close(): void {}
}

/** How long one call may take, over the socket or the CLI. */
export const REQUEST_TIMEOUT_MS = 30000;

/** Talks JSON-RPC to the per-user daemon over its socket. */
export class SocketTransport implements Transport {
  readonly kind = "socket" as const;
  private sock: Socket;
  private buf = "";
  private next = 1;
  private pending = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>();
  private timeoutMs: number;
  private ended = false;
  /** Change notifications (`memory/changed`) pushed by the daemon. */
  readonly notifications: any[] = [];
  /** The daemon's hello reply. */
  info: any;

  get closed(): boolean {
    return this.ended;
  }

  private constructor(sock: Socket, timeoutMs: number) {
    this.sock = sock;
    this.timeoutMs = timeoutMs;
    sock.setEncoding("utf8");
    sock.on("data", (d: string) => this.onData(d));
    const fail = (e: Error) => {
      this.ended = true;
      for (const p of this.pending.values()) p.reject(e);
      this.pending.clear();
    };
    sock.on("error", fail);
    sock.on("close", () => fail(new AkbError("io", "memory daemon closed the connection")));
  }

  /**
   * Connect and say hello. `config` is the resolved server configuration from
   * `akb mcp --scoped --print-config`, so the daemon resolves layers exactly as akb does.
   */
  static async open(
    endpoint: string,
    token: string,
    config: unknown,
    id: Identity,
    timeoutMs = REQUEST_TIMEOUT_MS,
  ): Promise<SocketTransport> {
    const sock = await new Promise<Socket>((resolve, reject) => {
      const s = connect(endpoint);
      s.once("connect", () => resolve(s));
      s.once("error", reject);
    });
    const t = new SocketTransport(sock, timeoutMs);
    try {
      t.info = await t.request("hello", {
        protocol: PROTOCOL,
        akb_version: "pi-akb-memory",
        token,
        config,
        session: id.session ?? null,
        agent: id.agent,
        actor: id.actor,
      }, { id: 0 });
    } catch (e) {
      t.close();
      throw e;
    }
    return t;
  }

  private onData(d: string) {
    this.buf += d;
    let i: number;
    while ((i = this.buf.indexOf("\n")) >= 0) {
      const line = this.buf.slice(0, i);
      this.buf = this.buf.slice(i + 1);
      const v = parseJson(line);
      if (!v) continue;
      if (v.method && v.id === undefined) {
        this.notifications.push(v);
        continue;
      }
      const p = this.pending.get(v.id);
      if (!p) continue;
      this.pending.delete(v.id);
      if (v.error) {
        const data = v.error.data;
        p.reject(data?.error ? fromEnvelope(data, v.error.message) : new AkbError(v.error.code === -32001 ? "protocol" : "internal", String(v.error.message)));
      } else {
        p.resolve(v.result);
      }
    }
  }

  /**
   * One JSON-RPC request. It fails after `timeoutMs` without a reply, closing the connection
   * (a daemon that stopped answering is not used again), or when `signal` aborts.
   */
  private request(method: string, params: unknown, options: { id?: number; signal?: AbortSignal } = {}): Promise<any> {
    if (this.ended) return Promise.reject(new AkbError("io", "memory daemon connection is closed", undefined, false));
    if (options.signal?.aborted) return Promise.reject(new AkbError("aborted", `${method} was cancelled`, undefined, false));
    const rid = options.id ?? this.next++;
    return new Promise((resolve, reject) => {
      const done = () => {
        clearTimeout(timer);
        options.signal?.removeEventListener("abort", onAbort);
      };
      const timer = setTimeout(() => {
        this.pending.delete(rid);
        done();
        reject(new AkbError("timeout", `memory daemon did not answer ${method} within ${this.timeoutMs / 1000}s`, "the connection was closed; the next call reconnects"));
        this.close();
      }, this.timeoutMs);
      const onAbort = () => {
        this.pending.delete(rid);
        done();
        reject(new AkbError("aborted", `${method} was cancelled`));
      };
      options.signal?.addEventListener("abort", onAbort, { once: true });
      this.pending.set(rid, {
        resolve: (v) => {
          done();
          resolve(v);
        },
        reject: (e) => {
          done();
          reject(e);
        },
      });
      this.sock.write(JSON.stringify({ jsonrpc: "2.0", id: rid, method, params }) + "\n");
    });
  }

  call(tool: string, args: Record<string, unknown>, options: CallOptions = {}): Promise<any> {
    return this.request("call", { tool, args }, { signal: options.signal });
  }

  status(): Promise<any> {
    return this.request("status", {});
  }

  close(): void {
    this.ended = true;
    for (const p of this.pending.values()) p.reject(new AkbError("io", "memory daemon connection is closed"));
    this.pending.clear();
    this.sock.destroy();
  }
}

/** Wire protocol spoken by this client (akb `remote::PROTOCOL`). */
export const PROTOCOL = 2;

export type TransportMode = "auto" | "socket" | "cli";

/**
 * Open a transport. `socket` requires the daemon (started on demand); `cli` never uses it;
 * `auto` tries the socket and falls back to the CLI.
 */
export async function openTransport(
  exec: Exec,
  bin: string,
  id: Identity,
  mode: TransportMode,
  cwd?: string,
  options: { timeoutMs?: number } = {},
): Promise<Transport> {
  const cli = new CliTransport(exec, bin, id, cwd);
  if (mode === "cli") return cli;
  try {
    const st = await exec(bin, ["memory", "daemon", "start"], { timeout: 15000, cwd });
    const s = parseJson(st.stdout);
    if (st.code !== 0 || !s?.running) throw fromEnvelope(s, st.stderr.trim() || "memory daemon did not start");
    const token = readFileSync(join(s.dir, "token"), "utf8").trim();
    const cfg = await exec(bin, ["mcp", "--scoped", ...scopeFlags(id), "--print-config"], { timeout: 15000, cwd });
    const config = parseJson(cfg.stdout);
    if (cfg.code !== 0 || !config) throw fromEnvelope(config, cfg.stderr.trim() || "akb mcp --print-config failed");
    return await SocketTransport.open(s.endpoint, token, config, id, options.timeoutMs);
  } catch (e) {
    if (mode === "socket") throw e;
    return cli;
  }
}
