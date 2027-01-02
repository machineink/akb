// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// Settings, later wins:
//   defaults
//   < <agent dir>/settings.json "akbMemory"  < <agent dir>/akb-memory.json
//   < <project>/.pi/settings.json "akbMemory" < <project>/.pi/akb-memory.json   (trusted projects only)
//   < environment (PI_AKB_*).
// The agent dir is pi's (`getAgentDir()`: PI_CODING_AGENT_DIR / --agent-dir, else ~/.pi/agent).
// Project files cannot set `bin`, `agent` or `actor`: a checked-out repository must not choose
// the executable, another agent's memory layer, or the provenance of writes.

import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, isAbsolute, join, resolve } from "node:path";
import { discoverBundles } from "./discover.ts";
import type { TransportMode } from "./transport.ts";

export interface Settings {
  /** `akb` executable. */
  bin: string;
  /** auto: daemon socket, else CLI; socket: daemon only; cli: never the daemon. */
  transport: TransportMode;
  /** Inject retrieved context before each prompt. */
  inject: boolean;
  /** Character budget for the injected message. */
  budget: number;
  /** Results per source. */
  limit: number;
  /** Minimum relevance score for a knowledge hit to be injected (okf_search scores). */
  minScore: number;
  /** Minimum relevance score for a memory hit to be injected (memory_recall scores). */
  memoryMinScore: number;
  /** Within each source, drop hits scoring below this fraction of the source's best hit. */
  relativeScore: number;
  /**
   * Knowledge bundles searched for context and by akb_knowledge_*. Unset: discovered (see
   * `discover`). Set: exactly these. Relative paths resolve from the project directory.
   */
  bundles: string[];
  /** When `bundles` is unset, find the bundles in the project (cwd, subdirectories, repo root). */
  discover: boolean;
  /** Paths left out of discovery. */
  exclude: string[];
  /** Where `bundles` came from: "settings", "env", "discovered" or "none". */
  bundlesFrom: "settings" | "env" | "discovered" | "none";
  /** Let akb_knowledge_* read any directory as `bundle`, not only the knowledge bundles. */
  unrestricted: boolean;
  /** Stable agent name (agent layer). */
  agent: string;
  /** Actor recorded on writes. */
  actor: string;
  /** End the session layer when the pi session ends. */
  endSession: boolean;
  /** Inject an `akb prime` briefing on the first prompt of a new, resumed or compacted session. */
  prime: boolean;
  /** Character budget for the briefing. */
  primeBudget: number;
  /** Settings that were ignored, as `<source>: <key>: <reason>`. */
  invalid: string[];
}

export const DEFAULTS: Settings = {
  bin: "akb",
  transport: "auto",
  inject: true,
  budget: 4000,
  limit: 5,
  minScore: 2,
  memoryMinScore: 0.5,
  relativeScore: 0.3,
  bundles: [],
  discover: true,
  exclude: [],
  bundlesFrom: "none",
  unrestricted: false,
  agent: "pi",
  actor: "pi/agent",
  endSession: true,
  prime: true,
  primeBudget: 3000,
  invalid: [],
};

type Kind = "bool" | "int" | "number" | "string" | "paths" | "transport";

/** The type of each setting a file or the environment may set. */
const KINDS: Record<string, Kind> = {
  bin: "string",
  transport: "transport",
  inject: "bool",
  budget: "int",
  limit: "int",
  minScore: "number",
  memoryMinScore: "number",
  relativeScore: "number",
  bundles: "paths",
  discover: "bool",
  exclude: "paths",
  unrestricted: "bool",
  agent: "string",
  actor: "string",
  endSession: "bool",
  prime: "bool",
  primeBudget: "int",
};

/** Keys a project's `.pi` may not set. */
const USER_ONLY = new Set(["bin", "agent", "actor"]);

/**
 * `v` as the setting `key`, or an error. Strings "true"/"false" (and 1/0, on/off, yes/no) are
 * booleans and numeric strings are numbers, so env values and hand-written JSON both work.
 */
function coerce(key: string, v: unknown): { value: unknown } | { error: string } {
  const kind = KINDS[key];
  if (!kind) return { error: "unknown setting" };
  switch (kind) {
    case "bool": {
      if (typeof v === "boolean") return { value: v };
      const t = typeof v === "string" || typeof v === "number" ? String(v).trim().toLowerCase() : undefined;
      if (t !== undefined && ["1", "true", "on", "yes"].includes(t)) return { value: true };
      if (t !== undefined && ["0", "false", "off", "no"].includes(t)) return { value: false };
      return { error: `expected a boolean, got ${JSON.stringify(v)}` };
    }
    case "int":
    case "number": {
      const n = typeof v === "number" ? v : typeof v === "string" && v.trim() !== "" ? Number(v) : NaN;
      if (!Number.isFinite(n) || n < 0) return { error: `expected a non-negative number, got ${JSON.stringify(v)}` };
      if (kind === "int" && (!Number.isInteger(n) || n < 1)) return { error: `expected a positive integer, got ${JSON.stringify(v)}` };
      return { value: n };
    }
    case "string":
      return typeof v === "string" && v.trim() !== "" ? { value: v } : { error: `expected a non-empty string, got ${JSON.stringify(v)}` };
    case "transport":
      return v === "auto" || v === "socket" || v === "cli" ? { value: v } : { error: `expected auto, socket or cli, got ${JSON.stringify(v)}` };
    case "paths":
      return Array.isArray(v) && v.every((x) => typeof x === "string")
        ? { value: v }
        : { error: `expected an array of paths, got ${JSON.stringify(v)}` };
  }
}

function readJson(path: string, invalid: string[]): Record<string, unknown> {
  if (!existsSync(path)) return {};
  try {
    const v = JSON.parse(readFileSync(path, "utf8"));
    if (v && typeof v === "object" && !Array.isArray(v)) return v;
    invalid.push(`${path}: not a JSON object`);
  } catch (e) {
    invalid.push(`${path}: ${(e as Error).message}`);
  }
  return {};
}

/**
 * Settings from one location: `settings.json` `akbMemory`, then `akb-memory.json`. Relative
 * paths resolve from `base` (the project directory).
 */
function layer(dir: string, project: boolean, base: string, invalid: string[]): Partial<Settings> {
  const out: Record<string, unknown> = {};
  const settings = readJson(join(dir, "settings.json"), invalid).akbMemory;
  for (const [file, values] of [
    [join(dir, "settings.json"), settings && typeof settings === "object" ? settings : {}],
    [join(dir, "akb-memory.json"), readJson(join(dir, "akb-memory.json"), invalid)],
  ] as const) {
    for (const [k, v] of Object.entries(values as Record<string, unknown>)) {
      if (project && USER_ONLY.has(k)) {
        invalid.push(`${file}: ${k}: only user settings or the environment can set it`);
        continue;
      }
      const c = coerce(k, v);
      if ("error" in c) invalid.push(`${file}: ${k}: ${c.error}`);
      else out[k] = KINDS[k] === "paths" ? (c.value as string[]).map((b) => resolve(base, b)) : c.value;
    }
  }
  return out as Partial<Settings>;
}

function paths(v: string, cwd: string): string[] {
  return v.split(delimiter).filter(Boolean).map((b) => (isAbsolute(b) ? b : resolve(cwd, b)));
}

export interface LoadOptions {
  /**
   * Is the project trusted (`ctx.isProjectTrusted()`)? An untrusted project's `.pi` settings are
   * ignored. Default true; the extension passes false when pi has no `isProjectTrusted`.
   */
  trusted?: boolean;
  /** pi's agent directory (`getAgentDir()`). Default: PI_CODING_AGENT_DIR, else ~/.pi/agent. */
  agentDir?: string;
}

/** pi's agent directory as `getAgentDir()` resolves it, for the given environment. */
export function agentDirOf(env: NodeJS.ProcessEnv, home: string): string {
  const d = env.PI_CODING_AGENT_DIR;
  if (!d) return join(home, ".pi", "agent");
  if (d === "~") return home;
  return d.startsWith("~/") ? join(home, d.slice(2)) : resolve(d);
}

/** Resolve settings for a working directory. */
export function loadSettings(
  cwd: string,
  env: NodeJS.ProcessEnv = process.env,
  home = homedir(),
  options: LoadOptions = {},
): Settings {
  const invalid: string[] = [];
  const user = layer(options.agentDir ?? agentDirOf(env, home), false, cwd, invalid);
  const project = options.trusted === false ? {} : layer(join(cwd, ".pi"), true, cwd, invalid);
  if (options.trusted === false && existsSync(join(cwd, ".pi"))) {
    invalid.push(`${join(cwd, ".pi")}: ignored: the project is not trusted (or this pi cannot tell: it has no isProjectTrusted)`);
  }
  const s: Settings = { ...DEFAULTS, ...user, ...project, bundles: [], invalid };
  const configured = project.bundles ?? user.bundles;
  const fromEnv: Record<string, string | undefined> = {
    bin: env.PI_AKB_BIN,
    transport: env.PI_AKB_TRANSPORT,
    inject: env.PI_AKB_INJECT,
    budget: env.PI_AKB_BUDGET,
    limit: env.PI_AKB_LIMIT,
    minScore: env.PI_AKB_MIN_SCORE,
    memoryMinScore: env.PI_AKB_MEMORY_MIN_SCORE,
    relativeScore: env.PI_AKB_RELATIVE_SCORE,
    discover: env.PI_AKB_DISCOVER,
    unrestricted: env.PI_AKB_UNRESTRICTED,
    agent: env.AKB_AGENT,
    // PI_AKB_ACTOR for this extension only; AKB_ACTOR as for every akb harness (AGENTS.md §2.4).
    actor: env.PI_AKB_ACTOR || env.AKB_ACTOR,
    endSession: env.PI_AKB_END_SESSION,
    prime: env.PI_AKB_PRIME,
    primeBudget: env.PI_AKB_PRIME_BUDGET,
  };
  for (const [k, v] of Object.entries(fromEnv)) {
    if (v === undefined || v === "") continue;
    const c = coerce(k, v);
    if ("error" in c) invalid.push(`env: ${k}: ${c.error}`);
    else (s as any)[k] = c.value;
  }
  if (env.PI_AKB_EXCLUDE) s.exclude = paths(env.PI_AKB_EXCLUDE, cwd);
  const envBundles = env.PI_AKB_BUNDLES?.trim();
  if (envBundles === "-" || envBundles?.toLowerCase() === "none") {
    s.bundles = [];
    s.bundlesFrom = "env";
  } else if (envBundles) {
    s.bundles = paths(envBundles, cwd);
    s.bundlesFrom = "env";
  } else if (Array.isArray(configured)) {
    s.bundles = configured;
    s.bundlesFrom = "settings";
  } else if (s.discover) {
    s.bundles = discoverBundles(cwd, s.exclude);
    s.bundlesFrom = s.bundles.length ? "discovered" : "none";
  }
  return s;
}
