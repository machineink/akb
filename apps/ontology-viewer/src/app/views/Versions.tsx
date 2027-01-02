// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { api } from "../api.ts";
import { Await, Badge, BundleNav, Digest, Findings, LevelBadge, useAsync } from "../components.tsx";
import { href } from "../router.ts";
import type { VersionsResponse } from "../types.ts";

export function VersionsPage({ data }: { data: VersionsResponse }) {
  const ns = data.namespace;
  return (
    <section>
      <h1 tabIndex={-1}>Versions of {ns}</h1>
      <BundleNav ns={ns} current="versions" />
      <p>
        Repository <code>{data.repository}</code>.
      </p>
      <table>
        <caption className="visually-hidden">Tags of {data.repository}</caption>
        <thead>
          <tr>
            <th scope="col">Tag</th>
            <th scope="col">Digest</th>
            <th scope="col">Created</th>
            <th scope="col">Pushed</th>
            <th scope="col">Held</th>
            <th scope="col">AI-XF level</th>
            <th scope="col">Validation report</th>
          </tr>
        </thead>
        <tbody>
          {data.versions.length === 0 ? (
            <tr>
              <td colSpan={7}>No tags.</td>
            </tr>
          ) : (
            data.versions.map((v) => (
              <tr key={`${v.tag}@${v.digest}`}>
                <th scope="row">
                  <code>{v.tag}</code>
                </th>
                <td>
                  <Digest value={v.digest} />
                </td>
                <td>{v.created ? <time dateTime={v.created}>{v.created}</time> : ""}</td>
                <td>{v.pushed_at ? <time dateTime={v.pushed_at}>{v.pushed_at}</time> : ""}</td>
                <td>{v.held ? <Badge kind="held">held</Badge> : <span className="muted">no</span>}</td>
                <td>{v.level === undefined ? "" : <LevelBadge level={v.level} />}</td>
                <td>
                  {v.report ? (
                    <>
                      <a href={href.report(ns, v.digest)}>report</a>: <Findings errors={v.report.errors} warnings={v.report.warnings} />
                      {v.report.aixf_level !== undefined && v.report.aixf_level !== null ? `, level ${v.report.aixf_level}` : null}
                      {v.report.producer ? ` (by ${v.report.producer})` : null}
                    </>
                  ) : (
                    <span className="muted">none</span>
                  )}
                </td>
              </tr>
            ))
          )}
        </tbody>
      </table>
    </section>
  );
}

export function VersionsView({ ns }: { ns: string }) {
  const data = useAsync(() => api.versions(ns), [ns]);
  return <Await value={data} what={`versions of ${ns}`}>{(d) => <VersionsPage data={d} />}</Await>;
}
