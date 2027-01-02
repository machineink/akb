/**
 * Thin adapter over akb-wasm (`@machineink/akb-wasm` web build, served by the viewer under
 * `/akb-wasm/` when it was built). Everything here is optional: when the module or a function
 * is missing, callers fall back to TypeScript (`graph.ts`).
 */
import type { ApiClient } from "./api.ts";

/** What the viewer uses of the module (README: akb-wasm additions). */
interface AkbWasmBundle {
  neighborhood?(id: string, depth: number): unknown;
}

interface AkbWasmModule {
  default?: (input?: unknown) => Promise<unknown>;
  Bundle?: { fromLayer?(bytes: Uint8Array): AkbWasmBundle };
  WasmBundle?: { fromLayer?(bytes: Uint8Array): AkbWasmBundle };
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

/** The akb-wasm bundle of a bundle layer, fetched once through the proxy. */
function bundleOf(api: ApiClient, repository: string, layerDigest: string): Promise<AkbWasmBundle | null> {
  let p = bundles.get(layerDigest);
  if (!p) {
    p = (async () => {
      const mod = await loadAkbWasm();
      const cls = mod?.Bundle ?? mod?.WasmBundle;
      if (!cls?.fromLayer) return null;
      try {
        return cls.fromLayer(await api.blob(repository, layerDigest));
      } catch {
        return null;
      }
    })();
    bundles.set(layerDigest, p);
  }
  return p;
}

/**
 * The node ids of a neighbourhood result: `{nodes: [id | {id}]}` or a plain array. Returns
 * `null` for anything else, so the caller falls back.
 */
export function neighborhoodIds(result: unknown): Set<string> | null {
  const list = Array.isArray(result) ? result : (result as { nodes?: unknown } | null)?.nodes;
  if (!Array.isArray(list)) return null;
  const ids = new Set<string>();
  for (const n of list) {
    if (typeof n === "string") ids.add(n);
    else if (n && typeof (n as { id?: unknown }).id === "string") ids.add((n as { id: string }).id);
    else return null;
  }
  return ids;
}

/** Node ids within `depth` typed edges of `id`, computed by akb-wasm; `null` when unavailable. */
export async function wasmNeighborhood(
  api: ApiClient,
  layer: { repository: string; layer_digest: string },
  id: string,
  depth: number,
): Promise<Set<string> | null> {
  const b = await bundleOf(api, layer.repository, layer.layer_digest);
  if (!b?.neighborhood) return null;
  try {
    return neighborhoodIds(b.neighborhood(id, depth));
  } catch {
    return null;
  }
}
