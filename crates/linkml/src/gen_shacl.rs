// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! SHACL Core shapes (Turtle) from a [`SchemaView`].
//!
//! The shapes validate the triples produced by [`crate::rdf::project_instance`]:
//!
//! - one `sh:NodeShape` per class that is neither abstract nor a mixin, with
//!   `sh:targetClass` = the class IRI. Instances are typed with their whole
//!   `is_a` chain, so a shape only repeats a slot when its induced definition
//!   differs from the `is_a` parent's (new slots, `slot_usage` refinements);
//! - per slot a property shape with `sh:path` = the induced `slot_uri`,
//!   `sh:minCount 1` for required slots and `sh:maxCount 1` for
//!   single-valued slots (`sh:severity sh:Violation`), and value constraints:
//!   `sh:datatype` (see [`crate::view::BaseType::rdf_datatype`]) with
//!   `sh:pattern` for types, `sh:in` for enums, `sh:nodeKind` +
//!   `sh:class` for class ranges, `sh:minInclusive` / `sh:maxInclusive`,
//!   and `sh:or` for `any_of`;
//! - recommended slots get a separate `sh:minCount 1` shape at
//!   `sh:severity sh:Warning`; open-vocabulary enums put their `sh:in` in a
//!   separate `sh:Warning` shape; deprecated slots get a `sh:maxCount 0`
//!   `sh:Warning` shape;
//! - nested class values are validated by their own class's targeted shape.
//!   `sh:class` is omitted where a descendant class widens the slot with
//!   `any_of` (AI-XF withheld markers in `sources`), since the descendant's
//!   instances are also instances of this class.

use crate::model::SlotDefinition;
use crate::rdf::{TurtlePrefixes, quote_literal};
use crate::view::{RangeKind, SchemaView};

const SH: &str = "http://www.w3.org/ns/shacl#";

/// Generate SHACL Core shapes for every concrete class of `view`, as Turtle.
pub fn to_shacl_turtle(view: &SchemaView) -> String {
    let mut prefixes = TurtlePrefixes::default();
    prefixes.add("sh", SH);
    prefixes.add("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#");
    prefixes.add("rdfs", "http://www.w3.org/2000/01/rdf-schema#");
    prefixes.add("xsd", "http://www.w3.org/2001/XMLSchema#");
    prefixes.add_all(view.prefixes());
    let schema_names: Vec<&str> = view
        .imported_schemas()
        .iter()
        .chain(std::iter::once(view.schema()))
        .filter(|s| !s.classes.is_empty())
        .map(|s| s.name.as_str())
        .collect();
    for name in schema_names {
        if let Some(ns) = shape_namespace(view, name) {
            prefixes.add(&format!("{name}sh"), &ns);
        }
    }

    let mut body = String::new();
    for class in view.all_classes().filter(|c| has_shape(view, &c.name)) {
        let Some(class_iri) = view.class_uri(&class.name) else {
            continue;
        };
        let Some(shape_iri) = shape_iri(view, &class.name) else {
            continue;
        };
        let mut preds: Vec<(String, String)> = vec![
            ("a".into(), "sh:NodeShape".into()),
            ("rdfs:label".into(), quote_literal(&class.name)),
        ];
        if let Some(d) = &class.description {
            preds.push(("rdfs:comment".into(), quote_literal(d)));
        }
        preds.push(("sh:targetClass".into(), prefixes.iri(&class_iri)));
        let parent = class.is_a.as_deref().filter(|p| has_shape(view, p));
        for slot in view.induced_slots(&class.name) {
            if let Some(p) = parent
                && view
                    .induced_slot(p, &slot.name)
                    .is_some_and(|ps| same_constraints(&ps, &slot))
            {
                continue;
            }
            for shape in property_shapes(view, &prefixes, &class.name, &slot) {
                preds.push(("sh:property".into(), shape));
            }
        }
        body.push_str(&prefixes.iri(&shape_iri));
        body.push('\n');
        let lines: Vec<String> = preds.iter().map(|(p, o)| format!("    {p} {o}")).collect();
        body.push_str(&lines.join(" ;\n"));
        body.push_str(" .\n\n");
    }
    format!("{}\n{body}", prefixes.header())
}

/// Whether `class` gets a node shape (it exists and is neither abstract nor a mixin).
fn has_shape(view: &SchemaView, class: &str) -> bool {
    view.class(class)
        .is_some_and(|c| !c.is_abstract() && !c.is_mixin())
}

/// The namespace of the shapes of classes defined by schema `schema_name`: `<schema id>/shapes#`.
fn shape_namespace(view: &SchemaView, schema_name: &str) -> Option<String> {
    let schema = std::iter::once(view.schema())
        .chain(view.imported_schemas())
        .find(|s| s.name == schema_name)?;
    Some(format!(
        "{}/shapes#",
        schema.id.trim_end_matches(['/', '#'])
    ))
}

/// The IRI of the node shape of `class`: `<defining schema id>/shapes#<Class>`.
pub fn shape_iri(view: &SchemaView, class: &str) -> Option<String> {
    let c = view.class(class)?;
    let schema = c.from_schema.as_deref().unwrap_or(&view.schema().name);
    Some(format!("{}{}", shape_namespace(view, schema)?, c.name))
}

fn same_constraints(a: &SlotDefinition, b: &SlotDefinition) -> bool {
    let strip = |s: &SlotDefinition| SlotDefinition {
        domain_of: Vec::new(),
        description: None,
        ..s.clone()
    };
    strip(a) == strip(b)
}

/// Whether some other class inheriting from `class` widens `slot` with `any_of`.
fn widened_by_descendant(view: &SchemaView, class: &str, slot: &SlotDefinition) -> bool {
    slot.any_of.is_empty()
        && view.all_classes().any(|d| {
            d.name != class
                && view.is_descendant_of(&d.name, class)
                && view
                    .induced_slot(&d.name, &slot.name)
                    .is_some_and(|s| !s.any_of.is_empty())
        })
}

fn block(preds: &[(String, String)], indent: &str) -> String {
    let inner: Vec<String> = preds
        .iter()
        .map(|(p, o)| format!("{indent}    {p} {o}"))
        .collect();
    format!("[\n{}\n{indent}]", inner.join(" ;\n"))
}

fn property_shapes(
    view: &SchemaView,
    prefixes: &TurtlePrefixes,
    class: &str,
    slot: &SlotDefinition,
) -> Vec<String> {
    let Some(path) = slot.slot_uri.as_deref() else {
        return Vec::new();
    };
    let path = prefixes.iri(path);
    let key = slot.key();
    let mut shapes = Vec::new();

    let mut main: Vec<(String, String)> = vec![
        ("sh:path".into(), path.clone()),
        ("sh:name".into(), quote_literal(key)),
    ];
    if let Some(d) = &slot.description {
        main.push(("sh:description".into(), quote_literal(d)));
    }
    if slot.is_required() {
        main.push(("sh:minCount".into(), "1".into()));
    }
    if !slot.is_multivalued() {
        main.push(("sh:maxCount".into(), "1".into()));
    }
    let mut warning_in: Option<String> = None;
    if slot.any_of.is_empty() {
        let (constraints, open_in) = value_constraints(view, prefixes, class, slot, true);
        main.extend(constraints);
        warning_in = open_in;
    } else {
        let alternatives: Vec<String> = slot
            .any_of
            .iter()
            .map(|alt| {
                let mut s = slot.clone();
                s.any_of.clear();
                s.range = alt.range.clone().or_else(|| slot.range.clone());
                s.pattern = alt.pattern.clone().or_else(|| slot.pattern.clone());
                s.equals_string = alt
                    .equals_string
                    .clone()
                    .or_else(|| slot.equals_string.clone());
                s.minimum_value = alt.minimum_value.or(slot.minimum_value);
                s.maximum_value = alt.maximum_value.or(slot.maximum_value);
                let (constraints, _) = value_constraints(view, prefixes, class, &s, false);
                block(&constraints, "            ")
            })
            .collect();
        main.push(("sh:or".into(), format!("( {} )", alternatives.join(" "))));
    }
    main.push(("sh:severity".into(), "sh:Violation".into()));
    shapes.push(block(&main, "    "));

    if slot.is_recommended() && !slot.is_required() {
        let preds = vec![
            ("sh:path".into(), path.clone()),
            ("sh:name".into(), quote_literal(key)),
            ("sh:minCount".into(), "1".into()),
            ("sh:severity".into(), "sh:Warning".into()),
            (
                "sh:message".into(),
                quote_literal(&format!("missing recommended key `{key}`")),
            ),
        ];
        shapes.push(block(&preds, "    "));
    }
    if let Some(list) = warning_in {
        let preds = vec![
            ("sh:path".into(), path.clone()),
            ("sh:name".into(), quote_literal(key)),
            ("sh:in".into(), list),
            ("sh:severity".into(), "sh:Warning".into()),
            (
                "sh:message".into(),
                quote_literal(&format!(
                    "`{key}` has a value outside its open vocabulary; kept as is"
                )),
            ),
        ];
        shapes.push(block(&preds, "    "));
    }
    if let Some(note) = &slot.deprecated {
        let preds = vec![
            ("sh:path".into(), path),
            ("sh:name".into(), quote_literal(key)),
            ("sh:maxCount".into(), "0".into()),
            ("sh:severity".into(), "sh:Warning".into()),
            (
                "sh:message".into(),
                quote_literal(&format!("`{key}` is deprecated: {note}")),
            ),
        ];
        shapes.push(block(&preds, "    "));
    }
    shapes
}

fn number_literal(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n:?}")
    }
}

/// Value constraints of `slot` (without `any_of`). Returns the constraints
/// and, for an open-vocabulary enum, the `sh:in` list for a warning shape.
fn value_constraints(
    view: &SchemaView,
    prefixes: &TurtlePrefixes,
    class: &str,
    slot: &SlotDefinition,
    allow_widening_check: bool,
) -> (Vec<(String, String)>, Option<String>) {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut open_in = None;
    let mut patterns: Vec<String> = slot.pattern.iter().cloned().collect();
    match view.slot_range_kind(slot) {
        RangeKind::Type { name, base } => {
            out.push(("sh:datatype".into(), prefixes.iri(base.rdf_datatype())));
            patterns.extend(view.type_patterns(&name));
            if matches!(
                base,
                crate::view::BaseType::Datetime | crate::view::BaseType::DateOrDatetime
            ) {
                patterns.push(OKF_TIMESTAMP_PATTERN.into());
            } else if base == crate::view::BaseType::Date {
                patterns.push(FULL_DATE_PATTERN.into());
            }
            let mut bounds = vec![(slot.minimum_value, slot.maximum_value)];
            bounds.extend(
                view.type_chain(&name)
                    .iter()
                    .map(|t| (t.minimum_value, t.maximum_value)),
            );
            for (min, max) in bounds {
                if let Some(min) = min {
                    out.push(("sh:minInclusive".into(), number_literal(min)));
                }
                if let Some(max) = max {
                    out.push(("sh:maxInclusive".into(), number_literal(max)));
                }
            }
        }
        RangeKind::Enum(e) => {
            let values: Vec<String> = view
                .permissible_values(&e)
                .iter()
                .map(|v| quote_literal(v))
                .collect();
            let list = format!("( {} )", values.join(" "));
            if view.is_open_vocabulary(slot) {
                open_in = Some(list);
            } else {
                out.push(("sh:in".into(), list));
            }
        }
        RangeKind::Class(c) => {
            out.push(("sh:nodeKind".into(), "sh:BlankNodeOrIRI".into()));
            let widened = allow_widening_check && widened_by_descendant(view, class, slot);
            if !widened && let Some(iri) = view.class_uri(&c) {
                out.push(("sh:class".into(), prefixes.iri(&iri)));
            }
        }
        RangeKind::Unknown(_) => {}
    }
    for p in patterns {
        out.push(("sh:pattern".into(), quote_literal(&p)));
    }
    if let Some(v) = &slot.equals_string {
        out.push(("sh:in".into(), format!("( {} )", quote_literal(v))));
    }
    (out, open_in)
}

/// Pattern for built-in `datetime` values (OKF timestamp: date-time with offset or full-date).
pub(crate) const OKF_TIMESTAMP_PATTERN: &str = "^[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])([Tt]([01][0-9]|2[0-3]):[0-5][0-9]:([0-5][0-9]|60)(\\.[0-9]+)?([Zz]|[+-]([01][0-9]|2[0-3]):[0-5][0-9]))?$";
/// Pattern for built-in `date` values (RFC 3339 full-date).
pub(crate) const FULL_DATE_PATTERN: &str = "^[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$";
