// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/**
 * The link graph of one bundle for display: edge filters, the neighbourhood of a focus
 * concept (the TypeScript fallback for akb-wasm's `neighborhood`) and a force layout.
 */
import { forceCenter, forceCollide, forceLink, forceManyBody, forceSimulation, type SimulationNodeDatum } from "d3-force";
import type { BundleGraph, EdgeOrigin, GraphEdge, GraphNode } from "./types.ts";

export const ORIGINS: EdgeOrigin[] = ["declared", "inverse", "body"];

/** Which edges to show; an absent set means every value. */
export interface EdgeFilter {
  rels?: ReadonlySet<string>;
  origins?: ReadonlySet<string>;
}

/** The node key of an edge's target: the id in this bundle, else `namespace/id`. */
export function targetKey(e: GraphEdge, ns: string): string {
  return e.to.namespace && e.to.namespace !== ns ? `${e.to.namespace}/${e.to.id}` : e.to.id;
}

export function filterEdges(edges: GraphEdge[], f: EdgeFilter): GraphEdge[] {
  return edges.filter((e) => (!f.rels || f.rels.has(e.rel)) && (!f.origins || f.origins.has(e.origin)));
}

/** Every rel in the graph, sorted. */
export function relsOf(g: BundleGraph): string[] {
  return [...new Set(g.edges.map((e) => e.rel))].sort();
}

/**
 * Node keys within `depth` edges of `focus`, following edges in either direction. Concepts of
 * other bundles are included as leaves (their own edges are not in this graph).
 */
export function neighbourhood(g: BundleGraph, focus: string, depth: number, f: EdgeFilter = {}): Set<string> {
  const adj = new Map<string, Set<string>>();
  const add = (a: string, b: string) => {
    let s = adj.get(a);
    if (!s) adj.set(a, (s = new Set()));
    s.add(b);
  };
  for (const e of filterEdges(g.edges, f)) {
    const t = targetKey(e, g.namespace);
    add(e.from, t);
    add(t, e.from);
  }
  const seen = new Set([focus]);
  let frontier = [focus];
  for (let d = 0; d < depth && frontier.length; d++) {
    const next: string[] = [];
    for (const k of frontier) {
      for (const n of adj.get(k) ?? []) {
        if (!seen.has(n)) {
          seen.add(n);
          next.push(n);
        }
      }
    }
    frontier = next;
  }
  return seen;
}

export interface ViewNode extends SimulationNodeDatum {
  key: string;
  /** The concept's namespace and id (for links). */
  ns: string;
  id: string;
  title: string;
  type: string;
  status: string;
  trust_tier: string;
  /** A concept of another bundle. */
  external: boolean;
  /** A reference that names no concept (drawn, but not a link). */
  unresolved: boolean;
  focus: boolean;
}

export interface ViewEdge {
  source: string;
  target: string;
  rel: string;
  origin: EdgeOrigin;
  tier?: string | null;
  state?: string | null;
}

export interface ViewGraph {
  nodes: ViewNode[];
  edges: ViewEdge[];
}

/**
 * The nodes and edges to draw: the filtered graph, restricted to `within` (a neighbourhood)
 * when given. Targets outside the bundle appear as external nodes.
 */
export function viewGraph(g: BundleGraph, f: EdgeFilter, within?: ReadonlySet<string>, focus?: string): ViewGraph {
  const keep = (k: string) => !within || within.has(k);
  const nodes = new Map<string, ViewNode>();
  const local = new Map<string, GraphNode>(g.nodes.map((n) => [n.id, n]));
  const addLocal = (n: GraphNode) =>
    nodes.set(n.id, {
      key: n.id,
      ns: g.namespace,
      id: n.id,
      title: n.title || n.id,
      type: n.type,
      status: n.status,
      trust_tier: n.trust_tier,
      external: false,
      unresolved: false,
      focus: n.id === focus,
    });
  for (const n of g.nodes) if (keep(n.id)) addLocal(n);
  const edges: ViewEdge[] = [];
  for (const e of filterEdges(g.edges, f)) {
    const t = targetKey(e, g.namespace);
    if (!keep(e.from) || !keep(t) || !nodes.has(e.from)) continue;
    if (!nodes.has(t)) {
      const n = local.get(t);
      if (n) addLocal(n);
      else {
        const ns = e.to.namespace && e.to.namespace !== g.namespace ? e.to.namespace : g.namespace;
        nodes.set(t, {
          key: t,
          ns,
          id: e.to.id,
          title: t,
          type: "",
          status: "",
          trust_tier: "",
          external: ns !== g.namespace,
          unresolved: e.to.unresolved === true,
          focus: t === focus,
        });
      }
    }
    edges.push({ source: e.from, target: t, rel: e.rel, origin: e.origin, tier: e.tier, state: e.state });
  }
  return { nodes: [...nodes.values()], edges };
}

export interface Positioned {
  nodes: Array<ViewNode & { x: number; y: number }>;
  edges: ViewEdge[];
  /** Bounding box of the node centres. */
  bounds: { minX: number; minY: number; maxX: number; maxY: number };
}

/** A force layout, run to completion synchronously (deterministic for the same input). */
export function layout(v: ViewGraph, ticks = 300): Positioned {
  const nodes = v.nodes.map((n) => ({ ...n }));
  const links = v.edges.map((e) => ({ source: e.source, target: e.target }));
  const sim = forceSimulation<ViewNode>(nodes)
    .force("link", forceLink<ViewNode, { source: string; target: string }>(links).id((d) => d.key).distance(70))
    .force("charge", forceManyBody().strength(-220))
    .force("collide", forceCollide(18))
    .force("center", forceCenter(0, 0))
    .stop();
  for (let i = 0; i < ticks; i++) sim.tick();
  const placed = nodes.map((n) => ({ ...n, x: n.x ?? 0, y: n.y ?? 0 }));
  const xs = placed.map((n) => n.x);
  const ys = placed.map((n) => n.y);
  const bounds = placed.length
    ? { minX: Math.min(...xs), minY: Math.min(...ys), maxX: Math.max(...xs), maxY: Math.max(...ys) }
    : { minX: 0, minY: 0, maxX: 0, maxY: 0 };
  return { nodes: placed, edges: v.edges, bounds };
}
