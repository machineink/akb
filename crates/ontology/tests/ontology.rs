// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::path::{Path, PathBuf};

use akb_okf::time::Instant;
use akb_ontology::coverage::{RULE_DEPRECATED_CLASS, RULE_UNKNOWN_CLASS, RULE_UNMAPPED_TYPE};
use akb_ontology::{
    CONFIG_PATH, MappingStatus, OntologyError, OntologyFormat, OntologyManager, diff,
    enrich_projection, ontology_triples, register_rules,
};
use akb_rdf::project::{ProjectOptions, parse_turtle, project_bundle};
use akb_rdf::sparql::{self, Engine, QueryOutput};

const TABLE_TYPE: &str = "BigQuery Table";

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("mkdir");
    for entry in fs::read_dir(from).expect("read_dir") {
        let entry = entry.expect("entry");
        let dest = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), &dest).expect("copy");
        }
    }
}

fn acme_copy() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("acme_retail");
    copy_dir(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/upstream/acme_retail"),
        &root,
    );
    (tmp, root)
}

#[test]
fn import_map_check_and_export_on_acme() {
    register_rules();
    let (_tmp, root) = acme_copy();
    let bundle = akb_okf::fs::load(&root).expect("load");
    let mut mgr = OntologyManager::open(&root).expect("open");
    assert!(mgr.list().is_empty());

    let s = mgr.import("dcat", None, None).expect("import dcat");
    assert_eq!(
        (s.prefix.as_str(), s.iri.as_str()),
        ("dcat", "http://www.w3.org/ns/dcat#")
    );
    assert!(s.classes >= 9 && s.properties >= 20, "{s:?}");
    assert!(root.join(".okf/ontologies/dcat.ttl").is_file());
    assert!(root.join(CONFIG_PATH).is_file());
    // The registry lives in a dot path, so it is not part of the bundle.
    assert_eq!(
        akb_okf::fs::load(&root).expect("reload").concepts.len(),
        bundle.concepts.len()
    );

    let m = mgr.map(TABLE_TYPE, "dcat:Dataset", false).expect("map");
    assert_eq!(m.class_iri, "http://www.w3.org/ns/dcat#Dataset");
    assert!(m.known && !m.deprecated);
    assert_eq!(m.label.as_deref(), Some("Dataset"));

    // Errors without force.
    assert!(matches!(
        mgr.map("Metric", "dcat:NoSuchClass", false),
        Err(OntologyError::UnknownClass(_))
    ));
    assert!(matches!(
        mgr.map("Metric", "nope:Thing", false),
        Err(OntologyError::UnknownPrefix(_))
    ));
    assert!(matches!(
        mgr.map("Metric", "dcat:distribution", false),
        Err(OntologyError::NotAClass(_))
    ));
    assert!(matches!(
        mgr.map(" ", "dcat:Dataset", false),
        Err(OntologyError::EmptyType)
    ));

    // Persisted and reloaded.
    let mgr2 = OntologyManager::open(&root).expect("reopen");
    assert_eq!(mgr2.config(), mgr.config());
    assert_eq!(
        mgr2.class_iri_for_type("bigquery table").as_deref(),
        Some("http://www.w3.org/ns/dcat#Dataset")
    );

    let report = mgr.check(&bundle);
    let table = report
        .types
        .iter()
        .find(|t| t.type_name == TABLE_TYPE)
        .expect("table type");
    assert_eq!(table.status, MappingStatus::Mapped);
    assert_eq!(table.concept_ids, vec!["tables/orders"]);
    for t in report.types.iter().filter(|t| t.type_name != TABLE_TYPE) {
        assert_eq!(t.status, MappingStatus::Unmapped, "{}", t.type_name);
    }
    assert_eq!(report.unmapped_count, report.types.len() - 1);
    assert_eq!(
        report.coverage_pct,
        (1000.0 / report.types.len() as f64).round() / 10.0
    );
    let findings = report.findings();
    assert_eq!(findings.len(), report.unmapped_count);
    assert!(
        findings
            .iter()
            .all(|f| f.rule == RULE_UNMAPPED_TYPE && f.severity == akb_okf::rules::Severity::Info)
    );
    assert!(akb_okf::rules::known(RULE_UNMAPPED_TYPE));
    let json = serde_json::to_value(&report).expect("json");
    assert_eq!(json["types"][0]["status"], serde_json::json!("unmapped"));

    // Forced mapping to an unknown class is reported.
    mgr.map("Skill", "dcat:NoSuchClass", true).expect("forced");
    let report = mgr.check(&bundle);
    assert_eq!(
        report
            .types
            .iter()
            .find(|t| t.type_name == "Skill")
            .map(|t| t.status),
        Some(MappingStatus::UnknownClass)
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|f| f.rule == RULE_UNKNOWN_CLASS && f.concept_id == "skills/run-on-bq")
    );
    assert_eq!(
        mgr.unmap("skill").expect("unmap").as_deref(),
        Some("dcat:NoSuchClass")
    );
    assert_eq!(mgr.unmap("Skill").expect("unmap again"), None);

    // Exports parse as Turtle.
    let skos = mgr.export_skos(&bundle).expect("skos");
    let triples = parse_turtle(&skos).expect("skos parses");
    assert!(triples.iter().any(|t| t.predicate.as_str()
        == "http://www.w3.org/2004/02/skos/core#exactMatch"
        && t.object.to_string() == "<http://www.w3.org/ns/dcat#Dataset>"));
    assert!(skos.contains("skos:ConceptScheme"));
    assert!(
        triples
            .iter()
            .any(|t| t.subject.to_string() == "<urn:okf:acme_retail/tag/finance>")
    );
    let owl = mgr.export_owl(&bundle).expect("owl");
    let triples = parse_turtle(&owl).expect("owl parses");
    assert!(triples.iter().any(|t| t.predicate.as_str()
        == "http://www.w3.org/2000/01/rdf-schema#subClassOf"
        && t.object.to_string() == "<http://www.w3.org/ns/dcat#Dataset>"));

    // Show and term search.
    let details = mgr.show("dcat").expect("show");
    assert_eq!(
        details.ontology_iri.as_deref(),
        Some("http://www.w3.org/ns/dcat")
    );
    assert_eq!(details.mapped_types, vec![TABLE_TYPE]);
    let hits = mgr
        .terms(Some("dcat"), Some("DOWNLOAD"), false, 0)
        .expect("terms");
    assert!(
        hits.iter().any(|h| h.curie == "dcat:downloadURL"),
        "{hits:?}"
    );
    let classes = mgr.terms(None, None, true, 3).expect("terms");
    assert_eq!(classes.len(), 3);
    assert!(matches!(
        mgr.terms(Some("nope"), None, false, 0),
        Err(OntologyError::UnknownOntology(_))
    ));

    // Removing the ontology leaves the mapping dangling.
    let removed = mgr.remove("dcat").expect("remove");
    assert!(removed.file_removed);
    assert_eq!(removed.dangling_types, vec![TABLE_TYPE]);
    assert!(!root.join(".okf/ontologies/dcat.ttl").exists());
    assert_eq!(
        mgr.check(&bundle)
            .types
            .iter()
            .find(|t| t.type_name == TABLE_TYPE)
            .map(|t| t.status),
        Some(MappingStatus::UnknownClass)
    );
}

#[test]
fn suggestions_rank_plausible_classes() {
    let (_tmp, root) = acme_copy();
    let bundle = akb_okf::fs::load(&root).expect("load");
    let mut mgr = OntologyManager::open(&root).expect("open");
    for b in ["dcat", "dcterms", "schema", "prov"] {
        mgr.import(b, None, None).expect("import");
    }
    let policy = mgr.suggest(&bundle, Some("Policy"), 5);
    assert_eq!(policy[0].count, 2);
    assert_eq!(
        policy[0].candidates.first().map(|c| c.curie.as_str()),
        Some("dcterms:Policy"),
        "{policy:#?}"
    );
    let metric = mgr.suggest(&bundle, Some("Metric"), 5);
    assert!(
        metric[0]
            .candidates
            .iter()
            .any(|c| c.curie == "schema:StatisticalVariable"),
        "{metric:#?}"
    );
    let table = mgr.suggest(&bundle, Some(TABLE_TYPE), 5);
    assert!(
        table[0]
            .candidates
            .iter()
            .take(3)
            .any(|c| c.curie == "schema:Table"),
        "{table:#?}"
    );
    // Without a type: every unmapped type of the bundle.
    let all = mgr.suggest(&bundle, None, 3);
    assert_eq!(all.len(), mgr.check(&bundle).types.len());
    assert!(all.iter().all(|s| s.candidates.len() <= 3));
}

#[test]
fn overrides_enrichment_and_sparql_with_ontologies() {
    register_rules();
    let (_tmp, root) = acme_copy();
    fs::write(
        root.join("policies/override.md"),
        "---\ntype: Policy\ntitle: Override\nx-okf-class: prov:Plan\n---\n",
    )
    .expect("write");
    fs::write(
        root.join("policies/bad-override.md"),
        "---\ntype: Policy\nx-okf-class: prov:Nope\n---\n",
    )
    .expect("write");
    let bundle = akb_okf::fs::load(&root).expect("load");
    let mut mgr = OntologyManager::open(&root).expect("open");
    mgr.import("dcat", None, None).expect("dcat");
    mgr.import("prov", None, None).expect("prov");
    mgr.map(TABLE_TYPE, "dcat:Dataset", false).expect("map");

    let report = mgr.check(&bundle);
    let ov: Vec<_> = report
        .overrides
        .iter()
        .map(|o| (o.concept_id.as_str(), o.status))
        .collect();
    assert_eq!(
        ov,
        vec![
            ("policies/bad-override", MappingStatus::UnknownClass),
            ("policies/override", MappingStatus::Mapped)
        ]
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|f| f.rule == RULE_UNKNOWN_CLASS && f.concept_id == "policies/bad-override")
    );

    let mut p =
        project_bundle(&bundle, &ProjectOptions::at(Instant::from_secs(0))).expect("project");
    let added = enrich_projection(&mgr, &bundle, &mut p);
    // Unknown classes are still added (the check reports them); only invalid IRIs are skipped.
    assert_eq!(added, 3);
    let typed = |id: &str, class: &str| {
        p.triples.iter().any(|t| {
            t.subject.to_string() == format!("<{}>", p.concept_iri(id))
                && t.predicate.as_str() == "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"
                && t.object.to_string() == format!("<{class}>")
        })
    };
    assert!(typed("tables/orders", "http://www.w3.org/ns/dcat#Dataset"));
    assert!(typed("policies/override", "http://www.w3.org/ns/prov#Plan"));
    assert!(typed(
        "policies/bad-override",
        "http://www.w3.org/ns/prov#Nope"
    ));

    let ontologies = ontology_triples(&mgr).expect("ontology triples");
    assert_eq!(ontologies.len(), 2);
    let q = "SELECT ?c ?label WHERE { ?c a ?cls . ?cls rdfs:label ?label . FILTER(STRSTARTS(STR(?cls), STR(dcat:))) }";
    let q = format!("PREFIX dcat: <http://www.w3.org/ns/dcat#>\n{q}");
    let out = sparql::query(Engine::Oxigraph, &p, &ontologies, &q).expect("query");
    let QueryOutput::Select(s) = out else {
        panic!("select expected")
    };
    assert_eq!(s.results.bindings.len(), 1);
    assert_eq!(s.results.bindings[0]["label"].value, "Dataset");
}

#[test]
fn deprecated_classes_and_rdf_xml_import() {
    let (_tmp, root) = acme_copy();
    let bundle = akb_okf::fs::load(&root).expect("load");
    let file = root.join("../finance.owl");
    fs::write(
        &file,
        r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#" xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="http://example.org/fin"><rdfs:label>Finance</rdfs:label><owl:versionInfo>2</owl:versionInfo></owl:Ontology>
  <owl:Class rdf:about="http://example.org/fin#Metric"><rdfs:label>Metric</rdfs:label></owl:Class>
  <owl:Class rdf:about="http://example.org/fin#Measure"><rdfs:label>Measure</rdfs:label><owl:deprecated rdf:datatype="http://www.w3.org/2001/XMLSchema#boolean">true</owl:deprecated></owl:Class>
  <owl:ObjectProperty rdf:about="http://example.org/fin#measures"/>
</rdf:RDF>"#,
    )
    .expect("write");
    let mut mgr = OntologyManager::open(&root).expect("open");
    let s = mgr
        .import(file.to_str().expect("utf-8 path"), Some("fin"), None)
        .expect("import rdf/xml");
    assert_eq!(s.iri, "http://example.org/fin#");
    assert_eq!((s.classes, s.properties), (2, 1));
    assert_eq!(s.version.as_deref(), Some("2"));
    assert!(root.join(".okf/ontologies/fin.rdf").is_file());
    assert!(
        OntologyManager::open(&root)
            .expect("reopen")
            .ontology("fin")
            .is_ok()
    );

    mgr.map("Metric", "fin:Measure", false)
        .expect("deprecated classes are known");
    mgr.map("Policy", "<http://example.org/fin#Metric>", false)
        .expect("IRI form");
    let report = mgr.check(&bundle);
    let status = |t: &str| {
        report
            .types
            .iter()
            .find(|x| x.type_name == t)
            .map(|x| x.status)
    };
    assert_eq!(status("Metric"), Some(MappingStatus::DeprecatedClass));
    assert_eq!(status("Policy"), Some(MappingStatus::Mapped));
    assert!(
        report
            .findings()
            .iter()
            .any(|f| f.rule == RULE_DEPRECATED_CLASS)
    );
    let top = mgr.suggest(&bundle, Some("Metric"), 2);
    assert_eq!(top[0].candidates[0].curie, "fin:Metric");
    assert!(matches!(
        mgr.import("no-such-source", None, None),
        Err(OntologyError::SourceNotFound(_))
    ));
    assert!(matches!(
        mgr.import("dcat", Some("9bad"), None),
        Err(OntologyError::InvalidPrefix(_))
    ));
}

#[test]
fn diff_of_two_versions() {
    let old = r#"@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix ex: <http://ex.org/v#> .
ex:A a owl:Class ; rdfs:label "A" .
ex:B a owl:Class ; rdfs:label "Bee" ; rdfs:subClassOf ex:A .
ex:C a owl:Class .
ex:p a owl:ObjectProperty .
"#;
    let new = r#"@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix ex: <http://ex.org/v#> .
ex:A a owl:Class ; rdfs:label "A" ; owl:deprecated true .
ex:B a owl:Class ; rdfs:label "B" ; rdfs:subClassOf ex:D .
ex:D a owl:Class .
ex:q a owl:DatatypeProperty .
"#;
    let d = diff(old, new, OntologyFormat::Turtle).expect("diff");
    assert_eq!(d.added_classes, vec!["http://ex.org/v#D"]);
    assert_eq!(d.removed_classes, vec!["http://ex.org/v#C"]);
    assert_eq!(d.added_properties, vec!["http://ex.org/v#q"]);
    assert_eq!(d.removed_properties, vec!["http://ex.org/v#p"]);
    assert_eq!(d.relabelled.len(), 1);
    assert_eq!(
        (
            d.relabelled[0].old.as_deref(),
            d.relabelled[0].new.as_deref()
        ),
        (Some("Bee"), Some("B"))
    );
    assert_eq!(d.newly_deprecated, vec!["http://ex.org/v#A"]);
    assert_eq!(d.hierarchy_changes.len(), 1);
    assert_eq!(
        d.hierarchy_changes[0].added_parents,
        vec!["http://ex.org/v#D"]
    );
    assert_eq!(
        d.hierarchy_changes[0].removed_parents,
        vec!["http://ex.org/v#A"]
    );
    assert!(
        diff(old, old, OntologyFormat::Turtle)
            .expect("same")
            .is_empty()
    );
    let json = serde_json::to_value(&d).expect("json");
    assert!(json["hierarchy_changes"].is_array());
}
