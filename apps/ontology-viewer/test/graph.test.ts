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
  test("node lists of ids or objects are accepted", () => {
    expect(sorted(neighborhoodIds({ nodes: [{ id: "a" }, { id: "b" }], edges: [] })!)).toEqual(["a", "b"]);
    expect(sorted(neighborhoodIds(["a", "c"])!)).toEqual(["a", "c"]);
  });

  test("anything else means fall back", () => {
    expect(neighborhoodIds(null)).toBeNull();
    expect(neighborhoodIds({ edges: [] })).toBeNull();
    expect(neighborhoodIds({ nodes: [1, 2] })).toBeNull();
  });
});
