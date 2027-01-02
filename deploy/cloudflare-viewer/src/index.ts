// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// Cloudflare Worker in front of the akb ontology viewer running in a Cloudflare Container.
//
// Every request goes to one named Durable Object (`AkbViewer`, instance "viewer"), which owns one
// container running apps/ontology-viewer (`bun dist/server.js`). The viewer reads the akb-server
// registry at AKB_REGISTRY_URL over the Internet and adds AKB_REGISTRY_TOKEN server-side, so the
// container needs Internet access; the token never leaves the container.
//
// Why not a Service Binding to the akb-registry Worker: the registry is called by the viewer
// process inside the container, not by this Worker, and the registry's Bearer challenge names
// its public token realm. A binding would need the container's egress routed through an
// outbound handler and the realm rewritten, for no gain over HTTPS to the registry's URL.
//
// The viewer keeps no state (its caches are rebuilt on demand), so one instance that sleeps when
// idle is enough; several instances behind random names would also work.

import { DurableObject } from "cloudflare:workers";

/** Port the viewer listens on inside the container (PORT). */
const CONTAINER_PORT = 8080;
/** Name of the single Durable Object (and container) that serves the viewer. */
const VIEWER_INSTANCE = "viewer";
/** Upper bound for a cold start of the Bun server. */
const READY_TIMEOUT_MS = 60_000;
/** Grace period for in-flight requests before an image upgrade. */
const DRAIN_TIMEOUT_MS = 10_000;
const SIGTERM = 15;
const NAMED_INSTANCE_TYPES = ["lite", "basic", "standard-1", "standard-2", "standard-3", "standard-4"] as const;
type NamedInstanceType = (typeof NAMED_INSTANCE_TYPES)[number];

/** Optional secret that `wrangler types` cannot see (set with `wrangler secret put`). */
interface OptionalBindings {
  AKB_REGISTRY_TOKEN?: string;
}
type ViewerEnv = Env & OptionalBindings;

/** The registry URL, or `undefined` while it is unset or still the placeholder. */
function registryUrl(env: ViewerEnv): string | undefined {
  try {
    const url = new URL(String(env.AKB_REGISTRY_URL));
    return url.protocol === "https:" || url.protocol === "http:" ? url.href.replace(/\/$/, "") : undefined;
  } catch {
    return undefined;
  }
}

/** The container environment: the registry, its optional credential and the viewer settings. */
function containerEnv(env: ViewerEnv, registry: string): Record<string, string> {
  const out: Record<string, string> = {
    AKB_REGISTRY_URL: registry,
    PORT: String(CONTAINER_PORT),
    HOST: "0.0.0.0",
  };
  for (const [name, value] of Object.entries(env as unknown as Record<string, unknown>)) {
    if (name.startsWith("AKB_VIEWER_") && typeof value === "string" && value !== "") out[name] = value;
  }
  if (env.AKB_REGISTRY_TOKEN) out.AKB_REGISTRY_TOKEN = env.AKB_REGISTRY_TOKEN;
  return out;
}

function instanceType(env: ViewerEnv): NamedInstanceType {
  const configured = env.AKB_CONTAINER_INSTANCE_TYPE as string;
  return (NAMED_INSTANCE_TYPES as readonly string[]).includes(configured) ? (configured as NamedInstanceType) : "basic";
}

function sleepAfterMs(env: ViewerEnv): number {
  const minutes = Number(env.AKB_CONTAINER_SLEEP_AFTER_MINUTES);
  const clamped = Number.isFinite(minutes) ? Math.min(Math.max(minutes, 1), 360) : 15;
  return clamped * 60_000;
}

function unavailable(message: string): Response {
  return Response.json(
    { error: { kind: "unavailable", code: 503, message } },
    { status: 503, headers: { "Retry-After": "5" } },
  );
}

export class AkbViewer extends DurableObject<ViewerEnv> {
  /** Shared by concurrent requests while the container starts. */
  private starting: Promise<void> | undefined;
  /** Set once /healthz answered for the running container; reset when it stops. */
  private ready = false;

  constructor(ctx: DurableObjectState, env: ViewerEnv) {
    super(ctx, env);
    // A Durable Object restarted by a deploy starts without an inactivity timeout.
    const container = ctx.container;
    if (container?.running) {
      void ctx.blockConcurrencyWhile(() => container.setInactivityTimeout(sleepAfterMs(env)));
    }
  }

  override async fetch(request: Request): Promise<Response> {
    const container = this.ctx.container;
    if (!container) return unavailable("akb-ontology-viewer: no container is configured for this Durable Object");
    if (!container.running) this.ready = false;
    if (!this.ready) {
      this.starting ??= this.startAndWaitUntilReady().finally(() => {
        this.starting = undefined;
      });
      try {
        await this.starting;
      } catch (error) {
        console.error("the viewer did not become ready", error);
        return unavailable(error instanceof Error ? error.message : String(error));
      }
    }
    // The container speaks plain HTTP behind Cloudflare's TLS.
    const url = new URL(request.url);
    url.protocol = "http:";
    url.port = "";
    return container.getTcpPort(CONTAINER_PORT).fetch(new Request(url, request));
  }

  private async startAndWaitUntilReady(): Promise<void> {
    const container = this.ctx.container!;
    const image = container.images.viewer;
    if (!image) throw new Error("akb-ontology-viewer: wrangler.jsonc does not define the viewer image");

    // A deploy restarts this Durable Object but not its container: replace one on an older image.
    const info = await container.inspect();
    if (info && info.image !== "" && info.image !== image) {
      console.log("viewer image changed; draining the old container", { from: info.image, to: image });
      await this.stopGracefully();
    }

    if (!container.running) {
      const registry = registryUrl(this.env);
      if (!registry) {
        throw new Error("akb-ontology-viewer: set AKB_REGISTRY_URL to the registry's https:// URL (wrangler deploy --var AKB_REGISTRY_URL:…)");
      }
      container.start({
        image,
        instance: instanceType(this.env),
        // The viewer reads the registry over the Internet.
        enableInternet: true,
        env: containerEnv(this.env, registry),
      });
    }
    await container.setInactivityTimeout(sleepAfterMs(this.env));

    // Gate on /healthz (the server listens), not /readyz: a cold registry must not keep the
    // viewer from serving its pages, which report registry errors themselves.
    const port = container.getTcpPort(CONTAINER_PORT);
    const deadline = Date.now() + READY_TIMEOUT_MS;
    let lastError: unknown;
    while (Date.now() < deadline) {
      if (!container.running) throw new Error("the viewer exited during startup; check the container logs");
      try {
        const response = await port.fetch("http://container/healthz", { signal: AbortSignal.timeout(2_000) });
        await response.body?.cancel();
        if (response.ok) {
          this.ready = true;
          return;
        }
        lastError = new Error(`/healthz returned ${response.status}`);
      } catch (error) {
        lastError = error;
      }
      await scheduler.wait(250);
    }
    throw new Error(`the viewer was not ready within ${READY_TIMEOUT_MS / 1000}s`, { cause: lastError });
  }

  private async stopGracefully(): Promise<void> {
    const container = this.ctx.container!;
    container.signal(SIGTERM);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([
        container.monitor().catch((error: unknown) => console.error("the viewer stopped with an error", error)),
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
  async fetch(request: Request, env: ViewerEnv): Promise<Response> {
    // The viewer is read-only; refuse writes before waking the container.
    if (request.method !== "GET" && request.method !== "HEAD") {
      return Response.json(
        { error: { kind: "usage", code: 405, message: "the viewer is read-only: only GET and HEAD are allowed" } },
        { status: 405, headers: { Allow: "GET, HEAD" } },
      );
    }
    return env.AKB_VIEWER.getByName(VIEWER_INSTANCE).fetch(request);
  },
} satisfies ExportedHandler<ViewerEnv>;
