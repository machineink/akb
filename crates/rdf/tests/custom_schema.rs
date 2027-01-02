// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Projection, SHACL, SPARQL and JSON-LD with a schema that extends AI-XF.

use akb_okf::bundle::{Bundle, InputFile};
use akb_okf::time::Instant;
use akb_rdf::jsonld::to_jsonld;
use akb_rdf::project::{CustomSchema, ProjectOptions, Projection, project_bundle, to_turtle};
use akb_rdf::shacl::{self, ShaclSeverity};
use akb_rdf::sparql::{self, Engine, QueryOutput};
use oxrdf::dataset::CanonicalizationAlgorithm;
use oxrdf::{Graph, Triple};

const SCHEMA: &str = include_str!("../../../testdata/linkml/service.linkml.yaml");
const NS: &str = "https://example.org/service/ns#";

fn bundle(frontmatter: &str) -> Bundle {
    Bundle::from_files(
        "shop",
        [
            InputFile::text("index.md", "---\nokf_version: \"0.3\"\n---\n"),
            InputFile::text(
                "services/checkout.md",
                format!("---\ntype: Service\ntitle: Checkout\n{frontmatter}---\n\nText.\n"),
            ),
        ],
    )
}

fn project(b: &Bundle, custom: bool) -> Projection {
    let mut opts = ProjectOptions::at(Instant::from_secs(0));
    if custom {
        opts.custom_schema = Some(CustomSchema::new(
            akb_linkml::view_for(SCHEMA).expect("schema"),
        ));
    }
    project_bundle(b, &opts).expect("project")
}

fn predicates(p: &Projection) -> Vec<&str> {
    p.triples.iter().map(|t| t.predicate.as_str()).collect()
}

#[test]
fn schema_keys_use_the_schema_iris_and_other_keys_stay_extensions() {
    let b = bundle("tier: gold\nreplicas: 3\nx-acme-owner: ops\n");
    let ext = |k: &str| akb_rdf::project::extension_iri(k);

    let p = project(&b, true);
    let preds = predicates(&p);
    assert!(preds.contains(&format!("{NS}tier").as_str()));
    assert!(preds.contains(&format!("{NS}replicas").as_str()));
    assert!(!preds.contains(&ext("tier").as_str()));
    assert!(preds.contains(&ext("x-acme-owner").as_str()));
    assert!(p.prefixes.contains(&("svc".into(), NS.into())));
    assert!(to_turtle(&p).expect("turtle").contains("svc:tier \"gold\""));

    // Without the schema the same keys are extension keys, as before.
    let p = project(&b, false);
    assert!(predicates(&p).contains(&ext("tier").as_str()));
}

#[test]
fn generated_shapes_match_the_data() {
    let good = project(&bundle("tier: gold\nreplicas: 3\n"), true);
    let r = shacl::validate(&good, &shacl::shapes_for(&good).expect("shapes")).expect("shacl");
    assert_eq!(r.violations, 0, "{:#?}", r.results);

    for (frontmatter, path) in [
        ("replicas: 3\n", "tier"),
        ("tier: bronze\n", "tier"),
        ("tier: gold\nreplicas: 0\n", "replicas"),
    ] {
        let bad = project(&bundle(frontmatter), true);
        let r = shacl::validate(&bad, &shacl::shapes_for(&bad).expect("shapes")).expect("shacl");
        assert_eq!(r.violations, 1, "{frontmatter}: {:#?}", r.results);
        let v = r
            .results
            .iter()
            .find(|r| r.severity == ShaclSeverity::Violation)
            .expect("violation");
        assert_eq!(v.path.as_deref(), Some(&*format!("{NS}{path}")));
        assert_eq!(v.concept_id.as_deref(), Some("services/checkout"));
    }
}

#[test]
fn schema_prefix_is_predeclared_in_sparql() {
    let p = project(&bundle("tier: gold\nreplicas: 3\n"), true);
    for engine in [Engine::Oxigraph, Engine::Grafeo] {
        let q = "SELECT ?s WHERE { ?s a svc:Service ; svc:tier \"gold\" }";
        let QueryOutput::Select(r) = sparql::query(engine, &p, &[], q).expect("query") else {
            panic!("not a SELECT result");
        };
        assert_eq!(r.results.bindings.len(), 1, "{engine:?}");
    }
}

#[test]
fn jsonld_round_trips() {
    fn canonical(triples: &[Triple]) -> Graph {
        let mut g: Graph = triples.iter().collect();
        g.canonicalize(CanonicalizationAlgorithm::Unstable);
        g
    }
    let p = project(
        &bundle("tier: gold\nreplicas: 3\nx-acme-owner: ops\n"),
        true,
    );
    let doc = to_jsonld(&p);
    let text = doc.to_string();
    let parsed: Vec<Triple> = oxjsonld::JsonLdParser::new()
        .for_slice(text.as_bytes())
        .map(|q| {
            let q = q.expect("valid JSON-LD");
            Triple::new(q.subject, q.predicate, q.object)
        })
        .collect();
    assert_eq!(canonical(&p.triples), canonical(&parsed));
    // The concept is typed with the schema's class term and uses its keys.
    assert!(text.contains("\"tier\":\"gold\""), "{text}");
}
