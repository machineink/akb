// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! JSON Schema (draft 2020-12) from a [`SchemaView`].
//!
//! The JSON Schema approximates [`crate::validate`]: one `$defs` entry per
//! class (with flattened induced slots) and per enum. OKF tolerance rules are
//! encoded where JSON Schema can express them: optional properties also
//! accept `null`, a multivalued property accepts a list or a single item, and
//! `additionalProperties` stays open. Recommended slots, open-vocabulary
//! enums (`examples` instead of `enum`) and deprecated slots are not errors
//! in JSON Schema; the Rust validator reports them as warnings.

use serde_json::{Map, Value, json};

use crate::model::SlotDefinition;
use crate::view::{BaseType, RangeKind, SchemaView};

/// Generate a JSON Schema for `view`. The root `$ref` points at `root_class`,
/// or at the tree-root class when `None` (no root `$ref` if neither exists).
pub fn to_json_schema(view: &SchemaView, root_class: Option<&str>) -> Value {
    let schema = view.schema();
    let mut defs = Map::new();
    for class in view.all_classes() {
        let mut properties = Map::new();
        let mut required = Vec::new();
        for slot in view.induced_slots(&class.name) {
            let mut prop = slot_schema(view, &slot);
            if !slot.is_required() {
                prop = json!({ "anyOf": [prop, { "type": "null" }] });
            }
            if let (Value::Object(m), Some(d)) = (&mut prop, &slot.description) {
                m.insert("description".into(), Value::String(d.clone()));
            }
            if slot.deprecated.is_some()
                && let Value::Object(m) = &mut prop
            {
                m.insert("deprecated".into(), Value::Bool(true));
            }
            if slot.is_required() {
                required.push(Value::String(slot.key().to_string()));
            }
            properties.insert(slot.key().to_string(), prop);
        }
        let mut def = Map::new();
        def.insert("type".into(), json!("object"));
        if let Some(d) = &class.description {
            def.insert("description".into(), json!(d));
        }
        def.insert("properties".into(), Value::Object(properties));
        if !required.is_empty() {
            def.insert("required".into(), Value::Array(required));
        }
        def.insert("additionalProperties".into(), Value::Bool(true));
        defs.insert(class.name.clone(), Value::Object(def));
    }
    for e in view.all_enums() {
        let values: Vec<Value> = e.permissible_values.keys().map(|k| json!(k)).collect();
        let mut def = Map::new();
        def.insert("type".into(), json!("string"));
        if let Some(d) = &e.description {
            def.insert("description".into(), json!(d));
        }
        if e.is_open_vocabulary() {
            def.insert("examples".into(), Value::Array(values));
        } else {
            def.insert("enum".into(), Value::Array(values));
        }
        defs.insert(e.name.clone(), Value::Object(def));
    }

    let mut out = Map::new();
    out.insert(
        "$schema".into(),
        json!("https://json-schema.org/draft/2020-12/schema"),
    );
    out.insert("$id".into(), json!(schema.id));
    out.insert(
        "title".into(),
        json!(schema.title.clone().unwrap_or_else(|| schema.name.clone())),
    );
    if let Some(d) = &schema.description {
        out.insert("description".into(), json!(d));
    }
    if let Some(v) = &schema.version {
        out.insert("version".into(), json!(v));
    }
    let root = root_class.map(str::to_string).or_else(|| view.tree_root());
    if let Some(root) = root.filter(|r| defs.contains_key(r)) {
        out.insert("$ref".into(), json!(format!("#/$defs/{root}")));
    }
    out.insert("$defs".into(), Value::Object(defs));
    Value::Object(out)
}

fn slot_schema(view: &SchemaView, slot: &SlotDefinition) -> Value {
    let item = if slot.any_of.is_empty() {
        range_schema(view, slot)
    } else {
        let alts: Vec<Value> = slot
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
                range_schema(view, &s)
            })
            .collect();
        json!({ "anyOf": alts })
    };
    if slot.is_multivalued() {
        // OKF v0.3 §11.2 rule 2: a single item is a list with one item.
        json!({ "anyOf": [ { "type": "array", "items": item }, item ] })
    } else {
        item
    }
}

fn range_schema(view: &SchemaView, slot: &SlotDefinition) -> Value {
    let mut patterns: Vec<String> = slot.pattern.iter().cloned().collect();
    let mut m = Map::new();
    match view.slot_range_kind(slot) {
        RangeKind::Class(c) => return json!({ "$ref": format!("#/$defs/{c}") }),
        RangeKind::Enum(e) => {
            if patterns.is_empty() && slot.equals_string.is_none() {
                return json!({ "$ref": format!("#/$defs/{e}") });
            }
            m.insert("$ref".into(), json!(format!("#/$defs/{e}")));
        }
        RangeKind::Type { name, base } => {
            let ty = match base {
                BaseType::Integer => "integer",
                BaseType::Float | BaseType::Double | BaseType::Decimal => "number",
                BaseType::Boolean => "boolean",
                _ => "string",
            };
            m.insert("type".into(), json!(ty));
            patterns.extend(view.type_patterns(&name));
            match base {
                BaseType::Date => patterns.push(crate::gen_shacl::FULL_DATE_PATTERN.into()),
                BaseType::Datetime | BaseType::DateOrDatetime => {
                    patterns.push(crate::gen_shacl::OKF_TIMESTAMP_PATTERN.into());
                }
                BaseType::Uri => {
                    m.insert("format".into(), json!("uri"));
                }
                _ => {}
            }
            let mut bounds = vec![(slot.minimum_value, slot.maximum_value)];
            bounds.extend(
                view.type_chain(&name)
                    .iter()
                    .map(|t| (t.minimum_value, t.maximum_value)),
            );
            for (min, max) in bounds {
                if let Some(min) = min {
                    m.insert("minimum".into(), json_number(min));
                }
                if let Some(max) = max {
                    m.insert("maximum".into(), json_number(max));
                }
            }
        }
        RangeKind::Unknown(_) => {}
    }
    if let Some(v) = &slot.equals_string {
        m.insert("const".into(), json!(v));
    }
    match patterns.len() {
        0 => {}
        1 => {
            m.insert("pattern".into(), json!(patterns[0]));
        }
        _ => {
            let all: Vec<Value> = patterns.iter().map(|p| json!({ "pattern": p })).collect();
            m.insert("allOf".into(), Value::Array(all));
        }
    }
    Value::Object(m)
}

fn json_number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}
