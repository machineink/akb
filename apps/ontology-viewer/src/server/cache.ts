// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/** A response body with the headers the viewer forwards to the browser. */
export interface CachedResponse {
  status: number;
  headers: Record<string, string>;
  body: Uint8Array<ArrayBuffer>;
}

/**
 * Registry responses for `/api/*`, kept for `ttlMs` and keyed by path and `Accept`. Holds at
 * most `maxEntries` (oldest dropped first). Concurrent misses for one key share one fetch.
 */
export class TtlCache {
  private entries = new Map<string, { value: CachedResponse; expires: number }>();
  private inflight = new Map<string, Promise<CachedResponse>>();

  constructor(
    private ttlMs: number,
    private now: () => number = Date.now,
    private maxEntries = 1000,
  ) {}

  get(key: string): CachedResponse | undefined {
    const e = this.entries.get(key);
    if (!e) return undefined;
    if (e.expires <= this.now()) {
      this.entries.delete(key);
      return undefined;
    }
    return e.value;
  }

  set(key: string, value: CachedResponse): void {
    if (this.ttlMs <= 0) return;
    this.entries.delete(key);
    this.entries.set(key, { value, expires: this.now() + this.ttlMs });
    while (this.entries.size > this.maxEntries) {
      const oldest = this.entries.keys().next().value;
      if (oldest === undefined) break;
      this.entries.delete(oldest);
    }
  }

  /** The cached value, else `load()` (shared with concurrent callers); only `200`s are kept. */
  async getOrLoad(key: string, load: () => Promise<CachedResponse>): Promise<CachedResponse> {
    const hit = this.get(key);
    if (hit) return hit;
    const pending = this.inflight.get(key);
    if (pending) return pending;
    const p = load()
      .then((v) => {
        if (v.status === 200) this.set(key, v);
        return v;
      })
      .finally(() => this.inflight.delete(key));
    this.inflight.set(key, p);
    return p;
  }

  get size(): number {
    return this.entries.size;
  }
}

/**
 * Immutable blobs by digest, least recently used dropped first once `maxBytes` is exceeded.
 * A blob larger than `maxBytes` is never kept.
 */
export class BlobCache {
  private entries = new Map<string, CachedResponse>();
  private bytes = 0;
  private inflight = new Map<string, Promise<CachedResponse>>();

  constructor(private maxBytes: number) {}

  get(digest: string): CachedResponse | undefined {
    const e = this.entries.get(digest);
    if (!e) return undefined;
    this.entries.delete(digest);
    this.entries.set(digest, e);
    return e;
  }

  set(digest: string, value: CachedResponse): void {
    if (value.body.byteLength > this.maxBytes) return;
    const old = this.entries.get(digest);
    if (old) {
      this.bytes -= old.body.byteLength;
      this.entries.delete(digest);
    }
    this.entries.set(digest, value);
    this.bytes += value.body.byteLength;
    while (this.bytes > this.maxBytes) {
      const oldest = this.entries.keys().next().value;
      if (oldest === undefined) break;
      this.bytes -= this.entries.get(oldest)!.body.byteLength;
      this.entries.delete(oldest);
    }
  }

  async getOrLoad(digest: string, load: () => Promise<CachedResponse>): Promise<CachedResponse> {
    const hit = this.get(digest);
    if (hit) return hit;
    const pending = this.inflight.get(digest);
    if (pending) return pending;
    const p = load()
      .then((v) => {
        if (v.status === 200) this.set(digest, v);
        return v;
      })
      .finally(() => this.inflight.delete(digest));
    this.inflight.set(digest, p);
    return p;
  }

  get totalBytes(): number {
    return this.bytes;
  }
}
