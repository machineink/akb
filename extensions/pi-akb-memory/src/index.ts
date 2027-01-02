// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// pi-akb-memory: akb memory for pi (ADR 0001).
//
// - Tools for the akb memory functions (recall, get, context, remember, update, verify, link,
//   contradict, resolve, forget, promote, layers, session end) and for knowledge bundles
//   (search, get).
// - Calls go to the per-user akb daemon over its socket, or to the `akb` CLI when no daemon
//   is available; akb runs the same code either way.
// - Before each prompt, the prompt is used as a query against the memory layers and the
//   configured knowledge bundles, and the relevant hits are injected as one compact message.
// - When the pi session ends, the session layer is archived (never deleted).

import { readFileSync, realpathSync } from "node:fs";
import { homedir } from "node:os";
import { basename, resolve } from "node:path";
import { type ExtensionAPI, getAgentDir } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import { loadSettings, type Settings } from "./config.ts";
import { briefingRefs, execFailure, frameBriefing, prime, render, retrieve } from "./context.ts";
import { bundleNamespace } from "./discover.ts";
import { AkbError, type Exec, type Identity, openTransport, parseJson, fromEnvelope, type Transport } from "./transport.ts";

export { agentDirOf, DEFAULTS, loadSettings, type LoadOptions, type Settings } from "./config.ts";
export { bundleNamespace, discoverBundles, isKnowledgeBundle } from "./discover.ts";
export { briefingRefs, clean, frameBriefing, prime, render, retrieve, searchQuery, type Hit, type PrimeResult, type Rendered } from "./context.ts";
export * from "./transport.ts";

const S = Type.String;
const O = Type.Optional;
const scopeEnum = Type.Union([Type.Literal("session"), Type.Literal("agent"), Type.Literal("user")]);
/** Layers that reads can name; `repo` is the read-only `<repo>/.akb/memory` layer. */
const readScopes = O(Type.Array(Type.Union(["session", "agent", "user", "global", "repo"].map((s) => Type.Literal(s)))));
const ifMatch = O(S({ description: "etag from akb_memory_get; fails with a conflict if the memory changed since" }));
const limit = O(Type.Integer({ minimum: 1 }));

/** Tool name → (akb tool, description, parameters). */
const MEMORY_TOOLS = {
  akb_memory_recall: ["memory_recall", "Ranked recall across memory layers (session > agent > user > global, and the read-only repo layer). Call before akb_memory_remember.", Type.Object({
    query: S(), limit, tag: O(S()), all: O(Type.Boolean()),
    scopes: readScopes, applies_to: O(Type.Array(S())), archived: O(Type.Boolean()),
  })],
  akb_memory_get: ["memory_get", "Read one memory (namespace/id) with provenance, links, body and etag.", Type.Object({ id: S() })],
  akb_memory_context: ["memory_context", "A compact digest of the memory layers, optionally focused by a query.", Type.Object({
    query: O(S()), budget: O(Type.Integer({ minimum: 500 })), scopes: readScopes,
  })],
  akb_memory_remember: ["memory_remember", "Store a memory as a falsifiable claim with sources. Writes the session layer unless scope says agent or user.", Type.Object({
    title: S(), content: S(), scope: O(scopeEnum), type: O(S()), description: O(S()), id: O(S({ description: "memory id (default: from the title)" })),
    tags: O(Type.Array(S())), sources: O(Type.Array(S())),
    links: O(Type.Array(Type.Object({ rel: S(), to: S(), note: O(S()) }))),
    confidence: O(Type.Union([Type.Literal("high"), Type.Literal("medium"), Type.Literal("low")])),
    stale_after: O(S()), applies_to: O(Type.Array(S())), shared: O(Type.Boolean()),
  })],
  akb_memory_update: ["memory_update", "Replace or append content, or change title/tags/description. Pass if_match.", Type.Object({
    id: S(), if_match: ifMatch, content: O(S()), append: O(S()), title: O(S()), description: O(S()), tags: O(Type.Array(S())),
  })],
  akb_memory_verify: ["memory_verify", "Record that a memory was actually checked (by: process:<name>; human: actors are refused).", Type.Object({ id: S(), by: S(), if_match: ifMatch })],
  akb_memory_link: ["memory_link", "Typed relationship (supports, depends-on, supersedes, …) from one memory to another.", Type.Object({ from: S(), rel: S(), to: S(), note: O(S()), if_match: ifMatch })],
  akb_memory_contradict: ["memory_contradict", "Record that two memories disagree; rewrite neither.", Type.Object({ a: S(), b: S(), note: O(S()), if_match: ifMatch })],
  akb_memory_resolve: ["memory_resolve", "Resolve a contradiction (superseded, reconciled, both-stand).", Type.Object({
    a: S(), b: S(), by: S(), outcome: Type.Union([Type.Literal("superseded"), Type.Literal("reconciled"), Type.Literal("both-stand")]), if_match: ifMatch,
  })],
  akb_memory_forget: ["memory_forget", "Retire a memory as a tombstone (never deleted), optionally naming its successor.", Type.Object({
    id: S(), reason: O(S()), successor: O(S()), merged: O(Type.Boolean()), if_match: ifMatch,
  })],
  akb_memory_promote: ["memory_promote", "Move a memory to a broader layer (agent, user, or parent session): copy with derived-from, tombstone the original.", Type.Object({
    id: S(), to: Type.Union([Type.Literal("agent"), Type.Literal("user"), Type.Literal("parent")]), reason: O(S()), if_match: ifMatch,
  })],
  akb_memory_layers: ["memory_scopes", "The memory layers: scope, namespace, path, writable, default scope.", Type.Object({})],
  akb_memory_session_end: ["memory_session_end", "Archive this session's memory layer and list promotion candidates.", Type.Object({})],
} as const;

/** akb tools that never write: safe to retry after the daemon connection broke mid-call. */
const READ_ONLY = new Set(["memory_recall", "memory_get", "memory_context", "memory_scopes"]);

function text(v: unknown) {
  return { content: [{ type: "text" as const, text: JSON.stringify(v, null, 2) }], details: v as any };
}

/** An error the model sees in full: `kind: message (hint: …)`. pi shows only `message`. */
function toolError(e: unknown): Error {
  if (!(e instanceof AkbError)) return e instanceof Error ? e : new Error(String(e));
  const msg = `${e.kind}: ${e.message}${e.hint ? ` (hint: ${e.hint})` : ""}`;
  return new AkbError(e.kind, msg, e.hint, e.sent);
}

/** The session id in a pi session file's header (first line), else from its name. */
function sessionIdOf(file: string): string | undefined {
  try {
    const id = parseJson(readFileSync(file, "utf8").split("\n", 1)[0])?.id;
    if (typeof id === "string" && id) return id;
  } catch {
    // Unreadable: fall back to the name, `<timestamp>_<id>.jsonl`.
  }
  const m = basename(file).match(/_([^_]+)\.jsonl$/);
  return m?.[1];
}

/** What the extension needs from pi's context objects (tools, events, commands). */
interface Ctx {
  cwd: string;
  hasUI?: boolean;
  ui?: { notify(message: string, type?: "info" | "warning" | "error"): void };
  sessionManager: { getSessionId(): string; getEntries?(): unknown[] };
  isProjectTrusted?(): boolean;
}

export interface Deps {
  /** Override command execution (tests). Defaults to pi.exec. */
  exec?: Exec;
  /** Override settings (tests). `trusted` is `ctx.isProjectTrusted()`. */
  settings?: (cwd: string, trusted: boolean) => Settings;
  /** Socket request timeout in ms (tests). */
  timeoutMs?: number;
}

/** Build the extension with optional dependency overrides. */
export function createExtension(deps: Deps = {}) {
  return function (pi: ExtensionAPI) {
    const exec: Exec =
      deps.exec ??
      (async (command, args, options) => {
        const r = await pi.exec(command, args, options);
        return { stdout: r.stdout, stderr: r.stderr, code: r.code };
      });
    const defaultSettings = (cwd: string, trusted: boolean) => loadSettings(cwd, process.env, homedir(), { trusted, agentDir: getAgentDir() });
    let settings: Settings | undefined;
    let transport: Promise<Transport> | undefined;
    let identity: Identity | undefined;
    let cwd = process.cwd();
    /** Set on resume or fork: the session layers whose archives recall also searches. */
    let lineage: { parent?: string; namespaces?: Promise<Set<string>> } | undefined;
    let primeWarned = false;

    const conf = (ctx?: Ctx) => {
      if (ctx?.cwd) cwd = ctx.cwd;
      // A pi without isProjectTrusted cannot say the project is trusted: its `.pi` is ignored.
      const trusted = typeof ctx?.isProjectTrusted === "function" ? ctx.isProjectTrusted() : false;
      settings ??= (deps.settings ?? defaultSettings)(cwd, trusted);
      return settings;
    };
    /** The open transport; a closed one (the daemon went away) is replaced. */
    const connect = async (ctx?: Ctx): Promise<Transport> => {
      const s = conf(ctx);
      if (transport) {
        const t = await transport.catch(() => undefined);
        if (t && !t.closed) return t;
        transport = undefined;
      }
      identity = {
        agent: s.agent,
        actor: s.actor,
        session: ctx?.sessionManager.getSessionId() ?? identity?.session,
        parentSession: lineage?.parent,
        memoryConfig: process.env.AKB_MEMORY_CONFIG || undefined,
      };
      const p = openTransport(exec, s.bin, identity, s.transport, cwd, { timeoutMs: deps.timeoutMs });
      transport = p;
      p.catch(() => {
        if (transport === p) transport = undefined;
      });
      return p;
    };
    /**
     * One akb memory call. When the daemon connection breaks, the transport is reopened (which
     * restarts the daemon, or falls back to the CLI in auto mode) and the call is retried once,
     * if it cannot have written anything twice.
     */
    const callMemory = async (ctx: Ctx | undefined, tool: string, args: Record<string, unknown>, signal?: AbortSignal) => {
      const t = await connect(ctx);
      try {
        return await t.call(tool, args, { signal });
      } catch (e) {
        if (!(e instanceof AkbError) || e.kind !== "io" || t.kind !== "socket") throw e;
        if (e.sent && !READ_ONLY.has(tool)) {
          throw new AkbError("io", e.message, "the daemon connection broke during a write; recall before retrying, it may have been stored", true);
        }
        t.close();
        return await (await connect(ctx)).call(tool, args, { signal });
      }
    };
    /** The namespaces of this session's layers (and its parent's), from memory_scopes. */
    const lineageNamespaces = (ctx: Ctx | undefined): Promise<Set<string>> => {
      if (!lineage) return Promise.resolve(new Set());
      lineage.namespaces ??= callMemory(ctx, "memory_scopes", {})
        .then((v) => new Set<string>((v?.layers ?? []).filter((l: any) => l.scope === "session").map((l: any) => String(l.namespace))))
        .catch(() => {
          if (lineage) lineage.namespaces = undefined;
          return new Set<string>();
        });
      return lineage.namespaces;
    };
    /**
     * memory_recall that, after a resume or fork, also finds this session's (and its parent's)
     * archived memories: pi archives the session layer when it exits.
     */
    const recall = async (ctx: Ctx | undefined, args: Record<string, unknown>, signal?: AbortSignal) => {
      const r = await callMemory(ctx, "memory_recall", args, signal);
      if (!lineage || args.archived === true || !Array.isArray(r?.results)) return r;
      const own = await lineageNamespaces(ctx);
      if (own.size === 0) return r;
      const a = await callMemory(ctx, "memory_recall", { ...args, archived: true, scopes: ["session"] }, signal).catch(() => undefined);
      const seen = new Set(r.results.map((h: any) => h.ref));
      // An archive's ref is `session-<id>/…`, or `session-<id>@<archive>/…` when the same session
      // id is live again or was archived more than once.
      const extra = (a?.results ?? []).filter((h: any) => own.has(String(h.ref).split("/")[0].split("@")[0]) && !seen.has(h.ref));
      if (extra.length === 0) return r;
      const results = [...r.results, ...extra].sort((x: any, y: any) => y.score - x.score).slice(0, Number(args.limit ?? 10));
      return { ...r, results, count: results.length };
    };
    const reset = async () => {
      const t = transport;
      transport = undefined;
      settings = undefined;
      if (t) (await t.catch(() => undefined))?.close();
    };

    for (const [name, [tool, description, parameters]] of Object.entries(MEMORY_TOOLS)) {
      pi.registerTool({
        name,
        label: name.replace(/_/g, " "),
        description,
        parameters,
        async execute(_id, params, signal, _update, ctx) {
          try {
            const args = params as Record<string, unknown>;
            return text(tool === "memory_recall" ? await recall(ctx, args, signal) : await callMemory(ctx, tool, args, signal));
          } catch (e) {
            throw toolError(e);
          }
        },
      });
    }

    /** `bundle` named by a tool call: a knowledge bundle's namespace, directory name or path. */
    const pickBundle = (s: Settings, arg: string): string => {
      const real = (p: string) => {
        try {
          return realpathSync(p);
        } catch {
          return resolve(p);
        }
      };
      const byName = s.bundles.find((b) => arg === bundleNamespace(b) || arg === basename(b));
      if (byName) return byName;
      const p = real(resolve(cwd, arg));
      const byPath = s.bundles.find((b) => real(b) === p);
      if (byPath) return byPath;
      if (s.unrestricted) return p;
      const known = s.bundles.map((b) => `${bundleNamespace(b)} (${b})`).join(", ") || "none";
      throw new AkbError("usage", `bundle ${arg} is not one of the knowledge bundles: ${known}`, "pass a namespace or path from the list, or set akbMemory.unrestricted to read any directory");
    };
    const bundlesFor = (s: Settings, bundle: string | undefined): string[] => {
      const bundles = bundle ? [pickBundle(s, bundle)] : s.bundles;
      if (bundles.length === 0) {
        throw new AkbError("usage", "no knowledge bundles: none found in the project, and none configured (akbMemory.bundles in .pi/settings.json, .pi/akb-memory.json or PI_AKB_BUNDLES)");
      }
      return bundles;
    };
    /** One read-only okf tool call on a bundle. */
    const okf = async (s: Settings, bundle: string, tool: string, args: unknown, signal?: AbortSignal) => {
      const r = await exec(s.bin, ["mcp", "--bundle", bundle, "--read-only", "--call", tool, "--args", JSON.stringify(args)], { timeout: 20000, cwd, signal });
      const v = parseJson(r.stdout);
      if (r.code === 0 && v !== undefined && !v?.error) return { bundle, value: v };
      const e = fromEnvelope(v, execFailure(s.bin, r));
      return { bundle, error: e };
    };

    pi.registerTool({
      name: "akb_knowledge_search",
      label: "akb knowledge search",
      description: "Ranked search of the configured akb knowledge bundles (or one bundle, by namespace or path). Returns refs, titles, types, trust tiers and descriptions.",
      promptSnippet: "Search akb knowledge bundles for concepts relevant to a question",
      parameters: Type.Object({ query: S(), bundle: O(S({ description: "a knowledge bundle's namespace or path (default: all)" })), limit }),
      async execute(_id, params, signal, _update, ctx) {
        try {
          const s = conf(ctx);
          const bundles = bundlesFor(s, params.bundle);
          const all = await Promise.all(bundles.map((b) => okf(s, b, "okf_search", { query: params.query, limit: params.limit ?? s.limit }, signal)));
          const failed = all.filter((r) => r.error);
          if (failed.length === all.length) {
            throw new AkbError(failed[0].error!.kind, failed.map((r) => `${r.bundle}: ${r.error!.message}`).join("; "), failed[0].error!.hint);
          }
          return text({
            results: all.map((r) => (r.error ? { bundle: r.bundle, error: `${r.error.kind}: ${r.error.message}` } : { bundle: r.bundle, items: r.value.items ?? [] })),
          });
        } catch (e) {
          throw toolError(e);
        }
      },
    });

    pi.registerTool({
      name: "akb_knowledge_get",
      label: "akb knowledge get",
      description: "Read one concept from a knowledge bundle by ref (namespace/id), id or concept path: frontmatter, trust, freshness and body.",
      parameters: Type.Object({ id: S(), bundle: O(S({ description: "a knowledge bundle's namespace or path (default: all, in order)" })) }),
      async execute(_id, params, signal, _update, ctx) {
        try {
          const s = conf(ctx);
          const bundles = bundlesFor(s, params.bundle);
          const all = await Promise.all(bundles.map((b) => okf(s, b, "okf_get", { id: params.id }, signal)));
          const hit = all.find((r) => !r.error);
          if (hit) return text({ bundle: hit.bundle, concept: hit.value });
          // A bundle that failed to load says more than another's "not found".
          const errors = all.map((r) => r.error!);
          const worst = errors.find((e) => !/not found/i.test(e.message)) ?? errors[errors.length - 1];
          const detail = all.length > 1 ? all.map((r) => `${r.bundle}: ${r.error!.message}`).join("; ") : worst.message;
          throw new AkbError(worst.kind, `${params.id}: ${detail}`, worst.hint);
        } catch (e) {
          throw toolError(e);
        }
      },
    });

    pi.registerTool({
      name: "akb_prime",
      label: "akb prime",
      description: "A short briefing to re-orient after a lost or compacted session: the knowledge bundles here (what each holds, where to start, recent changes, open contradictions) and the memory layers (recent memories, the last archived session). Pass query (the task) for the most relevant concepts and memories.",
      promptSnippet: "Get a briefing on the knowledge bundles and memory in this project",
      parameters: Type.Object({ query: O(S()), budget: O(Type.Integer({ minimum: 500 })) }),
      async execute(_id, params, signal, _update, ctx) {
        const s = conf(ctx);
        const r = await prime(exec, s, { query: params.query, budget: params.budget ?? 6000, session: ctx.sessionManager.getSessionId(), cwd, signal });
        if ("error" in r) throw new Error(r.error);
        return { content: [{ type: "text" as const, text: frameBriefing(r.markdown) }], details: { markdown: r.markdown } };
      },
    });

    pi.registerCommand("akb-memory", {
      description: "Show akb memory transport, layers and settings",
      handler: async (_args, ctx) => {
        const s = conf(ctx);
        const t = await connect(ctx).catch((e: Error) => e);
        const layers = t instanceof Error ? t.message : await t.call("memory_scopes", {}).catch((e: Error) => e.message);
        const msg = JSON.stringify({ transport: t instanceof Error ? "unavailable" : t.kind, settings: s, invalid: s.invalid, layers }, null, 2);
        // Print and RPC modes have no UI to notify.
        if (ctx.hasUI) ctx.ui.notify(msg, s.invalid.length ? "warning" : "info");
        else process.stderr.write(msg + "\n");
      },
    });

    // A briefing is due on the first prompt after the session starts, is resumed or forked,
    // or is compacted: the moments the agent has lost (part of) its context.
    let briefingDue = false;
    // Refs already in the conversation since it was last compacted: not injected again.
    let injected = new Set<string>();

    pi.on("session_start", async (event, ctx) => {
      await reset();
      injected = new Set();
      const resumed =
        event.reason === "resume" ||
        event.reason === "fork" ||
        (event.reason === "startup" && (ctx.sessionManager.getEntries?.().length ?? 0) > 0);
      lineage = undefined;
      if (resumed) {
        lineage = {};
        if (event.reason === "fork" && event.previousSessionFile) lineage.parent = sessionIdOf(event.previousSessionFile);
      }
      const s = conf(ctx);
      briefingDue = event.reason !== "reload";
      if (s.invalid.length && ctx.hasUI && event.reason !== "reload") ctx.ui.notify(`akb memory: ignored settings:\n${s.invalid.join("\n")}`, "warning");
    });

    pi.on("session_compact", async () => {
      briefingDue = true;
      injected = new Set();
    });

    pi.on("before_agent_start", async (event, ctx) => {
      const s = conf(ctx);
      if (event.messageType !== "user") return;
      const parts: string[] = [];
      let refs: string[] = [];
      let primed = false;
      if (s.prime && briefingDue) {
        briefingDue = false;
        const r = await prime(exec, s, { query: event.prompt, session: ctx.sessionManager.getSessionId(), cwd }).catch((e: Error) => ({ error: e.message }));
        if ("markdown" in r) {
          parts.push(frameBriefing(r.markdown));
          for (const ref of briefingRefs(r.markdown)) injected.add(ref);
          primed = true;
        } else if (!primeWarned) {
          primeWarned = true;
          if (ctx.hasUI) ctx.ui.notify(`akb briefing unavailable: ${r.error}`, "warning");
        }
      }
      if (s.inject) {
        const memory = await connect(ctx).then(
          () => (a: { query: string; limit: number }) => recall(ctx, a),
          () => undefined,
        );
        const hits = (await retrieve(memory, exec, s, event.prompt)).filter((h) => !injected.has(h.ref));
        const r = render(hits, s.budget);
        if (r) {
          parts.push(r.content);
          refs = r.refs;
          for (const ref of r.refs) injected.add(ref);
        }
      }
      if (parts.length === 0) return;
      return {
        message: {
          customType: "akb-context",
          content: parts.join("\n\n"),
          display: false,
          details: { refs, primed },
        },
      };
    });

    pi.on("session_shutdown", async (event, ctx) => {
      const s = conf(ctx);
      if (event.reason !== "reload" && s.endSession) {
        await callMemory(ctx, "memory_session_end", {}).catch(() => undefined);
      }
      await reset();
    });
  };
}

export default createExtension();
