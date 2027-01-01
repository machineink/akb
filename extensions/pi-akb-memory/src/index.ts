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

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import { loadSettings, type Settings } from "./config.ts";
import { prime, render, retrieve } from "./context.ts";
import { type Exec, type Identity, openTransport, type Transport } from "./transport.ts";

export { agentDirOf, DEFAULTS, loadSettings, type LoadOptions, type Settings } from "./config.ts";
export { bundleNamespace, discoverBundles, isKnowledgeBundle } from "./discover.ts";
export { prime, render, retrieve } from "./context.ts";
export * from "./transport.ts";

const S = Type.String;
const O = Type.Optional;
const scopeEnum = Type.Union([Type.Literal("session"), Type.Literal("agent"), Type.Literal("user")]);
const ifMatch = O(S({ description: "etag from akb_memory_get; fails with a conflict if the memory changed since" }));

/** Tool name → (akb tool, description, parameters). */
const MEMORY_TOOLS = {
  akb_memory_recall: ["memory_recall", "Ranked recall across memory layers (session > agent > user > global). Call before akb_memory_remember.", Type.Object({
    query: S(), limit: O(Type.Number()), tag: O(S()), all: O(Type.Boolean()),
    scopes: O(Type.Array(S())), applies_to: O(Type.Array(S())), archived: O(Type.Boolean()),
  })],
  akb_memory_get: ["memory_get", "Read one memory (namespace/id) with provenance, links, body and etag.", Type.Object({ id: S() })],
  akb_memory_context: ["memory_context", "A compact digest of the memory layers, optionally focused by a query.", Type.Object({ query: O(S()), budget: O(Type.Number()) })],
  akb_memory_remember: ["memory_remember", "Store a memory as a falsifiable claim with sources. Writes the session layer unless scope says agent or user.", Type.Object({
    title: S(), content: S(), scope: O(scopeEnum), type: O(S()), description: O(S()),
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

function text(v: unknown) {
  return { content: [{ type: "text" as const, text: JSON.stringify(v, null, 2) }], details: v as any };
}

export interface Deps {
  /** Override command execution (tests). Defaults to pi.exec. */
  exec?: Exec;
  /** Override settings (tests). */
  settings?: (cwd: string) => Settings;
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
    let settings: Settings | undefined;
    let transport: Promise<Transport> | undefined;
    let identity: Identity | undefined;
    let cwd = process.cwd();

    const conf = (c?: string) => {
      if (c) cwd = c;
      settings ??= (deps.settings ?? loadSettings)(cwd);
      return settings;
    };
    const connect = (ctx?: { cwd: string; sessionManager: { getSessionId(): string } }) => {
      const s = conf(ctx?.cwd);
      if (!transport) {
        identity = {
          agent: s.agent,
          actor: s.actor,
          session: ctx?.sessionManager.getSessionId() ?? identity?.session,
          memoryConfig: process.env.AKB_MEMORY_CONFIG || undefined,
        };
        transport = openTransport(exec, s.bin, identity, s.transport, cwd);
        transport.catch(() => (transport = undefined));
      }
      return transport;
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
        async execute(_id, params, _signal, _update, ctx) {
          const t = await connect(ctx);
          return text(await t.call(tool, params as Record<string, unknown>));
        },
      });
    }

    pi.registerTool({
      name: "akb_knowledge_search",
      label: "akb knowledge search",
      description: "Ranked search of the configured akb knowledge bundles (or one bundle). Returns refs, titles, types, trust tiers and descriptions.",
      promptSnippet: "Search akb knowledge bundles for concepts relevant to a question",
      parameters: Type.Object({ query: S(), bundle: O(S()), limit: O(Type.Number()) }),
      async execute(_id, params, _signal, _update, ctx) {
        const s = conf(ctx.cwd);
        const bundles = params.bundle ? [params.bundle] : s.bundles;
        if (bundles.length === 0) throw new Error("no knowledge bundles: none found in the project, and none configured (akbMemory.bundles in .pi/settings.json, .pi/akb-memory.json or PI_AKB_BUNDLES)");
        const results = [];
        for (const b of bundles) {
          const r = await exec(s.bin, ["mcp", "--bundle", b, "--read-only", "--call", "okf_search", "--args", JSON.stringify({ query: params.query, limit: params.limit ?? s.limit })], { timeout: 20000 });
          const v = JSON.parse(r.stdout || "{}");
          if (r.code !== 0) throw new Error(v?.error?.message ?? r.stderr);
          results.push({ bundle: b, items: v.items ?? [] });
        }
        return text({ results });
      },
    });

    pi.registerTool({
      name: "akb_knowledge_get",
      label: "akb knowledge get",
      description: "Read one concept from a knowledge bundle by ref (namespace/id), id or concept path: frontmatter, trust, freshness and body.",
      parameters: Type.Object({ id: S(), bundle: O(S()) }),
      async execute(_id, params, _signal, _update, ctx) {
        const s = conf(ctx.cwd);
        const bundles = params.bundle ? [params.bundle] : s.bundles;
        let last = "not found";
        for (const b of bundles) {
          const r = await exec(s.bin, ["mcp", "--bundle", b, "--read-only", "--call", "okf_get", "--args", JSON.stringify({ id: params.id })], { timeout: 20000 });
          const v = JSON.parse(r.stdout || "{}");
          if (r.code === 0) return text({ bundle: b, concept: v });
          last = v?.error?.message ?? r.stderr;
        }
        throw new Error(`${params.id}: ${last}`);
      },
    });

    pi.registerTool({
      name: "akb_prime",
      label: "akb prime",
      description: "A short briefing to re-orient after a lost or compacted session: the knowledge bundles here (what each holds, where to start, recent changes, open contradictions) and the memory layers (recent memories, the last archived session). Pass query (the task) for the most relevant concepts and memories.",
      promptSnippet: "Get a briefing on the knowledge bundles and memory in this project",
      parameters: Type.Object({ query: O(S()), budget: O(Type.Number()) }),
      async execute(_id, params, _signal, _update, ctx) {
        const s = conf(ctx.cwd);
        const md = await prime(exec, s, { query: params.query, budget: params.budget ?? 6000, session: ctx.sessionManager.getSessionId(), cwd });
        if (!md) throw new Error("akb prime failed (is akb on PATH?)");
        return { content: [{ type: "text" as const, text: md }], details: { markdown: md } };
      },
    });

    pi.registerCommand("akb-memory", {
      description: "Show akb memory transport, layers and settings",
      handler: async (_args, ctx) => {
        const s = conf(ctx.cwd);
        const t = await connect(ctx).catch((e: Error) => e);
        const layers = t instanceof Error ? t.message : await t.call("memory_scopes", {}).catch((e: Error) => e.message);
        const msg = JSON.stringify({ transport: t instanceof Error ? "unavailable" : t.kind, settings: s, layers }, null, 2);
        if (ctx.hasUI) ctx.ui.notify(msg, "info");
      },
    });

    // A briefing is due on the first prompt after the session starts, is resumed or forked,
    // or is compacted: the moments the agent has lost (part of) its context.
    let briefingDue = false;

    pi.on("session_start", async (event, ctx) => {
      await reset();
      conf(ctx.cwd);
      briefingDue = event.reason !== "reload";
    });

    pi.on("session_compact", async () => {
      briefingDue = true;
    });

    pi.on("before_agent_start", async (event, ctx) => {
      const s = conf(ctx.cwd);
      if (event.messageType !== "user") return;
      const parts: string[] = [];
      let refs: string[] = [];
      let primed = false;
      if (s.prime && briefingDue) {
        briefingDue = false;
        const md = await prime(exec, s, { query: event.prompt, session: ctx.sessionManager.getSessionId(), cwd }).catch(() => undefined);
        if (md) {
          parts.push(md.trim());
          primed = true;
        }
      }
      if (s.inject) {
        const t = await connect(ctx).catch(() => undefined);
        const hits = await retrieve(t, exec, s, event.prompt);
        const content = render(hits, s.budget);
        if (content) {
          parts.push(content);
          refs = hits.map((h) => h.ref);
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
      const s = conf(ctx.cwd);
      if (event.reason !== "reload" && s.endSession) {
        const t = await connect(ctx).catch(() => undefined);
        await t?.call("memory_session_end", {}).catch(() => undefined);
      }
      await reset();
    });
  };
}

export default createExtension();
