// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { describe, expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { Shell } from "../src/app/App.tsx";
import { countEntries } from "../src/app/components.tsx";
import { parseHash } from "../src/app/router.ts";
import type {
  BundleDetail,
  BundleGraph,
  BundlesResponse,
  ConceptDetail,
  OntologyResponse,
  SearchResponse,
  ValidationReport,
  VersionsResponse,
} from "../src/app/types.ts";
import { BundlePage } from "../src/app/views/Bundle.tsx";
import { ConceptPage } from "../src/app/views/Concept.tsx";
import { FederationPage } from "../src/app/views/Federation.tsx";
import { GraphPage } from "../src/app/views/Graph.tsx";
import { OntologyPage, TypeHierarchyPage } from "../src/app/views/Ontology.tsx";
import { ReportPage } from "../src/app/views/Report.tsx";
import { SearchForm, SearchResults } from "../src/app/views/Search.tsx";
import { VersionsPage } from "../src/app/views/Versions.tsx";
import bundleJson from "./fixtures/bundle.json";
import bundlesJson from "./fixtures/bundles.json";
import conceptJson from "./fixtures/concept.json";
import graphJson from "./fixtures/graph.json";
import ontologyJson from "./fixtures/ontology.json";
import reportJson from "./fixtures/report.json";
import searchJson from "./fixtures/search.json";
import versionsJson from "./fixtures/versions.json";

const bundles = bundlesJson as BundlesResponse;
const bundle = bundleJson as unknown as BundleDetail;
const versions = versionsJson as VersionsResponse;
const report = reportJson as ValidationReport;
const concept = conceptJson as ConceptDetail;
const graph = graphJson as BundleGraph;
const ontology = ontologyJson as OntologyResponse;
const search = searchJson as SearchResponse;

const render = (el: React.ReactElement) => renderToStaticMarkup(el);
const noop = () => {};

describe("Federation view", () => {
  test("lists every held bundle with level, findings and report", () => {
    const html = render(<FederationPage data={bundles} />);
    expect(html).toContain("Federation example");
    expect(html).toContain("2 bundles held. Resolution order: akb → ext.");
    expect(html).toContain('<a href="#/b/akb">akb</a>');
    expect(html).toContain('<a href="#/b/ext">ext</a>');
    expect(html).toContain("Level 3");
    expect(html).toContain("no level");
    expect(html).toContain("0.1.0, latest");
    expect(html).toContain(`href="#/b/akb/reports/${encodeURIComponent(bundles.bundles[0]!.digest)}"`);
    expect(html).toContain('title="sha256:1111111111111111111111111111111111111111111111111111111111111111"');
  });

  test("an empty federation says so", () => {
    expect(render(<FederationPage data={{ bundles: [], count: 0 }} />)).toContain("holds no AI-XF bundles");
  });
});

describe("Bundle view", () => {
  test("metadata, describe counts, concepts and referrers", () => {
    const html = render(<BundlePage data={bundle} />);
    expect(html).toContain("<h1 tabindex=\"-1\">akb knowledge base</h1>");
    expect(html).toContain('aria-current="page">Overview</a>');
    expect(html).toContain("<caption>By type</caption>");
    expect(html).toContain('<th scope="row">Software Component</th><td class="num">2</td>');
    expect(html).toContain('<th scope="row">human-reviewed</th><td class="num">1</td>');
    expect(html).toContain('<a href="#/c/akb/akb-wasm">akb-wasm</a>');
    expect(html).toContain("Concepts (3)");
    expect(html).toContain("Level 4: no attested computation");
    expect(html).toContain(">validation report</a>");
    expect(html).toContain("vnd.akb.report.producer");
    expect(html).toContain("47.1 KiB");
  });

  test("describe counts may be objects or pair lists", () => {
    expect(countEntries({ b: 1, a: 2 })).toEqual([
      ["a", 2],
      ["b", 1],
    ]);
    expect(countEntries([["x", 3]])).toEqual([["x", 3]]);
    expect(countEntries([{ name: "y", count: 4 }])).toEqual([["y", 4]]);
    expect(countEntries(undefined)).toEqual([]);
  });
});

describe("Versions view", () => {
  test("every tag with digest, held state, level and report summary", () => {
    const html = render(<VersionsPage data={versions} />);
    expect(html).toContain("Versions of akb");
    expect(html).toContain("<code>0.1.0</code>");
    expect(html).toContain("<code>0.0.9</code>");
    expect(html).toContain("held</span>");
    expect(html).toContain(`href="#/b/akb/reports/${encodeURIComponent(versions.versions[0]!.digest)}"`);
    expect(html).toContain(", level 3");
    expect(html).toContain(" (by akb-server)");
    expect(html).toContain('<time dateTime="2026-12-29T12:00:00Z">2026-12-29T12:00:00Z</time>');
  });
});

describe("Validation report view", () => {
  test("summary, unmet requirements and the findings of every section", () => {
    const html = render(<ReportPage ns="akb" data={report} />);
    expect(html).toContain("Validation report of akb knowledge base");
    expect(html).toContain("Not valid: 1 errors, 1 warnings, 0 infos.");
    expect(html).toContain("akb-server 0.1.0");
    for (const s of ["OKF", "AI-XF", "LinkML", "SHACL"]) expect(html).toContain(`<h2>${s} <small>`);
    expect(html).toContain("does not conform");
    expect(html).toContain('<td class="sev-error">ERROR</td>');
    expect(html).toContain('<a href="#/c/akb/components/akb-wasm">components/akb-wasm.md</a>:2');
    expect(html).toContain("Add a one-line description.");
    expect(html).toContain("Level 4: no attested computation");
  });

  test("findings link to the AI-XF id of their concept when the bundle lists it", () => {
    const html = render(<ReportPage ns="akb" data={report} idOf={(p) => (p === "components/akb-wasm" ? "akb-wasm" : undefined)} />);
    expect(html).toContain('<a href="#/c/akb/akb-wasm">components/akb-wasm.md</a>:2');
  });
});

describe("Concept view", () => {
  const html = render(<ConceptPage data={concept} bundle={bundle} />);

  test("title, badges, trust and freshness", () => {
    expect(html).toContain("<h1 tabindex=\"-1\">akb-wasm</h1>");
    expect(html).toContain("badge-trust-machine-confirmed");
    expect(html).toContain("badge-freshness-stale");
    expect(html).toContain("not current");
    expect(html).toContain("last verified");
    expect(html).toContain('href="#/b/akb/graph?focus=akb-wasm&amp;depth=1"');
  });

  test("successor chain and backlinks link to concepts", () => {
    expect(html).toContain('Superseded by <span><a href="#/c/akb/akb-wasm-2">akb/akb-wasm-2</a></span><span> → <a href="#/c/akb/akb-wasm-3">');
    expect(html).toContain("Backlinks (1)");
    expect(html).toContain('<a href="#/c/akb/akb-cli">akb CLI</a>');
  });

  test("frontmatter table links ai-xf refs, typed links and URLs", () => {
    expect(html).toContain('<a href="#/c/akb/akb-wasm-2">ai-xf://akb/akb-wasm-2</a>');
    expect(html).toContain('<span class="rel">depends-on</span> → <a href="#/c/akb/akb-okf">akb-okf</a>');
    expect(html).toContain('<a href="#/c/ext/thing">ext/thing</a>');
    expect(html).toContain('href="https://github.com/machineink/akb/tree/main/crates/wasm" rel="noopener noreferrer nofollow"');
  });

  test("the body is sanitised Markdown with resolved relative links", () => {
    expect(html).toContain("<h1>Responsibilities</h1>");
    expect(html).toContain('<a href="#/c/akb/akb-okf">akb-okf</a>');
    expect(html).toContain('<a href="#/c/akb/okf-v0-3">the spec</a>');
    expect(html).not.toContain("<script");
    expect(html).toContain("&lt;script&gt;alert(&#x27;body&#x27;)&lt;/script&gt;");
    expect(html).toContain("&lt;script&gt;alert(&#x27;fm&#x27;)&lt;/script&gt;");
    expect(html).not.toContain('href="javascript');
  });

  test("provenance", () => {
    expect(html).toContain("<code>registry.example/kb/akb:0.1.0</code>");
    expect(html).toContain("<code>components/akb-wasm.md</code>");
  });
});

describe("Link graph view", () => {
  test("draws every node and edge with links to concepts and filters", () => {
    const html = render(<GraphPage graph={graph} navigate={noop} />);
    expect(html).toContain("Link graph of akb");
    expect(html).toContain("6 concepts, 5 links");
    expect(html.match(/<circle /g)!.length).toBeGreaterThanOrEqual(6);
    expect(html).toContain('<a href="#/c/akb/a" class="node-link" data-node="a">');
    expect(html).toContain('<a href="#/c/ext/x" class="node-link" data-node="ext/x">');
    expect(html).toContain('class="edge origin-inverse"');
    expect(html).toContain('class="edge origin-body"');
    for (const rel of ["depends-on", "implements", "relates-to", "depended-on-by"]) expect(html).toContain(`> ${rel}</label>`);
    for (const o of ["declared", "inverse", "body"]) expect(html).toContain(`> ${o}</label>`);
    expect(html).toMatch(/<svg[^>]*role="group"[^>]*aria-label="Link graph of akb"/);
  });

  test("a focus shows its neighbourhood, computed in TypeScript without akb-wasm", () => {
    const html = render(<GraphPage graph={graph} focus="d" depth={1} navigate={noop} />);
    expect(html).toContain("2 concepts, 1 links; neighbourhood of d at depth 1, computed in the browser");
    expect(html).toContain('class="node type-');
    expect(html).toContain(" focus");
    expect(html).toContain('<option value="d" selected="">D (d)</option>');
  });

  test("an unknown focus is reported and the whole bundle is drawn", () => {
    const html = render(<GraphPage graph={graph} focus="zzz" navigate={noop} />);
    expect(html).toContain("zzz is not in this bundle");
    expect(html).toContain("6 concepts, 5 links");
  });
});

describe("Ontology view", () => {
  const html = render(<OntologyPage data={ontology} />);

  test("coverage meter and type coverage", () => {
    expect(html).toMatch(/<meter id="coverage-meter" min="0" max="100" low="50" high="99" optimum="100" value="66.7">/);
    expect(html).toContain("<strong>66.7%</strong>, 1 unmapped");
    expect(html).toContain("badge-mapping-unmapped");
    expect(html).toContain('<a href="#/c/akb/components/akb-okf">components/akb-okf.md</a>');
  });

  test("ontologies and mappings tables", () => {
    expect(html).toContain('<code title="https://schema.org/">schema</code>');
    expect(html).toContain('<td class="num">800</td>');
    expect(html).toContain('<code title="https://schema.org/SoftwareSourceCode">schema:SoftwareSourceCode</code>');
    expect(html).toContain("Software Source Code");
  });

  test("OWL and SKOS trees are collapsible", () => {
    expect(html).toContain('<ul class="tree" aria-label="OWL class tree">');
    expect(html).toContain('<ul class="tree" aria-label="SKOS concept tree">');
    expect(html).toContain("<details open=\"\"><summary><code title=\"https://schema.org/CreativeWork\">schema:CreativeWork</code> Creative Work");
    // Deeper levels start collapsed.
    expect(html).toContain('<details><summary><code title="https://example.org/terms/concept">akb:concept</code>');
    expect(html).toContain('<li class="leaf"><code title="https://example.org/terms/term">akb:term</code> Term</li>');
  });

  test("empty trees say so", () => {
    const empty = render(<OntologyPage data={{ ...ontology, trees: { owl: [], skos: [] } }} />);
    expect(empty).toContain("No OWL class tree structure.");
  });

  test("a repeated node (several parents) says its children are listed above", () => {
    const skos = [{ iri: "urn:x", curie: "ex:x", children: [], repeated: true }];
    const html = render(<OntologyPage data={{ ...ontology, trees: { owl: [], skos } }} />);
    expect(html).toContain("(repeated; children listed above)");
  });

  test("an unreadable ontology registry is an error and hides coverage", () => {
    const broken = { ...ontology, error: "bad .okf/ontology.yaml", ontologies: [], mappings: [], coverage: null };
    const html = render(<OntologyPage data={broken} />);
    expect(html).toContain('role="alert"');
    expect(html).toContain("ontology registry is unreadable: bad .okf/ontology.yaml");
    expect(html).not.toContain("coverage-meter");
    expect(html).toContain("SKOS concept tree");
  });

  test("an ontology file that does not load shows its error", () => {
    const withError = { ...ontology, ontologies: [{ ...ontology.ontologies[0]!, error: "parse error at line 3" }] };
    expect(render(<OntologyPage data={withError} />)).toContain('<div class="sev-error">parse error at line 3</div>');
  });

  test("the akb-wasm section appears with a bundle layer", () => {
    const layer = { repository: "kb/akb", layer_digest: "sha256:00" };
    expect(render(<OntologyPage data={ontology} layer={layer} />)).toContain("Type hierarchy in the browser");
    expect(html).not.toContain("Type hierarchy in the browser");
  });
});

describe("Type hierarchy (akb-wasm)", () => {
  const html = render(
    <TypeHierarchyPage
      data={{
        types: [
          { type: "Term", count: 2, class: "skos:Concept", classIri: "http://www.w3.org/2004/02/skos/core#Concept", classSource: "ontology-registry", overrides: [] },
          { type: "Note", count: 1, overrides: [{ id: "n1", class: "schema:Thing", classIri: "https://schema.org/Thing" }] },
        ],
        skos: [{ iri: "urn:a", curie: "ex:a", label: "A", children: [{ iri: "urn:b", curie: "ex:b", children: [] }] }],
        sources: [
          { path: "ontology/t.skos.ttl", triples: 12 },
          { path: "ontology/bad.ttl", error: "syntax error" },
        ],
        truncated: false,
      }}
    />,
  );

  test("types with their class, its source and overrides", () => {
    expect(html).toContain("Computed by akb-wasm from the bundle layer: 2 types, 1 Turtle files read, 1 unreadable.");
    expect(html).toContain('<code title="http://www.w3.org/2004/02/skos/core#Concept">skos:Concept</code>');
    expect(html).toContain("ontology-registry");
    expect(html).toContain('<code>n1</code> → <code title="https://schema.org/Thing">schema:Thing</code>');
  });

  test("Turtle sources and the broader forest", () => {
    expect(html).toContain("<code>ontology/t.skos.ttl</code>: 12 triples");
    expect(html).toContain('<span class="sev-error">syntax error</span>');
    expect(html).toContain('aria-label="SKOS broader forest, computed in the browser"');
    expect(html).toContain("ex:b");
  });
});

describe("Search view", () => {
  test("results across the federation link to concepts", () => {
    const html = render(<SearchResults data={search} />);
    expect(html).toContain("2 results for “wasm”.");
    expect(html).toContain('<a href="#/c/akb/akb-wasm">akb-wasm</a>');
    expect(html).toContain('<a href="#/c/ext/wasm-notes">WASM notes</a>');
    expect(html).toContain("score 7.25");
  });

  test("no results", () => {
    expect(render(<SearchResults data={{ query: "zz", results: [], count: 0 }} />)).toContain("No concepts match “zz”.");
  });

  test("the form filters by namespace", () => {
    const html = render(<SearchForm q="wasm" ns="akb" namespaces={["akb", "ext"]} navigate={noop} />);
    expect(html).toContain('role="search"');
    expect(html).toContain('value="wasm"');
    expect(html).toContain('<option value="akb" selected="">akb</option>');
    expect(html).toContain('<option value="">all bundles</option>');
  });
});

describe("Shell", () => {
  test("renders navigation and the routed view", () => {
    const html = render(<Shell route={parseHash("#/b/akb")} />);
    expect(html).toContain('<nav aria-label="Main">');
    expect(html).toContain('<main id="main" tabindex="-1">');
    expect(html).toContain("Loading bundle akb…");
  });

  test("unknown routes are not found", () => {
    const html = render(<Shell route={parseHash("#/nope")} />);
    expect(html).toContain("Not found");
  });
});
