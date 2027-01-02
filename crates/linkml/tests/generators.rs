// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! JSON Schema, SHACL, OWL, docs and RDF projection.

mod common;

use akb_linkml::rdf::{RDF_TYPE, XSD_INTEGER};
use akb_linkml::{
    Term, Triple, aixf_view, okf_view, project_instance, to_json_schema, to_markdown, to_ntriples,
    to_owl_turtle, to_shacl_turtle,
};
use common::{REVENUE_FRONTMATTER, assert_plausible_turtle, yaml_map};
use serde_json::Value;

const OKF: &str = "https://w3id.org/okf/ns#";

fn project_revenue() -> Vec<Triple> {
    let view = okf_view().expect("okf");
    let fm = Value::Object(yaml_map(REVENUE_FRONTMATTER));
    let mut triples = Vec::new();
    let mut counter = 0;
    let subject = Term::Iri("https://acme.example/bundle/computations/revenue.md".into());
    project_instance(
        &view,
        "AttestedComputation",
        subject,
        &fm,
        &mut triples,
        &mut counter,
    );
    triples
}

#[test]
fn json_schema_has_defs() {
    let view = okf_view().expect("okf");
    let schema = to_json_schema(&view, None);
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["$ref"], "#/$defs/Concept");
    let concept = &schema["$defs"]["Concept"];
    assert_eq!(concept["type"], "object");
    assert_eq!(concept["required"], serde_json::json!(["type"]));
    assert!(concept["properties"]["verified"].is_object());
    assert_eq!(
        schema["$defs"]["AttestedComputation"]["required"],
        serde_json::json!(["type", "runtime"])
    );
    assert!(
        schema["$defs"]["ConceptStatus"]["examples"].is_array(),
        "open vocabulary uses examples"
    );

    let aixf = to_json_schema(&aixf_view().expect("aixf"), Some("BundleManifest"));
    assert_eq!(aixf["$ref"], "#/$defs/BundleManifest");
    assert!(aixf["$defs"]["BundleManifest"]["properties"]["ai-xf"].is_object());
    assert!(aixf["$defs"]["RelationshipType"].is_object());
}

#[test]
fn shacl_is_plausible_turtle() {
    for view in [okf_view().expect("okf"), aixf_view().expect("aixf")] {
        let ttl = to_shacl_turtle(&view);
        assert!(ttl.contains("sh:NodeShape"));
        assert!(ttl.contains("sh:targetClass okf:Concept"));
        assert!(ttl.contains("sh:path okf:conceptType"));
        assert!(ttl.contains("sh:severity sh:Warning"));
        assert!(
            !ttl.contains("AixfExtensions\n    a sh:NodeShape"),
            "mixins get no shape"
        );
        assert_plausible_turtle(&ttl);
    }
}

#[test]
fn owl_is_plausible_turtle() {
    for view in [okf_view().expect("okf"), aixf_view().expect("aixf")] {
        let ttl = to_owl_turtle(&view);
        assert!(ttl.contains("owl:Ontology"));
        assert!(ttl.contains("okf:AttestedComputation\n    a owl:Class"));
        assert!(ttl.contains("rdfs:subClassOf okf:Concept"));
        assert_plausible_turtle(&ttl);
    }
}

#[test]
fn markdown_docs_list_classes() {
    let md = to_markdown(&aixf_view().expect("aixf"));
    assert!(md.contains("### AixfConcept"));
    assert!(md.contains("### RelationshipType"));
    assert!(md.contains("| `ai-xf` |"));
}

#[test]
fn rdf_projection_of_revenue() {
    let triples = project_revenue();
    let subject = Term::Iri("https://acme.example/bundle/computations/revenue.md".into());
    let has =
        |s: &Term, p: &str, o: &Term| triples.iter().any(|t| &t.s == s && t.p == p && &t.o == o);
    assert!(has(
        &subject,
        RDF_TYPE,
        &Term::Iri(format!("{OKF}AttestedComputation"))
    ));
    assert!(has(&subject, RDF_TYPE, &Term::Iri(format!("{OKF}Concept"))));
    assert!(has(
        &subject,
        &format!("{OKF}conceptType"),
        &Term::string("Attested Computation")
    ));
    assert!(has(
        &subject,
        &format!("{OKF}runtime"),
        &Term::string("bigquery")
    ));
    assert_eq!(
        triples
            .iter()
            .filter(|t| t.s == subject && t.p == format!("{OKF}tags"))
            .count(),
        2
    );
    // Nested values are typed blank nodes; integers are xsd:integer.
    let sources: Vec<&Term> = triples
        .iter()
        .filter(|t| t.s == subject && t.p == format!("{OKF}sources"))
        .map(|t| &t.o)
        .collect();
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().all(|s| matches!(s, Term::Blank(_))));
    assert!(has(
        sources[1],
        RDF_TYPE,
        &Term::Iri(format!("{OKF}Source"))
    ));
    assert!(has(
        sources[1],
        &format!("{OKF}usage_count"),
        &Term::typed("5000", XSD_INTEGER)
    ));
    // The bare `verified` mapping is one verification event.
    assert_eq!(
        triples
            .iter()
            .filter(|t| t.s == subject && t.p == format!("{OKF}verified"))
            .count(),
        1
    );
}

#[test]
fn ntriples_lines_end_with_dot() {
    let nt = to_ntriples(&project_revenue());
    assert!(nt.lines().count() > 20);
    for line in nt.lines() {
        assert!(line.ends_with(" ."), "{line}");
        assert!(line.starts_with('<') || line.starts_with("_:"), "{line}");
    }
    assert!(nt.contains("<http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <https://w3id.org/okf/ns#AttestedComputation> ."));
    assert!(nt.contains("\"true\"^^<http://www.w3.org/2001/XMLSchema#boolean>"));
}

#[test]
fn rdf_projection_of_withheld_marker() {
    let view = aixf_view().expect("aixf");
    let fm = serde_json::json!({
        "type": "Claim",
        "sources": [{ "withheld": 2 }],
        "links": [{ "rel": "depends-on", "to": "x" }],
        "x-acme-owner": "team:x"
    });
    let mut triples = Vec::new();
    let mut counter = 0;
    project_instance(
        &view,
        "AixfConcept",
        Term::Blank("c".into()),
        &fm,
        &mut triples,
        &mut counter,
    );
    let aixf = "https://w3id.org/ai-xf/ns#";
    assert!(
        triples
            .iter()
            .any(|t| t.p == RDF_TYPE && t.o == Term::Iri(format!("{aixf}WithheldMarker")))
    );
    assert!(
        triples
            .iter()
            .any(|t| t.p == RDF_TYPE && t.o == Term::Iri(format!("{aixf}Link")))
    );
    assert!(
        triples
            .iter()
            .any(|t| t.p == format!("{aixf}withheld") && t.o == Term::typed("2", XSD_INTEGER))
    );
    assert!(
        !triples.iter().any(|t| t.p.contains("x-acme")),
        "extension keys are skipped"
    );
}
