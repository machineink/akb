// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
use std::path::PathBuf;

use akb_okf::bundle::{Bundle, InputFile};
use akb_okf::time::Instant;
use akb_rdf::jsonld::{bundle_jsonld, concept_jsonld, to_jsonld};
use akb_rdf::project::{ProjectOptions, Projection, parse_turtle, project_bundle, to_turtle};
use akb_rdf::vocab;
use oxrdf::dataset::CanonicalizationAlgorithm;
use oxrdf::{Graph, NamedNode, Triple};
use serde_json::{Value, json};

fn root(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn options() -> ProjectOptions {
    let mut opts = ProjectOptions::at(
        Instant::parse_okf("2026-08-01T00:00:00Z")
            .expect("instant")
            .0,
    );
    opts.include_body = true;
    opts
}

fn load(rel: &str) -> Bundle {
    akb_okf::fs::load(root(rel)).expect("load bundle")
}

/// Triples of a JSON-LD document, parsed by Oxigraph's JSON-LD parser from
/// the serialised text.
fn parse_jsonld(doc: &Value) -> Vec<Triple> {
    let text = serde_json::to_string_pretty(doc).expect("serialise");
    oxjsonld::JsonLdParser::new()
        .for_slice(text.as_bytes())
        .map(|q| {
            let q = q.unwrap_or_else(|e| panic!("invalid JSON-LD: {e}\n{text}"));
            Triple::new(q.subject, q.predicate, q.object)
        })
        .collect()
}

/// The graph of `triples` with canonical blank node labels.
fn canonical(triples: &[Triple]) -> Graph {
    let mut g: Graph = triples.iter().collect();
    g.canonicalize(CanonicalizationAlgorithm::Unstable);
    g
}

fn only_in(a: &Graph, b: &Graph) -> Vec<String> {
    let mut v: Vec<String> = a
        .iter()
        .filter(|t| !b.contains(*t))
        .map(|t| t.to_string())
        .collect();
    v.sort();
    v
}

fn assert_isomorphic(what: &str, expected: &[Triple], actual: &[Triple]) {
    let (e, a) = (canonical(expected), canonical(actual));
    assert!(
        e == a,
        "{what}: graphs differ\nmissing: {:#?}\nextra: {:#?}",
        only_in(&e, &a),
        only_in(&a, &e)
    );
}

/// `to_jsonld` round-trips: its JSON-LD parses to a graph isomorphic to the
/// projection's triples and to the Turtle serialisation's.
fn assert_round_trip(rel: &str) -> Projection {
    let p = project_bundle(&load(rel), &options()).expect("project");
    let doc = to_jsonld(&p);
    let from_jsonld = parse_jsonld(&doc);
    assert_eq!(
        from_jsonld.len(),
        p.triples.len(),
        "{rel}: one JSON-LD triple per projected triple"
    );
    assert_isomorphic(rel, &p.triples, &from_jsonld);
    let from_turtle = parse_turtle(&to_turtle(&p).expect("turtle")).expect("parse turtle");
    assert_isomorphic(rel, &from_turtle, &from_jsonld);
    p
}

#[test]
fn acme_retail_round_trips() {
    let p = assert_round_trip("testdata/upstream/acme_retail");
    assert!(
        p.triples
            .iter()
            .any(|t| t.predicate.as_str().starts_with(vocab::OKF_EXT)),
        "acme_retail has an extension key"
    );
}

#[test]
fn aixf_examples_round_trip() {
    assert_round_trip("testdata/aixf-examples");
}

#[test]
fn knowledge_round_trips() {
    assert_round_trip("knowledge");
}

#[test]
fn extension_bundle_round_trips_with_bare_extension_keys() {
    let b = extension_bundle();
    let p = project_bundle(&b, &options()).expect("project");
    let doc = to_jsonld(&p);
    assert_isomorphic("ext", &p.triples, &parse_jsonld(&doc));
    let text = doc.to_string();
    assert!(text.contains("\"x-acme-owner\":\"team:x\""), "{text}");
    assert!(text.contains("\"x-acme-weight\":3"), "{text}");
    assert!(
        text.contains("\"score\":{\"@value\":\"0.5\",\"@type\":\"xsd:double\"}"),
        "{text}"
    );
    assert!(text.contains("\"x-acme%3Aodd%20key\":\"v\""), "{text}");
}

fn extension_bundle() -> Bundle {
    Bundle::from_files(
        "ext",
        [
            InputFile::text("index.md", "---\nokf_version: \"0.3\"\ntitle: Ext\n---\n"),
            InputFile::text(
                "claims/c.md",
                "---\ntype: Table\ntitle: C\nx-acme-owner: team:x\n\"x-acme:odd key\": v\nokf: shadow\nx-acme-reviewers: [alice, bob]\nx-acme-review:\n  at: 2026-01-02T03:04:05Z\n  score: 0.5\n  passed: true\n  nested: { depth: 2 }\nsources:\n  - resource: r\n    usage_count: 7\n    x-acme-weight: 3\n---\n# C\nSee [d](d.md).\n",
            ),
            InputFile::text(
                "claims/d.md",
                "---\ntype: Table\ntitle: D\ntags: [x]\n---\n",
            ),
        ],
    )
}

fn knowledge_concept_doc(types: &[String]) -> (Projection, Value) {
    let b = load("knowledge");
    let p = project_bundle(&b, &options()).expect("project");
    let doc = concept_jsonld(&b, "computations/concepts-by-type", &options(), types)
        .expect("concept JSON-LD")
        .expect("concept exists");
    (p, doc)
}

#[test]
fn knowledge_concept_jsonld_is_typed_and_compacted() {
    let schema_class = "https://schema.org/SoftwareSourceCode".to_string();
    let (p, doc) = knowledge_concept_doc(std::slice::from_ref(&schema_class));
    let iri = p.concept_iri("computations/concepts-by-type");
    assert_eq!(doc["@id"], json!("bundle:computations/concepts-by-type"));
    assert_eq!(doc["@context"]["bundle"], json!(p.base));
    assert_eq!(doc["@context"]["@vocab"], json!(vocab::OKF_EXT));
    assert_eq!(
        doc["@type"],
        json!([
            "AixfAttestedComputation",
            "okf:AttestedComputation",
            "okf:Concept",
            schema_class
        ])
    );
    assert_eq!(
        doc["@context"]["AixfAttestedComputation"]["@id"],
        json!("aixf:AttestedComputation")
    );
    // Schema slots use their keys; derived facts are compact IRIs.
    assert_eq!(doc["title"], json!("Concepts by type"));
    assert_eq!(doc["type"], json!("Attested Computation"));
    assert_eq!(doc["tags"], json!(["computation", "rdf"]));
    assert_eq!(doc["okf:conceptId"], json!("computations/concepts-by-type"));
    assert_eq!(doc["okf:trustTier"], json!("unverified"));
    assert_eq!(doc["okf:stale"], json!(false));
    assert!(doc.get("okf:effectiveStatus").is_some());
    // Nested values are embedded with their class term.
    let params = doc["parameters"].as_array().expect("parameters");
    assert_eq!(params[0]["@type"], json!("Parameter"));
    assert_eq!(params[0]["name"], json!("type"));
    assert_eq!(params[0]["required"], json!(true));
    assert_eq!(doc["links"][0]["@type"], json!("TypedLink"));
    assert_eq!(doc["links"][0]["rel"], json!("derived-from"));
    // Links are @id references.
    let refs = doc["aixfrel:derived-from"].clone();
    assert!(
        refs.get("@id")
            .and_then(Value::as_str)
            .is_some_and(|s| s.starts_with("bundle:")),
        "{refs}"
    );
    assert!(doc["okf:linksTo"].to_string().contains("\"@id\":\"bundle:"));

    // The document's triples are the concept's projected triples (and the
    // nested values') plus the ontology type.
    let mut expected: Vec<Triple> = Vec::new();
    let mut frontier = vec![oxrdf::NamedOrBlankNode::from(NamedNode::new_unchecked(
        &iri,
    ))];
    while let Some(s) = frontier.pop() {
        for t in p.triples.iter().filter(|t| t.subject == s) {
            if let oxrdf::Term::BlankNode(b) = &t.object {
                frontier.push(b.clone().into());
            }
            expected.push(t.clone());
        }
    }
    expected.push(Triple::new(
        NamedNode::new_unchecked(&iri),
        NamedNode::new_unchecked(vocab::RDF_TYPE),
        NamedNode::new_unchecked(schema_class),
    ));
    assert_isomorphic("concept", &expected, &parse_jsonld(&doc));
}

#[test]
fn concept_jsonld_extension_keys_and_errors() {
    let b = extension_bundle();
    let doc = concept_jsonld(&b, "claims/c", &options(), &[])
        .expect("JSON-LD")
        .expect("exists");
    assert_eq!(doc["x-acme-owner"], json!("team:x"));
    assert_eq!(doc["x-acme-reviewers"], json!(["alice", "bob"]));
    assert_eq!(doc["x-acme-review"]["passed"], json!(true));
    assert_eq!(doc["x-acme-review"]["nested"]["depth"], json!(2));
    assert_eq!(doc["sources"][0]["x-acme-weight"], json!(3));
    assert_eq!(doc["sources"][0]["usage_count"], json!(7));
    // A key that is a context term is written as a compact IRI.
    assert_eq!(doc["okfx:okf"], json!("shadow"));
    assert_eq!(doc["okf:bodyLink"], json!({ "@id": "bundle:claims/d" }));
    let p = project_bundle(&b, &options()).expect("project");
    for t in parse_jsonld(&doc) {
        if t.subject.is_named_node() && !matches!(t.object, oxrdf::Term::BlankNode(_)) {
            assert!(p.triples.contains(&t), "{t} not projected");
        }
    }

    assert!(
        concept_jsonld(&b, "claims/missing", &options(), &[])
            .expect("ok")
            .is_none()
    );
    assert!(concept_jsonld(&b, "claims/c", &options(), &["not an iri".into()]).is_err());
}

#[test]
fn bundle_jsonld_lists_concepts() {
    let b = load("testdata/upstream/acme_retail");
    let p = project_bundle(&b, &options()).expect("project");
    let doc = bundle_jsonld(&b, &options()).expect("bundle JSON-LD");
    assert_eq!(doc["@id"], json!(p.base));
    assert_eq!(doc["@type"], json!("okf:Bundle"));
    let concepts = doc["okf:hasConcept"].as_array().expect("concepts");
    assert_eq!(concepts.len(), b.concepts.len());
    let rev = concepts
        .iter()
        .find(|c| c["okf:conceptId"] == json!("computations/revenue-ytd"))
        .expect("revenue-ytd");
    assert_eq!(rev["@id"], json!("bundle:computations/revenue-ytd"));
    assert_eq!(rev["@type"], json!(["AttestedComputation", "okf:Concept"]));
    assert!(rev["title"].is_string());
    assert_eq!(rev["type"], json!("Attested Computation"));
    assert!(rev.get("okf:trustTier").is_none());
    let triples = parse_jsonld(&doc);
    assert!(triples.len() > concepts.len() * 3);
    for t in &triples {
        assert!(p.triples.contains(t), "{t} not projected");
    }
}

#[test]
fn context_namespace_matches_vocab() {
    assert_eq!(
        akb_linkml::gen_jsonld_context::OKF_EXT_NAMESPACE,
        vocab::OKF_EXT
    );
}
