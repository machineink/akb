use std::path::PathBuf;

use rusalka_okf::bundle::{Bundle, InputFile};
use rusalka_okf::time::Instant;
use rusalka_rdf::project::{
    ProjectOptions, Projection, SchemaChoice, parse_turtle, project_bundle, to_ntriples, to_turtle,
};
use rusalka_rdf::shacl::{self, ShaclSeverity};
use rusalka_rdf::sparql::{self, Engine, QueryOutput};
use rusalka_rdf::vocab;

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
    let b = rusalka_okf::fs::load(testdata(rel)).expect("load bundle");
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
    assert!(rusalka_okf::rules::known(shacl::RULE_VIOLATION));
}
