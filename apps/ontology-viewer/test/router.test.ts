// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { describe, expect, test } from "bun:test";
import { href, parseHash, parseRef, refHref } from "../src/app/router.ts";

describe("parseHash", () => {
  test("every documented route", () => {
    expect(parseHash("")).toEqual({ view: "federation" });
    expect(parseHash("#/")).toEqual({ view: "federation" });
    expect(parseHash("#/b/akb")).toEqual({ view: "bundle", ns: "akb" });
    expect(parseHash("#/b/akb/versions")).toEqual({ view: "versions", ns: "akb" });
    expect(parseHash("#/b/akb/reports/sha256%3Aabc")).toEqual({ view: "report", ns: "akb", digest: "sha256:abc" });
    expect(parseHash("#/b/akb/graph")).toEqual({ view: "graph", ns: "akb" });
    expect(parseHash("#/b/akb/graph?focus=akb-okf&depth=2")).toEqual({ view: "graph", ns: "akb", focus: "akb-okf", depth: 2 });
    expect(parseHash("#/b/akb/ontology")).toEqual({ view: "ontology", ns: "akb" });
    expect(parseHash("#/c/akb/akb-wasm")).toEqual({ view: "concept", ns: "akb", id: "akb-wasm" });
    expect(parseHash("#/c/akb/components/akb-wasm")).toEqual({ view: "concept", ns: "akb", id: "components/akb-wasm" });
    expect(parseHash("#/search?q=wasm%20graph&ns=akb")).toEqual({ view: "search", q: "wasm graph", ns: "akb" });
    expect(parseHash("#/search")).toEqual({ view: "search", q: "" });
  });

  test("unknown and malformed routes are not-found", () => {
    expect(parseHash("#/nope").view).toBe("not-found");
    expect(parseHash("#/b/akb/unknown").view).toBe("not-found");
    expect(parseHash("#/c/akb").view).toBe("not-found");
    expect(parseHash("#/b/%E0%A4%A").view).toBe("not-found");
    expect(parseHash("#/b/akb/graph?depth=-1")).toEqual({ view: "graph", ns: "akb" });
  });

  test("href round-trips through parseHash", () => {
    const ns = "a b/c";
    expect(parseHash(href.bundle(ns))).toEqual({ view: "bundle", ns });
    expect(parseHash(href.report("akb", "sha256:ff"))).toEqual({ view: "report", ns: "akb", digest: "sha256:ff" });
    expect(parseHash(href.concept("akb", "dir/x y"))).toEqual({ view: "concept", ns: "akb", id: "dir/x y" });
    expect(parseHash(href.graph("akb", "x", 3))).toEqual({ view: "graph", ns: "akb", focus: "x", depth: 3 });
    expect(parseHash(href.search("a&b", "akb"))).toEqual({ view: "search", q: "a&b", ns: "akb" });
  });
});

describe("references", () => {
  test("ai-xf URIs, ns/id refs and bare ids", () => {
    expect(parseRef("ai-xf://ext/thing", "akb")).toEqual({ ns: "ext", id: "thing" });
    expect(parseRef("ext/thing", "akb")).toEqual({ ns: "ext", id: "thing" });
    expect(parseRef("akb-okf", "akb")).toEqual({ ns: "akb", id: "akb-okf" });
    expect(refHref("ai-xf://ext/thing", "akb")).toBe("#/c/ext/thing");
  });

  test("URLs and junk are not references", () => {
    expect(parseRef("https://example.com/x", "akb")).toBeUndefined();
    expect(parseRef("javascript:alert(1)", "akb")).toBeUndefined();
    expect(parseRef("ai-xf://", "akb")).toBeUndefined();
    expect(parseRef("/abs", "akb")).toBeUndefined();
    expect(parseRef("two words", "akb")).toBeUndefined();
    expect(parseRef("", "akb")).toBeUndefined();
  });
});
