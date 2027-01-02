// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { describe, expect, test } from "bun:test";
import { ApiClient, ApiError } from "../src/app/api.ts";
import bundlesFixture from "./fixtures/bundles.json";

function fakeFetch(respond: (url: string) => Response) {
  const calls: Array<{ url: string; init?: RequestInit }> = [];
  const f = async (url: string, init?: RequestInit) => {
    calls.push({ url, init });
    return respond(url);
  };
  return { f, calls };
}

describe("ApiClient", () => {
  test("every fetcher asks the proxy for the documented /akb/v1 path", async () => {
    const { f, calls } = fakeFetch(() => Response.json({}));
    const api = new ApiClient({ fetch: f });
    await api.bundles();
    await api.bundle("akb");
    await api.versions("akb");
    await api.report("akb", "sha256:abc");
    await api.graph("akb");
    await api.ontology("akb");
    await api.concept("akb", "akb-wasm");
    await api.search("wasm");
    expect(calls.map((c) => c.url)).toEqual([
      "/api/bundles",
      "/api/bundles/akb",
      "/api/bundles/akb/versions",
      "/api/bundles/akb/reports/sha256%3Aabc",
      "/api/bundles/akb/graph",
      "/api/bundles/akb/ontology",
      "/api/concepts/akb/akb-wasm",
      "/api/search?q=wasm",
    ]);
    expect(new Headers(calls[0]!.init?.headers).get("accept")).toBe("application/json");
  });

  test("path segments are encoded; concept ids keep their slashes", async () => {
    const { f, calls } = fakeFetch(() => Response.json({}));
    const api = new ApiClient({ fetch: f, base: "http://viewer" });
    await api.concept("a b", "dir/x?y#z");
    await api.bundle("../v2");
    await api.search("a&b=c", { namespace: "akb", limit: 5 });
    expect(calls.map((c) => c.url)).toEqual([
      "http://viewer/api/concepts/a%20b/dir/x%3Fy%23z",
      "http://viewer/api/bundles/..%2Fv2",
      "http://viewer/api/search?q=a%26b%3Dc&namespace=akb&limit=5",
    ]);
  });

  test("returns the parsed body", async () => {
    const { f } = fakeFetch(() => Response.json(bundlesFixture));
    const data = await new ApiClient({ fetch: f }).bundles();
    expect(data.count).toBe(2);
    expect(data.bundles[0]!.namespace).toBe("akb");
  });

  test("akb error envelopes become ApiError with kind and hint", async () => {
    const { f } = fakeFetch(() =>
      Response.json(
        { error: { kind: "validation", code: 404, reason: "x", message: "namespace `nope` is not held", hint: "list held namespaces" } },
        { status: 404 },
      ),
    );
    const err = await new ApiClient({ fetch: f }).bundle("nope").catch((e) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err.status).toBe(404);
    expect(err.kind).toBe("validation");
    expect(err.message).toBe("namespace `nope` is not held");
    expect(err.hint).toBe("list held namespaces");
  });

  test("registry error lists and non-JSON errors are reported too", async () => {
    const reg = fakeFetch(() => Response.json({ errors: [{ code: "DENIED", message: "denied" }] }, { status: 403 }));
    const e1 = await new ApiClient({ fetch: reg.f }).bundles().catch((e) => e);
    expect(e1.message).toBe("denied");
    const text = fakeFetch(() => new Response("bad gateway", { status: 502, statusText: "Bad Gateway" }));
    const e2 = await new ApiClient({ fetch: text.f }).bundles().catch((e) => e);
    expect(e2.message).toBe("502 Bad Gateway");
    expect(e2.kind).toBe("http");
  });

  test("responses are reused within the TTL; failures are not", async () => {
    let now = 0;
    let fail = true;
    const { f, calls } = fakeFetch(() => (fail ? new Response("x", { status: 500 }) : Response.json({ ok: true })));
    const api = new ApiClient({ fetch: f, ttlMs: 1000, now: () => now });
    await api.bundles().catch(() => undefined);
    fail = false;
    await api.bundles();
    await api.bundles();
    expect(calls).toHaveLength(2);
    now = 1500;
    await api.bundles();
    expect(calls).toHaveLength(3);
  });

  test("blobs come from /oci/<repository>/blobs/<digest>", async () => {
    const { f, calls } = fakeFetch(() => new Response(new Uint8Array([1, 2, 3])));
    const api = new ApiClient({ fetch: f });
    expect(api.blobUrl("kb/akb", "sha256:ab")).toBe("/oci/kb/akb/blobs/sha256%3Aab");
    expect(await api.blob("kb/akb", "sha256:ab")).toEqual(new Uint8Array([1, 2, 3]));
    expect(calls[0]!.url).toBe("/oci/kb/akb/blobs/sha256%3Aab");
  });
});
