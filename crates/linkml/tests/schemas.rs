// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The embedded OKF and AI-XF schemas load and resolve.

use akb_linkml::{
    DefaultImportResolver, RangeKind, SchemaDefinition, SchemaView, aixf_view, okf_schema_source,
    okf_view,
};

fn assert_everything_resolves(view: &SchemaView) {
    for class in view.all_classes() {
        assert!(
            view.class_uri(&class.name).is_some(),
            "class uri {}",
            class.name
        );
        for slot in view.induced_slots(&class.name) {
            let uri = slot.slot_uri.as_deref().unwrap_or_default();
            assert!(
                uri.starts_with("http"),
                "{}.{} slot_uri {uri}",
                class.name,
                slot.name
            );
            let ranges: Vec<String> = if slot.any_of.is_empty() {
                slot.range.iter().cloned().collect()
            } else {
                slot.any_of.iter().filter_map(|a| a.range.clone()).collect()
            };
            assert!(
                !ranges.is_empty(),
                "{}.{} has no range",
                class.name,
                slot.name
            );
            for r in ranges {
                assert!(
                    !matches!(view.range_kind(&r), RangeKind::Unknown(_)),
                    "{}.{} range {r}",
                    class.name,
                    slot.name
                );
            }
        }
    }
    for e in view.all_enums() {
        assert!(view.enum_uri(&e.name).is_some());
        assert!(
            !view.permissible_values(&e.name).is_empty(),
            "enum {} has values",
            e.name
        );
    }
    for t in view.all_types() {
        assert!(view.type_base(&t.name).is_some(), "type {}", t.name);
    }
}

#[test]
fn okf_schema_loads_and_resolves() {
    let view = okf_view().expect("okf schema");
    assert_eq!(view.schema().name, "okf");
    assert_eq!(view.schema().version.as_deref(), Some("0.3"));
    for c in [
        "Concept",
        "AttestedComputation",
        "Parameter",
        "Executor",
        "Attester",
        "Source",
        "UsageWindow",
        "GenerationEvent",
        "VerificationEvent",
        "BundleMetadata",
    ] {
        assert!(view.class(c).is_some(), "class {c}");
    }
    assert_everything_resolves(&view);
    assert_eq!(
        view.class_uri("Concept").as_deref(),
        Some("https://w3id.org/okf/ns#Concept")
    );
    assert_eq!(
        view.slot_uri("type").as_deref(),
        Some("https://w3id.org/okf/ns#conceptType")
    );
    assert_eq!(
        view.slot_uri("title").as_deref(),
        Some("http://purl.org/dc/terms/title")
    );
    assert_eq!(view.expand_curie("okf:Foo"), "https://w3id.org/okf/ns#Foo");
    assert_eq!(view.tree_root().as_deref(), Some("Concept"));
}

#[test]
fn aixf_schema_loads_and_resolves() {
    let view = aixf_view().expect("aixf schema");
    assert_eq!(view.schema().name, "aixf");
    assert_eq!(
        view.imported_schemas()
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["types", "okf"]
    );
    for c in [
        "Concept",
        "AixfConcept",
        "TypedLink",
        "WithheldMarker",
        "MediaObject",
        "BundleManifest",
        "FederationManifest",
    ] {
        assert!(view.class(c).is_some(), "class {c}");
    }
    assert_everything_resolves(&view);
    assert_eq!(view.tree_root().as_deref(), Some("AixfConcept"));
    assert_eq!(
        view.class_uri("AixfConcept").as_deref(),
        Some("https://w3id.org/ai-xf/ns#Concept")
    );
    // Induced slots of AixfConcept include OKF's and AI-XF's.
    let names: Vec<String> = view
        .induced_slots("AixfConcept")
        .into_iter()
        .map(|s| s.name)
        .collect();
    for n in [
        "type",
        "sources",
        "verified",
        "id",
        "aliases",
        "provenance",
        "links",
        "media",
    ] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    // `ai_xf` is written `ai-xf` in instances.
    let ai_xf = view.induced_slot("BundleManifest", "ai_xf").expect("ai_xf");
    assert_eq!(ai_xf.key(), "ai-xf");
    assert!(ai_xf.is_required());
}

#[test]
fn relationship_type_carries_inverses() {
    let view = aixf_view().expect("aixf schema");
    let e = view.get_enum("RelationshipType").expect("enum");
    assert!(e.is_open_vocabulary());
    for (text, pv) in e.permissible_values.iter() {
        let inverse = pv
            .annotations
            .get("inverse")
            .and_then(|v| v.as_str())
            .expect("inverse annotation");
        let back = view
            .permissible_value("RelationshipType", inverse)
            .expect("inverse is a value");
        assert_eq!(
            back.annotations.get("inverse").and_then(|v| v.as_str()),
            Some(text),
            "inverse of {inverse}"
        );
    }
    let symmetric: Vec<&str> = e
        .permissible_values
        .iter()
        .filter(|(_, pv)| pv.annotations.get("symmetric").and_then(|v| v.as_bool()) == Some(true))
        .map(|(t, _)| t)
        .collect();
    assert_eq!(symmetric, vec!["relates-to", "contradicts"]);
    for rel in [
        "depicts",
        "remediated-by",
        "discussed-in",
        "imported",
        "exported-to",
        "describes",
    ] {
        assert!(
            view.permissible_value("RelationshipType", rel).is_some(),
            "{rel}"
        );
    }
}

#[test]
fn attested_computation_induced_slots() {
    let view = okf_view().expect("okf schema");
    let slots = view.induced_slots("AttestedComputation");
    let names: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
    let concept: Vec<String> = view
        .induced_slots("Concept")
        .into_iter()
        .map(|s| s.name)
        .collect();
    for n in &concept {
        assert!(names.contains(&n.as_str()), "inherits {n}");
    }
    let runtime = slots.iter().find(|s| s.name == "runtime").expect("runtime");
    assert!(runtime.is_required());
    assert!(
        !view
            .induced_slot("Concept", "type")
            .map(|s| s.is_multivalued())
            .unwrap_or(true)
    );
    assert_eq!(
        view.class_ancestors("AttestedComputation"),
        vec!["AttestedComputation", "Concept"]
    );
    // Source refines `resource` as required; Concept does not.
    assert!(
        view.induced_slot("Source", "resource")
            .expect("resource")
            .is_required()
    );
    assert!(
        !view
            .induced_slot("Concept", "resource")
            .expect("resource")
            .is_required()
    );
}

#[test]
fn class_for_okf_type_picks_most_specific() {
    let okf = okf_view().expect("okf");
    assert_eq!(
        okf.class_for_okf_type("Attested Computation").as_deref(),
        Some("AttestedComputation")
    );
    assert_eq!(
        okf.class_for_okf_type("BigQuery Table").as_deref(),
        Some("Concept")
    );
    let aixf = aixf_view().expect("aixf");
    assert_eq!(
        aixf.class_for_okf_type("Attested Computation").as_deref(),
        Some("AixfAttestedComputation")
    );
    assert_eq!(
        aixf.class_for_okf_type("System").as_deref(),
        Some("AixfConcept")
    );
}

#[test]
fn okf_schema_parses_standalone() {
    let schema = SchemaDefinition::from_yaml_str(okf_schema_source()).expect("parse");
    assert_eq!(schema.id, "https://w3id.org/okf/schema");
    assert_eq!(schema.default_prefix.as_deref(), Some("okf"));
    assert_eq!(
        schema.prefixes.get("okf").map(String::as_str),
        Some("https://w3id.org/okf/ns#")
    );
    let view = SchemaView::new(schema, &DefaultImportResolver).expect("view");
    assert!(view.get_type("OkfTimestamp").is_some());
    assert!(view.get_type("integer").is_some());
}
