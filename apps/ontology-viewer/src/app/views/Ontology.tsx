// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { api } from "../api.ts";
import { Await, Badge, BundleNav, ErrorView, useAsync } from "../components.tsx";
import { href } from "../router.ts";
import type { OntologyResponse, TreeNode } from "../types.ts";
import { type LayerRef, type TypeHierarchy, type WasmSkosNode, wasmTypeHierarchy } from "../wasm.ts";

/** A class tree as nested, collapsible lists (`<details>`: keyboard and screen-reader friendly). */
function Tree({ nodes, label }: { nodes: Array<TreeNode | WasmSkosNode>; label: string }) {
  if (nodes.length === 0) return <p>No {label} structure.</p>;
  return (
    <ul className="tree" aria-label={label}>
      {nodes.map((n, i) => (
        <TreeItem key={`${n.iri}#${i}`} node={n} depth={0} />
      ))}
    </ul>
  );
}

function TreeItem({ node, depth }: { node: TreeNode | WasmSkosNode; depth: number }) {
  const repeated = "repeated" in node && node.repeated;
  const label = (
    <>
      <code title={node.iri}>{node.curie || node.iri}</code>
      {node.label ? ` ${node.label}` : null}
      {repeated ? <span className="muted"> (repeated; children listed above)</span> : null}
    </>
  );
  if (!node.children.length) return <li className="leaf">{label}</li>;
  return (
    <li>
      <details open={depth < 1}>
        <summary>
          {label} <span className="muted">({node.children.length})</span>
        </summary>
        <ul>
          {node.children.map((c, i) => (
            <TreeItem key={`${c.iri}#${i}`} node={c} depth={depth + 1} />
          ))}
        </ul>
      </details>
    </li>
  );
}

/**
 * What akb-wasm reads from the bundle layer itself: each concept type with the class it maps to
 * and where that mapping comes from, the Turtle files read, and the `skos:broader` forest.
 */
export function TypeHierarchyPage({ data }: { data: TypeHierarchy }) {
  const read = data.sources.filter((s) => s.error === undefined);
  const failed = data.sources.filter((s) => s.error !== undefined);
  return (
    <>
      <p className="muted" role="status">
        Computed by akb-wasm from the bundle layer: {data.types.length} types, {read.length} Turtle files read
        {failed.length ? `, ${failed.length} unreadable` : ""}.
      </p>
      <table>
        <caption className="visually-hidden">Concept types and their classes, computed in the browser</caption>
        <thead>
          <tr>
            <th scope="col">Type</th>
            <th scope="col" className="num">
              Concepts
            </th>
            <th scope="col">Class</th>
            <th scope="col">Mapped by</th>
            <th scope="col">Per-concept overrides</th>
          </tr>
        </thead>
        <tbody>
          {data.types.map((t) => (
            <tr key={t.type}>
              <th scope="row">{t.type}</th>
              <td className="num">{t.count}</td>
              <td>{t.class ? <code title={t.classIri ?? undefined}>{t.class}</code> : <span className="muted">none</span>}</td>
              <td>{t.classSource ?? <span className="muted">none</span>}</td>
              <td>
                {t.overrides.length
                  ? t.overrides.map((o, i) => (
                      <span key={o.id}>
                        {i ? ", " : ""}
                        <code>{o.id}</code> → <code title={o.classIri ?? undefined}>{o.class}</code>
                      </span>
                    ))
                  : ""}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {data.sources.length ? (
        <details>
          <summary>Turtle files read ({data.sources.length})</summary>
          <ul>
            {data.sources.map((s) => (
              <li key={s.path}>
                <code>{s.path}</code>: {s.error === undefined ? `${s.triples ?? 0} triples` : <span className="sev-error">{s.error}</span>}
              </li>
            ))}
          </ul>
        </details>
      ) : null}
      {data.skos.length ? (
        <>
          <h3>skos:broader forest</h3>
          <Tree nodes={data.skos} label="SKOS broader forest, computed in the browser" />
          {data.truncated ? <p className="warning">The forest was cut at 20 000 nodes.</p> : null}
        </>
      ) : null}
    </>
  );
}

function TypeHierarchySection({ layer }: { layer?: LayerRef }) {
  const data = useAsync(() => (layer ? wasmTypeHierarchy(api, layer) : Promise.resolve(null)), [layer?.layer_digest]);
  return (
    <section aria-labelledby="type-hierarchy">
      <h2 id="type-hierarchy">Type hierarchy in the browser</h2>
      <Await value={data} what="the bundle with akb-wasm">
        {(d) => (d ? <TypeHierarchyPage data={d} /> : <p className="muted">akb-wasm is not available; the server's view above is complete.</p>)}
      </Await>
    </section>
  );
}

function CoverageSection({ ns, cov }: { ns: string; cov: NonNullable<OntologyResponse["coverage"]> }) {
  const pct = Math.max(0, Math.min(100, cov.coverage_pct));
  return (
    <section>
      <h2>Coverage</h2>
      <p className="coverage">
        <label htmlFor="coverage-meter">Types mapped to a known class</label>{" "}
        <meter id="coverage-meter" min={0} max={100} low={50} high={99} optimum={100} value={pct}>
          {pct.toFixed(0)}%
        </meter>{" "}
        <strong>{pct.toFixed(pct % 1 ? 1 : 0)}%</strong>, {cov.unmapped_count} unmapped
      </p>
      <table>
        <caption>Types</caption>
        <thead>
          <tr>
            <th scope="col">Type</th>
            <th scope="col" className="num">
              Concepts
            </th>
            <th scope="col">Mapped class</th>
            <th scope="col">Status</th>
          </tr>
        </thead>
        <tbody>
          {cov.types.map((t) => (
            <tr key={t.type}>
              <th scope="row">{t.type}</th>
              <td className="num">{t.count}</td>
              <td>{t.mapped_class ? <code title={t.class_iri}>{t.mapped_class}</code> : <span className="muted">none</span>}</td>
              <td>
                <Badge kind={`mapping-${t.status}`}>{t.status}</Badge>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {cov.overrides.length ? (
        <table>
          <caption>Per-concept overrides (x-okf-class)</caption>
          <thead>
            <tr>
              <th scope="col">Concept</th>
              <th scope="col">Class</th>
              <th scope="col">Status</th>
            </tr>
          </thead>
          <tbody>
            {cov.overrides.map((o) => (
              <tr key={o.concept_id}>
                <th scope="row">
                  <a href={href.concept(ns, o.concept_id)}>{o.path}</a>
                </th>
                <td>
                  <code title={o.class_iri}>{o.class}</code>
                </td>
                <td>
                  <Badge kind={`mapping-${o.status}`}>{o.status}</Badge>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : null}
    </section>
  );
}

export function OntologyPage({ data, layer }: { data: OntologyResponse; layer?: LayerRef }) {
  const ns = data.namespace;
  return (
    <section>
      <h1 tabIndex={-1}>Ontology of {ns}</h1>
      <BundleNav ns={ns} current="ontology" />
      {data.error ? <ErrorView error={new Error(`The bundle's ontology registry is unreadable: ${data.error}`)} /> : null}

      {data.coverage ? <CoverageSection ns={ns} cov={data.coverage} /> : null}

      <section>
        <h2>Registered ontologies</h2>
        <table>
          <caption className="visually-hidden">Registered ontologies</caption>
          <thead>
            <tr>
              <th scope="col">Prefix</th>
              <th scope="col">Title</th>
              <th scope="col">Version</th>
              <th scope="col" className="num">
                Classes
              </th>
              <th scope="col" className="num">
                Properties
              </th>
            </tr>
          </thead>
          <tbody>
            {data.ontologies.length === 0 ? (
              <tr>
                <td colSpan={5}>None.</td>
              </tr>
            ) : (
              data.ontologies.map((o) => (
                <tr key={o.prefix}>
                  <th scope="row">
                    <code title={o.iri}>{o.prefix}</code>
                  </th>
                  <td>
                    {o.title ?? ""}
                    {o.error ? <div className="sev-error">{o.error}</div> : null}
                  </td>
                  <td>{o.version ?? ""}</td>
                  <td className="num">{o.classes}</td>
                  <td className="num">{o.properties}</td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </section>

      <section>
        <h2>Type mappings</h2>
        <table>
          <caption className="visually-hidden">Concept type to class mappings</caption>
          <thead>
            <tr>
              <th scope="col">Type</th>
              <th scope="col">Class</th>
              <th scope="col">Label</th>
              <th scope="col" className="num">
                Concepts
              </th>
            </tr>
          </thead>
          <tbody>
            {data.mappings.length === 0 ? (
              <tr>
                <td colSpan={4}>None.</td>
              </tr>
            ) : (
              data.mappings.map((m) => (
                <tr key={m.type}>
                  <th scope="row">{m.type}</th>
                  <td>
                    <code title={m.class}>{m.curie || m.class}</code>
                  </td>
                  <td>{m.label ?? ""}</td>
                  <td className="num">{Array.isArray(m.concepts) ? m.concepts.length : m.concepts}</td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </section>

      <section>
        <h2>OWL class tree</h2>
        <p className="muted">rdfs:subClassOf over the mapped classes.</p>
        <Tree nodes={data.trees.owl} label="OWL class tree" />
      </section>

      <section>
        <h2>SKOS concept tree</h2>
        <p className="muted">skos:broader and skos:narrower.</p>
        <Tree nodes={data.trees.skos} label="SKOS concept tree" />
      </section>

      {layer ? <TypeHierarchySection layer={layer} /> : null}
    </section>
  );
}

export function OntologyView({ ns }: { ns: string }) {
  const data = useAsync(async () => {
    const [ontology, bundle] = await Promise.all([api.ontology(ns), api.bundle(ns).catch(() => undefined)]);
    return { ontology, layer: bundle ? { repository: bundle.repository, layer_digest: bundle.layer_digest } : undefined };
  }, [ns]);
  return <Await value={data} what={`the ontology of ${ns}`}>{(d) => <OntologyPage data={d.ontology} layer={d.layer} />}</Await>;
}
