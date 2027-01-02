// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/**
 * Server-side client of the akb-server registry. It follows the registry's Bearer challenge
 * (Docker token flow): a request is sent with the token last issued for its kind of path; on
 * `401` with `WWW-Authenticate: Bearer realm=…,service=…,scope=…` the configured credential
 * (`AKB_REGISTRY_TOKEN`) is exchanged at `realm` for a token, and the request is retried once.
 * The credential and issued tokens never leave this module.
 */

export interface BearerChallenge {
  realm: string;
  service?: string;
  scope?: string;
  error?: string;
}

/** Parse `WWW-Authenticate: Bearer k="v",…`; `undefined` for other schemes. */
export function parseBearerChallenge(header: string | null): BearerChallenge | undefined {
  if (!header) return undefined;
  const m = /^\s*Bearer\s+(.*)$/i.exec(header);
  if (!m) return undefined;
  const params: Record<string, string> = {};
  const re = /([A-Za-z][A-Za-z0-9_-]*)\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^\s,]*))/g;
  for (const p of m[1]!.matchAll(re)) {
    params[p[1]!.toLowerCase()] = (p[2] ?? p[3] ?? "").replace(/\\(.)/g, "$1");
  }
  if (!params.realm) return undefined;
  return { realm: params.realm, service: params.service, scope: params.scope, error: params.error };
}

/** `Authorization` value for `AKB_REGISTRY_TOKEN`: `user:secret` is Basic, anything else Bearer. */
export function credentialHeader(token: string | undefined): string | undefined {
  if (!token) return undefined;
  return token.includes(":") ? `Basic ${Buffer.from(token).toString("base64")}` : `Bearer ${token}`;
}

export interface RegistryClientOptions {
  baseUrl: string;
  token?: string;
  fetch?: typeof fetch;
  now?: () => number;
  /** Per-request timeout. */
  timeoutMs?: number;
}

export class RegistryError extends Error {
  constructor(
    message: string,
    readonly status = 502,
  ) {
    super(message);
  }
}

interface IssuedToken {
  token: string;
  expires: number;
}

export class RegistryClient {
  readonly baseUrl: URL;
  private credential?: string;
  private fetchImpl: typeof fetch;
  private now: () => number;
  private timeoutMs: number;
  /** Issued tokens by `realm service scope`. */
  private tokens = new Map<string, IssuedToken>();
  /** The challenge last seen for a kind of path (`api`, `repo:<name>`). */
  private challenges = new Map<string, BearerChallenge>();

  constructor(opts: RegistryClientOptions) {
    this.baseUrl = new URL(opts.baseUrl.endsWith("/") ? opts.baseUrl : `${opts.baseUrl}/`);
    this.credential = credentialHeader(opts.token);
    this.fetchImpl = opts.fetch ?? fetch;
    this.now = opts.now ?? Date.now;
    this.timeoutMs = opts.timeoutMs ?? 30_000;
  }

  /** The absolute URL of a registry path such as `/akb/v1/bundles`. */
  url(pathAndQuery: string): URL {
    return new URL(pathAndQuery.replace(/^\/+/, ""), this.baseUrl);
  }

  /**
   * GET (or HEAD) `pathAndQuery` on the registry. `kind` groups paths that share a challenge
   * scope, so a token issued for one is tried first for the next.
   */
  async get(
    pathAndQuery: string,
    kind: string,
    headers: Record<string, string> = {},
    method: "GET" | "HEAD" = "GET",
  ): Promise<Response> {
    const url = this.url(pathAndQuery);
    const known = this.challenges.get(kind);
    const cached = known ? this.cachedToken(known) : undefined;
    let res = await this.send(url, method, headers, cached ? `Bearer ${cached}` : undefined);
    if (res.status !== 401) return res;
    const challenge = parseBearerChallenge(res.headers.get("www-authenticate"));
    if (!challenge) return res;
    await res.body?.cancel();
    this.challenges.set(kind, challenge);
    const token = await this.exchange(challenge, challenge.error === "insufficient_scope" || !!cached);
    res = await this.send(url, method, headers, `Bearer ${token}`);
    return res;
  }

  private async send(
    url: URL,
    method: string,
    headers: Record<string, string>,
    authorization: string | undefined,
  ): Promise<Response> {
    const h = new Headers(headers);
    if (authorization) h.set("authorization", authorization);
    let res = await this.fetchImpl(url, {
      method,
      headers: h,
      redirect: "manual",
      signal: AbortSignal.timeout(this.timeoutMs),
    });
    // A blob store may redirect to a presigned URL: follow once, without our credentials.
    if (res.status >= 300 && res.status < 400 && res.headers.get("location")) {
      const next = new URL(res.headers.get("location")!, url);
      await res.body?.cancel();
      if (next.protocol !== "http:" && next.protocol !== "https:") {
        throw new RegistryError(`registry redirected to an unsupported URL scheme ${next.protocol}`);
      }
      h.delete("authorization");
      res = await this.fetchImpl(next, {
        method,
        headers: h,
        redirect: "manual",
        signal: AbortSignal.timeout(this.timeoutMs),
      });
    }
    return res;
  }

  private key(c: BearerChallenge): string {
    return `${c.realm} ${c.service ?? ""} ${c.scope ?? ""}`;
  }

  private cachedToken(c: BearerChallenge): string | undefined {
    const t = this.tokens.get(this.key(c));
    if (!t) return undefined;
    if (t.expires <= this.now()) {
      this.tokens.delete(this.key(c));
      return undefined;
    }
    return t.token;
  }

  /** Exchange the configured credential at the challenge's realm for a token. */
  private async exchange(c: BearerChallenge, fresh: boolean): Promise<string> {
    if (!fresh) {
      const t = this.cachedToken(c);
      if (t) return t;
    }
    let realm: URL;
    try {
      realm = new URL(c.realm);
    } catch {
      throw new RegistryError(`registry token realm ${JSON.stringify(c.realm)} is not a URL`);
    }
    if (realm.protocol !== "http:" && realm.protocol !== "https:") {
      throw new RegistryError(`registry token realm uses an unsupported scheme ${realm.protocol}`);
    }
    if (c.service) realm.searchParams.set("service", c.service);
    for (const s of (c.scope ?? "").split(/\s+/).filter(Boolean)) {
      realm.searchParams.append("scope", s);
    }
    const headers = new Headers({ accept: "application/json" });
    if (this.credential) headers.set("authorization", this.credential);
    const res = await this.fetchImpl(realm, {
      method: "GET",
      headers,
      redirect: "manual",
      signal: AbortSignal.timeout(this.timeoutMs),
    });
    if (!res.ok) {
      await res.body?.cancel();
      throw new RegistryError(
        this.credential
          ? `the registry refused AKB_REGISTRY_TOKEN (token endpoint answered ${res.status})`
          : "the registry requires credentials; set AKB_REGISTRY_TOKEN",
      );
    }
    const body = (await res.json().catch(() => ({}))) as {
      token?: unknown;
      access_token?: unknown;
      expires_in?: unknown;
    };
    const token = typeof body.token === "string" ? body.token : body.access_token;
    if (typeof token !== "string" || !token) {
      throw new RegistryError("the registry token endpoint returned no token");
    }
    const lifetime = typeof body.expires_in === "number" && body.expires_in > 0 ? body.expires_in : 60;
    // Renew a little early so a token never expires in flight.
    this.tokens.set(this.key(c), { token, expires: this.now() + Math.max(lifetime - 10, 1) * 1000 });
    return token;
  }
}
