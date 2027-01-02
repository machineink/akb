// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Server } from "bun";
import { type ViewerConfig, createServer } from "../src/server.ts";
import { parseBearerChallenge } from "../src/server/registry.ts";
import { CONTENT_SECURITY_POLICY } from "../src/server/security.ts";

const SECRET = "s3cret-registry-credential";
const LAYER = new TextEncoder().encode("pretend this is a tar+gzip bundle layer");
const LAYER_DIGEST = `sha256:${new Bun.CryptoHasher("sha256").update(LAYER).digest("hex")}`;
const WRONG_DIGEST = `sha256:${"0".repeat(64)}`;

interface Seen {
  method: string;
  path: string;
  headers: Headers;
}

/** A registry that wants a token issued by its own token endpoint, as akb-server does. */
function mockRegistry() {
  const state = {
    seen: [] as Seen[],
    tokenRequests: [] as Seen[],
    issued: 0,
    expiresIn: 300,
    acceptedCredential: (h: string | null) => h === `Bearer ${SECRET}` || h === `Basic ${btoa(`viewer:${SECRET}`)}`,
  };
  const valid = new Set<string>();
  const server = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    fetch(req) {
      const url = new URL(req.url);
      const base = `http://${url.host}`;
      const entry = { method: req.method, path: url.pathname + url.search, headers: req.headers };
      if (url.pathname === "/readyz") return new Response("ready\n");
      if (url.pathname === "/akb/v1/token") {
        state.tokenRequests.push(entry);
        if (!state.acceptedCredential(req.headers.get("authorization"))) {
          return new Response("{}", { status: 401, headers: { "www-authenticate": `Bearer realm="${base}/akb/v1/token"` } });
        }
        const token = `issued-${++state.issued}`;
        valid.add(token);
        return Response.json({ token, access_token: token, expires_in: state.expiresIn });
      }
      state.seen.push(entry);
      const auth = req.headers.get("authorization") ?? "";
      const scope = url.pathname.startsWith("/v2/kb/akb/") ? "repository:kb/akb:pull" : "repository:kb/akb:pull repository:kb/ext:pull";
      if (!auth.startsWith("Bearer ") || !valid.has(auth.slice(7))) {
        return Response.json(
          { error: { kind: "auth", code: 401, message: "authentication required" } },
          {
            status: 401,
            headers: { "www-authenticate": `Bearer realm="${base}/akb/v1/token",service="akb-server",scope="${scope}"` },
          },
        );
      }
      if (url.pathname === `/v2/kb/akb/blobs/${LAYER_DIGEST}`) {
        return new Response(LAYER, { headers: { "content-type": "application/vnd.oci.image.layer.v1.tar+gzip", "docker-content-digest": LAYER_DIGEST } });
      }
      if (url.pathname === `/v2/kb/akb/blobs/${WRONG_DIGEST}`) return new Response("tampered");
      if (url.pathname === "/akb/v1/concepts/akb/missing") {
        return Response.json({ error: { kind: "validation", code: 404, message: "no concept" } }, { status: 404 });
      }
      if (url.pathname.startsWith("/akb/v1/")) {
        return Response.json(
          { path: url.pathname, search: url.search, accept: req.headers.get("accept") },
          {
            headers: {
              etag: '"v1"',
              vary: "Accept",
              "set-cookie": "session=registry-internal",
              "x-internal-secret": "do-not-forward",
              server: "akb-server",
            },
          },
        );
      }
      return Response.json({ errors: [{ code: "NAME_UNKNOWN", message: "unknown" }] }, { status: 404 });
    },
  });
  return { server, state, revoke: () => valid.clear() };
}

let registry: ReturnType<typeof mockRegistry>;
let viewer: Server<undefined>;
let clock = 1_000_000;
let base: string;

async function startViewer(overrides: Partial<ViewerConfig> = {}) {
  viewer = await createServer({
    registryUrl: registry.server.url.href,
    registryToken: SECRET,
    port: 0,
    hostname: "127.0.0.1",
    cacheSeconds: 30,
    blobCacheBytes: 1024 * 1024,
    app: "none",
    now: () => clock,
    ...overrides,
  });
  base = viewer.url.href.replace(/\/$/, "");
}

beforeEach(async () => {
  clock = 1_000_000;
  registry = mockRegistry();
  await startViewer();
});

afterEach(() => {
  viewer.stop(true);
  registry.server.stop(true);
});

/** A GET sent over a socket, so the path reaches the server exactly as written. */
async function rawGet(path: string): Promise<string> {
  const { hostname, port } = new URL(base);
  let out = "";
  const done = Promise.withResolvers<string>();
  await Bun.connect({
    hostname,
    port: Number(port),
    socket: {
      open(s) {
        s.write(`GET ${path} HTTP/1.1\r\nHost: ${hostname}\r\nConnection: close\r\n\r\n`);
      },
      data(_s, d) {
        out += new TextDecoder().decode(d);
      },
      close() {
        done.resolve(out);
      },
    },
  });
  return done.promise;
}

const dataRequests = () => registry.state.seen.filter((s) => s.headers.get("authorization")?.startsWith("Bearer issued-"));

describe("registry token flow", () => {
  test("a 401 challenge is answered with a token from the realm, requested with the configured credential", async () => {
    const res = await fetch(`${base}/api/bundles`);
    expect(res.status).toBe(200);
    expect(((await res.json()) as { path: string }).path).toBe("/akb/v1/bundles");
    expect(registry.state.tokenRequests).toHaveLength(1);
    const t = registry.state.tokenRequests[0]!;
    expect(t.headers.get("authorization")).toBe(`Bearer ${SECRET}`);
    const q = new URL(`http://x${t.path}`).searchParams;
    expect(q.get("service")).toBe("akb-server");
    expect(q.getAll("scope")).toEqual(["repository:kb/akb:pull", "repository:kb/ext:pull"]);
    expect(dataRequests()).toHaveLength(1);
  });

  test("the issued token is reused for later requests until it expires", async () => {
    await fetch(`${base}/api/bundles`);
    await fetch(`${base}/api/search?q=wasm`);
    expect(registry.state.tokenRequests).toHaveLength(1);
    // The second request went straight to the registry with the cached token.
    expect(registry.state.seen.at(-1)!.headers.get("authorization")).toBe("Bearer issued-1");
    clock += 301_000;
    await fetch(`${base}/api/concepts/akb/x`);
    expect(registry.state.tokenRequests).toHaveLength(2);
  });

  test("a revoked token is exchanged again", async () => {
    await fetch(`${base}/api/bundles`);
    registry.revoke();
    const res = await fetch(`${base}/api/search?q=x`);
    expect(res.status).toBe(200);
    expect(registry.state.tokenRequests).toHaveLength(2);
  });

  test("user:secret is sent as Basic credentials", async () => {
    viewer.stop(true);
    await startViewer({ registryToken: `viewer:${SECRET}` });
    const res = await fetch(`${base}/api/bundles`);
    expect(res.status).toBe(200);
    expect(registry.state.tokenRequests[0]!.headers.get("authorization")).toBe(`Basic ${btoa(`viewer:${SECRET}`)}`);
  });

  test("refused credentials become a 502 without a challenge for the browser", async () => {
    viewer.stop(true);
    await startViewer({ registryToken: "wrong" });
    const res = await fetch(`${base}/api/bundles`);
    expect(res.status).toBe(502);
    expect(res.headers.get("www-authenticate")).toBeNull();
    const body = await res.text();
    expect(body).toContain("AKB_REGISTRY_TOKEN");
    expect(body).not.toContain("wrong");
  });

  test("blobs follow the challenge of their repository", async () => {
    const res = await fetch(`${base}/oci/kb/akb/blobs/${LAYER_DIGEST}`);
    expect(res.status).toBe(200);
    expect(new Uint8Array(await res.arrayBuffer())).toEqual(LAYER);
    const q = new URL(`http://x${registry.state.tokenRequests[0]!.path}`).searchParams;
    expect(q.getAll("scope")).toEqual(["repository:kb/akb:pull"]);
  });
});

describe("header stripping", () => {
  test("browser credentials and cookies never reach the registry", async () => {
    await fetch(`${base}/api/bundles`, {
      headers: { cookie: "viewer-session=abc", authorization: "Bearer browser-token", "x-forwarded-for": "10.0.0.1" },
    });
    for (const s of registry.state.seen) {
      expect(s.headers.get("cookie")).toBeNull();
      expect(s.headers.get("authorization") ?? "").not.toContain("browser-token");
      expect(s.headers.get("x-forwarded-for")).toBeNull();
    }
  });

  test("only safe registry headers reach the browser, and no credential does", async () => {
    const res = await fetch(`${base}/api/bundles`);
    expect(res.headers.get("set-cookie")).toBeNull();
    expect(res.headers.get("x-internal-secret")).toBeNull();
    expect(res.headers.get("server")).not.toBe("akb-server");
    expect(res.headers.get("www-authenticate")).toBeNull();
    expect(res.headers.get("etag")).toBe('"v1"');
    expect(res.headers.get("content-type")).toContain("application/json");
    const all = [...res.headers].map(([k, v]) => `${k}: ${v}`).join("\n") + (await res.text());
    expect(all).not.toContain(SECRET);
    expect(all).not.toContain("issued-1");
  });

  test("Accept is forwarded", async () => {
    const res = await fetch(`${base}/api/bundles/akb`, { headers: { accept: "application/ld+json" } });
    expect(((await res.json()) as { accept: string }).accept).toBe("application/ld+json");
  });
});

describe("cache", () => {
  test("/api responses are cached for AKB_VIEWER_CACHE_SECONDS, keyed by path and Accept", async () => {
    await fetch(`${base}/api/bundles`);
    await fetch(`${base}/api/bundles`);
    expect(dataRequests()).toHaveLength(1);
    await fetch(`${base}/api/bundles`, { headers: { accept: "application/ld+json" } });
    expect(dataRequests()).toHaveLength(2);
    await fetch(`${base}/api/bundles?x=1`);
    expect(dataRequests()).toHaveLength(3);
    clock += 29_000;
    await fetch(`${base}/api/bundles`);
    expect(dataRequests()).toHaveLength(3);
    clock += 2_000;
    await fetch(`${base}/api/bundles`);
    expect(dataRequests()).toHaveLength(4);
  });

  test("a cache lifetime of 0 disables the cache", async () => {
    viewer.stop(true);
    await startViewer({ cacheSeconds: 0 });
    await fetch(`${base}/api/bundles`);
    await fetch(`${base}/api/bundles`);
    expect(dataRequests()).toHaveLength(2);
  });

  test("errors are not cached", async () => {
    await fetch(`${base}/api/concepts/akb/missing`);
    const before = registry.state.seen.length;
    await fetch(`${base}/api/concepts/akb/missing`);
    expect(registry.state.seen.length).toBeGreaterThan(before);
  });

  test("blobs are cached by digest without expiry and marked immutable", async () => {
    const a = await fetch(`${base}/oci/kb/akb/blobs/${LAYER_DIGEST}`);
    expect(a.headers.get("cache-control")).toContain("immutable");
    expect(a.headers.get("docker-content-digest")).toBe(LAYER_DIGEST);
    clock += 10 * 24 * 3600 * 1000;
    const b = await fetch(`${base}/oci/kb/akb/blobs/${LAYER_DIGEST}`);
    expect(b.status).toBe(200);
    expect(registry.state.seen.filter((s) => s.path.startsWith("/v2/"))).toHaveLength(2); // challenge + fetch, once
  });

  test("a blob whose bytes do not match its digest is refused", async () => {
    const res = await fetch(`${base}/oci/kb/akb/blobs/${WRONG_DIGEST}`);
    expect(res.status).toBe(502);
    expect(await res.text()).toContain("does not match");
  });
});

describe("request checks", () => {
  for (const method of ["POST", "PUT", "PATCH", "DELETE", "OPTIONS"]) {
    test(`${method} is refused everywhere`, async () => {
      for (const path of ["/api/bundles", `/oci/kb/akb/blobs/${LAYER_DIGEST}`, "/", "/healthz", "/anything"]) {
        const res = await fetch(`${base}${path}`, { method, body: method === "OPTIONS" ? undefined : "{}" });
        expect(res.status).toBe(405);
        expect(res.headers.get("allow")).toBe("GET, HEAD");
      }
      expect(registry.state.seen).toHaveLength(0);
    });
  }

  test("HEAD returns headers without a body", async () => {
    const res = await fetch(`${base}/api/bundles`, { method: "HEAD" });
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toContain("application/json");
    expect(await res.text()).toBe("");
  });

  test("the token endpoint and unknown API paths are not proxied", async () => {
    for (const path of ["/api/token", "/api/token?service=akb-server", "/api/v2/", "/api/"]) {
      const res = await fetch(`${base}${path}`);
      expect(res.status).toBe(404);
    }
    expect(registry.state.seen).toHaveLength(0);
    expect(registry.state.tokenRequests).toHaveLength(0);
  });

  test("dot segments cannot climb out of /akb/v1", async () => {
    // Sent raw: fetch() would resolve the dot segments before they reach the viewer.
    const raw = await rawGet(`/api/bundles/%2e%2e/%2e%2e/v2/kb/akb/blobs/${LAYER_DIGEST}`);
    expect(raw).toMatch(/^HTTP\/1\.1 (400|404)/);
    const slash = await fetch(`${base}/api/bundles/..%2f..%2fv2`);
    expect(slash.status).toBe(400);
    expect(registry.state.seen).toHaveLength(0);
  });

  test("blob paths need a repository name and a digest", async () => {
    expect((await fetch(`${base}/oci/kb/akb/blobs/latest`)).status).toBe(400);
    expect((await fetch(`${base}/oci/KB/blobs/${LAYER_DIGEST}`)).status).toBe(400);
    expect((await fetch(`${base}/oci/kb/akb/manifests/${LAYER_DIGEST}`)).status).toBe(404);
    expect(registry.state.seen).toHaveLength(0);
  });
});

describe("health", () => {
  test("/healthz is always ok; /readyz checks the registry", async () => {
    expect(await (await fetch(`${base}/healthz`)).text()).toBe("ok\n");
    expect((await fetch(`${base}/readyz`)).status).toBe(200);
    registry.server.stop(true);
    expect((await fetch(`${base}/readyz`)).status).toBe(503);
  });

  test("an unreachable registry is a 502", async () => {
    registry.server.stop(true);
    const res = await fetch(`${base}/api/bundles`);
    expect(res.status).toBe(502);
    expect(((await res.json()) as { error: { kind: string } }).error.kind).toBe("registry");
  });
});

describe("Content-Security-Policy", () => {
  test("the policy allows only same-origin scripts and wasm compilation", () => {
    expect(CONTENT_SECURITY_POLICY).toContain("script-src 'self' 'wasm-unsafe-eval'");
    expect(CONTENT_SECURITY_POLICY).toContain("default-src 'none'");
    expect(CONTENT_SECURITY_POLICY).toContain("frame-ancestors 'none'");
    expect(CONTENT_SECURITY_POLICY).not.toContain("unsafe-inline");
    expect(CONTENT_SECURITY_POLICY).not.toMatch(/'unsafe-eval'/);
  });

  test("every proxy response carries it", async () => {
    for (const [path, method] of [
      ["/api/bundles", "GET"],
      ["/healthz", "GET"],
      ["/api/token", "GET"],
      ["/api/bundles", "POST"],
      [`/oci/kb/akb/blobs/${LAYER_DIGEST}`, "GET"],
    ] as const) {
      const res = await fetch(`${base}${path}`, { method });
      expect(res.headers.get("content-security-policy")).toBe(CONTENT_SECURITY_POLICY);
      expect(res.headers.get("x-content-type-options")).toBe("nosniff");
    }
  });
});

describe("the production app", () => {
  let app: Server<undefined>;
  let appBase: string;
  beforeAll(async () => {
    app = await createServer({
      registryUrl: "http://127.0.0.1:9",
      port: 0,
      hostname: "127.0.0.1",
      cacheSeconds: 30,
      blobCacheBytes: 1024,
      app: "bundle",
    });
    appBase = app.url.href.replace(/\/$/, "");
  });
  afterAll(() => app.stop(true));

  test("index.html is served with the CSP and loads only same-origin scripts", async () => {
    const res = await fetch(`${appBase}/`);
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toContain("text/html");
    expect(res.headers.get("content-security-policy")).toBe(CONTENT_SECURITY_POLICY);
    const html = await res.text();
    const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\b[^>]*>/gi)];
    expect(scripts.length).toBeGreaterThan(0);
    for (const [, attrs, body] of scripts) {
      expect(body!.trim()).toBe(""); // no inline script
      const src = /src="([^"]+)"/.exec(attrs!)?.[1];
      expect(src).toMatch(/^\/[^/]/);
      const js = await fetch(`${appBase}${src}`);
      expect(js.status).toBe(200);
      expect(js.headers.get("content-type")).toContain("javascript");
      expect(js.headers.get("content-security-policy")).toBe(CONTENT_SECURITY_POLICY);
    }
  });

  test("any other path is the app (hash routing)", async () => {
    const res = await fetch(`${appBase}/deep/link`);
    expect(await res.text()).toContain('<div id="root">');
  });
});

describe("akb-wasm assets", () => {
  test("the web build is served from wasmDir with wasm and module types", async () => {
    const dir = join(tmpdir(), `akb-viewer-wasm-${process.pid}`);
    await Bun.write(`${dir}/akb_wasm.js`, "export default async function init() {}");
    await Bun.write(`${dir}/akb_wasm_bg.wasm`, new Uint8Array([0, 97, 115, 109]));
    await Bun.write(`${dir}/secret.txt`, "no");
    viewer.stop(true);
    await startViewer({ wasmDir: dir });
    const js = await fetch(`${base}/akb-wasm/akb_wasm.js`);
    expect(js.status).toBe(200);
    expect(js.headers.get("content-type")).toContain("text/javascript");
    expect(js.headers.get("content-security-policy")).toBe(CONTENT_SECURITY_POLICY);
    const wasm = await fetch(`${base}/akb-wasm/akb_wasm_bg.wasm`);
    expect(wasm.headers.get("content-type")).toBe("application/wasm");
    expect((await fetch(`${base}/akb-wasm/secret.txt`)).status).toBe(404);
    expect((await fetch(`${base}/akb-wasm/missing.js`)).status).toBe(404);
    expect((await fetch(`${base}/akb-wasm/..%2fsecret.js`)).status).toBe(404);
    rmSync(dir, { recursive: true, force: true });
  });

  test("without a build, akb-wasm is a 404 and the app falls back", async () => {
    viewer.stop(true);
    await startViewer({ wasmDir: undefined });
    expect((await fetch(`${base}/akb-wasm/akb_wasm.js`)).status).toBe(404);
  });
});

describe("parseBearerChallenge", () => {
  test("parses quoted and bare parameters", () => {
    expect(
      parseBearerChallenge('Bearer realm="https://r.example/akb/v1/token",service="akb-server",scope="repository:a:pull repository:b:pull",error="insufficient_scope"'),
    ).toEqual({
      realm: "https://r.example/akb/v1/token",
      service: "akb-server",
      scope: "repository:a:pull repository:b:pull",
      error: "insufficient_scope",
    });
    expect(parseBearerChallenge("Bearer realm=https://r/t")).toEqual({ realm: "https://r/t", service: undefined, scope: undefined, error: undefined });
  });

  test("ignores other schemes and missing realms", () => {
    expect(parseBearerChallenge('Basic realm="x"')).toBeUndefined();
    expect(parseBearerChallenge('Bearer service="x"')).toBeUndefined();
    expect(parseBearerChallenge(null)).toBeUndefined();
  });
});
