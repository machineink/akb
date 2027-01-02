// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! JSON-LD 1.1 `@context` from a [`SchemaView`].
//!
//! The context reproduces the triples of
//! [`crate::rdf::project_instance_with_extensions`] (with extension keys in
//! [`OKF_EXT_NAMESPACE`]) when it expands an instance whose node objects
//! carry `@id` and `@type`:
//!
//! - `@version: 1.1`, the view's prefixes (plus `xsd` and `okfx`) and
//!   `@vocab` = [`OKF_EXT_NAMESPACE`], so a key no slot declares expands to
//!   `okfx:<key>` like a projected extension key;
//! - one term per class, named after the class and mapped to its `class_uri`,
//!   with a type-scoped `@context` holding one term per induced slot of the
//!   class (see [`class_terms`]). Slot terms live only in these scoped
//!   contexts because the same key means different predicates in different
//!   classes (`type` is `okf:conceptType` on a concept, `okf:parameterType`
//!   on a parameter). Type-scoped contexts do not propagate, so a nested
//!   mapping is read with the terms of its own `@type` only, as the
//!   projection reads it with the slots of its range class;
//! - a slot term maps the slot key (alias, else name) to the induced
//!   `slot_uri`, with `@type` `xsd:integer`, `xsd:double` or `xsd:boolean`
//!   for those ranges (the projection's literal datatypes) and
//!   `@container: @set` for multivalued slots. Every other range has no
//!   coercion: the projection writes strings, timestamps, enum values, URIs
//!   and non-mapping class values as plain literals, never as IRIs.
//!
//! OKF's `type` slot is the literal `okf:conceptType`; the RDF class of a node
//! is its JSON-LD `@type`, which the projection fills with the class and its
//! `is_a` chain. A node names exactly one class term, its own class, and the
//! rest of the chain as compact IRIs
//! (`"@type": ["AttestedComputation", "okf:Concept"]`): with several class
//! terms, which scoped context wins depends on the processor.
//!
//! Known differences from the projection, all on values the validator
//! rejects or that JSON cannot carry: a native non-integer number expands to
//! the canonical `xsd:double` form (`1.5E0`, the projection writes `1.5`), a
//! string in an integer, double or boolean slot is coerced to that datatype,
//! an empty string is a literal (the projection skips it), and an extension
//! key is not percent-encoded.

use serde_json::{Map, Value, json};

use crate::rdf::{XSD_BOOLEAN, XSD_DOUBLE, XSD_INTEGER};
use crate::view::{BaseType, RangeKind, SchemaView};

/// Namespace of frontmatter extension keys, prefix `okfx:` (the
/// `akb-rdf` projection's `vocab::OKF_EXT`).
pub const OKF_EXT_NAMESPACE: &str = "https://w3id.org/okf/ext#";

const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

/// The JSON-LD term of one induced slot of a class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonLdTerm {
    /// The instance key: the slot's alias, else its name.
    pub name: String,
    /// The induced `slot_uri`.
    pub iri: String,
    /// The `@type` coercion: `xsd:integer`, `xsd:double` or `xsd:boolean`
    /// (full IRIs) for those ranges, else `None`.
    pub datatype: Option<&'static str>,
    /// Whether the slot is multivalued (`@container: @set`).
    pub multivalued: bool,
}

/// The terms of the induced slots of `class`, in [`SchemaView::induced_slots`]
/// order. `any_of` slots have no coercion.
pub fn class_terms(view: &SchemaView, class: &str) -> Vec<JsonLdTerm> {
    view.induced_slots(class)
        .into_iter()
        .filter_map(|slot| {
            let iri = slot.slot_uri.clone()?;
            let datatype = if slot.any_of.is_empty() {
                match view.slot_range_kind(&slot) {
                    RangeKind::Type { base, .. } => coercion(base),
                    _ => None,
                }
            } else {
                None
            };
            Some(JsonLdTerm {
                name: slot.key().to_string(),
                iri,
                datatype,
                multivalued: slot.is_multivalued(),
            })
        })
        .collect()
}

fn coercion(base: BaseType) -> Option<&'static str> {
    match base {
        BaseType::Integer => Some(XSD_INTEGER),
        BaseType::Float | BaseType::Double | BaseType::Decimal => Some(XSD_DOUBLE),
        BaseType::Boolean => Some(XSD_BOOLEAN),
        _ => None,
    }
}

/// Generate the JSON-LD context document `{"@context": {...}}` for `view`
/// (see the [module documentation](self)).
pub fn to_jsonld_context(view: &SchemaView) -> Value {
    let mut prefixes: Vec<(String, String)> = Vec::new();
    let mut add_prefix = |p: &str, ns: &str| {
        if !prefixes.iter().any(|(q, _)| q == p) {
            prefixes.push((p.to_string(), ns.to_string()));
        }
    };
    for (p, ns) in view.prefixes().iter() {
        add_prefix(p, ns);
    }
    add_prefix("xsd", XSD);
    add_prefix("okfx", OKF_EXT_NAMESPACE);

    let mut ctx = Map::new();
    ctx.insert("@version".into(), json!(1.1));
    ctx.insert("@vocab".into(), json!(OKF_EXT_NAMESPACE));
    for (p, ns) in &prefixes {
        ctx.insert(p.clone(), prefix_definition(ns));
    }
    for class in view.all_classes() {
        let Some(iri) = view.class_uri(&class.name) else {
            continue;
        };
        let mut scoped = Map::new();
        for term in class_terms(view, &class.name) {
            scoped.insert(term.name.clone(), term_definition(&term, &prefixes));
        }
        let mut def = Map::new();
        def.insert("@id".into(), json!(compact_iri(&iri, &prefixes)));
        if !scoped.is_empty() {
            def.insert("@context".into(), Value::Object(scoped));
        }
        ctx.insert(class.name.clone(), Value::Object(def));
    }
    json!({ "@context": ctx })
}

/// The definition of a prefix term: the namespace string when it ends with
/// a gen-delim character (JSON-LD 1.1 then allows it as a compact IRI
/// prefix), else `{"@id": ns, "@prefix": true}`.
pub fn prefix_definition(ns: &str) -> Value {
    if ns.ends_with([':', '/', '?', '#', '[', ']', '@']) {
        json!(ns)
    } else {
        json!({ "@id": ns, "@prefix": true })
    }
}

/// The definition of a slot term.
pub fn term_definition(term: &JsonLdTerm, prefixes: &[(String, String)]) -> Value {
    let mut def = Map::new();
    def.insert("@id".into(), json!(compact_iri(&term.iri, prefixes)));
    if let Some(dt) = term.datatype {
        def.insert("@type".into(), json!(compact_iri(dt, prefixes)));
    }
    if term.multivalued {
        def.insert("@container".into(), json!("@set"));
    }
    Value::Object(def)
}

/// `iri` as a compact IRI `prefix:local` with the longest matching
/// namespace of `prefixes`, else unchanged. The local part is never empty
/// and never starts with `//` (which JSON-LD reads as an absolute IRI).
pub fn compact_iri(iri: &str, prefixes: &[(String, String)]) -> String {
    prefixes
        .iter()
        .filter(|(p, ns)| {
            !p.is_empty()
                && p != "_"
                && !ns.is_empty()
                && iri.len() > ns.len()
                && iri.starts_with(ns.as_str())
                && !iri[ns.len()..].starts_with("//")
        })
        .max_by_key(|(_, ns)| ns.len())
        .map(|(p, ns)| format!("{p}:{}", &iri[ns.len()..]))
        .unwrap_or_else(|| iri.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rdf::{Term, Triple, project_instance_with_extensions};
    use crate::validate::{choose_any_of, is_absent};
    use oxrdf::{BlankNode, Graph, Literal, NamedNode, NamedOrBlankNode};

    fn scoped<'a>(ctx: &'a Value, class: &str, key: &str) -> &'a Value {
        &ctx["@context"][class]["@context"][key]
    }

    #[test]
    fn okf_context_terms() {
        let view = crate::okf_view().expect("okf");
        let ctx = to_jsonld_context(&view);
        let c = &ctx["@context"];
        assert_eq!(c["@version"], json!(1.1));
        assert_eq!(c["@vocab"], json!(OKF_EXT_NAMESPACE));
        assert_eq!(c["okf"], json!("https://w3id.org/okf/ns#"));
        assert_eq!(c["okfx"], json!(OKF_EXT_NAMESPACE));
        assert_eq!(c["dcterms"], json!("http://purl.org/dc/terms/"));
        assert_eq!(
            c["AttestedComputation"]["@id"],
            json!("okf:AttestedComputation")
        );
        assert_eq!(
            scoped(&ctx, "Concept", "type"),
            &json!({ "@id": "okf:conceptType" })
        );
        assert_eq!(
            scoped(&ctx, "Parameter", "type"),
            &json!({ "@id": "okf:parameterType" })
        );
        assert_eq!(
            scoped(&ctx, "Concept", "title"),
            &json!({ "@id": "dcterms:title" })
        );
        assert_eq!(
            scoped(&ctx, "Concept", "tags"),
            &json!({ "@id": "okf:tags", "@container": "@set" })
        );
        assert_eq!(
            scoped(&ctx, "Concept", "sources"),
            &json!({ "@id": "okf:sources", "@container": "@set" })
        );
        assert_eq!(
            scoped(&ctx, "Source", "usage_count"),
            &json!({ "@id": "okf:usage_count", "@type": "xsd:integer" })
        );
        assert_eq!(
            scoped(&ctx, "Parameter", "required"),
            &json!({ "@id": "okf:parameterRequired", "@type": "xsd:boolean" })
        );
        // No slot term at the top level: undeclared keys fall back to @vocab.
        assert!(c.get("title").is_none());
    }

    #[test]
    fn aixf_context_terms() {
        let view = crate::aixf_view().expect("aixf");
        let ctx = to_jsonld_context(&view);
        assert_eq!(ctx["@context"]["aixf"], json!("https://w3id.org/ai-xf/ns#"));
        assert_eq!(ctx["@context"]["AixfConcept"]["@id"], json!("aixf:Concept"));
        assert_eq!(
            scoped(&ctx, "TypedLink", "to"),
            &json!({ "@id": "aixf:to" })
        );
        assert_eq!(
            scoped(&ctx, "UsageWindow", "to"),
            &json!({ "@id": "okf:usageTo" })
        );
        assert_eq!(
            scoped(&ctx, "BundleManifest", "ai-xf"),
            &json!({ "@id": "aixf:specVersion" })
        );
        // `any_of` slots carry no coercion.
        assert_eq!(
            scoped(&ctx, "AixfConcept", "links"),
            &json!({ "@id": "aixf:links", "@container": "@set" })
        );
    }

    #[test]
    fn compaction_and_prefix_definitions() {
        let prefixes = vec![
            ("okf".to_string(), "https://w3id.org/okf/ns#".to_string()),
            ("ex".to_string(), "https://ex.org/".to_string()),
            ("exa".to_string(), "https://ex.org/a/".to_string()),
        ];
        assert_eq!(
            compact_iri("https://w3id.org/okf/ns#tags", &prefixes),
            "okf:tags"
        );
        assert_eq!(compact_iri("https://ex.org/a/b", &prefixes), "exa:b");
        assert_eq!(compact_iri("https://ex.org/", &prefixes), "https://ex.org/");
        assert_eq!(compact_iri("https://ex.org//x", &prefixes), "ex:/x");
        let bare = vec![("ex".to_string(), "https://ex.org".to_string())];
        assert_eq!(compact_iri("https://ex.org//x", &bare), "https://ex.org//x");
        assert_eq!(compact_iri("urn:x", &prefixes), "urn:x");
        assert_eq!(prefix_definition("urn:x:"), json!("urn:x:"));
        assert_eq!(
            prefix_definition("https://ex.org/kb"),
            json!({ "@id": "https://ex.org/kb", "@prefix": true })
        );
    }

    /// `value` with `@type` on every node the projection types: the class
    /// term, then the rest of its `is_a` chain as compact IRIs.
    fn with_types(view: &SchemaView, class: &str, value: &Value) -> Value {
        let Value::Object(map) = value else {
            return value.clone();
        };
        let prefixes: Vec<(String, String)> = view
            .prefixes()
            .iter()
            .map(|(p, ns)| (p.to_string(), ns.clone()))
            .collect();
        let mut types = vec![class.to_string()];
        for parent in view.class_is_a_chain(class).iter().skip(1) {
            types.push(compact_iri(&view.class_uri(parent).unwrap(), &prefixes));
        }
        let mut out = Map::new();
        out.insert("@type".into(), json!(types));
        let slots = view.induced_slots(class);
        for (key, v) in map {
            let typed = match slots.iter().find(|s| s.key() == key) {
                Some(slot) => {
                    let each = |item: &Value| -> Value {
                        let mut slot = slot.clone();
                        if !slot.any_of.is_empty()
                            && let Some((alt, _, _)) = choose_any_of(view, class, &slot, item, "")
                        {
                            slot = alt;
                        }
                        match view.slot_range_kind(&slot) {
                            RangeKind::Class(c) if item.is_object() => with_types(view, &c, item),
                            _ => item.clone(),
                        }
                    };
                    match v {
                        Value::Array(items) => {
                            Value::Array(items.iter().filter(|i| !is_absent(i)).map(each).collect())
                        }
                        v => each(v),
                    }
                }
                None => v.clone(),
            };
            out.insert(key.clone(), typed);
        }
        Value::Object(out)
    }

    fn graph_of(triples: &[Triple]) -> Graph {
        let node = |t: &Term| -> NamedOrBlankNode {
            match t {
                Term::Iri(i) => NamedNode::new_unchecked(i.clone()).into(),
                Term::Blank(b) => BlankNode::new_unchecked(b.clone()).into(),
                Term::Literal { .. } => panic!("literal subject"),
            }
        };
        let mut g = Graph::new();
        for t in triples {
            let o: oxrdf::Term = match &t.o {
                Term::Literal {
                    value,
                    datatype: Some(dt),
                    ..
                } => {
                    Literal::new_typed_literal(value.clone(), NamedNode::new_unchecked(dt.clone()))
                        .into()
                }
                Term::Literal { value, .. } => Literal::new_simple_literal(value.clone()).into(),
                other => node(other).into(),
            };
            g.insert(&oxrdf::Triple::new(
                node(&t.s),
                NamedNode::new_unchecked(t.p.clone()),
                o,
            ));
        }
        g.canonicalize(oxrdf::dataset::CanonicalizationAlgorithm::Unstable);
        g
    }

    fn expand_to_graph(doc: &Value) -> Graph {
        let text = serde_json::to_string(doc).unwrap();
        let mut g = Graph::new();
        for q in oxjsonld::JsonLdParser::new().for_slice(text.as_bytes()) {
            let q = q.expect("valid JSON-LD");
            g.insert(&oxrdf::Triple::new(q.subject, q.predicate, q.object));
        }
        g.canonicalize(oxrdf::dataset::CanonicalizationAlgorithm::Unstable);
        g
    }

    fn assert_same_graph(expected: &Graph, actual: &Graph) {
        if expected != actual {
            let only = |a: &Graph, b: &Graph| -> Vec<String> {
                a.iter()
                    .filter(|t| !b.contains(*t))
                    .map(|t| t.to_string())
                    .collect()
            };
            panic!(
                "graphs differ\nonly in projection: {:#?}\nonly in JSON-LD: {:#?}",
                only(expected, actual),
                only(actual, expected)
            );
        }
    }

    /// Expanding frontmatter (with `@id` and `@type` added) with the context
    /// gives the projection's triples, extension keys included.
    #[test]
    fn context_expansion_matches_projection() {
        let view = crate::aixf_view().expect("aixf");
        let fm = json!({
            "type": "Attested Computation",
            "id": "revenue",
            "title": "Revenue",
            "tags": ["finance", "kpi"],
            "status": "draft",
            "x-acme-owner": "team:x",
            "x-acme-meta": { "ok": true, "n": 2, "list": ["a", "b"] },
            "sources": [
                {
                    "resource": "tables/orders.md",
                    "usage_count": 3,
                    "usage_window": { "from": "2026-01-01T00:00:00Z", "to": "2026-02-01T00:00:00Z" },
                    "x-acme-weight": 3
                },
                { "withheld": 2 }
            ],
            "links": [
                { "rel": "depends-on", "to": "orders", "x-acme-note": "n" },
                { "withheld": 1 }
            ],
            "parameters": [ { "name": "year", "type": "integer", "required": true } ],
            "executor": { "resource": "run.sh", "receipt": ["query", "result"] },
            "generated": { "by": "agent", "at": "2026-01-01T00:00:00Z" },
            "runtime": "bash"
        });
        let class = view.class_for_okf_type("Attested Computation").unwrap();
        assert_eq!(class, "AixfAttestedComputation");
        let subject = "urn:okf:demo/computations/revenue";

        let mut triples = Vec::new();
        let mut counter = 0;
        project_instance_with_extensions(
            &view,
            &class,
            Term::Iri(subject.into()),
            &fm,
            &mut triples,
            &mut counter,
            &|k: &str| format!("{OKF_EXT_NAMESPACE}{k}"),
        );
        assert!(triples.iter().any(|t| t.p.ends_with("ext#x-acme-weight")));

        let mut doc = with_types(&view, &class, &fm);
        let obj = doc.as_object_mut().unwrap();
        obj.insert("@id".into(), json!(subject));
        obj.insert(
            "@context".into(),
            to_jsonld_context(&view)["@context"].clone(),
        );
        assert_same_graph(&graph_of(&triples), &expand_to_graph(&doc));
    }
}
