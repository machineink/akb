// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/** Building blocks shared by the views. */
import { type DependencyList, type ReactNode, useEffect, useState } from "react";
import { ApiError } from "./api.ts";
import { href } from "./router.ts";
import type { Counts } from "./types.ts";

export type Async<T> = { state: "loading" } | { state: "error"; error: Error } | { state: "ok"; data: T };

/** Run `load` when `deps` change; stale results are dropped. */
export function useAsync<T>(load: () => Promise<T>, deps: DependencyList): Async<T> {
  const [s, set] = useState<Async<T>>({ state: "loading" });
  useEffect(() => {
    let live = true;
    set({ state: "loading" });
    load().then(
      (data) => live && set({ state: "ok", data }),
      (error: unknown) => live && set({ state: "error", error: error instanceof Error ? error : new Error(String(error)) }),
    );
    return () => {
      live = false;
    };
  }, deps);
  return s;
}

export function Loading({ what }: { what: string }) {
  return (
    <p className="loading" role="status" aria-live="polite">
      Loading {what}…
    </p>
  );
}

export function ErrorView({ error }: { error: Error }) {
  const hint = error instanceof ApiError ? error.hint : undefined;
  const status = error instanceof ApiError ? `${error.status} ` : "";
  return (
    <div className="error" role="alert">
      <p>
        <strong>{status}</strong>
        {error.message}
      </p>
      {hint ? <p className="hint">{hint}</p> : null}
    </div>
  );
}

/** Show `render(data)` once loaded. */
export function Await<T>({ value, what, children }: { value: Async<T>; what: string; children: (data: T) => ReactNode }) {
  if (value.state === "loading") return <Loading what={what} />;
  if (value.state === "error") return <ErrorView error={value.error} />;
  return <>{children(value.data)}</>;
}

/** `[name, count]` pairs of a counts object or list, largest first. */
export function countEntries(c: Counts | undefined | null): Array<[string, number]> {
  if (!c) return [];
  let pairs: Array<[string, number]>;
  if (Array.isArray(c)) {
    pairs = c.map((x) =>
      Array.isArray(x) ? [String(x[0]), Number(x[1])] : [String(x.name ?? x.key ?? ""), Number(x.count)],
    );
  } else pairs = Object.entries(c).map(([k, v]) => [k, Number(v)]);
  return pairs.sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
}

export function CountsTable({ caption, counts, label }: { caption: string; counts: Counts | undefined | null; label: string }) {
  const rows = countEntries(counts);
  return (
    <table className="counts">
      <caption>{caption}</caption>
      <thead>
        <tr>
          <th scope="col">{label}</th>
          <th scope="col" className="num">
            Concepts
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.length === 0 ? (
          <tr>
            <td colSpan={2}>none</td>
          </tr>
        ) : (
          rows.map(([k, n]) => (
            <tr key={k}>
              <th scope="row">{k || "(none)"}</th>
              <td className="num">{n}</td>
            </tr>
          ))
        )}
      </tbody>
    </table>
  );
}

/** A digest shortened for display, in full on hover and for assistive technology. */
export function Digest({ value }: { value: string }) {
  const [alg, hex] = value.includes(":") ? value.split(":", 2) : ["", value];
  const short = hex ? `${alg ? `${alg}:` : ""}${hex.slice(0, 12)}` : value;
  return (
    <code className="digest" title={value} aria-label={value}>
      {short}
    </code>
  );
}

export function Badge({ kind, children }: { kind: string; children: ReactNode }) {
  return <span className={`badge badge-${kind.replace(/[^a-z0-9-]/gi, "")}`}>{children}</span>;
}

export function TrustBadge({ tier }: { tier: string }) {
  return <Badge kind={`trust-${tier}`}>{tier || "unknown"}</Badge>;
}

export function LevelBadge({ level }: { level: number | string | null | undefined }) {
  return level === null || level === undefined ? <Badge kind="level-none">no level</Badge> : <Badge kind="level">Level {level}</Badge>;
}

export function Findings({ errors, warnings }: { errors?: number | null; warnings?: number | null }) {
  return (
    <span className="findings">
      <span className={errors ? "sev-error" : undefined}>{errors ?? "?"} errors</span>,{" "}
      <span className={warnings ? "sev-warn" : undefined}>{warnings ?? "?"} warnings</span>
    </span>
  );
}

/** Navigation between the views of one bundle. */
export function BundleNav({ ns, current }: { ns: string; current: string }) {
  const items: Array<[string, string, string]> = [
    ["bundle", href.bundle(ns), "Overview"],
    ["versions", href.versions(ns), "Versions"],
    ["graph", href.graph(ns), "Link graph"],
    ["ontology", href.ontology(ns), "Ontology"],
  ];
  return (
    <nav className="tabs" aria-label={`Bundle ${ns}`}>
      <ul>
        {items.map(([key, link, label]) => (
          <li key={key}>
            <a href={link} aria-current={key === current ? "page" : undefined}>
              {label}
            </a>
          </li>
        ))}
      </ul>
    </nav>
  );
}

export function formatBytes(n: number | undefined): string {
  if (n === undefined) return "";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KiB`;
  return `${(n / 1024 / 1024).toFixed(1)} MiB`;
}
