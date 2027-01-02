// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/**
 * Thin adapter over akb-wasm (`@machineink/akb-wasm` web build, served by the viewer under
 * `/akb-wasm/` when it was built). Everything here is optional: when the module or a function
 * is missing, callers fall back to TypeScript (`graph.ts`) or leave the section out.
 */
import type { ApiClient } from "./api.ts";

/** A class tree node of `typeHierarchy().skos`. */
export interface WasmSkosNode {
  iri: string;
  curie: string;
  label?: string | null;
  children: WasmSkosNode[];
}

/** `bundle.typeHierarchy()` (crates/wasm/README.md). */
export interface TypeHierarchy {
  types: Array<{
    type: string;
    count: number;
    class?: string | null;
    classIri?: string | null;
    /** `ontology-registry` (`.okf/ontology.yaml`) or `type-vocabulary` (the manifest's types document). */
    classSource?: string | null;
    overrides: Array<{ id: string; class: string; classIri?: string | null }>;
  }>;
  skos: WasmSkosNode[];
  sources: Array<{ path: string; triples?: number; error?: string }>;
  truncated: boolean;
}

/** What the viewer uses of the module. */
interface AkbWasmBundle {
  neighborhood?(id: string, depth: number): unknown;
  typeHierarchy?(): unknown;
}

interface AkbWasmModule {
  default?: (input?: unknown) => Promise<unknown>;
  Bundle?: { fromLayer?(bytes: Uint8Array): AkbWasmBundle };
}

export const WASM_MODULE_URL = "/akb-wasm/akb_wasm.js";

let modulePromise: Promise<AkbWasmModule | null> | undefined;
const bundles = new Map<string, Promise<AkbWasmBundle | null>>();

/** Load and initialise akb-wasm once; `null` when it is not available. */
export function loadAkbWasm(url = WASM_MODULE_URL): Promise<AkbWasmModule | null> {
  modulePromise ??= (async () => {
    try {
      const href = typeof location === "undefined" ? url : new URL(url, location.origin).href;
      const mod = (await import(/* @vite-ignore */ href)) as AkbWasmModule;
      await mod.default?.();
      return mod;
    } catch {
      return null;
    }
  })();
  return modulePromise;
}

/** The bundle layer of a held bundle, as the registry lists it. */
export interface LayerRef {
  repository: string;
  layer_digest: string;
}

/** The akb-wasm bundle of a bundle layer, fetched once through the proxy. */
function bundleOf(api: ApiClient, layer: LayerRef): Promise<AkbWasmBundle | null> {
  let p = bundles.get(layer.layer_digest);
  if (!p) {
    p = (async () => {
      const mod = await loadAkbWasm();
      if (!mod?.Bundle?.fromLayer) return null;
      try {
        return mod.Bundle.fromLayer(await api.blob(layer.repository, layer.layer_digest));
      } catch {
        return null;
      }
    })();
    bundles.set(layer.layer_digest, p);
  }
  return p;
}

/**
 * The graph node keys (`graph.ts` `targetKey`) of a `neighborhood()` result in bundle `ns`:
 * every node's id, plus the remote (`namespace/id`) and unresolved (the reference as written)
 * ends of its edges, which the link graph shows as leaves. `null` for anything else, so the
 * caller falls back.
 */
export function neighborhoodIds(result: unknown, ns: string): Set<string> | null {
  const r = result as { nodes?: unknown; edges?: unknown } | null;
  if (!r || !Array.isArray(r.nodes)) return null;
  const ids = new Set<string>();
  for (const n of r.nodes) {
    const id = (n as { id?: unknown } | null)?.id;
    if (typeof id !== "string") return null;
    ids.add(id);
  }
  for (const e of Array.isArray(r.edges) ? r.edges : []) {
    const to = (e as { to?: { kind?: unknown; namespace?: unknown; id?: unknown; to?: unknown } } | null)?.to;
    if (to?.kind === "remote" && typeof to.namespace === "string" && typeof to.id === "string") {
      ids.add(to.namespace === ns ? to.id : `${to.namespace}/${to.id}`);
    } else if (to?.kind === "unresolved" && typeof to.to === "string") {
      ids.add(to.to);
    }
  }
  return ids;
}

/** Node keys within `depth` typed edges of `id`, computed by akb-wasm; `null` when unavailable. */
export async function wasmNeighborhood(api: ApiClient, ns: string, layer: LayerRef, id: string, depth: number): Promise<Set<string> | null> {
  const b = await bundleOf(api, layer);
  if (!b?.neighborhood) return null;
  try {
    return neighborhoodIds(b.neighborhood(id, depth), ns);
  } catch {
    return null;
  }
}

/** The bundle's concept types, their classes and its SKOS `broader` forest, computed by akb-wasm; `null` when unavailable. */
export async function wasmTypeHierarchy(api: ApiClient, layer: LayerRef): Promise<TypeHierarchy | null> {
  const b = await bundleOf(api, layer);
  if (!b?.typeHierarchy) return null;
  try {
    const h = b.typeHierarchy() as TypeHierarchy | null;
    return h && Array.isArray(h.types) && Array.isArray(h.skos) && Array.isArray(h.sources) ? h : null;
  } catch {
    return null;
  }
}
