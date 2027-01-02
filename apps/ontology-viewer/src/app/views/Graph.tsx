// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api.ts";
import { Await, BundleNav, useAsync } from "../components.tsx";
import { type EdgeFilter, ORIGINS, layout, neighbourhood, relsOf, viewGraph } from "../graph.ts";
import { href } from "../router.ts";
import type { BundleGraph } from "../types.ts";
import { type LayerRef, wasmNeighborhood } from "../wasm.ts";

const DEPTHS = [1, 2, 3, 4];
const PAD = 60;

/** A stable palette slot for a concept type. */
function typeSlot(type: string): number {
  let h = 0;
  for (const ch of type) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return h % 8;
}

function toggled(set: ReadonlySet<string>, v: string): Set<string> {
  const s = new Set(set);
  if (s.has(v)) s.delete(v);
  else s.add(v);
  return s;
}

export interface GraphPageProps {
  graph: BundleGraph;
  focus?: string;
  depth?: number;
  /** The bundle layer, for akb-wasm's neighbourhood. */
  layer?: LayerRef;
  /** Navigate (tests pass a no-op). */
  navigate?: (hash: string) => void;
}

export function GraphPage({ graph, focus, depth = 1, layer, navigate = (h) => (location.hash = h) }: GraphPageProps) {
  const ns = graph.namespace;
  const allRels = useMemo(() => relsOf(graph), [graph]);
  const [rels, setRels] = useState<ReadonlySet<string>>(() => new Set(allRels));
  const [origins, setOrigins] = useState<ReadonlySet<string>>(() => new Set(ORIGINS));
  const filter: EdgeFilter = useMemo(() => ({ rels, origins }), [rels, origins]);
  const unfiltered = rels.size === allRels.length && origins.size === ORIGINS.length;
  const focusKnown = focus !== undefined && graph.nodes.some((n) => n.id === focus);

  const [wasmIds, setWasmIds] = useState<{ key: string; ids: Set<string> } | null>(null);
  const wasmKey = `${focus}\n${depth}`;
  useEffect(() => {
    if (!focusKnown || !layer || !unfiltered) return;
    let live = true;
    wasmNeighborhood(api, ns, layer, focus!, depth).then((ids) => {
      if (live && ids) setWasmIds({ key: wasmKey, ids });
    });
    return () => {
      live = false;
    };
  }, [focusKnown, layer?.layer_digest, unfiltered, wasmKey]);

  const fromWasm = unfiltered && wasmIds?.key === wasmKey ? wasmIds.ids : null;
  const within = useMemo(
    () => (focusKnown ? (fromWasm ?? neighbourhood(graph, focus!, depth, filter)) : undefined),
    [graph, focus, focusKnown, depth, filter, fromWasm],
  );
  const view = useMemo(() => viewGraph(graph, filter, within, focus), [graph, filter, within, focus]);
  const placed = useMemo(() => layout(view), [view]);

  const { minX, minY, maxX, maxY } = placed.bounds;
  const vb = { x: minX - PAD, y: minY - PAD, w: Math.max(maxX - minX + 2 * PAD, 200), h: Math.max(maxY - minY + 2 * PAD, 200) };
  const [t, setT] = useState({ k: 1, x: 0, y: 0 });
  useEffect(() => setT({ k: 1, x: 0, y: 0 }), [placed]);
  const svgRef = useRef<SVGSVGElement>(null);
  const drag = useRef<{ id: number; x: number; y: number } | null>(null);

  const unitsPerPixel = () => {
    const w = svgRef.current?.clientWidth || vb.w;
    return vb.w / w;
  };
  const zoom = (factor: number) => setT((s) => ({ ...s, k: Math.min(8, Math.max(0.2, s.k * factor)) }));
  useEffect(() => {
    const el = svgRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      zoom(e.deltaY < 0 ? 1.15 : 1 / 1.15);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, []);
  const onPointerDown = (e: ReactPointerEvent<SVGSVGElement>) => {
    if ((e.target as Element).closest("a")) return;
    drag.current = { id: e.pointerId, x: e.clientX, y: e.clientY };
    e.currentTarget.setPointerCapture(e.pointerId);
  };
  const onPointerMove = (e: ReactPointerEvent<SVGSVGElement>) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    const u = unitsPerPixel();
    const dx = (e.clientX - d.x) * u;
    const dy = (e.clientY - d.y) * u;
    drag.current = { id: d.id, x: e.clientX, y: e.clientY };
    setT((s) => ({ ...s, x: s.x + dx, y: s.y + dy }));
  };
  const onPointerUp = () => {
    drag.current = null;
  };
  const onKeyDown = (e: ReactKeyboardEvent<SVGSVGElement>) => {
    const step = vb.w / 20;
    const moves: Record<string, [number, number]> = { ArrowLeft: [step, 0], ArrowRight: [-step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] };
    const m = moves[e.key];
    if (m) {
      e.preventDefault();
      setT((s) => ({ ...s, x: s.x + m[0], y: s.y + m[1] }));
    } else if (e.key === "+" || e.key === "=") zoom(1.2);
    else if (e.key === "-") zoom(1 / 1.2);
    else if (e.key === "0") setT({ k: 1, x: 0, y: 0 });
  };

  const cx = vb.x + vb.w / 2;
  const cy = vb.y + vb.h / 2;
  const transform = `translate(${t.x} ${t.y}) translate(${cx} ${cy}) scale(${t.k}) translate(${-cx} ${-cy})`;
  const pos = new Map(placed.nodes.map((n) => [n.key, n]));
  const showLabels = placed.nodes.length <= 80;
  const types = [...new Set(placed.nodes.filter((n) => n.type).map((n) => n.type))].sort();
  const sortedNodes = [...graph.nodes].sort((a, b) => a.title.localeCompare(b.title));

  return (
    <section>
      <h1 tabIndex={-1}>Link graph of {ns}</h1>
      <BundleNav ns={ns} current="graph" />
      <form className="graph-controls" onSubmit={(e) => e.preventDefault()}>
        <label>
          Focus{" "}
          <select value={focusKnown ? focus : ""} onChange={(e) => navigate(href.graph(ns, e.currentTarget.value || undefined, depth))}>
            <option value="">whole bundle</option>
            {sortedNodes.map((n) => (
              <option key={n.id} value={n.id}>
                {n.title} ({n.id})
              </option>
            ))}
          </select>
        </label>{" "}
        <label>
          Depth{" "}
          <select value={depth} disabled={!focusKnown} onChange={(e) => navigate(href.graph(ns, focus, Number(e.currentTarget.value)))}>
            {DEPTHS.map((d) => (
              <option key={d} value={d}>
                {d}
              </option>
            ))}
          </select>
        </label>
        <fieldset>
          <legend>Origin</legend>
          {ORIGINS.map((o) => (
            <label key={o} className={`origin-${o}`}>
              <input type="checkbox" checked={origins.has(o)} onChange={() => setOrigins((s) => toggled(s, o))} /> {o}
            </label>
          ))}
        </fieldset>
        <fieldset>
          <legend>Relation</legend>
          {allRels.map((r) => (
            <label key={r}>
              <input type="checkbox" checked={rels.has(r)} onChange={() => setRels((s) => toggled(s, r))} /> {r}
            </label>
          ))}
        </fieldset>
        <div className="zoom" role="group" aria-label="Zoom">
          <button type="button" onClick={() => zoom(1.25)} aria-label="Zoom in">
            +
          </button>
          <button type="button" onClick={() => zoom(0.8)} aria-label="Zoom out">
            −
          </button>
          <button type="button" onClick={() => setT({ k: 1, x: 0, y: 0 })}>
            Reset
          </button>
        </div>
      </form>
      <p className="muted" role="status">
        {placed.nodes.length} concepts, {placed.edges.length} links
        {focusKnown ? `; neighbourhood of ${focus} at depth ${depth}, computed ${fromWasm ? "by akb-wasm" : "in the browser"}` : ""}
        {focus && !focusKnown ? `; ${focus} is not in this bundle` : ""}. Drag to pan, scroll or +/− to zoom.
      </p>
      <svg
        ref={svgRef}
        className="graph"
        viewBox={`${vb.x} ${vb.y} ${vb.w} ${vb.h}`}
        role="group"
        aria-label={`Link graph of ${ns}`}
        tabIndex={0}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onKeyDown={onKeyDown}
      >
        <defs>
          <marker id="arrow" viewBox="0 0 10 10" refX="20" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
            <path d="M 0 0 L 10 5 L 0 10 z" className="arrow" />
          </marker>
        </defs>
        <g transform={transform}>
          {placed.edges.map((e, i) => {
            const a = pos.get(e.source);
            const b = pos.get(e.target);
            if (!a || !b) return null;
            return (
              <line key={i} x1={a.x} y1={a.y} x2={b.x} y2={b.y} className={`edge origin-${e.origin}`} markerEnd="url(#arrow)">
                <title>{`${e.source} ${e.rel} ${e.target} (${[e.origin, e.tier, e.state].filter(Boolean).join(", ")})`}</title>
              </line>
            );
          })}
          {placed.nodes.map((n) => {
            const shape = (
              <>
                <circle
                  cx={n.x}
                  cy={n.y}
                  r={n.focus ? 11 : 8}
                  className={`node type-${n.unresolved ? "unresolved" : n.external ? "external" : typeSlot(n.type)} trust-${n.trust_tier || "unknown"}${n.focus ? " focus" : ""}`}
                />
                {showLabels || n.focus ? (
                  <text x={n.x + 12} y={n.y + 4} className="label">
                    {n.title}
                  </text>
                ) : null}
                <title>{`${n.title} (${n.unresolved ? "unresolved reference" : n.external ? `${n.ns}/${n.id}` : `${n.type}, ${n.status}, ${n.trust_tier}`})`}</title>
              </>
            );
            return n.unresolved ? (
              <g key={n.key} className="node-unresolved">
                {shape}
              </g>
            ) : (
              <a key={n.key} href={href.concept(n.ns, n.id)} className="node-link" data-node={n.key}>
                {shape}
              </a>
            );
          })}
        </g>
      </svg>
      {types.length ? (
        <ul className="legend" aria-label="Concept types">
          {types.map((ty) => (
            <li key={ty}>
              <svg width="12" height="12" aria-hidden="true">
                <circle cx="6" cy="6" r="5" className={`node type-${typeSlot(ty)}`} />
              </svg>{" "}
              {ty}
            </li>
          ))}
        </ul>
      ) : null}
      <details>
        <summary>Links as a table</summary>
        <table>
          <caption className="visually-hidden">Links shown in the graph</caption>
          <thead>
            <tr>
              <th scope="col">From</th>
              <th scope="col">Rel</th>
              <th scope="col">To</th>
              <th scope="col">Origin</th>
            </tr>
          </thead>
          <tbody>
            {placed.edges.map((e, i) => {
              const target = pos.get(e.target);
              return (
                <tr key={i}>
                  <td>
                    <a href={href.concept(ns, e.source)}>{pos.get(e.source)?.title ?? e.source}</a>
                  </td>
                  <td>{e.rel}</td>
                  <td>{target && !target.unresolved ? <a href={href.concept(target.ns, target.id)}>{target.title}</a> : e.target}</td>
                  <td>{e.origin}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </details>
    </section>
  );
}

export function GraphView({ ns, focus, depth }: { ns: string; focus?: string; depth?: number }) {
  const data = useAsync(async () => {
    const [graph, bundle] = await Promise.all([api.graph(ns), api.bundle(ns).catch(() => undefined)]);
    return { graph, layer: bundle ? { repository: bundle.repository, layer_digest: bundle.layer_digest } : undefined };
  }, [ns]);
  return (
    <Await value={data} what={`the link graph of ${ns}`}>
      {(d) => <GraphPage graph={d.graph} focus={focus} depth={depth} layer={d.layer} />}
    </Await>
  );
}
