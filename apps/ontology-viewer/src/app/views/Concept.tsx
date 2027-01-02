// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import type { ReactNode } from "react";
import { ApiError, api } from "../api.ts";
import { Await, Badge, Digest, TrustBadge, useAsync } from "../components.tsx";
import { type LinkContext, Markdown, safeHref } from "../markdown.tsx";
import { href, refHref } from "../router.ts";
import type { BundleDetail, ConceptDetail } from "../types.ts";

/** A frontmatter value: scalars as text (references and URLs as links), lists and maps nested. */
function Value({ value, ctx }: { value: unknown; ctx: LinkContext }): ReactNode {
  if (value === null || value === undefined) return <span className="muted">null</span>;
  if (typeof value === "string") {
    if (value.startsWith("ai-xf://")) {
      const h = refHref(value, ctx.ns);
      return h ? <a href={h}>{value}</a> : value;
    }
    if (/^(https?|mailto):/i.test(value)) {
      const link = safeHref(value, ctx);
      return link ? (
        <a href={link.href} rel="noopener noreferrer nofollow" target="_blank">
          {value}
        </a>
      ) : (
        value
      );
    }
    return value;
  }
  if (typeof value !== "object") return String(value);
  if (Array.isArray(value)) {
    if (value.length === 0) return <span className="muted">[]</span>;
    return (
      <ul className="fm-list">
        {value.map((v, i) => (
          <li key={i}>
            <Value value={v} ctx={ctx} />
          </li>
        ))}
      </ul>
    );
  }
  const entries = Object.entries(value as Record<string, unknown>);
  return (
    <dl className="fm-map">
      {entries.map(([k, v]) => (
        <div key={k}>
          <dt>{k}</dt>
          <dd>
            <Value value={v} ctx={ctx} />
          </dd>
        </div>
      ))}
    </dl>
  );
}

/** Typed links of the frontmatter (`links: [{rel, to, …}]`), with their targets linked. */
function LinksValue({ value, ctx }: { value: unknown; ctx: LinkContext }): ReactNode {
  if (!Array.isArray(value)) return <Value value={value} ctx={ctx} />;
  return (
    <ul className="fm-list">
      {value.map((l, i) => {
        const link = l as { rel?: unknown; to?: unknown; target?: unknown };
        const to = typeof link.to === "string" ? link.to : typeof link.target === "string" ? link.target : undefined;
        const h = to ? refHref(to, ctx.ns) : undefined;
        if (typeof link.rel !== "string" || !to) {
          return (
            <li key={i}>
              <Value value={l} ctx={ctx} />
            </li>
          );
        }
        return (
          <li key={i}>
            <span className="rel">{link.rel}</span> → {h ? <a href={h}>{to}</a> : <code>{to}</code>}
          </li>
        );
      })}
    </ul>
  );
}

export function ConceptPage({ data, bundle }: { data: ConceptDetail; bundle?: BundleDetail }) {
  const ns = data.namespace;
  const byPath = new Map(bundle?.concepts.map((c) => [c.concept_id, c.id]) ?? []);
  const ctx: LinkContext = { ns, path: data.path, idForPath: (p) => byPath.get(p) };
  const successors = data.successors ?? [];
  const backlinks = data.backlinks ?? [];
  return (
    <article>
      <p className="breadcrumbs">
        <a href={href.bundle(ns)}>{ns}</a> / <code>{data.id}</code>
      </p>
      <h1 tabIndex={-1}>{data.title}</h1>
      {data.description ? <p className="lead">{data.description}</p> : null}
      <p className="badges">
        <Badge kind="type">{data.type}</Badge> <Badge kind={`status-${data.status}`}>{data.status}</Badge>{" "}
        <TrustBadge tier={data.trust.tier} /> <Badge kind={`freshness-${data.freshness}`}>{data.freshness}</Badge>
        {data.current ? null : (
          <>
            {" "}
            <Badge kind="not-current">not current</Badge>
          </>
        )}{" "}
        <a href={href.graph(ns, data.id, 1)}>Show in link graph</a>
      </p>
      {data.warnings?.map((w, i) => (
        <p key={i} className="warning" role="note">
          {w}
        </p>
      ))}
      {successors.length ? (
        <nav className="successors" aria-label="Successors">
          Superseded by{" "}
          {successors.map((s, i) => {
            const h = refHref(s, ns);
            return (
              <span key={s}>
                {i > 0 ? " → " : ""}
                {h ? <a href={h}>{s}</a> : <code>{s}</code>}
              </span>
            );
          })}
        </nav>
      ) : null}

      <section>
        <h2>Body</h2>
        <Markdown source={data.body} ctx={ctx} />
      </section>

      <section>
        <h2>Trust and freshness</h2>
        <dl className="meta">
          <dt>Trust tier</dt>
          <dd>
            <TrustBadge tier={data.trust.tier} />
            {data.trust.last_verified_at ? (
              <>
                {" "}
                last verified <time dateTime={data.trust.last_verified_at}>{data.trust.last_verified_at}</time>
              </>
            ) : null}
          </dd>
          <dt>Verifications</dt>
          <dd>
            {data.trust.current?.length ?? 0} current, {data.trust.superseded?.length ?? 0} superseded, {data.trust.ignored?.length ?? 0}{" "}
            ignored
          </dd>
          <dt>Freshness</dt>
          <dd>{data.freshness}</dd>
        </dl>
      </section>

      <section>
        <h2>Frontmatter</h2>
        <table className="frontmatter">
          <caption className="visually-hidden">Frontmatter of {data.id}</caption>
          <tbody>
            {Object.entries(data.frontmatter).map(([k, v]) => (
              <tr key={k}>
                <th scope="row">{k}</th>
                <td>{k === "links" ? <LinksValue value={v} ctx={ctx} /> : <Value value={v} ctx={ctx} />}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>

      <section>
        <h2>Backlinks ({backlinks.length})</h2>
        {backlinks.length ? (
          <table>
            <caption className="visually-hidden">Concepts that link to {data.id}</caption>
            <thead>
              <tr>
                <th scope="col">From</th>
                <th scope="col">Rel</th>
              </tr>
            </thead>
            <tbody>
              {backlinks.map((b, i) => {
                const h = refHref(b.ref, ns);
                return (
                  <tr key={i}>
                    <th scope="row">{h ? <a href={h}>{b.title || b.ref}</a> : b.title || b.ref}</th>
                    <td>
                      <span className="rel">{b.rel}</span>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        ) : (
          <p>Nothing links here.</p>
        )}
      </section>

      <section>
        <h2>Provenance</h2>
        <dl className="meta">
          <dt>Bundle</dt>
          <dd>
            <code>{data.provenance.ref}</code>
          </dd>
          <dt>Manifest digest</dt>
          <dd>
            <Digest value={data.provenance.digest} />
          </dd>
          <dt>Path</dt>
          <dd>
            <code>{data.path}</code>
          </dd>
        </dl>
      </section>
    </article>
  );
}

/**
 * Load a concept by AI-XF id. An OKF concept id (a path, as validation findings and relative
 * links name concepts) is looked up in the bundle's concept list when the id is not found.
 */
async function loadConcept(ns: string, id: string): Promise<{ concept: ConceptDetail; bundle?: BundleDetail }> {
  const bundleP = api.bundle(ns).catch(() => undefined);
  try {
    const concept = await api.concept(ns, id);
    return { concept, bundle: await bundleP };
  } catch (e) {
    const bundle = await bundleP;
    if (!(e instanceof ApiError && e.status === 404) || !bundle) throw e;
    const hit = bundle.concepts.find((c) => c.concept_id === id || c.path === id);
    if (!hit || hit.id === id) throw e;
    return { concept: await api.concept(ns, hit.id), bundle };
  }
}

export function ConceptView({ ns, id }: { ns: string; id: string }) {
  const data = useAsync(() => loadConcept(ns, id), [ns, id]);
  return <Await value={data} what={`${ns}/${id}`}>{(d) => <ConceptPage data={d.concept} bundle={d.bundle} />}</Await>;
}
