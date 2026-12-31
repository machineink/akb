// Settings, later wins:
//   defaults
//   < ~/.pi/agent/settings.json "akbMemory"  < ~/.pi/agent/akb-memory.json
//   < <project>/.pi/settings.json "akbMemory" < <project>/.pi/akb-memory.json
//   < environment (PI_AKB_*).
// Project files cannot set `bin`: a checked-out repository must not choose the executable.

import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, dirname, isAbsolute, join, resolve } from "node:path";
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
  /** Minimum relevance score for a hit to be injected. */
  minScore: number;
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
}

export const DEFAULTS: Settings = {
  bin: "akb",
  transport: "auto",
  inject: true,
  budget: 4000,
  limit: 5,
  minScore: 0.5,
  bundles: [],
  discover: true,
  exclude: [],
  bundlesFrom: "none",
  agent: "pi",
  actor: "pi/agent",
  endSession: true,
  prime: true,
  primeBudget: 3000,
};

function readJson(path: string): any {
  if (!existsSync(path)) return {};
  try {
    const v = JSON.parse(readFileSync(path, "utf8"));
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

/** Settings from one location: `settings.json` `akbMemory`, then `akb-memory.json`. */
function layer(dir: string, project: boolean): Partial<Settings> {
  const out: Record<string, unknown> = {
    ...(readJson(join(dir, "settings.json")).akbMemory ?? {}),
    ...readJson(join(dir, "akb-memory.json")),
  };
  if (project) delete out.bin;
  delete out.bundlesFrom;
  // Relative bundle paths are relative to the project (the directory holding .pi/).
  if (Array.isArray(out.bundles)) out.bundles = out.bundles.map((b) => resolve(project ? dirname(dir) : dir, String(b)));
  if (Array.isArray(out.exclude)) out.exclude = out.exclude.map((b) => resolve(project ? dirname(dir) : dir, String(b)));
  return out as Partial<Settings>;
}

function bool(v: string | undefined): boolean | undefined {
  if (v === undefined || v === "") return undefined;
  return !["0", "false", "off", "no"].includes(v.toLowerCase());
}

function num(v: string | undefined): number | undefined {
  const n = v === undefined || v === "" ? NaN : Number(v);
  return Number.isFinite(n) ? n : undefined;
}

/** Resolve settings for a working directory. */
export function loadSettings(cwd: string, env: NodeJS.ProcessEnv = process.env, home = homedir()): Settings {
  const user = layer(join(home, ".pi", "agent"), false);
  const project = layer(join(cwd, ".pi"), true);
  const s: Settings = { ...DEFAULTS, ...user, ...project, bundles: [] };
  const configured = project.bundles ?? user.bundles;
  const e = {
    bin: env.PI_AKB_BIN || undefined,
    transport: (env.PI_AKB_TRANSPORT as TransportMode) || undefined,
    inject: bool(env.PI_AKB_INJECT),
    budget: num(env.PI_AKB_BUDGET),
    limit: num(env.PI_AKB_LIMIT),
    minScore: num(env.PI_AKB_MIN_SCORE),
    discover: bool(env.PI_AKB_DISCOVER),
    agent: env.AKB_AGENT || undefined,
    actor: env.PI_AKB_ACTOR || undefined,
    endSession: bool(env.PI_AKB_END_SESSION),
    prime: bool(env.PI_AKB_PRIME),
    primeBudget: num(env.PI_AKB_PRIME_BUDGET),
  };
  for (const [k, v] of Object.entries(e)) if (v !== undefined) (s as any)[k] = v;
  if (!["auto", "socket", "cli"].includes(s.transport)) s.transport = "auto";
  if (env.PI_AKB_BUNDLES !== undefined && env.PI_AKB_BUNDLES !== "") {
    s.bundles = env.PI_AKB_BUNDLES.split(delimiter).filter(Boolean).map((b) => (isAbsolute(b) ? b : resolve(cwd, b)));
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
