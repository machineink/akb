// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { describe, expect, test } from "bun:test";
import { filterEdges, layout, neighbourhood, relsOf, targetKey, viewGraph } from "../src/app/graph.ts";
import type { BundleGraph } from "../src/app/types.ts";
import { neighborhoodIds } from "../src/app/wasm.ts";
import graphFixture from "./fixtures/graph.json";

const graph = graphFixture as BundleGraph;
const sorted = (s: Iterable<string>) => [...s].sort();

describe("neighbourhood (TypeScript fallback)", () => {
  test("depth 0 is the focus alone", () => {
    expect(sorted(neighbourhood(graph, "a", 0))).toEqual(["a"]);
  });

  test("edges are followed in both directions, one hop per level", () => {
    expect(sorted(neighbourhood(graph, "a", 1))).toEqual(["a", "b", "ext/x"]);
    expect(sorted(neighbourhood(graph, "a", 2))).toEqual(["a", "b", "c", "ext/x"]);
    expect(sorted(neighbourhood(graph, "d", 1))).toEqual(["c", "d"]);
    expect(sorted(neighbourhood(graph, "d", 3))).toEqual(["a", "b", "c", "d"]);
    expect(sorted(neighbourhood(graph, "a", 10))).toEqual(["a", "b", "c", "d", "ext/x"]);
  });

  test("an isolated or unknown concept has only itself", () => {
    expect(sorted(neighbourhood(graph, "e", 3))).toEqual(["e"]);
    expect(sorted(neighbourhood(graph, "nope", 3))).toEqual(["nope"]);
  });

  test("filters apply before the walk", () => {
    expect(sorted(neighbourhood(graph, "a", 3, { origins: new Set(["declared"]) }))).toEqual(["a", "b", "c", "ext/x"]);
    expect(sorted(neighbourhood(graph, "a", 3, { rels: new Set(["relates-to"]) }))).toEqual(["a", "ext/x"]);
    expect(sorted(neighbourhood(graph, "d", 3, { origins: new Set(["declared", "inverse"]) }))).toEqual(["d"]);
  });

  test("targets in the same namespace are local", () => {
    expect(targetKey(graph.edges[2]!, "akb")).toBe("c");
    expect(targetKey(graph.edges[4]!, "akb")).toBe("ext/x");
  });
});

describe("filters and view graph", () => {
  test("relsOf lists every rel once", () => {
    expect(relsOf(graph)).toEqual(["depended-on-by", "depends-on", "implements", "relates-to"]);
  });

  test("filterEdges by rel and origin", () => {
    expect(filterEdges(graph.edges, { origins: new Set(["body"]) }).map((e) => e.from)).toEqual(["c"]);
    expect(filterEdges(graph.edges, {})).toHaveLength(5);
  });

  test("the whole bundle, with other bundles' concepts as external nodes", () => {
    const v = viewGraph(graph, {});
    expect(v.nodes.map((n) => n.key).sort()).toEqual(["a", "b", "c", "d", "e", "ext/x"]);
    const x = v.nodes.find((n) => n.key === "ext/x")!;
    expect(x).toMatchObject({ ns: "ext", id: "x", external: true });
    expect(v.edges).toHaveLength(5);
  });

  test("an unresolved target is a node of its own, marked unresolved", () => {
    const g: BundleGraph = {
      namespace: "akb",
      nodes: [{ id: "a", ref: "akb/a", type: "Note", title: "A", status: "draft", trust_tier: "unverified" }],
      edges: [{ from: "a", to: { id: "./gone.md", unresolved: true }, rel: "relates-to", origin: "body" }],
    };
    const v = viewGraph(g, {});
    expect(v.nodes.find((n) => n.key === "./gone.md")).toMatchObject({ unresolved: true, external: false });
    expect(v.nodes.find((n) => n.key === "a")!.unresolved).toBe(false);
  });

  test("a neighbourhood keeps only edges between its nodes", () => {
    const within = neighbourhood(graph, "a", 1);
    const v = viewGraph(graph, {}, within, "a");
    expect(v.nodes.map((n) => n.key).sort()).toEqual(["a", "b", "ext/x"]);
    expect(v.edges.map((e) => `${e.source}>${e.target}`).sort()).toEqual(["a>b", "a>ext/x", "b>a"]);
    expect(v.nodes.find((n) => n.key === "a")!.focus).toBe(true);
  });

  test("layout places every node at finite coordinates, deterministically", () => {
    const v = viewGraph(graph, {});
    const a = layout(v, 100);
    const b = layout(v, 100);
    expect(a.nodes).toHaveLength(6);
    for (const n of a.nodes) {
      expect(Number.isFinite(n.x)).toBe(true);
      expect(Number.isFinite(n.y)).toBe(true);
    }
    expect(a.nodes.map((n) => [n.x, n.y])).toEqual(b.nodes.map((n) => [n.x, n.y]));
    expect(a.bounds.maxX).toBeGreaterThan(a.bounds.minX);
    expect(layout({ nodes: [], edges: [] }).bounds).toEqual({ minX: 0, minY: 0, maxX: 0, maxY: 0 });
  });
});

describe("akb-wasm neighbourhood results", () => {
  // The shape of crates/wasm `bundle.neighborhood(id, depth)`.
  const result = {
    nodes: [
      { id: "a", path: "a.md", type: "Note", title: "A", status: "draft", trustTier: "unverified", depth: 0 },
      { id: "b", path: "b.md", type: "Note", title: "B", status: "draft", trustTier: "unverified", depth: 1 },
    ],
    edges: [
      { from: "a", to: { kind: "local", id: "b" }, rel: "depends-on", origin: "declared" },
      { from: "a", to: { kind: "remote", namespace: "ext", id: "x" }, rel: "references", origin: "declared" },
      { from: "a", to: { kind: "remote", namespace: "kb", id: "c" }, rel: "references", origin: "declared" },
      { from: "b", to: { kind: "unresolved", to: "nowhere" }, rel: "relates-to", origin: "body" },
    ],
  };

  test("node ids plus the remote and unresolved ends of their edges, keyed as in the graph", () => {
    expect(sorted(neighborhoodIds(result, "kb")!)).toEqual(["a", "b", "c", "ext/x", "nowhere"]);
    expect(sorted(neighborhoodIds({ nodes: [{ id: "a" }], edges: [] }, "kb")!)).toEqual(["a"]);
  });

  test("anything else means fall back", () => {
    expect(neighborhoodIds(null, "kb")).toBeNull();
    expect(neighborhoodIds(undefined, "kb")).toBeNull();
    expect(neighborhoodIds({ edges: [] }, "kb")).toBeNull();
    expect(neighborhoodIds({ nodes: [1, 2] }, "kb")).toBeNull();
  });
});
