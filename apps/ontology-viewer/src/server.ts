// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/**
 * The viewer's Bun server: serves the single-page app, proxies the registry's read-only
 * `/akb/v1` API under `/api/*` and bundle layers under `/oci/:repo/blobs/:digest`, and adds
 * the registry credential server-side so it never reaches the browser.
 */
import { existsSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import type { Server } from "bun";
import appHtml from "./app/index.html";
import { BlobCache, type CachedResponse, TtlCache } from "./server/cache.ts";
import { RegistryClient, RegistryError } from "./server/registry.ts";
import { SECURITY_HEADERS, withSecurityHeaders } from "./server/security.ts";

/**
 * How the single-page app is served: `hmr` is Bun's development server (hot reload; Bun
 * answers those routes, so they carry no security headers), `bundle` serves a production
 * build (the ahead-of-time build in `dist/`, else one built in memory at start), `none`
 * serves no app (tests of the proxy).
 */
export type AppMode = "hmr" | "bundle" | "none";

export interface ViewerConfig {
  registryUrl: string;
  registryToken?: string;
  port: number;
  hostname: string;
  /** Lifetime of cached `/akb/v1` responses; `0` disables the cache. */
  cacheSeconds: number;
  /** Memory for immutable blobs. */
  blobCacheBytes: number;
  app: AppMode;
  /** akb-wasm web build (`akb_wasm.js`, `akb_wasm_bg.wasm`), served under `/akb-wasm/`. */
  wasmDir?: string;
  /** Registry requests go through this `fetch` (tests). */
  fetch?: typeof fetch;
  /** Clock for the caches and tokens (tests). */
  now?: () => number;
}

/** The first segments of `/akb/v1/<segment>` the viewer proxies; `token` is never among them. */
export const API_SEGMENTS = new Set(["federation", "bundles", "concepts", "search", "resolve", "schemas"]);

/** Registry response headers passed to the browser; every other header is dropped. */
const FORWARDED_RESPONSE_HEADERS = ["content-type", "etag", "last-modified", "vary", "docker-content-digest"];

const DIGEST = /^(sha256:[a-f0-9]{64}|sha512:[a-f0-9]{128})$/;
const REPOSITORY = /^[a-z0-9]+(?:(?:[._]|__|-+)[a-z0-9]+)*(?:\/[a-z0-9]+(?:(?:[._]|__|-+)[a-z0-9]+)*)*$/;
const WASM_FILE = /^[A-Za-z0-9][A-Za-z0-9._-]*\.(js|wasm)$/;

function defaultWasmDir(): string | undefined {
  const candidates = [
    process.env.AKB_WASM_DIR,
    join(import.meta.dir, "public", "akb-wasm"),
    resolve(import.meta.dir, "..", "..", "..", "target", "wasm-pkg", "akb-wasm", "web"),
  ];
  return candidates.find((d) => d && existsSync(join(d, "akb_wasm.js")));
}

function isDevelopment(): boolean {
  return (
    process.env.NODE_ENV !== "production" &&
    process.execArgv.some((f) => f === "--hot" || f === "--watch")
  );
}

/** The configuration from the environment (README: Configuration). */
export function configFromEnv(env: Record<string, string | undefined> = process.env): ViewerConfig {
  const number = (name: string, fallback: number): number => {
    const v = env[name];
    if (v === undefined || v === "") return fallback;
    const n = Number(v);
    if (!Number.isFinite(n) || n < 0) throw new Error(`${name}=${JSON.stringify(v)} is not a non-negative number`);
    return n;
  };
  return {
    registryUrl: env.AKB_REGISTRY_URL || "http://127.0.0.1:5000",
    registryToken: env.AKB_REGISTRY_TOKEN || undefined,
    port: number("PORT", 3000),
    hostname: env.HOST || "0.0.0.0",
    cacheSeconds: number("AKB_VIEWER_CACHE_SECONDS", 30),
    blobCacheBytes: 256 * 1024 * 1024,
    app: isDevelopment() ? "hmr" : "bundle",
    wasmDir: defaultWasmDir(),
  };
}

function errorResponse(status: number, kind: string, message: string, extra: Record<string, string> = {}): Response {
  const headers = withSecurityHeaders(new Headers({ "content-type": "application/json", ...extra }));
  return new Response(JSON.stringify({ error: { kind, code: status, message } }), { status, headers });
}

function methodNotAllowed(): Response {
  return errorResponse(405, "usage", "the viewer is read-only: only GET and HEAD are allowed", {
    allow: "GET, HEAD",
  });
}

async function capture(res: Response): Promise<CachedResponse> {
  const headers: Record<string, string> = {};
  for (const h of FORWARDED_RESPONSE_HEADERS) {
    const v = res.headers.get(h);
    if (v !== null) headers[h] = v;
  }
  return { status: res.status, headers, body: new Uint8Array(await res.arrayBuffer()) };
}

function toResponse(c: CachedResponse, method: string, cacheControl: string): Response {
  const headers = withSecurityHeaders(new Headers(c.headers));
  headers.set("cache-control", cacheControl);
  return new Response(method === "HEAD" ? null : c.body, { status: c.status, headers });
}

function registryFailure(e: unknown): Response {
  if (e instanceof RegistryError) return errorResponse(e.status, "registry", e.message);
  const message = e instanceof Error && e.name === "TimeoutError" ? "the registry did not answer in time" : "the registry is unreachable";
  return errorResponse(502, "registry", message);
}

/** `401`/`407` from the registry after the token flow: never pass a challenge to the browser. */
function refused(c: CachedResponse): CachedResponse | undefined {
  if (c.status !== 401 && c.status !== 407) return undefined;
  return {
    status: 502,
    headers: { "content-type": "application/json" },
    body: new TextEncoder().encode(
      JSON.stringify({ error: { kind: "registry", code: 502, message: "the registry refused the viewer's credentials" } }),
    ),
  };
}

function digestMatches(digest: string, body: Uint8Array): boolean {
  const [alg, hex] = digest.split(":") as ["sha256" | "sha512", string];
  return new Bun.CryptoHasher(alg).update(body).digest("hex") === hex;
}

/** The request handlers of the viewer's own paths (everything but the app). */
export function createHandlers(config: ViewerConfig) {
  const registry = new RegistryClient({
    baseUrl: config.registryUrl,
    token: config.registryToken,
    fetch: config.fetch,
    now: config.now,
  });
  const apiCache = new TtlCache(config.cacheSeconds * 1000, config.now);
  const blobCache = new BlobCache(config.blobCacheBytes);

  async function api(req: Request): Promise<Response> {
    if (req.method !== "GET" && req.method !== "HEAD") return methodNotAllowed();
    const url = new URL(req.url);
    const rest = url.pathname.slice("/api/".length);
    const segments = rest.split("/");
    let decoded: string[];
    try {
      decoded = segments.map((s) => decodeURIComponent(s));
    } catch {
      return errorResponse(400, "usage", "malformed percent-encoding in the path");
    }
    if (!API_SEGMENTS.has(decoded[0] ?? "")) {
      return errorResponse(404, "not-found", `no API path /api/${rest}`);
    }
    if (decoded.some((s) => s === "." || s === ".." || s.includes("/") || s.includes("\\"))) {
      return errorResponse(400, "usage", "path segments may not be . or .. or contain slashes");
    }
    const path = `/akb/v1/${rest}${url.search}`;
    const accept = (req.headers.get("accept") || "application/json").slice(0, 512);
    try {
      const c = await apiCache.getOrLoad(`${path}\n${accept}`, async () => {
        const got = await capture(await registry.get(path, "api", { accept }));
        return refused(got) ?? got;
      });
      return toResponse(c, req.method, "no-cache");
    } catch (e) {
      return registryFailure(e);
    }
  }

  async function blob(req: Request): Promise<Response> {
    if (req.method !== "GET" && req.method !== "HEAD") return methodNotAllowed();
    const m = /^\/oci\/(.+)\/blobs\/([^/]+)$/.exec(new URL(req.url).pathname);
    if (!m) return errorResponse(404, "not-found", "expected /oci/<repository>/blobs/<digest>");
    let repo: string;
    let digest: string;
    try {
      repo = decodeURIComponent(m[1]!);
      digest = decodeURIComponent(m[2]!);
    } catch {
      return errorResponse(400, "usage", "malformed percent-encoding in the path");
    }
    if (!REPOSITORY.test(repo)) return errorResponse(400, "usage", `${JSON.stringify(repo)} is not a repository name`);
    if (!DIGEST.test(digest)) return errorResponse(400, "usage", `${JSON.stringify(digest)} is not a sha256 or sha512 digest`);
    try {
      const c = await blobCache.getOrLoad(digest, async () => {
        const got = await capture(await registry.get(`/v2/${repo}/blobs/${digest}`, `repo:${repo}`, { accept: "*/*" }));
        if (got.status === 200 && !digestMatches(digest, got.body)) {
          throw new RegistryError(`the registry returned a blob that does not match ${digest}`);
        }
        if (got.status === 200) {
          got.headers["content-type"] = "application/octet-stream";
          got.headers["docker-content-digest"] = digest;
        }
        return refused(got) ?? got;
      });
      return toResponse(c, req.method, c.status === 200 ? "public, max-age=31536000, immutable" : "no-store");
    } catch (e) {
      return registryFailure(e);
    }
  }

  function healthz(req: Request): Response {
    if (req.method !== "GET" && req.method !== "HEAD") return methodNotAllowed();
    const headers = withSecurityHeaders(new Headers({ "content-type": "text/plain; charset=utf-8", "cache-control": "no-store" }));
    return new Response(req.method === "HEAD" ? null : "ok\n", { headers });
  }

  async function readyz(req: Request): Promise<Response> {
    if (req.method !== "GET" && req.method !== "HEAD") return methodNotAllowed();
    let ready = false;
    try {
      const res = await (config.fetch ?? fetch)(registry.url("/readyz"), {
        signal: AbortSignal.timeout(5000),
        redirect: "manual",
      });
      await res.body?.cancel();
      ready = res.ok;
    } catch {
      ready = false;
    }
    const headers = withSecurityHeaders(new Headers({ "content-type": "text/plain; charset=utf-8", "cache-control": "no-store" }));
    const body = ready ? "ready\n" : "registry not ready\n";
    return new Response(req.method === "HEAD" ? null : body, { status: ready ? 200 : 503, headers });
  }

  async function wasm(req: Request): Promise<Response> {
    if (req.method !== "GET" && req.method !== "HEAD") return methodNotAllowed();
    const name = new URL(req.url).pathname.slice("/akb-wasm/".length);
    const m = WASM_FILE.exec(name);
    if (!config.wasmDir || !m) return errorResponse(404, "not-found", "akb-wasm is not available");
    const file = Bun.file(join(config.wasmDir, name));
    if (!(await file.exists())) return errorResponse(404, "not-found", "akb-wasm is not available");
    const headers = withSecurityHeaders(
      new Headers({
        "content-type": m[1] === "wasm" ? "application/wasm" : "text/javascript; charset=utf-8",
        "cache-control": "no-cache",
      }),
    );
    return new Response(req.method === "HEAD" ? null : file, { headers });
  }

  return { api, blob, healthz, readyz, wasm, apiCache, blobCache };
}

interface Asset {
  body: Blob;
  contentType: string;
  etag?: string;
}

/** The production build of the app: from `dist/` when built ahead of time, else built now. */
async function appAssets(): Promise<Map<string, Asset>> {
  const assets = new Map<string, Asset>();
  if (appHtml.files?.length) {
    for (const f of appHtml.files) {
      const name = basename(f.path);
      assets.set(f.loader === "html" ? "/" : `/${name}`, {
        body: Bun.file(resolve(import.meta.dir, f.path)),
        contentType: f.headers["content-type"],
        etag: f.headers.etag,
      });
    }
    return assets;
  }
  const built = await Bun.build({
    entrypoints: [appHtml.index],
    target: "browser",
    minify: true,
    publicPath: "/",
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
  });
  if (!built.success) throw new AggregateError(built.logs, "building the app failed");
  for (const o of built.outputs) {
    const name = basename(o.path);
    assets.set(name.endsWith(".html") ? "/" : `/${name}`, {
      body: o,
      contentType: o.type || "application/octet-stream",
      etag: o.hash ? `"${o.hash}"` : undefined,
    });
  }
  return assets;
}

function serveAsset(req: Request, assets: Map<string, Asset>): Response {
  if (req.method !== "GET" && req.method !== "HEAD") return methodNotAllowed();
  const path = new URL(req.url).pathname;
  // Hash routing: every other path is the app's index, the router reads the fragment.
  const asset = assets.get(path) ?? assets.get("/");
  if (!asset) return errorResponse(404, "not-found", "no such file");
  const isIndex = asset === assets.get("/");
  const headers = withSecurityHeaders(
    new Headers({
      "content-type": asset.contentType,
      "cache-control": isIndex ? "no-cache" : "public, max-age=31536000, immutable",
    }),
  );
  if (asset.etag) {
    headers.set("etag", asset.etag);
    if (req.headers.get("if-none-match") === asset.etag) return new Response(null, { status: 304, headers });
  }
  return new Response(req.method === "HEAD" ? null : asset.body, { headers });
}

/** Start the viewer. */
export async function createServer(config: ViewerConfig): Promise<Server<undefined>> {
  const h = createHandlers(config);
  const assets = config.app === "bundle" ? await appAssets() : new Map<string, Asset>();
  const own = {
    "/healthz": h.healthz,
    "/readyz": h.readyz,
    "/api/*": h.api,
    "/oci/*": h.blob,
    "/akb-wasm/*": h.wasm,
  };
  const app =
    config.app === "hmr"
      ? { "/*": { GET: appHtml, HEAD: appHtml } }
      : {
          "/*": (req: Request) => {
            if (req.method !== "GET" && req.method !== "HEAD") return methodNotAllowed();
            return config.app === "bundle" ? serveAsset(req, assets) : errorResponse(404, "not-found", "no app");
          },
        };
  return Bun.serve({
    port: config.port,
    hostname: config.hostname,
    development: config.app === "hmr" ? { hmr: true, console: true } : false,
    routes: { ...own, ...app },
    fetch(req) {
      return req.method !== "GET" && req.method !== "HEAD" ? methodNotAllowed() : errorResponse(404, "not-found", "no such path");
    },
    error(e) {
      console.error(e);
      return errorResponse(500, "internal", "internal error");
    },
  });
}

export { SECURITY_HEADERS };

if (import.meta.main) {
  const config = configFromEnv();
  const server = await createServer(config);
  console.log(
    `akb ontology viewer on ${server.url} (registry ${config.registryUrl}, app ${config.app}, akb-wasm ${config.wasmDir ? "available" : "not built"})`,
  );
}
