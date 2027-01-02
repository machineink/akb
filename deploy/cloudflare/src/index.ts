// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// Cloudflare Worker in front of akb-server running in a Cloudflare Container.
//
// Every request goes to one named Durable Object (`AkbRegistry`, instance "registry"), which
// owns one container. Registry state lives in R2, so the container is disposable: it sleeps
// after AKB_CONTAINER_SLEEP_AFTER_MINUTES without requests and starts again (reloading the
// federation index from R2) on the next one.
//
// Why one instance: akb-server's tag updates, upload sessions and garbage collection assume a
// single writer, and its in-memory federation index only sees pushes it handled itself. Several
// instances over one bucket would race on tags and serve stale federation views. To scale reads
// later, add a pool of read-only instances (AKB_SERVER_READ_ONLY=true, routed by method) that
// reload their index periodically, keeping writes on this one instance.
//
// This uses the Durable Object Container API (ctx.container) directly; the @cloudflare/containers
// `Container` class is deprecated.

import { DurableObject } from "cloudflare:workers";

/** Port akb-server listens on inside the container (AKB_SERVER_LISTEN). */
const CONTAINER_PORT = 8080;
/** Name of the single Durable Object (and container) that serves the registry. */
const REGISTRY_INSTANCE = "registry";
/** Upper bound for a cold start: boot plus the federation index reload from R2. */
const READY_TIMEOUT_MS = 120_000;
/** Grace period for akb-server to finish in-flight requests before an image upgrade. */
const DRAIN_TIMEOUT_MS = 30_000;
const SIGTERM = 15;
const NAMED_INSTANCE_TYPES = ["lite", "basic", "standard-1", "standard-2", "standard-3", "standard-4"] as const;
type NamedInstanceType = (typeof NAMED_INSTANCE_TYPES)[number];

/**
 * Optional bindings that `wrangler types` cannot see: secrets set with `wrangler secret put`
 * (it only types `secrets.required`) and a var that wrangler.jsonc leaves out by default.
 */
interface OptionalBindings {
  AKB_SERVER_TOKENS?: string;
  AKB_SERVER_TOKENS_JSON?: string;
  OTEL_EXPORTER_OTLP_HEADERS?: string;
  AKB_SERVER_METRICS_TOKEN?: string;
  AKB_SERVER_READ_ONLY?: string;
}
type AkbEnv = Env & OptionalBindings;

/** The container environment: every non-empty string binding named AKB_SERVER_*, OTEL_* or RUST_LOG. */
function containerEnv(env: Record<string, unknown>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [name, value] of Object.entries(env)) {
    const forwarded = name.startsWith("AKB_SERVER_") || name.startsWith("OTEL_") || name === "RUST_LOG";
    if (forwarded && typeof value === "string" && value !== "") out[name] = value;
  }
  out.AKB_SERVER_LISTEN = `0.0.0.0:${CONTAINER_PORT}`;
  return out;
}

function instanceType(env: AkbEnv): NamedInstanceType {
  const configured = env.AKB_CONTAINER_INSTANCE_TYPE as string;
  return (NAMED_INSTANCE_TYPES as readonly string[]).includes(configured)
    ? (configured as NamedInstanceType)
    : "standard-1";
}

function sleepAfterMs(env: AkbEnv): number {
  const minutes = Number(env.AKB_CONTAINER_SLEEP_AFTER_MINUTES);
  const clamped = Number.isFinite(minutes) ? Math.min(Math.max(minutes, 1), 360) : 15;
  return clamped * 60_000;
}

/** Refuse to start an Internet-facing registry that accepts anonymous pushes, unless opted in. */
function configurationError(env: AkbEnv): string | undefined {
  const readOnly = ["true", "1", "yes"].includes((env.AKB_SERVER_READ_ONLY ?? "").toLowerCase());
  const hasTokens = Boolean(env.AKB_SERVER_TOKENS || env.AKB_SERVER_TOKENS_JSON);
  // String(): `wrangler types` types vars as their configured literal ("false").
  if (!hasTokens && !readOnly && String(env.AKB_ALLOW_ANONYMOUS_PUSH) !== "true") {
    return "akb-registry: no push tokens configured; set the AKB_SERVER_TOKENS or AKB_SERVER_TOKENS_JSON secret (or AKB_ALLOW_ANONYMOUS_PUSH=true)";
  }
  return undefined;
}

function unavailable(message: string): Response {
  return Response.json(
    { errors: [{ code: "UNAVAILABLE", message }] },
    { status: 503, headers: { "Retry-After": "5" } },
  );
}

export class AkbRegistry extends DurableObject<AkbEnv> {
  /** Shared by concurrent requests while the container starts. */
  private starting: Promise<void> | undefined;
  /** Set once /readyz answered for the running container; reset when it stops. */
  private ready = false;

  constructor(ctx: DurableObjectState, env: AkbEnv) {
    super(ctx, env);
    // A Durable Object restarted by a deploy starts without an inactivity timeout.
    const container = ctx.container;
    if (container?.running) {
      void ctx.blockConcurrencyWhile(() => container.setInactivityTimeout(sleepAfterMs(env)));
    }
  }

  override async fetch(request: Request): Promise<Response> {
    const container = this.ctx.container;
    if (!container) return unavailable("akb-registry: no container is configured for this Durable Object");
    if (!container.running) this.ready = false;
    if (!this.ready) {
      this.starting ??= this.startAndWaitUntilReady().finally(() => {
        this.starting = undefined;
      });
      try {
        await this.starting;
      } catch (error) {
        console.error("akb-server did not become ready", error);
        return unavailable(error instanceof Error ? error.message : String(error));
      }
    }
    // Keep the Host header (federation refs fall back to it) and the streaming body; only the
    // scheme changes, because the container speaks plain HTTP behind Cloudflare's TLS.
    const url = new URL(request.url);
    url.protocol = "http:";
    url.port = "";
    return container.getTcpPort(CONTAINER_PORT).fetch(new Request(url, request));
  }

  private async startAndWaitUntilReady(): Promise<void> {
    const container = this.ctx.container!;
    const image = container.images.akb_server;
    if (!image) throw new Error("akb-registry: wrangler.jsonc does not define the akb_server image");

    // A deploy restarts this Durable Object but not its container: replace a container that runs
    // an older image, letting akb-server drain on SIGTERM first.
    const info = await container.inspect();
    if (info && info.image !== "" && info.image !== image) {
      console.log("akb-server image changed; draining the old container", { from: info.image, to: image });
      await this.stopGracefully();
    }

    if (!container.running) {
      const problem = configurationError(this.env);
      if (problem) throw new Error(problem);
      container.start({
        image,
        instance: instanceType(this.env),
        // akb-server reaches R2 (and an OTLP collector) over the Internet.
        enableInternet: true,
        env: containerEnv(this.env as unknown as Record<string, unknown>),
      });
    }
    await container.setInactivityTimeout(sleepAfterMs(this.env));

    // start() returns before the process listens; /readyz turns 200 once the federation index is
    // loaded from storage, so the first request after a cold start sees every held bundle.
    const port = container.getTcpPort(CONTAINER_PORT);
    const deadline = Date.now() + READY_TIMEOUT_MS;
    let lastError: unknown;
    while (Date.now() < deadline) {
      if (!container.running) throw new Error("akb-server exited during startup; check the container logs");
      try {
        const response = await port.fetch("http://container/readyz", { signal: AbortSignal.timeout(2_000) });
        await response.body?.cancel();
        if (response.ok) {
          this.ready = true;
          return;
        }
        lastError = new Error(`/readyz returned ${response.status}`);
      } catch (error) {
        lastError = error;
      }
      await scheduler.wait(250);
    }
    throw new Error(`akb-server was not ready within ${READY_TIMEOUT_MS / 1000}s`, { cause: lastError });
  }

  private async stopGracefully(): Promise<void> {
    const container = this.ctx.container!;
    container.signal(SIGTERM);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([
        container.monitor().catch((error: unknown) => console.error("akb-server stopped with an error", error)),
        new Promise<void>((resolve) => {
          timer = setTimeout(resolve, DRAIN_TIMEOUT_MS);
        }),
      ]);
    } finally {
      if (timer !== undefined) clearTimeout(timer);
    }
    if (container.running) await container.destroy();
    this.ready = false;
  }
}

export default {
  async fetch(request: Request, env: AkbEnv): Promise<Response> {
    const url = new URL(request.url);
    const headers = new Headers(request.headers);
    headers.set("X-Forwarded-Host", url.host);
    headers.set("X-Forwarded-Proto", url.protocol.replace(/:$/, ""));
    const clientIp = request.headers.get("CF-Connecting-IP");
    if (clientIp) {
      const prior = request.headers.get("X-Forwarded-For");
      headers.set("X-Forwarded-For", prior ? `${prior}, ${clientIp}` : clientIp);
    }
    // Pass the body through as a stream: blob uploads are never buffered in the Worker.
    const forwarded = new Request(request, { headers, redirect: "manual" });
    return env.AKB_REGISTRY.getByName(REGISTRY_INSTANCE).fetch(forwarded);
  },
} satisfies ExportedHandler<AkbEnv>;
