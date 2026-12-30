// Settings: defaults < ~/.pi/agent/akb-memory.json < <cwd>/.pi/akb-memory.json < environment.

import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, isAbsolute, join, resolve } from "node:path";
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
  /** Knowledge bundles searched for context and by akb_knowledge_*. */
  bundles: string[];
  /** Stable agent name (agent layer). */
  agent: string;
  /** Actor recorded on writes. */
  actor: string;
  /** End the session layer when the pi session ends. */
  endSession: boolean;
}

export const DEFAULTS: Settings = {
  bin: "akb",
  transport: "auto",
  inject: true,
  budget: 4000,
  limit: 5,
  minScore: 0.5,
  bundles: [],
  agent: "pi",
  actor: "pi/agent",
  endSession: true,
};

function readJson(path: string): Partial<Settings> {
  if (!existsSync(path)) return {};
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch {
    return {};
  }
}

function bool(v: string | undefined): boolean | undefined {
  if (v === undefined || v === "") return undefined;
  return !["0", "false", "off", "no"].includes(v.toLowerCase());
}

function num(v: string | undefined): number | undefined {
  const n = v === undefined || v === "" ? NaN : Number(v);
  return Number.isFinite(n) ? n : undefined;
}

/** Resolve settings for a working directory. Relative bundle paths resolve from `cwd`. */
export function loadSettings(cwd: string, env: NodeJS.ProcessEnv = process.env, home = homedir()): Settings {
  const s: Settings = { ...DEFAULTS, ...readJson(join(home, ".pi", "agent", "akb-memory.json")), ...readJson(join(cwd, ".pi", "akb-memory.json")) };
  const e = {
    bin: env.PI_AKB_BIN || undefined,
    transport: (env.PI_AKB_TRANSPORT as TransportMode) || undefined,
    inject: bool(env.PI_AKB_INJECT),
    budget: num(env.PI_AKB_BUDGET),
    limit: num(env.PI_AKB_LIMIT),
    minScore: num(env.PI_AKB_MIN_SCORE),
    bundles: env.PI_AKB_BUNDLES ? env.PI_AKB_BUNDLES.split(delimiter).filter(Boolean) : undefined,
    agent: env.AKB_AGENT || undefined,
    actor: env.PI_AKB_ACTOR || undefined,
    endSession: bool(env.PI_AKB_END_SESSION),
  };
  for (const [k, v] of Object.entries(e)) if (v !== undefined) (s as any)[k] = v;
  if (!["auto", "socket", "cli"].includes(s.transport)) s.transport = "auto";
  s.bundles = s.bundles.map((b) => (isAbsolute(b) ? b : resolve(cwd, b)));
  return s;
}
