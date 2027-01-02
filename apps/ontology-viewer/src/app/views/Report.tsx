// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { api } from "../api.ts";
import { Await, BundleNav, Digest, LevelBadge, useAsync } from "../components.tsx";
import { href } from "../router.ts";
import type { ReportSection, ValidationReport } from "../types.ts";

const SECTIONS: Array<[keyof ValidationReport["sections"], string]> = [
  ["okf", "OKF"],
  ["aixf", "AI-XF"],
  ["linkml", "LinkML"],
  ["shacl", "SHACL"],
];

function severityClass(s: string): string {
  return s === "ERROR" ? "sev-error" : s === "WARN" ? "sev-warn" : "sev-info";
}

/**
 * The AI-XF id of a concept named by its OKF concept id (findings name concepts by path), from
 * the held bundle's concept list; the concept view resolves anything not found here.
 */
export type ConceptIdOf = (conceptId: string) => string | undefined;

function SectionView({ ns, title, section, idOf }: { ns: string; title: string; section: ReportSection; idOf: ConceptIdOf }) {
  const extra = [section.schema ? `schema ${section.schema}` : "", section.conforms === undefined ? "" : section.conforms ? "conforms" : "does not conform"]
    .filter(Boolean)
    .join(", ");
  return (
    <section>
      <h2>
        {title}{" "}
        <small>
          {section.errors} errors, {section.warnings} warnings, {section.infos} infos{extra ? `; ${extra}` : ""}
        </small>
      </h2>
      {section.findings.length === 0 ? (
        <p>No findings.</p>
      ) : (
        <table>
          <caption className="visually-hidden">{title} findings</caption>
          <thead>
            <tr>
              <th scope="col">Severity</th>
              <th scope="col">Rule</th>
              <th scope="col">Where</th>
              <th scope="col">Message</th>
            </tr>
          </thead>
          <tbody>
            {section.findings.map((f, i) => (
              <tr key={i}>
                <td className={severityClass(f.severity)}>{f.severity}</td>
                <td>
                  <code>{f.rule}</code>
                </td>
                <td>
                  <a href={href.concept(ns, idOf(f.concept_id) ?? f.concept_id)}>{f.path}</a>
                  {f.line ? `:${f.line}` : ""}
                </td>
                <td>
                  {f.message}
                  {f.suggestion ? <div className="hint">{f.suggestion}</div> : null}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

export function ReportPage({ ns, data, idOf = () => undefined }: { ns: string; data: ValidationReport; idOf?: ConceptIdOf }) {
  const s = data.summary;
  return (
    <section>
      <h1 tabIndex={-1}>Validation report of {data.bundle.name ?? data.bundle.namespace ?? ns}</h1>
      <BundleNav ns={ns} current="report" />
      <p className={s.valid ? "verdict ok" : "verdict fail"}>
        {s.valid ? "Valid" : "Not valid"}: {s.errors} errors, {s.warnings} warnings, {s.infos} infos.
      </p>
      <dl className="meta">
        <dt>Bundle manifest</dt>
        <dd>
          <Digest value={data.bundle.digest} />
        </dd>
        <dt>Produced by</dt>
        <dd>
          {data.tool.name} {data.tool.version}
        </dd>
        <dt>Evaluated at</dt>
        <dd>
          <time dateTime={data.evaluated_at}>{data.evaluated_at}</time>
          {data.generated_at ? ` (bundle generated ${data.generated_at})` : ""}
        </dd>
        <dt>OKF version</dt>
        <dd>
          {data.okf_version ?? "undeclared"}
          {data.spec_version ? ` (rules of ${data.spec_version})` : ""}
        </dd>
        <dt>AI-XF level</dt>
        <dd>
          <LevelBadge level={data.aixf_level} />
        </dd>
      </dl>
      {data.unmet.length ? (
        <section>
          <h2>Unmet AI-XF requirements</h2>
          <ul>
            {data.unmet.map((u, i) => (
              <li key={i}>
                Level {u.level}: {u.reason}
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {SECTIONS.map(([key, title]) => (
        <SectionView key={key} ns={ns} title={title} section={data.sections[key]} idOf={idOf} />
      ))}
    </section>
  );
}

export function ReportView({ ns, digest }: { ns: string; digest: string }) {
  const data = useAsync(async () => {
    const [report, bundle] = await Promise.all([api.report(ns, digest), api.bundle(ns).catch(() => undefined)]);
    const ids = new Map(bundle?.concepts.map((c) => [c.concept_id, c.id]) ?? []);
    return { report, idOf: (conceptId: string) => ids.get(conceptId) };
  }, [ns, digest]);
  return <Await value={data} what="the validation report">{(d) => <ReportPage ns={ns} data={d.report} idOf={d.idOf} />}</Await>;
}
