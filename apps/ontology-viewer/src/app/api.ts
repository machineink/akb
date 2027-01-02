// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/** Typed fetchers for the viewer's proxy of akb-server (`/api/*` = `/akb/v1/*`, `/oci/*`). */
import type {
  BundleDetail,
  BundleGraph,
  BundlesResponse,
  ConceptDetail,
  OntologyResponse,
  SearchResponse,
  ValidationReport,
  VersionsResponse,
} from "./types.ts";

/** A failed request: the akb error envelope's `kind` and `message` when there is one. */
export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly kind: string,
    readonly hint?: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

export interface ApiClientOptions {
  /** Prefix of every path (default: same origin). */
  base?: string;
  fetch?: (input: string, init?: RequestInit) => Promise<Response>;
  /** How long a response is reused within the page (default 30 s). */
  ttlMs?: number;
  now?: () => number;
}

/** One path segment, percent-encoded. */
const seg = (s: string) => encodeURIComponent(s);
/** A concept id, which may contain `/`, encoded segment by segment. */
const idPath = (id: string) => id.split("/").map(seg).join("/");

async function errorOf(res: Response): Promise<ApiError> {
  let body: unknown;
  try {
    body = await res.json();
  } catch {
    body = undefined;
  }
  const env = (body as { error?: { kind?: string; message?: string; hint?: string } } | undefined)?.error;
  const reg = (body as { errors?: Array<{ code?: string; message?: string }> } | undefined)?.errors?.[0];
  const message = env?.message ?? reg?.message ?? `${res.status} ${res.statusText}`.trim();
  const kind = env?.kind ?? (res.status === 404 ? "not-found" : "http");
  return new ApiError(message, res.status, kind, env?.hint);
}

export class ApiClient {
  private base: string;
  private fetchImpl: (input: string, init?: RequestInit) => Promise<Response>;
  private ttlMs: number;
  private now: () => number;
  private memo = new Map<string, { at: number; value: Promise<unknown> }>();

  constructor(opts: ApiClientOptions = {}) {
    this.base = opts.base ?? "";
    this.fetchImpl = opts.fetch ?? ((input, init) => fetch(input, init));
    this.ttlMs = opts.ttlMs ?? 30_000;
    this.now = opts.now ?? Date.now;
  }

  /** GET `/api<path>` as JSON, reusing a response younger than the TTL. */
  json<T>(path: string): Promise<T> {
    const url = `${this.base}/api${path}`;
    const hit = this.memo.get(url);
    if (hit && this.now() - hit.at < this.ttlMs) return hit.value as Promise<T>;
    const value = (async () => {
      const res = await this.fetchImpl(url, { headers: { accept: "application/json" } });
      if (!res.ok) throw await errorOf(res);
      return (await res.json()) as T;
    })();
    this.memo.set(url, { at: this.now(), value });
    value.catch(() => this.memo.delete(url));
    return value;
  }

  bundles(): Promise<BundlesResponse> {
    return this.json("/bundles");
  }

  bundle(ns: string): Promise<BundleDetail> {
    return this.json(`/bundles/${seg(ns)}`);
  }

  versions(ns: string): Promise<VersionsResponse> {
    return this.json(`/bundles/${seg(ns)}/versions`);
  }

  /** The validation report of the bundle manifest `digest`. */
  report(ns: string, digest: string): Promise<ValidationReport> {
    return this.json(`/bundles/${seg(ns)}/reports/${seg(digest)}`);
  }

  graph(ns: string): Promise<BundleGraph> {
    return this.json(`/bundles/${seg(ns)}/graph`);
  }

  ontology(ns: string): Promise<OntologyResponse> {
    return this.json(`/bundles/${seg(ns)}/ontology`);
  }

  concept(ns: string, id: string): Promise<ConceptDetail> {
    return this.json(`/concepts/${seg(ns)}/${idPath(id)}`);
  }

  search(q: string, opts: { namespace?: string; limit?: number } = {}): Promise<SearchResponse> {
    const p = new URLSearchParams({ q });
    if (opts.namespace) p.set("namespace", opts.namespace);
    if (opts.limit !== undefined) p.set("limit", String(opts.limit));
    return this.json(`/search?${p}`);
  }

  /** URL of a blob (a bundle layer) through the proxy. */
  blobUrl(repository: string, digest: string): string {
    return `${this.base}/oci/${repository.split("/").map(seg).join("/")}/blobs/${seg(digest)}`;
  }

  /** The bytes of a blob (a bundle layer, `tar+gzip`). */
  async blob(repository: string, digest: string): Promise<Uint8Array> {
    const res = await this.fetchImpl(this.blobUrl(repository, digest));
    if (!res.ok) throw await errorOf(res);
    return new Uint8Array(await res.arrayBuffer());
  }
}

/** The client the app uses. */
export const api = new ApiClient();
