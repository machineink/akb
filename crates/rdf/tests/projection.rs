// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
use std::path::PathBuf;

use akb_okf::bundle::{Bundle, InputFile};
use akb_okf::time::Instant;
use akb_rdf::project::{
    self, ProjectOptions, Projection, SchemaChoice, parse_turtle, project_bundle, to_ntriples,
    to_turtle,
};
use akb_rdf::shacl::{self, ShaclSeverity};
use akb_rdf::sparql::{self, Engine, QueryOutput};
use akb_rdf::vocab;

fn testdata(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join(rel)
}

fn now() -> Instant {
    Instant::parse_okf("2026-08-01T00:00:00Z")
        .expect("instant")
        .0
}

fn project(rel: &str) -> (Bundle, Projection) {
    let b = akb_okf::fs::load(testdata(rel)).expect("load bundle");
    let mut opts = ProjectOptions::at(now());
    opts.include_body = true;
    let p = project_bundle(&b, &opts).expect("project");
    (b, p)
}

fn has(p: &Projection, s: &str, pred: &str, o_iri: &str) -> bool {
    p.triples.iter().any(|t| {
        t.subject.to_string() == format!("<{s}>")
            && t.predicate.as_str() == pred
            && t.object.to_string() == format!("<{o_iri}>")
    })
}

fn has_lit(p: &Projection, s: &str, pred: &str, lit: &str) -> bool {
    p.triples.iter().any(|t| {
        t.subject.to_string() == format!("<{s}>")
            && t.predicate.as_str() == pred
            && matches!(&t.object, oxrdf::Term::Literal(l) if l.value() == lit)
    })
}

#[test]
fn acme_projection_round_trips_through_turtle() {
    let (b, p) = project("upstream/acme_retail");
    assert_eq!(p.schema, SchemaChoice::Okf);
    assert_eq!(p.base, "urn:okf:acme_retail/");
    assert_eq!(p.concepts.len(), b.concepts.len());
    let rev = p.concept_iri("computations/revenue-ytd");
    assert!(has(
        &p,
        &rev,
        vocab::RDF_TYPE,
        "https://w3id.org/okf/ns#AttestedComputation"
    ));
    assert!(has(
        &p,
        &rev,
        vocab::RDF_TYPE,
        "https://w3id.org/okf/ns#Concept"
    ));
    assert!(has_lit(
        &p,
        &rev,
        vocab::OKF_CONCEPT_ID,
        "computations/revenue-ytd"
    ));
    assert!(has_lit(&p, &rev, vocab::OKF_TRUST_TIER, "human-reviewed"));
    assert!(has_lit(&p, &rev, vocab::OKF_STALE, "false"));
    assert!(has_lit(
        &p,
        &rev,
        vocab::DCTERMS_TITLE,
        "Revenue for a fiscal year"
    ));
    assert!(has(
        &p,
        &rev,
        vocab::OKF_TAGGED_WITH,
        "urn:okf:acme_retail/tag/finance"
    ));
    assert!(has(
        &p,
        "urn:okf:acme_retail/tag/finance",
        vocab::RDF_TYPE,
        vocab::SKOS_CONCEPT
    ));
    assert!(has(
        &p,
        &rev,
        vocab::OKF_LINKS_TO,
        &p.concept_iri("policies/revenue-recognition")
    ));
    assert!(has(
        &p,
        &rev,
        "https://w3id.org/okf/ns#derivedFromSource",
        &p.concept_iri("policies/revenue-recognition")
    ));
    assert!(has(
        &p,
        &rev,
        "https://w3id.org/okf/ns#executorConcept",
        &p.concept_iri("skills/run-on-bq")
    ));
    assert!(has(
        &p,
        "https://w3id.org/okf/ns#derivedFromSource",
        vocab::RDFS_SUB_PROPERTY_OF,
        vocab::OKF_LINKS_TO
    ));
    assert!(has(&p, &p.base, vocab::OKF_HAS_CONCEPT, &rev));
    assert!(has_lit(&p, &p.base, vocab::OKF_OKF_VERSION, "0.3"));

    let ttl = to_turtle(&p).expect("turtle");
    assert!(ttl.contains("@prefix okf: <https://w3id.org/okf/ns#>"));
    let reparsed = parse_turtle(&ttl).expect("turtle re-parses");
    assert_eq!(reparsed.len(), p.triples.len());
    let nt = to_ntriples(&p);
    assert_eq!(nt.lines().count(), p.triples.len());
}

#[test]
fn aixf_projection_has_typed_link_triples() {
    let (_, p) = project("aixf-examples");
    assert_eq!(p.schema, SchemaChoice::Aixf);
    assert_eq!(p.base, "urn:okf:example-payments/");
    let ps = p.concept_iri("concepts/payment-service");
    assert!(has(
        &p,
        &ps,
        vocab::RDF_TYPE,
        "https://w3id.org/ai-xf/ns#Concept"
    ));
    assert!(has(
        &p,
        &ps,
        "https://w3id.org/ai-xf/rel#depends-on",
        &p.concept_iri("concepts/orders-table")
    ));
    assert!(has(
        &p,
        &ps,
        "https://w3id.org/ai-xf/rel#authored-by",
        &p.concept_iri("people/jane-doe")
    ));
    assert!(has(
        &p,
        "https://w3id.org/ai-xf/rel#depends-on",
        vocab::RDFS_SUB_PROPERTY_OF,
        vocab::OKF_LINKS_TO
    ));
    assert!(has_lit(&p, &ps, vocab::OKF_EFFECTIVE_STATUS, "deprecated"));
    let ttl = to_turtle(&p).expect("turtle");
    assert_eq!(parse_turtle(&ttl).expect("re-parse").len(), p.triples.len());
}

fn sorted_bindings(out: &QueryOutput) -> Vec<Vec<(String, String)>> {
    let QueryOutput::Select(s) = out else {
        panic!("expected SELECT results, got {out:?}")
    };
    let mut rows: Vec<Vec<(String, String)>> = s
        .results
        .bindings
        .iter()
        .map(|b| {
            b.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        format!("{}|{}|{:?}|{:?}", v.kind, v.value, v.datatype, v.lang),
                    )
                })
                .collect()
        })
        .collect();
    rows.sort();
    rows
}

#[test]
fn sparql_engines_agree_on_acme_computations() {
    let (_, p) = project("upstream/acme_retail");
    let q = "SELECT ?c ?t WHERE { ?c a okf:AttestedComputation ; dcterms:title ?t }";
    let ox = sparql::query(Engine::Oxigraph, &p, &[], q).expect("oxigraph");
    let gr = sparql::query(Engine::Grafeo, &p, &[], q).expect("grafeo");
    let rows = sorted_bindings(&ox);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows, sorted_bindings(&gr));
    let json = serde_json::to_value(&ox).expect("json");
    assert_eq!(json["head"]["vars"], serde_json::json!(["c", "t"]));
    assert_eq!(
        json["results"]["bindings"].as_array().map(Vec::len),
        Some(2)
    );

    // Typed, optional and aggregated values agree too.
    let q2 = "SELECT ?c ?stale ?tier ?n WHERE { ?c okf:stale ?stale ; okf:trustTier ?tier . OPTIONAL { SELECT ?c (COUNT(?x) AS ?n) WHERE { ?c okf:linksTo ?x } GROUP BY ?c } }";
    let ox2 = sparql::query(Engine::Oxigraph, &p, &[], q2).expect("oxigraph");
    let gr2 = sparql::query(Engine::Grafeo, &p, &[], q2).expect("grafeo");
    assert_eq!(sorted_bindings(&ox2), sorted_bindings(&gr2));

    for engine in [Engine::Oxigraph, Engine::Grafeo] {
        let ask =
            sparql::query(engine, &p, &[], "ASK { ?c okf:runtime \"bigquery\" }").expect("ask");
        assert_eq!(ask, QueryOutput::Boolean { boolean: true }, "{engine:?}");
        let c = sparql::query(engine, &p, &[], "CONSTRUCT { ?c rdfs:label ?t } WHERE { ?c a okf:AttestedComputation ; dcterms:title ?t }")
            .expect("construct");
        let QueryOutput::Graph { triples } = c else {
            panic!("graph expected")
        };
        assert_eq!(triples.lines().count(), 2, "{engine:?}: {triples}");
    }
    let extra = vec!["@prefix ex: <http://ex.org/> . ex:a ex:b ex:c .".to_string()];
    let ask = sparql::query(
        Engine::Grafeo,
        &p,
        &extra,
        "ASK { <http://ex.org/a> ?p ?o }",
    )
    .expect("ask extra");
    assert_eq!(ask, QueryOutput::Boolean { boolean: true });
}

#[test]
fn default_shapes_conform_on_upstream_bundles() {
    shacl::register_rules();
    for name in ["acme_retail", "crypto_bitcoin", "ga4", "stackoverflow"] {
        let (_, p) = project(&format!("upstream/{name}"));
        let shapes = shacl::default_shapes(p.schema).expect("shapes");
        let report = shacl::validate(&p, &shapes).expect("validate");
        let violations: Vec<_> = report
            .results
            .iter()
            .filter(|r| r.severity == ShaclSeverity::Violation)
            .collect();
        assert!(violations.is_empty(), "{name}: {violations:#?}");
    }
    let (_, p) = project("aixf-examples");
    let report =
        shacl::validate(&p, &shacl::default_shapes(p.schema).expect("shapes")).expect("validate");
    assert_eq!(report.violations, 0, "aixf-examples: {:#?}", report.results);
}

#[test]
fn missing_runtime_is_a_violation_mapped_to_its_concept() {
    let b = Bundle::from_files(
        "broken",
        [
            InputFile::text("index.md", "---\nokf_version: \"0.3\"\n---\n"),
            InputFile::text(
                "computations/no-runtime.md",
                "---\ntype: Attested Computation\ntitle: No runtime\nsources:\n  - { title: missing resource }\n---\n# Computation\n```sql\nSELECT 1\n```\n",
            ),
            InputFile::text("tables/ok.md", "---\ntype: Table\ntitle: Fine\n---\n"),
        ],
    );
    let p = project_bundle(&b, &ProjectOptions::at(now())).expect("project");
    assert_eq!(p.base, "urn:okf:broken/");
    let report = shacl::validate(
        &p,
        &shacl::default_shapes(SchemaChoice::Okf).expect("shapes"),
    )
    .expect("validate");
    assert!(!report.conforms);
    let runtime = report
        .results
        .iter()
        .find(|r| {
            r.severity == ShaclSeverity::Violation
                && r.path.as_deref() == Some("https://w3id.org/okf/ns#runtime")
        })
        .unwrap_or_else(|| panic!("no runtime violation: {:#?}", report.results));
    assert_eq!(
        runtime.concept_id.as_deref(),
        Some("computations/no-runtime")
    );
    // The nested source entry without `resource` maps back through its blank node.
    let source = report
        .results
        .iter()
        .find(|r| r.path.as_deref() == Some("https://w3id.org/okf/ns#resource"))
        .unwrap_or_else(|| panic!("no source violation: {:#?}", report.results));
    assert!(source.focus_node.starts_with("_:"));
    assert_eq!(
        source.concept_id.as_deref(),
        Some("computations/no-runtime")
    );

    shacl::register_rules();
    let findings = shacl::to_findings(&report);
    let f = findings
        .iter()
        .find(|f| f.rule == shacl::RULE_VIOLATION && f.message.contains("runtime"))
        .expect("finding");
    assert_eq!(f.concept_id, "computations/no-runtime");
    assert_eq!(f.path, "computations/no-runtime.md");
    assert!(akb_okf::rules::known(shacl::RULE_VIOLATION));
}

fn extension_bundle() -> Bundle {
    Bundle::from_files(
        "ext",
        [
            InputFile::text("index.md", "---\nokf_version: \"0.3\"\n---\n"),
            InputFile::text(
                "claims/c.md",
                "---\ntype: Table\ntitle: C\nx-acme-owner: team:x\nx-acme-reviewers: [alice, bob]\nx-acme-review:\n  at: 2026-01-02T03:04:05Z\n  score: 0.5\n  passed: true\n  skipped: null\n  nested: { depth: 2 }\nsources:\n  - resource: r\n    x-acme-weight: 3\n---\n# C\n",
            ),
        ],
    )
}

fn objects<'a>(p: &'a Projection, s: &oxrdf::NamedOrBlankNode, pred: &str) -> Vec<&'a oxrdf::Term> {
    p.triples
        .iter()
        .filter(|t| &t.subject == s && t.predicate.as_str() == pred)
        .map(|t| &t.object)
        .collect()
}

fn typed(value: &str, datatype: &str) -> oxrdf::Term {
    oxrdf::Literal::new_typed_literal(value, oxrdf::NamedNode::new_unchecked(datatype)).into()
}

fn blank_of(t: &oxrdf::Term) -> oxrdf::NamedOrBlankNode {
    match t {
        oxrdf::Term::BlankNode(b) => b.clone().into(),
        other => panic!("blank node expected, got {other}"),
    }
}

#[test]
fn extension_keys_project_under_okfx() {
    const XSD: &str = "http://www.w3.org/2001/XMLSchema#";
    let p = project_bundle(&extension_bundle(), &ProjectOptions::at(now())).expect("project");
    assert!(
        p.prefixes
            .iter()
            .any(|(px, ns)| px == "okfx" && ns == vocab::OKF_EXT)
    );
    assert_eq!(
        project::extension_iri("x-acme-owner"),
        "https://w3id.org/okf/ext#x-acme-owner"
    );
    assert_eq!(
        project::extension_iri("x-acme:a b/é%"),
        "https://w3id.org/okf/ext#x-acme%3Aa%20b%2F%C3%A9%25"
    );
    let c: oxrdf::NamedOrBlankNode =
        oxrdf::NamedNode::new_unchecked(p.concept_iri("claims/c")).into();
    let ext = project::extension_iri;
    assert_eq!(
        objects(&p, &c, &ext("x-acme-owner")),
        [&oxrdf::Literal::new_simple_literal("team:x").into()]
    );
    let mut reviewers: Vec<String> = objects(&p, &c, &ext("x-acme-reviewers"))
        .iter()
        .map(|t| t.to_string())
        .collect();
    reviewers.sort();
    assert_eq!(reviewers, ["\"alice\"", "\"bob\""]);

    let review = objects(&p, &c, &ext("x-acme-review"));
    assert_eq!(review.len(), 1);
    let review = blank_of(review[0]);
    assert_eq!(
        objects(&p, &review, &ext("at")),
        [&oxrdf::Literal::new_simple_literal("2026-01-02T03:04:05Z").into()],
        "timestamps stay strings"
    );
    assert_eq!(
        objects(&p, &review, &ext("score")),
        [&typed("0.5", &format!("{XSD}double"))]
    );
    assert_eq!(
        objects(&p, &review, &ext("passed")),
        [&typed("true", &format!("{XSD}boolean"))]
    );
    assert!(objects(&p, &review, &ext("skipped")).is_empty());
    let nested = blank_of(objects(&p, &review, &ext("nested"))[0]);
    assert_eq!(
        objects(&p, &nested, &ext("depth")),
        [&typed("2", &format!("{XSD}integer"))]
    );

    // Nested inside a defined mapping: attached to the `sources` entry's blank node.
    let sources = objects(&p, &c, "https://w3id.org/okf/ns#sources");
    assert_eq!(sources.len(), 1);
    let source = blank_of(sources[0]);
    assert_eq!(
        objects(&p, &source, &ext("x-acme-weight")),
        [&typed("3", &format!("{XSD}integer"))]
    );
    assert!(
        !p.triples.iter().any(
            |t| t.predicate.as_str() == ext("resource") || t.predicate.as_str() == ext("title")
        ),
        "defined keys keep their schema predicates"
    );

    for engine in [Engine::Oxigraph, Engine::Grafeo] {
        let out = sparql::query(
            engine,
            &p,
            &[],
            "SELECT ?o WHERE { ?c okfx:x-acme-owner ?o }",
        )
        .expect("query");
        let rows = sorted_bindings(&out);
        assert_eq!(rows.len(), 1, "{engine:?}: {rows:?}");
        assert_eq!(
            rows[0],
            [("o".to_string(), "literal|team:x|None|None".to_string())],
            "{engine:?}"
        );
        let w = sparql::query(
            engine,
            &p,
            &[],
            "SELECT ?w WHERE { ?c okf:sources ?s . ?s okf:resource \"r\" ; okfx:x-acme-weight ?w }",
        )
        .expect("nested query");
        assert_eq!(sorted_bindings(&w).len(), 1, "{engine:?}");
    }

    let ttl = to_turtle(&p).expect("turtle");
    assert!(
        ttl.contains("@prefix okfx: <https://w3id.org/okf/ext#>"),
        "{ttl}"
    );
    assert!(ttl.contains("okfx:x-acme-owner"), "{ttl}");
    let reparsed = parse_turtle(&ttl).expect("turtle re-parses");
    assert_eq!(reparsed.len(), p.triples.len());
    assert!(
        reparsed
            .iter()
            .any(|t| t.predicate.as_str() == ext("x-acme-owner")
                && t.object == oxrdf::Literal::new_simple_literal("team:x").into())
    );

    shacl::register_rules();
    let report =
        shacl::validate(&p, &shacl::default_shapes(p.schema).expect("shapes")).expect("validate");
    assert_eq!(report.violations, 0, "{:#?}", report.results);

    let mut off = ProjectOptions::at(now());
    off.include_extensions = false;
    let p = project_bundle(&extension_bundle(), &off).expect("project");
    assert!(
        !p.triples
            .iter()
            .any(|t| t.predicate.as_str().starts_with(vocab::OKF_EXT))
    );
}

#[test]
fn extension_keys_inside_aixf_links_attach_to_the_link_node() {
    let b = Bundle::from_files(
        "ext",
        [
            InputFile::text("index.md", "---\nokf_version: \"0.3\"\n---\n"),
            InputFile::text(
                "concepts/a.md",
                "---\ntype: Concept\ntitle: A\nlinks:\n  - rel: depends-on\n    to: b\n    x-acme-confidence: 0.9\n---\n",
            ),
            InputFile::text("concepts/b.md", "---\ntype: Concept\ntitle: B\n---\n"),
        ],
    );
    let mut opts = ProjectOptions::at(now());
    opts.schema = SchemaChoice::Aixf;
    let p = project_bundle(&b, &opts).expect("project");
    let q = "SELECT ?w WHERE { ?c aixf:links ?l . ?l aixf:rel \"depends-on\" ; okfx:x-acme-confidence ?w }";
    for engine in [Engine::Oxigraph, Engine::Grafeo] {
        let out = sparql::query(engine, &p, &[], q).expect("select");
        let rows = sorted_bindings(&out);
        assert_eq!(rows.len(), 1, "{engine:?}: {rows:?}");
        assert_eq!(rows[0][0].0, "w");
        assert!(
            rows[0][0].1.starts_with("literal|0.9|"),
            "{engine:?}: {rows:?}"
        );
    }
}

#[test]
fn acme_extension_key_is_projected() {
    let (_, p) = project("upstream/acme_retail");
    let gm: oxrdf::NamedOrBlankNode =
        oxrdf::NamedNode::new_unchecked(p.concept_iri("metrics/gross-margin")).into();
    let not = objects(&p, &gm, &project::extension_iri("x-acme-not"));
    assert_eq!(not.len(), 1, "one list item");
    let entry = blank_of(not[0]);
    assert_eq!(
        objects(&p, &entry, &project::extension_iri("term")),
        [&oxrdf::Literal::new_simple_literal("revenue minus product cost only").into()]
    );
}

/// Every bundle directory the default shapes must accept.
fn conformance_bundles() -> Vec<PathBuf> {
    let mut dirs = vec![
        testdata("aixf-examples"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../knowledge"),
    ];
    for parent in ["upstream", "aixf-federation"] {
        let mut children: Vec<PathBuf> = std::fs::read_dir(testdata(parent))
            .expect("read testdata dir")
            .map(|e| e.expect("dir entry").path())
            .filter(|p| p.is_dir())
            .collect();
        children.sort();
        assert!(!children.is_empty(), "{parent} has bundles");
        dirs.extend(children);
    }
    dirs
}

#[test]
fn default_shapes_conform_with_extensions_on_every_bundle() {
    shacl::register_rules();
    for dir in conformance_bundles() {
        let b = akb_okf::fs::load(&dir).expect("load bundle");
        let mut opts = ProjectOptions::at(now());
        opts.include_body = true;
        assert!(opts.include_extensions);
        let p = project_bundle(&b, &opts).expect("project");
        let report = shacl::validate(&p, &shacl::default_shapes(p.schema).expect("shapes"))
            .expect("validate");
        assert_eq!(
            report.violations,
            0,
            "{}: {:#?}",
            dir.display(),
            report.results
        );
        let ttl = to_turtle(&p).expect("turtle");
        assert_eq!(
            parse_turtle(&ttl).expect("re-parse").len(),
            p.triples.len(),
            "{}",
            dir.display()
        );
    }
}
