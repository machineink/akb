// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { useState } from "react";
import { api } from "../api.ts";
import {
  Await,
  BundleNav,
  CountsTable,
  Digest,
  Findings,
  LevelBadge,
  TrustBadge,
  formatBytes,
  useAsync,
} from "../components.tsx";
import { href } from "../router.ts";
import type { BundleDetail } from "../types.ts";

const REPORT_ARTIFACT = "application/vnd.akb.validation-report.v1+json";

function unmetList(u: BundleDetail["unmet"]): Array<{ level: number; reason: string }> {
  return (u ?? []).map((x) => (Array.isArray(x) ? { level: Number(x[0]), reason: String(x[1]) } : x));
}

export function BundlePage({ data }: { data: BundleDetail }) {
  const ns = data.namespace;
  const [filter, setFilter] = useState("");
  const f = filter.trim().toLowerCase();
  const concepts = data.concepts.filter(
    (c) => !f || c.title.toLowerCase().includes(f) || c.id.toLowerCase().includes(f) || c.type.toLowerCase().includes(f),
  );
  const unmet = unmetList(data.unmet);
  return (
    <section>
      <h1 tabIndex={-1}>{data.name ?? ns}</h1>
      <BundleNav ns={ns} current="bundle" />
      {data.description ? <p className="lead">{data.description}</p> : null}
      <dl className="meta">
        <dt>Namespace</dt>
        <dd>
          <code>{ns}</code>
        </dd>
        <dt>Reference</dt>
        <dd>
          <code>{data.ref}</code>
        </dd>
        <dt>Repository</dt>
        <dd>
          <code>{data.repository}</code>
          {data.tags?.length ? ` (tags: ${data.tags.join(", ")})` : null}
        </dd>
        <dt>Manifest digest</dt>
        <dd>
          <Digest value={data.digest} />
        </dd>
        <dt>Layer</dt>
        <dd>
          <Digest value={data.layer_digest} /> {formatBytes(data.size)}
        </dd>
        {data.pushed_at ? (
          <>
            <dt>Pushed</dt>
            <dd>
              <time dateTime={data.pushed_at}>{data.pushed_at}</time>
            </dd>
          </>
        ) : null}
        <dt>AI-XF level</dt>
        <dd>
          <LevelBadge level={data.level} />
        </dd>
        <dt>Findings</dt>
        <dd>{data.findings ? <Findings errors={data.findings.errors} warnings={data.findings.warnings} /> : "unknown"}</dd>
        <dt>Validation report</dt>
        <dd>
          {data.report ? (
            <>
              <a href={href.report(ns, data.digest)}>full report</a> by {data.report.producer ?? "unknown"}:{" "}
              <Findings errors={data.report.errors} warnings={data.report.warnings} />
            </>
          ) : (
            "none attached"
          )}
        </dd>
      </dl>

      {unmet.length ? (
        <section>
          <h2>Unmet AI-XF requirements</h2>
          <ul>
            {unmet.map((u, i) => (
              <li key={i}>
                Level {u.level}: {u.reason}
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      <section>
        <h2>Counts</h2>
        <div className="grid">
          <CountsTable caption="By type" label="Type" counts={data.describe?.by_type} />
          <CountsTable caption="By status" label="Status" counts={data.describe?.by_status} />
          <CountsTable caption="By trust" label="Trust tier" counts={data.describe?.by_trust} />
          <CountsTable caption="By tag" label="Tag" counts={data.describe?.by_tag} />
        </div>
      </section>

      <section>
        <h2>Concepts ({data.concepts.length})</h2>
        <p>
          <label>
            Filter{" "}
            <input type="search" value={filter} onChange={(e) => setFilter(e.currentTarget.value)} placeholder="title, id or type" />
          </label>
        </p>
        <table>
          <caption className="visually-hidden">Concepts of {ns}</caption>
          <thead>
            <tr>
              <th scope="col">Title</th>
              <th scope="col">Id</th>
              <th scope="col">Type</th>
              <th scope="col">Status</th>
              <th scope="col">Trust</th>
            </tr>
          </thead>
          <tbody>
            {concepts.map((c) => (
              <tr key={c.id}>
                <th scope="row">
                  <a href={href.concept(ns, c.id)}>{c.title}</a>
                </th>
                <td>
                  <code>{c.id}</code>
                </td>
                <td>{c.type}</td>
                <td>{c.status}</td>
                <td>
                  <TrustBadge tier={c.trust_tier} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>

      <section>
        <h2>Referrers</h2>
        {data.referrers?.length ? (
          <table>
            <caption className="visually-hidden">Referrers of the bundle manifest</caption>
            <thead>
              <tr>
                <th scope="col">Digest</th>
                <th scope="col">Artifact type</th>
                <th scope="col">Annotations</th>
              </tr>
            </thead>
            <tbody>
              {data.referrers.map((r) => (
                <tr key={r.digest}>
                  <td>
                    <Digest value={r.digest} />
                  </td>
                  <td>
                    {r.artifactType === REPORT_ARTIFACT ? (
                      <a href={href.report(ns, data.digest)}>validation report</a>
                    ) : (
                      <code>{r.artifactType ?? ""}</code>
                    )}
                  </td>
                  <td>
                    <dl className="annotations">
                      {Object.entries(r.annotations ?? {}).map(([k, v]) => (
                        <div key={k}>
                          <dt>{k}</dt>
                          <dd>{v}</dd>
                        </div>
                      ))}
                    </dl>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <p>No referrers.</p>
        )}
      </section>
    </section>
  );
}

export function BundleView({ ns }: { ns: string }) {
  const data = useAsync(() => api.bundle(ns), [ns]);
  return <Await value={data} what={`bundle ${ns}`}>{(d) => <BundlePage data={d} />}</Await>;
}
