// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/**
 * End-to-end test of the viewer against a real akb-server (`bun run e2e`).
 *
 * Builds akb and akb-server (cargo) and the viewer (`dist/`), then for each variant starts
 * akb-server on a free port with temporary storage and `--attach-reports`, pushes `knowledge/`
 * (tags v1 and v2) and the AI-XF test bundles (`testdata/aixf-examples`, the federation's
 * `data-eng` and `household`), starts the production viewer against it and drives every view
 * in Chromium with Playwright:
 *
 * - `public`: an open registry;
 * - `private`: `akb-server --private --token`, the viewer with `AKB_REGISTRY_TOKEN`; the token
 *   must not appear in anything the browser receives.
 *
 * Needs the akb-wasm web build (`bun run wasm`) and Chromium (`bunx playwright install
 * chromium`). Pushes run with `AKB_NOW` pinned; assertions avoid values that depend on the
 * server's clock (`pushed_at`, freshness).
 *
 * Environment: `CARGO_PROFILE` (default `dev`), `KEEP=1` keeps the work directories,
 * `E2E_VARIANTS=public,private` selects variants, `HEADED=1` shows the browser.
 */
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer as createNetServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Subprocess } from "bun";
import { type Browser, type Page, chromium } from "playwright";
import { neighbourhood, viewGraph } from "../src/app/graph.ts";
import type { BundleDetail, BundleGraph, ConceptDetail, OntologyResponse, VersionsResponse } from "../src/app/types.ts";
import { CONTENT_SECURITY_POLICY } from "../src/server/security.ts";

const APP = resolve(import.meta.dir, "..");
const ROOT = resolve(APP, "..", "..");
const AKB_NOW = "2026-12-30T00:00:00Z";
const PROFILE = process.env.CARGO_PROFILE || "dev";
const BIN = join(ROOT, "target", PROFILE === "dev" ? "debug" : PROFILE);
const WASM_DIR = process.env.AKB_WASM_DIR || join(ROOT, "target", "wasm-pkg", "akb-wasm", "web");
const TIMEOUT = 20_000;

type Variant = "public" | "private";

const children: Subprocess[] = [];
/** Set when the browser fetched a bundle layer of kb/akb through the viewer's /oci proxy. */
let observedLayerFetch = false;
const workDirs: string[] = [];

function log(msg: string) {
  console.log(`e2e: ${msg}`);
}

async function run(cmd: string[], opts: { cwd?: string; env?: Record<string, string | undefined> } = {}): Promise<string> {
  const p = Bun.spawn(cmd, { cwd: opts.cwd ?? ROOT, env: { ...process.env, ...opts.env }, stdout: "pipe", stderr: "pipe" });
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`${cmd.join(" ")} exited with ${code}\n${err}${out}`);
  return out;
}

function freePort(): Promise<number> {
  return new Promise((ok, fail) => {
    const s = createNetServer();
    s.once("error", fail);
    s.listen(0, "127.0.0.1", () => {
      const port = (s.address() as { port: number }).port;
      s.close(() => ok(port));
    });
  });
}

async function waitReady(url: string, what: string, proc: Subprocess, logFile: string) {
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    if (proc.exitCode !== null) throw new Error(`${what} exited with ${proc.exitCode}; log ${logFile}:\n${await Bun.file(logFile).text()}`);
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(2000) });
      if (res.ok) return;
    } catch {
      // not listening yet
    }
    await Bun.sleep(200);
  }
  throw new Error(`${what} was not ready at ${url} within 60 s`);
}

function start(cmd: string[], env: Record<string, string>, logFile: string): Subprocess {
  const p = Bun.spawn(cmd, { cwd: ROOT, env: { ...process.env, ...env }, stdout: Bun.file(logFile), stderr: Bun.file(logFile) });
  children.push(p);
  return p;
}

async function stopAll() {
  for (const p of children.splice(0)) {
    p.kill();
    await p.exited;
  }
  for (const d of workDirs.splice(0)) {
    if (process.env.KEEP === "1") log(`work directory kept: ${d}`);
    else rmSync(d, { recursive: true, force: true });
  }
}

/** The knowledge bundle's counts, independent of the server (`akb describe`). */
async function describeKnowledge(): Promise<{ concepts: number; types: Record<string, number>; status: Record<string, number> }> {
  return JSON.parse(await run([join(BIN, "akb"), "describe", "knowledge", "--now", AKB_NOW]));
}

interface Stack {
  registry: string;
  viewer: string;
  token?: string;
}

async function startStack(variant: Variant): Promise<Stack> {
  const work = mkdtempSync(join(tmpdir(), `akb-viewer-e2e-${variant}-`));
  workDirs.push(work);
  const token = variant === "private" ? `e2e-${crypto.randomUUID().replaceAll("-", "")}` : undefined;
  const regPort = await freePort();
  const registry = `http://127.0.0.1:${regPort}`;
  const serverArgs = [join(BIN, "akb-server"), "--storage", join(work, "storage"), "--listen", `127.0.0.1:${regPort}`, "--public-url", registry, "--attach-reports"];
  if (token) serverArgs.push("--private", "--token", token);
  const serverLog = join(work, "akb-server.log");
  const server = start(serverArgs, { AKB_NOW }, serverLog);
  await waitReady(`${registry}/readyz`, "akb-server", server, serverLog);

  const pushEnv = { AKB_NOW, AKB_REGISTRY_TOKEN: token };
  const push = (dir: string, ref: string, ...extra: string[]) =>
    run([join(BIN, "akb"), "push", dir, ref, "--registry", registry, "--insecure", ...extra], { env: pushEnv });
  // Two versions of knowledge/ with distinct manifests; v2, pushed last, is the one held.
  await push("knowledge", "ai-xf://akb:v1", "--annotation", "org.opencontainers.image.version=1");
  await push("knowledge", "ai-xf://akb:v2", "--annotation", "org.opencontainers.image.version=2");
  await push("testdata/aixf-examples", "ai-xf://example-payments:v1");
  await push("testdata/aixf-federation/data-eng", "ai-xf://data-eng:v1");
  await push("testdata/aixf-federation/household", "ai-xf://household:v1");
  log(`${variant}: akb-server on ${registry} holds akb (v1, v2), example-payments, data-eng, household`);

  const viewerPort = await freePort();
  const viewer = `http://127.0.0.1:${viewerPort}`;
  const viewerLog = join(work, "viewer.log");
  const viewerEnv: Record<string, string> = {
    NODE_ENV: "production",
    PORT: String(viewerPort),
    HOST: "127.0.0.1",
    AKB_REGISTRY_URL: registry,
    AKB_VIEWER_CACHE_SECONDS: "0",
  };
  if (token) viewerEnv.AKB_REGISTRY_TOKEN = token;
  const proc = start(["bun", join(APP, "dist", "server.js")], viewerEnv, viewerLog);
  await waitReady(`${viewer}/readyz`, "viewer", proc, viewerLog);
  log(`${variant}: viewer on ${viewer}`);
  return { registry, viewer, token };
}

/** Everything the browser saw: response texts (to look for the token) and console errors. */
interface Observed {
  errors: string[];
  bodies: Array<{ url: string; text: string; headers: Record<string, string> }>;
  /** Bodies still being read. */
  pending: Array<Promise<void>>;
}

function observe(page: Page): Observed {
  const o: Observed = { errors: [], bodies: [], pending: [] };
  page.on("console", (m) => {
    if (m.type() === "error") o.errors.push(`console: ${m.text()}`);
  });
  page.on("pageerror", (e) => o.errors.push(`page error: ${e.message}`));
  page.on("requestfailed", (r) => o.errors.push(`request failed: ${r.url()} ${r.failure()?.errorText ?? ""}`));
  page.on("response", (r) => {
    if (r.status() >= 400) o.errors.push(`HTTP ${r.status()}: ${r.url()}`);
    o.pending.push(
      (async () => {
        try {
          const body = await r.body();
          o.bodies.push({ url: r.url(), text: Buffer.from(body).toString("latin1"), headers: await r.allHeaders() });
        } catch {
          // redirects and responses of closed pages have no body
        }
      })(),
    );
  });
  return o;
}

async function apiJson<T>(page: Page, base: string, path: string): Promise<T> {
  const res = await page.request.get(`${base}/api${path}`);
  assert.equal(res.status(), 200, `GET /api${path}`);
  return (await res.json()) as T;
}

/** Load the app at `hash` afresh (a hash change alone would keep the page's state). */
async function go(page: Page, base: string, hash: string) {
  await page.goto("about:blank");
  await page.goto(`${base}/${hash}`);
  await page.locator("main h1").first().waitFor({ timeout: TIMEOUT });
}

async function statusText(page: Page, re: RegExp): Promise<string> {
  const loc = page.locator("p[role=status]").filter({ hasText: re }).first();
  await loc.waitFor({ timeout: TIMEOUT });
  return (await loc.textContent()) ?? "";
}

function counts(status: string): { nodes: number; links: number } {
  const m = /(\d+) concepts, (\d+) links/.exec(status);
  assert.ok(m, `no counts in ${JSON.stringify(status)}`);
  return { nodes: Number(m[1]), links: Number(m[2]) };
}

/** Rows of the table with `caption` as `[header cell, other cells…]` texts. */
async function tableRows(page: Page, caption: string): Promise<string[][]> {
  const table = page.locator("table").filter({ has: page.locator("caption", { hasText: caption }) }).first();
  await table.waitFor({ timeout: TIMEOUT });
  return table.locator("tbody tr").evaluateAll((rows) =>
    rows.map((r) => [...r.querySelectorAll("th, td")].map((c) => (c.textContent ?? "").trim())),
  );
}

async function checkViews(page: Page, stack: Stack) {
  const base = stack.viewer;
  const known = await describeKnowledge();

  // Federation: every pushed bundle, with its level, concept count and report.
  await go(page, base, "#/");
  assert.equal(await page.locator("main h1").textContent(), "Federation akb");
  await page.getByText("4 bundles held.").waitFor({ timeout: TIMEOUT });
  const fed = await tableRows(page, "Held bundles");
  assert.deepEqual(fed.map((r) => r[0]), ["akb", "data-eng", "example-payments", "household"]);
  const akbRow = fed[0]!;
  assert.equal(akbRow[2], "v2");
  assert.equal(akbRow[4], "Level 3");
  assert.equal(akbRow[5], String(known.concepts));
  assert.equal(akbRow[7], "report");
  log("federation view ok");

  // Bundle: describe counts agree with `akb describe knowledge`.
  await page.locator("main a", { hasText: /^akb$/ }).click();
  await page.waitForURL(/#\/b\/akb$/);
  await page.locator("main h1", { hasText: "akb knowledge base" }).waitFor({ timeout: TIMEOUT });
  const byType = Object.fromEntries((await tableRows(page, "By type")).map((r) => [r[0], Number(r[1])]));
  assert.deepEqual(byType, known.types);
  const byStatus = Object.fromEntries((await tableRows(page, "By status")).map((r) => [r[0], Number(r[1])]));
  assert.deepEqual(byStatus, known.status);
  await page.getByRole("heading", { name: `Concepts (${known.concepts})` }).waitFor();
  await page.getByText("full report").waitFor();
  log(`bundle view ok (${Object.keys(byType).length} types, ${known.concepts} concepts)`);

  // Versions: v1 and v2 with distinct digests, only v2 held, each with a report.
  const versions = await apiJson<VersionsResponse>(page, base, "/bundles/akb/versions");
  await page.locator("nav.tabs a", { hasText: "Versions" }).click();
  await page.locator("main h1", { hasText: "Versions of akb" }).waitFor({ timeout: TIMEOUT });
  const vrows = await tableRows(page, "Tags of kb/akb");
  assert.deepEqual(vrows.map((r) => r[0]).sort(), ["v1", "v2"]);
  const v1 = versions.versions.find((v) => v.tag === "v1")!;
  const v2 = versions.versions.find((v) => v.tag === "v2")!;
  assert.notEqual(v1.digest, v2.digest);
  for (const r of vrows) {
    assert.equal(r[4], r[0] === "v2" ? "held" : "no", `held state of ${r[0]}`);
    assert.match(r[6]!, /^report: 0 errors, 0 warnings, level 3 \(by akb-server\)$/);
  }
  const created = vrows.map((r) => r[2]);
  assert.ok(created.every((c) => c === AKB_NOW), `created ${created}`);
  log("versions view ok");

  // Validation report of the older version, reached from the versions table.
  await page.locator("tr", { has: page.locator("th", { hasText: "v1" }) }).getByRole("link", { name: "report" }).click();
  await page.locator("main h1", { hasText: "Validation report of akb knowledge base" }).waitFor({ timeout: TIMEOUT });
  assert.ok(page.url().endsWith(`#/b/akb/reports/${encodeURIComponent(v1.digest)}`), page.url());
  await page.getByText("Valid: 0 errors, 0 warnings, 0 infos.").waitFor();
  for (const s of ["OKF", "AI-XF", "LinkML", "SHACL"]) await page.locator("h2", { hasText: new RegExp(`^${s} `) }).waitFor();
  // A report with findings links each finding to its concept (an OKF path, resolved by the app).
  const dataEng = await apiJson<BundleDetail>(page, base, "/bundles/data-eng");
  await go(page, base, `#/b/data-eng/reports/${encodeURIComponent(dataEng.digest)}`);
  await page.getByText("Valid: 0 errors, 1 warnings, 1 infos.").waitFor({ timeout: TIMEOUT });
  const finding = page.locator("tr", { hasText: "okf/links/broken" });
  await finding.waitFor();
  await finding.getByRole("link").click();
  await page.locator("main h1", { hasText: "Event replay is cheaper than a batch backfill" }).waitFor({ timeout: TIMEOUT });
  log("validation report view ok");

  // Concept: frontmatter, body, successor chain, backlinks.
  await go(page, base, "#/c/example-payments/payments-api");
  assert.equal(await page.locator("main h1").textContent(), "Payments API");
  const fm = Object.fromEntries((await tableRows(page, "Frontmatter of payments-api")).map((r) => [r[0], r[1]]));
  assert.equal(fm.type, "System");
  assert.equal(fm.status, "deprecated");
  assert.equal(fm.superseded_by, "./payment-service.md");
  assert.match(fm.links!, /merged-into → payment-service/);
  await page.locator("main section", { has: page.locator("h2", { hasText: "Body" }) }).getByText("Merged into").waitFor();
  const successors = page.getByRole("navigation", { name: "Successors" });
  assert.equal(
    (await successors.textContent())?.trim(),
    "Superseded by example-payments/payment-service → example-payments/payment-service-v2",
  );
  await page.getByText("Nothing links here.").waitFor();
  await successors.getByRole("link", { name: "example-payments/payment-service", exact: true }).click();
  await page.locator("main h1", { hasText: /^Payment Service$/ }).waitFor({ timeout: TIMEOUT });
  const paymentService = await apiJson<ConceptDetail>(page, base, "/concepts/example-payments/payment-service");
  await page.getByRole("heading", { name: `Backlinks (${paymentService.backlinks!.length})` }).waitFor();
  const backlinks = await tableRows(page, "Concepts that link to payment-service");
  assert.ok(backlinks.some((r) => r[0] === "Payments API" && r[1] === "merged-into"), JSON.stringify(backlinks));
  assert.equal((await page.getByRole("navigation", { name: "Successors" }).textContent())?.trim(), "Superseded by example-payments/payment-service-v2");
  log("concept view ok");

  // Link graph of the whole bundle: SVG nodes and edges match the server's graph.
  const graph = await apiJson<BundleGraph>(page, base, "/bundles/akb/graph");
  const whole = viewGraph(graph, {});
  await go(page, base, "#/b/akb/graph");
  const all = counts(await statusText(page, /concepts, \d+ links/));
  assert.deepEqual(all, { nodes: whole.nodes.length, links: whole.edges.length });
  assert.equal(await page.locator("svg.graph a.node-link").count(), whole.nodes.length);
  assert.equal(await page.locator("svg.graph line.edge").count(), whole.edges.length);
  // Relation filter: without part-of, its edges go.
  const partOf = graph.edges.filter((e) => e.rel === "part-of").length;
  assert.ok(partOf > 0);
  await page.locator("fieldset", { hasText: "Relation" }).getByLabel("part-of", { exact: true }).uncheck();
  const filtered = counts(await statusText(page, new RegExp(`, ${whole.edges.length - partOf} links`)));
  assert.equal(filtered.links, whole.edges.length - partOf);
  assert.equal(await page.locator("svg.graph line.edge").count(), whole.edges.length - partOf);
  // Filters stay while the focus changes (same page); with every edge shown again akb-wasm computes.
  await page.locator("fieldset", { hasText: "Relation" }).getByLabel("part-of", { exact: true }).check();
  await statusText(page, new RegExp(`, ${whole.edges.length} links`));
  log(`link graph ok (${all.nodes} nodes, ${all.links} links; ${partOf} part-of links filtered)`);

  // Neighbourhoods by akb-wasm (the bundle layer through /oci), equal to the TypeScript walk.
  for (const depth of [1, 2]) {
    if (depth === 1) await go(page, base, "#/b/akb/graph?focus=akb-server&depth=1");
    else {
      await page.getByLabel("Depth").selectOption("2");
      await page.waitForURL(/depth=2$/);
    }
    const s = await statusText(page, new RegExp(`at depth ${depth}, computed by akb-wasm`));
    // The app's TypeScript fallback gives the same neighbourhood.
    const expected = viewGraph(graph, {}, neighbourhood(graph, "akb-server", depth), "akb-server");
    assert.deepEqual(counts(s), { nodes: expected.nodes.length, links: expected.edges.length }, `depth ${depth}`);
  }
  assert.ok(observedLayerFetch, "the bundle layer was not fetched through /oci");
  log("link graph neighbourhoods by akb-wasm ok");

  // Clicking a node opens its concept.
  await go(page, base, "#/b/example-payments/graph?focus=payments-api&depth=1");
  await statusText(page, /computed by akb-wasm/);
  await page.locator('svg.graph a.node-link[data-node="payments-api"] circle').click();
  await page.waitForURL(/#\/c\/example-payments\/payments-api$/);
  await page.locator("main h1", { hasText: "Payments API" }).waitFor({ timeout: TIMEOUT });
  log("graph node navigation ok");

  // Ontology: coverage, mappings, OWL and SKOS trees, akb-wasm's type hierarchy.
  const ontology = await apiJson<OntologyResponse>(page, base, "/bundles/akb/ontology");
  await go(page, base, "#/b/akb/ontology");
  await page.locator(".coverage strong", { hasText: `${ontology.coverage!.coverage_pct}%` }).waitFor({ timeout: TIMEOUT });
  const mappings = await tableRows(page, "Concept type to class mappings");
  assert.deepEqual(
    mappings.map((r) => [r[0], r[1]]),
    ontology.mappings.map((m) => [m.type, m.curie]),
  );
  assert.ok(mappings.some((r) => r[0] === "Software Component" && r[1] === "schema:SoftwareSourceCode"));
  const owl = page.locator('ul.tree[aria-label="OWL class tree"]');
  await owl.locator("summary", { hasText: "schema:Thing" }).waitFor();
  await owl.getByText("schema:SoftwareSourceCode").first().waitFor({ state: "attached" });
  const skos = page.locator('ul.tree[aria-label="SKOS concept tree"]');
  await skos.locator("summary", { hasText: ontology.trees.skos[0]!.curie }).waitFor();
  const wasmTypes = await statusText(page, /^Computed by akb-wasm from the bundle layer/);
  assert.match(wasmTypes, new RegExp(`: ${Object.keys(known.types).length} types, \\d+ Turtle files read\\.`));
  const hierarchy = await tableRows(page, "Concept types and their classes, computed in the browser");
  assert.deepEqual(
    hierarchy.map((r) => [r[0], r[2]]),
    ontology.coverage!.types.map((t) => [t.type, t.mapped_class]),
  );
  log(`ontology view ok (${ontology.mappings.length} mappings, coverage ${ontology.coverage!.coverage_pct}%)`);

  // Search: a linked query, then the form with a namespace.
  await go(page, base, "#/search?q=registry");
  const found = resultCount(await statusText(page, /results? for “registry”/));
  assert.ok(found > 0);
  assert.equal(await page.locator("ol.results > li").count(), found);
  await page.getByLabel("Query").fill("wasm");
  await page.getByLabel("Namespace").selectOption("akb");
  await page.getByRole("button", { name: "Search" }).click();
  await page.waitForURL(/#\/search\?q=wasm&ns=akb$/);
  await statusText(page, /results? for “wasm” in akb\./);
  const refs = await page.locator("ol.results code").allTextContents();
  assert.ok(refs.length > 0 && refs.every((r) => r.startsWith("akb/")), refs.join(", "));
  await page.locator("ol.results h2 a").first().click();
  await page.waitForURL(/#\/c\/akb\//);
  await page.locator("main h2", { hasText: "Frontmatter" }).waitFor({ timeout: TIMEOUT });
  log(`search view ok (${found} results for registry, ${refs.length} for wasm in akb)`);
}

function resultCount(status: string): number {
  const m = /^(\d+) results?/.exec(status.trim());
  assert.ok(m, status);
  return Number(m[1]);
}


async function checkSecurity(page: Page, stack: Stack, seen: Observed) {
  const base = stack.viewer;
  await Promise.all(seen.pending);
  for (const path of ["/", "/api/bundles", "/healthz"]) {
    const res = await page.request.get(`${base}${path}`);
    assert.equal(res.status(), 200, path);
    const h = res.headers();
    assert.equal(h["content-security-policy"], CONTENT_SECURITY_POLICY, `CSP of ${path}`);
    assert.equal(h["x-content-type-options"], "nosniff");
    assert.equal(h["x-frame-options"], "DENY");
  }
  const ready = await page.request.get(`${base}/readyz`);
  assert.equal(await ready.text(), "ready\n");
  // The viewer is read-only and never proxies the registry's token endpoint.
  assert.equal((await page.request.post(`${base}/api/bundles`)).status(), 405);
  assert.equal((await page.request.get(`${base}/api/token`)).status(), 404);
  assert.equal(seen.bodies.filter((b) => b.url.includes("/akb-wasm/akb_wasm_bg.wasm")).length > 0, true, "akb-wasm was not loaded");

  if (stack.token) {
    // The registry refuses anonymous reads, the viewer reads with its token, the browser never sees it.
    const anonymous = await fetch(`${stack.registry}/akb/v1/bundles`);
    assert.equal(anonymous.status, 401, "the private registry answered without a token");
    const html = await page.request.get(`${base}/`);
    const everything = [
      ...seen.bodies.map((b) => ({ url: b.url, text: `${JSON.stringify(b.headers)}\n${b.text}` })),
      { url: `${base}/`, text: await html.text() },
      { url: "document", text: await page.content() },
    ];
    for (const b of everything) assert.ok(!b.text.includes(stack.token), `the registry token appears in ${b.url}`);
    assert.ok(!seen.bodies.some((b) => "www-authenticate" in b.headers), "a registry challenge reached the browser");
    log(`token absent from ${everything.length} browser-visible responses`);
  }
  assert.deepEqual(seen.errors, [], "console errors or failed requests");
  log("security headers, read-only proxy and console ok");
}

async function runVariant(browser: Browser, variant: Variant) {
  const stack = await startStack(variant);
  const context = await browser.newContext();
  const page = await context.newPage();
  page.setDefaultTimeout(TIMEOUT);
  const seen = observe(page);
  page.on("request", (r) => {
    if (/\/oci\/kb\/akb\/blobs\/sha512(:|%3A)/.test(r.url())) observedLayerFetch = true;
  });
  observedLayerFetch = false;
  try {
    await checkViews(page, stack);
    await checkSecurity(page, stack, seen);
  } finally {
    await context.close();
    await stopAll();
  }
  log(`${variant}: every view passed`);
}

async function main() {
  const variants = (process.env.E2E_VARIANTS || "public,private").split(",").map((v) => v.trim()) as Variant[];
  if (!existsSync(join(WASM_DIR, "akb_wasm.js"))) {
    throw new Error(`the akb-wasm web build is missing at ${WASM_DIR}; run \`bun run wasm\` first`);
  }
  log(`building akb and akb-server (${PROFILE})`);
  await run(["cargo", "build", "-q", "--profile", PROFILE, "-p", "akb", "-p", "akb-server"]);
  log("building the viewer (dist/)");
  await run(["bun", "run", "build"], { cwd: APP, env: { AKB_WASM_DIR: WASM_DIR } });
  const browser = await chromium.launch({ headless: process.env.HEADED !== "1" });
  try {
    for (const v of variants) await runVariant(browser, v);
  } finally {
    await browser.close();
    await stopAll();
  }
  log(`passed: ${variants.join(", ")}`);
}

process.on("SIGINT", () => void stopAll().then(() => process.exit(130)));
try {
  await main();
} catch (e) {
  console.error(e instanceof Error ? (e.stack ?? e.message) : e);
  await stopAll();
  process.exit(1);
}
