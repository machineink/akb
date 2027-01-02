// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/** Hash routes of the app (README: Design) and the links to them. */

export type Route =
  | { view: "federation" }
  | { view: "bundle"; ns: string }
  | { view: "versions"; ns: string }
  | { view: "report"; ns: string; digest: string }
  | { view: "graph"; ns: string; focus?: string; depth?: number }
  | { view: "ontology"; ns: string }
  | { view: "concept"; ns: string; id: string }
  | { view: "search"; q: string; ns?: string }
  | { view: "not-found"; hash: string };

function decode(s: string): string | undefined {
  try {
    return decodeURIComponent(s);
  } catch {
    return undefined;
  }
}

/** Parse `location.hash` (`#/b/akb/graph?focus=x`). */
export function parseHash(hash: string): Route {
  const raw = hash.replace(/^#/, "");
  const q = raw.indexOf("?");
  const path = q < 0 ? raw : raw.slice(0, q);
  const params = new URLSearchParams(q < 0 ? "" : raw.slice(q + 1));
  const parts = path.split("/").filter(Boolean).map(decode);
  if (parts.some((p) => p === undefined || p === "")) return { view: "not-found", hash };
  const p = parts as string[];
  if (p.length === 0) return { view: "federation" };
  if (p[0] === "search" && p.length === 1) {
    const ns = params.get("ns") || undefined;
    return { view: "search", q: params.get("q") ?? "", ...(ns ? { ns } : {}) };
  }
  if (p[0] === "b" && p[1]) {
    const ns = p[1];
    if (p.length === 2) return { view: "bundle", ns };
    if (p.length === 3 && p[2] === "versions") return { view: "versions", ns };
    if (p.length === 3 && p[2] === "ontology") return { view: "ontology", ns };
    if (p.length === 3 && p[2] === "graph") {
      const focus = params.get("focus") || undefined;
      const d = Number(params.get("depth"));
      const depth = Number.isInteger(d) && d > 0 ? d : undefined;
      return { view: "graph", ns, ...(focus ? { focus } : {}), ...(depth ? { depth } : {}) };
    }
    if (p.length === 4 && p[2] === "reports") return { view: "report", ns, digest: p[3]! };
  }
  if (p[0] === "c" && p.length >= 3) return { view: "concept", ns: p[1]!, id: p.slice(2).join("/") };
  return { view: "not-found", hash };
}

const e = encodeURIComponent;

/** Links to every view. */
export const href = {
  federation: () => "#/",
  bundle: (ns: string) => `#/b/${e(ns)}`,
  versions: (ns: string) => `#/b/${e(ns)}/versions`,
  report: (ns: string, digest: string) => `#/b/${e(ns)}/reports/${e(digest)}`,
  graph: (ns: string, focus?: string, depth?: number) => {
    const p = new URLSearchParams();
    if (focus) p.set("focus", focus);
    if (focus && depth) p.set("depth", String(depth));
    const qs = p.toString();
    return `#/b/${e(ns)}/graph${qs ? `?${qs}` : ""}`;
  },
  ontology: (ns: string) => `#/b/${e(ns)}/ontology`,
  concept: (ns: string, id: string) => `#/c/${e(ns)}/${id.split("/").map(e).join("/")}`,
  search: (q: string, ns?: string) => {
    const p = new URLSearchParams({ q });
    if (ns) p.set("ns", ns);
    return `#/search?${p}`;
  },
};

/**
 * The concept a reference names, relative to namespace `ns`: `ai-xf://ns/id`, `ns/id` or a
 * bare `id`. Returns `undefined` for anything else (URLs, empty strings).
 */
export function parseRef(ref: string, ns: string): { ns: string; id: string } | undefined {
  let r = ref.trim();
  if (r.startsWith("ai-xf://")) {
    r = r.slice("ai-xf://".length);
    const i = r.indexOf("/");
    if (i <= 0 || i === r.length - 1) return undefined;
    return { ns: r.slice(0, i), id: r.slice(i + 1) };
  }
  if (!r || /^[a-z][a-z0-9+.-]*:/i.test(r) || r.startsWith("/") || /\s/.test(r)) return undefined;
  const i = r.indexOf("/");
  if (i < 0) return { ns, id: r };
  if (i === 0 || i === r.length - 1) return undefined;
  return { ns: r.slice(0, i), id: r.slice(i + 1) };
}

/** Link to the concept a reference names, or `undefined`. */
export function refHref(ref: string, ns: string): string | undefined {
  const r = parseRef(ref, ns);
  return r ? href.concept(r.ns, r.id) : undefined;
}
