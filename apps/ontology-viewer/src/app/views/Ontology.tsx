import { api } from "../api.ts";
import { Await, Badge, BundleNav, useAsync } from "../components.tsx";
import { href } from "../router.ts";
import type { OntologyResponse, TreeNode } from "../types.ts";

/** A class tree as nested, collapsible lists (`<details>`: keyboard and screen-reader friendly). */
function Tree({ nodes, label }: { nodes: TreeNode[]; label: string }) {
  if (nodes.length === 0) return <p>No {label} structure.</p>;
  return (
    <ul className="tree" aria-label={label}>
      {nodes.map((n, i) => (
        <TreeItem key={`${n.iri}#${i}`} node={n} depth={0} />
      ))}
    </ul>
  );
}

function TreeItem({ node, depth }: { node: TreeNode; depth: number }) {
  const label = (
    <>
      <code title={node.iri}>{node.curie || node.iri}</code>
      {node.label ? ` ${node.label}` : null}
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

export function OntologyPage({ data }: { data: OntologyResponse }) {
  const ns = data.namespace;
  const cov = data.coverage;
  const pct = Math.max(0, Math.min(100, cov.coverage_pct));
  return (
    <section>
      <h1 tabIndex={-1}>Ontology of {ns}</h1>
      <BundleNav ns={ns} current="ontology" />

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
                  <td>{o.title ?? ""}</td>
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
    </section>
  );
}

export function OntologyView({ ns }: { ns: string }) {
  const data = useAsync(() => api.ontology(ns), [ns]);
  return <Await value={data} what={`the ontology of ${ns}`}>{(d) => <OntologyPage data={d} />}</Await>;
}
