// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! OWL 2 ontology (Turtle) from a [`SchemaView`].
//!
//! - the root schema is an `owl:Ontology` (`owl:versionInfo`, `owl:imports`
//!   of the imported schema IRIs other than `linkml:types`);
//! - each class is an `owl:Class` with `rdfs:subClassOf` its `is_a` parent
//!   and mixins;
//! - each slot IRI (global slots and attributes, deduplicated by IRI) is an
//!   `owl:ObjectProperty` when every definition has a class range, else an
//!   `owl:DatatypeProperty`; `rdfs:range` is given only when all definitions
//!   agree;
//! - a closed enum is an `rdfs:Datatype` equivalent to `owl:oneOf` its
//!   values; an open-vocabulary enum (annotation `open_vocabulary`) is
//!   `xsd:string` with its values listed in `rdfs:comment`.

use crate::load::LINKML_TYPES_ID;
use crate::model::SlotDefinition;
use crate::rdf::{TurtlePrefixes, quote_literal};
use crate::view::{RangeKind, SchemaView};

const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

/// Generate an OWL ontology for `view`, as Turtle.
pub fn to_owl_turtle(view: &SchemaView) -> String {
    let mut prefixes = TurtlePrefixes::default();
    prefixes.add("owl", "http://www.w3.org/2002/07/owl#");
    prefixes.add("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#");
    prefixes.add("rdfs", "http://www.w3.org/2000/01/rdf-schema#");
    prefixes.add("xsd", "http://www.w3.org/2001/XMLSchema#");
    prefixes.add_all(view.prefixes());

    let mut body = String::new();
    let schema = view.schema();
    let mut onto: Vec<(String, String)> = vec![("a".into(), "owl:Ontology".into())];
    onto.push((
        "rdfs:label".into(),
        quote_literal(schema.title.as_deref().unwrap_or(&schema.name)),
    ));
    if let Some(d) = &schema.description {
        onto.push(("rdfs:comment".into(), quote_literal(d)));
    }
    if let Some(v) = &schema.version {
        onto.push(("owl:versionInfo".into(), quote_literal(v)));
    }
    for imported in view
        .imported_schemas()
        .iter()
        .filter(|s| s.id != LINKML_TYPES_ID && !s.id.is_empty())
    {
        onto.push(("owl:imports".into(), prefixes.iri(&imported.id)));
    }
    write_block(&mut body, &prefixes.iri(&schema.id), &onto);

    for class in view.all_classes() {
        let Some(iri) = view.class_uri(&class.name) else {
            continue;
        };
        let mut preds: Vec<(String, String)> = vec![
            ("a".into(), "owl:Class".into()),
            ("rdfs:label".into(), quote_literal(&class.name)),
        ];
        if let Some(d) = &class.description {
            preds.push(("rdfs:comment".into(), quote_literal(d)));
        }
        for parent in class.is_a.iter().chain(class.mixins.iter()) {
            if let Some(p) = view.class_uri(parent) {
                preds.push(("rdfs:subClassOf".into(), prefixes.iri(&p)));
            }
        }
        if let Some(d) = &class.deprecated {
            preds.push(("owl:deprecated".into(), "true".into()));
            preds.push((
                "rdfs:comment".into(),
                quote_literal(&format!("Deprecated: {d}")),
            ));
        }
        write_block(&mut body, &prefixes.iri(&iri), &preds);
    }

    // Collect every slot definition (global slots and class-induced ones) by IRI.
    let mut by_iri: Vec<(String, Vec<SlotDefinition>)> = Vec::new();
    let mut add =
        |iri: String, slot: SlotDefinition| match by_iri.iter_mut().find(|(i, _)| *i == iri) {
            Some((_, defs)) => defs.push(slot),
            None => by_iri.push((iri, vec![slot])),
        };
    for slot in view.all_slots() {
        if let Some(iri) = view.slot_uri(&slot.name) {
            let mut s = slot.clone();
            if s.range.is_none() && s.any_of.is_empty() {
                s.range = view
                    .schema()
                    .default_range
                    .clone()
                    .or_else(|| Some("string".into()));
            }
            add(iri, s);
        }
    }
    for class in view.all_classes() {
        for slot in view.induced_slots(&class.name) {
            if let Some(iri) = slot.slot_uri.clone() {
                add(iri, slot);
            }
        }
    }
    for (iri, defs) in &by_iri {
        let ranges: Vec<Vec<String>> = defs.iter().map(slot_ranges).collect();
        let kinds: Vec<RangeKind> = ranges
            .iter()
            .flatten()
            .map(|r| view.range_kind(r))
            .collect();
        let object = !kinds.is_empty() && kinds.iter().all(|k| matches!(k, RangeKind::Class(_)));
        let mut preds: Vec<(String, String)> = vec![(
            "a".into(),
            if object {
                "owl:ObjectProperty".into()
            } else {
                "owl:DatatypeProperty".into()
            },
        )];
        let first = &defs[0];
        preds.push(("rdfs:label".into(), quote_literal(first.key())));
        if let Some(d) = defs.iter().find_map(|d| d.description.as_ref()) {
            preds.push(("rdfs:comment".into(), quote_literal(d)));
        }
        let range_iris: Vec<Option<String>> = kinds.iter().map(|k| range_iri(view, k)).collect();
        let single_range = ranges.iter().all(|r| r.len() == 1);
        if single_range
            && let Some(Some(r)) = range_iris.first()
            && range_iris.iter().all(|x| x.as_deref() == Some(r.as_str()))
        {
            preds.push(("rdfs:range".into(), prefixes.iri(r)));
        }
        if defs.iter().any(|d| d.deprecated.is_some()) {
            preds.push(("owl:deprecated".into(), "true".into()));
        }
        write_block(&mut body, &prefixes.iri(iri), &preds);
    }

    for e in view.all_enums() {
        let Some(iri) = view.enum_uri(&e.name) else {
            continue;
        };
        let values: Vec<String> = e.permissible_values.keys().map(quote_literal).collect();
        let mut preds: Vec<(String, String)> = vec![
            ("a".into(), "rdfs:Datatype".into()),
            ("rdfs:label".into(), quote_literal(&e.name)),
        ];
        if let Some(d) = &e.description {
            preds.push(("rdfs:comment".into(), quote_literal(d)));
        }
        if e.is_open_vocabulary() {
            preds.push(("owl:equivalentClass".into(), "xsd:string".into()));
            let listed: Vec<&str> = e.permissible_values.keys().collect();
            preds.push((
                "rdfs:comment".into(),
                quote_literal(&format!(
                    "Open vocabulary; known values: {}",
                    listed.join(", ")
                )),
            ));
        } else {
            preds.push((
                "owl:equivalentClass".into(),
                format!("[ a rdfs:Datatype ; owl:oneOf ( {} ) ]", values.join(" ")),
            ));
        }
        write_block(&mut body, &prefixes.iri(&iri), &preds);
    }
    format!("{}\n{body}", prefixes.header())
}

fn slot_ranges(slot: &SlotDefinition) -> Vec<String> {
    if slot.any_of.is_empty() {
        slot.range.iter().cloned().collect()
    } else {
        slot.any_of.iter().filter_map(|a| a.range.clone()).collect()
    }
}

fn range_iri(view: &SchemaView, kind: &RangeKind) -> Option<String> {
    match kind {
        RangeKind::Class(c) => view.class_uri(c),
        RangeKind::Enum(e) => {
            if view.get_enum(e).is_some_and(|d| d.is_open_vocabulary()) {
                Some(XSD_STRING.into())
            } else {
                view.enum_uri(e)
            }
        }
        RangeKind::Type { base, .. } => Some(base.rdf_datatype().to_string()),
        RangeKind::Unknown(_) => None,
    }
}

fn write_block(out: &mut String, subject: &str, preds: &[(String, String)]) {
    out.push_str(subject);
    out.push('\n');
    let lines: Vec<String> = preds.iter().map(|(p, o)| format!("    {p} {o}")).collect();
    out.push_str(&lines.join(" ;\n"));
    out.push_str(" .\n\n");
}
