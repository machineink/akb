// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { api } from "../api.ts";
import { Await, Digest, Findings, LevelBadge, useAsync } from "../components.tsx";
import { href } from "../router.ts";
import type { BundlesResponse } from "../types.ts";

export function FederationPage({ data }: { data: BundlesResponse }) {
  const bundles = [...data.bundles].sort((a, b) => a.namespace.localeCompare(b.namespace));
  return (
    <section>
      <h1 tabIndex={-1}>{data.federation ? `Federation ${data.federation}` : "Federation"}</h1>
      <p>
        {data.count} {data.count === 1 ? "bundle" : "bundles"} held.
        {data.order?.length ? ` Resolution order: ${data.order.join(" → ")}.` : null}
      </p>
      <table>
        <caption>Held bundles</caption>
        <thead>
          <tr>
            <th scope="col">Namespace</th>
            <th scope="col">Name</th>
            <th scope="col">Tags</th>
            <th scope="col">Digest</th>
            <th scope="col">AI-XF level</th>
            <th scope="col" className="num">
              Concepts
            </th>
            <th scope="col">Findings</th>
            <th scope="col">Report</th>
          </tr>
        </thead>
        <tbody>
          {bundles.length === 0 ? (
            <tr>
              <td colSpan={8}>The registry holds no AI-XF bundles yet.</td>
            </tr>
          ) : (
            bundles.map((b) => (
              <tr key={b.namespace}>
                <th scope="row">
                  <a href={href.bundle(b.namespace)}>{b.namespace}</a>
                </th>
                <td>
                  {b.name ?? ""}
                  {b.description ? <div className="muted">{b.description}</div> : null}
                </td>
                <td>{(b.tags?.length ? b.tags : b.tag ? [b.tag] : []).join(", ")}</td>
                <td>
                  <Digest value={b.digest} />
                </td>
                <td>
                  <LevelBadge level={b.level} />
                </td>
                <td className="num">{b.counts?.concepts ?? ""}</td>
                <td>{b.findings ? <Findings errors={b.findings.errors} warnings={b.findings.warnings} /> : null}</td>
                <td>{b.report ? <a href={href.report(b.namespace, b.digest)}>report</a> : <span className="muted">none</span>}</td>
              </tr>
            ))
          )}
        </tbody>
      </table>
    </section>
  );
}

export function FederationView() {
  const data = useAsync(() => api.bundles(), []);
  return <Await value={data} what="the federation">{(d) => <FederationPage data={d} />}</Await>;
}
