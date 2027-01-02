// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Projection of instances to RDF triples, independent of any RDF library,
//! plus N-Triples and Turtle term serialisation.
//!
//! The projection agrees with [`crate::gen_shacl`]: the same predicate IRIs
//! (induced `slot_uri`), the same class IRIs, and literal datatypes chosen by
//! [`BaseType::rdf_datatype`].

use serde_json::Value;

use crate::model::{NamedMap, SlotDefinition, scalar_to_string};
use crate::validate::{choose_any_of, is_absent};
use crate::view::{BaseType, RangeKind, SchemaView};

/// `rdf:type`.
pub const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
/// `xsd:string`.
pub const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";
/// `xsd:integer`.
pub const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";
/// `xsd:double`.
pub const XSD_DOUBLE: &str = "http://www.w3.org/2001/XMLSchema#double";
/// `xsd:boolean`.
pub const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";

/// An RDF term.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Term {
    /// An IRI.
    Iri(String),
    /// A blank node with the given label (without `_:`).
    Blank(String),
    /// A literal. `datatype: None` (and no `lang`) is an `xsd:string` literal.
    Literal {
        /// Lexical form.
        value: String,
        /// Datatype IRI.
        datatype: Option<String>,
        /// Language tag.
        lang: Option<String>,
    },
}

impl Term {
    /// An `xsd:string` literal.
    pub fn string(value: impl Into<String>) -> Self {
        Term::Literal {
            value: value.into(),
            datatype: None,
            lang: None,
        }
    }

    /// A typed literal; `xsd:string` is normalised to `datatype: None`.
    pub fn typed(value: impl Into<String>, datatype: &str) -> Self {
        let datatype = (datatype != XSD_STRING).then(|| datatype.to_string());
        Term::Literal {
            value: value.into(),
            datatype,
            lang: None,
        }
    }

    /// The N-Triples form of the term.
    pub fn to_ntriples(&self) -> String {
        match self {
            Term::Iri(iri) => format!("<{}>", escape_iri(iri)),
            Term::Blank(label) => format!("_:{}", blank_label(label)),
            Term::Literal {
                value,
                datatype,
                lang,
            } => {
                let mut s = quote_literal(value);
                if let Some(lang) = lang {
                    s.push('@');
                    s.push_str(lang);
                } else if let Some(dt) = datatype.as_deref().filter(|dt| *dt != XSD_STRING) {
                    s.push_str("^^<");
                    s.push_str(&escape_iri(dt));
                    s.push('>');
                }
                s
            }
        }
    }
}

/// An RDF triple. The predicate is always an IRI.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Triple {
    /// Subject (an IRI or blank node).
    pub s: Term,
    /// Predicate IRI.
    pub p: String,
    /// Object.
    pub o: Term,
}

/// Project `value`, an instance of class `class_name`, to triples about `subject`.
///
/// - `subject rdf:type <class_uri>` for the class and each class of its
///   `is_a` chain (mixins are not types);
/// - for each induced slot present in `value` (null, empty string and empty
///   list are absent), one triple per value with the slot's `slot_uri`;
///   lists are repeated triples, a single value of a multivalued slot is one;
/// - nested class values become fresh blank nodes (`_:b<n>`, numbered from
///   `blank_counter`), projected recursively with their own `rdf:type`;
/// - literals follow the range: `xsd:integer`, `xsd:double`, `xsd:boolean`,
///   and plain (`xsd:string`) literals for strings, timestamps and enum
///   values. A scalar that does not fit its range keeps its JSON type, so
///   SHACL reports it as the validator does;
/// - `any_of` slots use the first alternative the value satisfies;
/// - keys no slot declares (OKF extension keys) are skipped; see
///   [`project_instance_with_extensions`] to project them.
pub fn project_instance(
    view: &SchemaView,
    class_name: &str,
    subject: Term,
    value: &Value,
    triples: &mut Vec<Triple>,
    blank_counter: &mut usize,
) {
    project_object(
        view,
        class_name,
        subject,
        value,
        triples,
        blank_counter,
        None,
    );
}

/// [`project_instance`], with keys no slot declares (OKF §4.1 extension keys)
/// projected too, at every nesting level.
///
/// A key of a mapping projected as class `C` (the instance itself, or a nested
/// class value such as a `sources` entry) is an extension key when no induced
/// slot of `C` has it as its key (alias, else name). Each becomes triples
/// about the node of that mapping, with predicate `extension_predicate(key)`.
/// Values are mapped by their JSON type: strings (timestamps included) are
/// `xsd:string` literals, integers `xsd:integer`, other numbers `xsd:double`,
/// booleans `xsd:boolean`; null is skipped; each list item (recursively)
/// is one triple; a mapping is a fresh blank node whose keys are all
/// extension keys, projected the same way.
pub fn project_instance_with_extensions(
    view: &SchemaView,
    class_name: &str,
    subject: Term,
    value: &Value,
    triples: &mut Vec<Triple>,
    blank_counter: &mut usize,
    extension_predicate: &dyn Fn(&str) -> String,
) {
    project_object(
        view,
        class_name,
        subject,
        value,
        triples,
        blank_counter,
        Some(extension_predicate),
    );
}

/// The predicate IRI of an extension key; `None` skips extension keys.
type ExtensionPredicate<'a> = Option<&'a dyn Fn(&str) -> String>;

fn project_object(
    view: &SchemaView,
    class_name: &str,
    subject: Term,
    value: &Value,
    triples: &mut Vec<Triple>,
    blank_counter: &mut usize,
    ext: ExtensionPredicate<'_>,
) {
    for class in view.class_is_a_chain(class_name) {
        if let Some(iri) = view.class_uri(&class) {
            triples.push(Triple {
                s: subject.clone(),
                p: RDF_TYPE.to_string(),
                o: Term::Iri(iri),
            });
        }
    }
    let Value::Object(map) = value else { return };
    let slots = view.induced_slots(class_name);
    for slot in &slots {
        let Some(v) = map.get(slot.key()).filter(|v| !is_absent(v)) else {
            continue;
        };
        let Some(p) = slot.slot_uri.clone() else {
            continue;
        };
        let items: Vec<&Value> = match v {
            Value::Array(items) => items.iter().filter(|i| !is_absent(i)).collect(),
            single => vec![single],
        };
        for item in items {
            let o = project_value(view, class_name, slot, item, triples, blank_counter, ext);
            triples.push(Triple {
                s: subject.clone(),
                p: p.clone(),
                o,
            });
        }
    }
    let Some(predicate) = ext else { return };
    for (key, v) in map {
        if slots.iter().any(|s| s.key() == key) {
            continue;
        }
        project_extension_value(
            &subject,
            &predicate(key),
            v,
            triples,
            blank_counter,
            predicate,
        );
    }
}

/// Triples `subject predicate <value>` for an extension value (see
/// [`project_instance_with_extensions`]).
fn project_extension_value(
    subject: &Term,
    predicate: &str,
    value: &Value,
    triples: &mut Vec<Triple>,
    counter: &mut usize,
    ext: &dyn Fn(&str) -> String,
) {
    match value {
        Value::Null => {}
        Value::Array(items) => {
            for item in items {
                project_extension_value(subject, predicate, item, triples, counter, ext);
            }
        }
        Value::Object(map) => {
            let node = new_blank(counter);
            triples.push(Triple {
                s: subject.clone(),
                p: predicate.to_string(),
                o: node.clone(),
            });
            for (key, v) in map {
                project_extension_value(&node, &ext(key), v, triples, counter, ext);
            }
        }
        scalar => {
            if let Some(o) = json_literal(scalar) {
                triples.push(Triple {
                    s: subject.clone(),
                    p: predicate.to_string(),
                    o,
                });
            }
        }
    }
}

fn new_blank(counter: &mut usize) -> Term {
    let t = Term::Blank(format!("b{counter}"));
    *counter += 1;
    t
}

fn project_value(
    view: &SchemaView,
    class: &str,
    slot: &SlotDefinition,
    value: &Value,
    triples: &mut Vec<Triple>,
    counter: &mut usize,
    ext: ExtensionPredicate<'_>,
) -> Term {
    if !slot.any_of.is_empty() {
        if let Some((alt, _, _)) = choose_any_of(view, class, slot, value, "") {
            return project_value(view, class, &alt, value, triples, counter, ext);
        }
        return json_literal(value).unwrap_or_else(|| new_blank(counter));
    }
    match view.slot_range_kind(slot) {
        RangeKind::Class(range_class) if value.is_object() => {
            let node = new_blank(counter);
            project_object(
                view,
                &range_class,
                node.clone(),
                value,
                triples,
                counter,
                ext,
            );
            node
        }
        RangeKind::Type { base, .. } => {
            typed_literal(base, value).unwrap_or_else(|| new_blank(counter))
        }
        RangeKind::Enum(_) => scalar_to_string(value)
            .filter(|_| value.is_string())
            .map(Term::string)
            .or_else(|| json_literal(value))
            .unwrap_or_else(|| new_blank(counter)),
        _ => json_literal(value).unwrap_or_else(|| new_blank(counter)),
    }
}

/// The literal for a scalar of a type-ranged slot (`None` for lists and mappings).
fn typed_literal(base: BaseType, value: &Value) -> Option<Term> {
    match (base, value) {
        (BaseType::Integer, Value::Number(n)) if n.is_i64() || n.is_u64() => {
            Some(Term::typed(n.to_string(), XSD_INTEGER))
        }
        (BaseType::Float | BaseType::Double | BaseType::Decimal, Value::Number(n)) => n
            .as_f64()
            .map(|f| Term::typed(double_lexical(f), XSD_DOUBLE)),
        (BaseType::Boolean, Value::Bool(b)) => Some(Term::typed(b.to_string(), XSD_BOOLEAN)),
        (
            BaseType::Integer
            | BaseType::Float
            | BaseType::Double
            | BaseType::Decimal
            | BaseType::Boolean,
            _,
        ) => json_literal(value),
        (_, Value::String(s)) => Some(Term::string(s.clone())),
        // Strings written unquoted (numbers, booleans) are kept as their text.
        (_, Value::Number(_) | Value::Bool(_)) => scalar_to_string(value).map(Term::string),
        _ => None,
    }
}

/// The literal for a scalar by its JSON type (`None` for lists and mappings).
fn json_literal(value: &Value) -> Option<Term> {
    match value {
        Value::String(s) => Some(Term::string(s.clone())),
        Value::Bool(b) => Some(Term::typed(b.to_string(), XSD_BOOLEAN)),
        Value::Number(n) if n.is_i64() || n.is_u64() => {
            Some(Term::typed(n.to_string(), XSD_INTEGER))
        }
        Value::Number(n) => n
            .as_f64()
            .map(|f| Term::typed(double_lexical(f), XSD_DOUBLE)),
        _ => None,
    }
}

/// An `xsd:double` lexical form.
pub(crate) fn double_lexical(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "INF".into() } else { "-INF".into() }
    } else {
        format!("{f:?}")
    }
}

/// Serialise triples as N-Triples, one per line, each ending with ` .`.
pub fn to_ntriples(triples: &[Triple]) -> String {
    let mut out = String::new();
    for t in triples {
        out.push_str(&t.s.to_ntriples());
        out.push(' ');
        out.push_str(&Term::Iri(t.p.clone()).to_ntriples());
        out.push(' ');
        out.push_str(&t.o.to_ntriples());
        out.push_str(" .\n");
    }
    out
}

/// Escape an IRI for `<…>` in N-Triples / Turtle (UCHAR for forbidden characters).
pub(crate) fn escape_iri(iri: &str) -> String {
    let mut out = String::with_capacity(iri.len());
    for c in iri.chars() {
        match c {
            '\u{0}'..='\u{20}' | '<' | '>' | '"' | '{' | '}' | '|' | '^' | '`' | '\\' => {
                out.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// A double-quoted N-Triples / Turtle string literal.
pub(crate) fn quote_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7F}' => {
                out.push_str(&format!("\\u{:04X}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A blank node label restricted to `[A-Za-z0-9_-]` (other characters become `_`).
fn blank_label(label: &str) -> String {
    let s: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    match s.chars().next() {
        None => "b".into(),
        Some('-') => format!("b{s}"),
        _ => s,
    }
}

fn is_pn_prefix(p: &str) -> bool {
    let mut chars = p.chars();
    match chars.next() {
        None => true,
        Some(c) if c.is_ascii_alphabetic() => {
            chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && !p.ends_with('.')
        }
        _ => false,
    }
}

fn is_simple_local(l: &str) -> bool {
    let mut chars = l.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {
            chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        }
        _ => false,
    }
}

/// Turtle prefix table used by the Turtle generators.
#[derive(Debug, Clone, Default)]
pub(crate) struct TurtlePrefixes {
    entries: Vec<(String, String)>,
}

impl TurtlePrefixes {
    /// Add a prefix unless the name or namespace is already present or invalid.
    pub(crate) fn add(&mut self, prefix: &str, ns: &str) {
        if !is_pn_prefix(prefix)
            || ns.is_empty()
            || self.entries.iter().any(|(p, n)| p == prefix || n == ns)
        {
            return;
        }
        self.entries.push((prefix.to_string(), ns.to_string()));
    }

    /// Add the view's prefixes.
    pub(crate) fn add_all(&mut self, prefixes: &NamedMap<String>) {
        for (p, ns) in prefixes.iter() {
            self.add(p, ns);
        }
    }

    /// `@prefix` lines.
    pub(crate) fn header(&self) -> String {
        self.entries
            .iter()
            .map(|(p, ns)| format!("@prefix {p}: <{}> .\n", escape_iri(ns)))
            .collect()
    }

    /// The Turtle form of an IRI: a prefixed name where possible, else `<iri>`.
    pub(crate) fn iri(&self, iri: &str) -> String {
        let best = self
            .entries
            .iter()
            .filter(|(_, ns)| iri.starts_with(ns.as_str()) && is_simple_local(&iri[ns.len()..]))
            .max_by_key(|(_, ns)| ns.len());
        match best {
            Some((p, ns)) => format!("{p}:{}", &iri[ns.len()..]),
            None => format!("<{}>", escape_iri(iri)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntriples_escaping() {
        let t = Triple {
            s: Term::Iri("https://ex.org/a b".into()),
            p: "https://ex.org/p".into(),
            o: Term::string("line\n\"q\" \\"),
        };
        assert_eq!(
            to_ntriples(&[t]),
            "<https://ex.org/a\\u0020b> <https://ex.org/p> \"line\\n\\\"q\\\" \\\\\" .\n"
        );
        assert_eq!(
            Term::typed("1", XSD_INTEGER).to_ntriples(),
            "\"1\"^^<http://www.w3.org/2001/XMLSchema#integer>"
        );
        assert_eq!(Term::Blank("x.y".into()).to_ntriples(), "_:x_y");
    }

    #[test]
    fn extension_keys_project_at_every_level() {
        let view = crate::aixf_view().expect("aixf");
        let fm = serde_json::json!({
            "type": "Claim",
            "title": "T",
            "x-acme-owner": "team:x",
            "x-acme-tags": ["a", null, ["b"]],
            "x-acme-meta": { "score": 1.5, "ok": true, "none": null },
            "sources": [{ "resource": "r", "x-acme-weight": 3 }]
        });
        let ext = |k: &str| format!("urn:ext#{k}");
        let mut triples = Vec::new();
        let mut counter = 0;
        let subject = Term::Iri("urn:c".into());
        project_instance_with_extensions(
            &view,
            "AixfConcept",
            subject.clone(),
            &fm,
            &mut triples,
            &mut counter,
            &ext,
        );
        let objects = |s: &Term, p: &str| -> Vec<Term> {
            triples
                .iter()
                .filter(|t| &t.s == s && t.p == p)
                .map(|t| t.o.clone())
                .collect()
        };
        assert_eq!(
            objects(&subject, "urn:ext#x-acme-owner"),
            [Term::string("team:x")]
        );
        assert_eq!(
            objects(&subject, "urn:ext#x-acme-tags"),
            [Term::string("a"), Term::string("b")]
        );
        let meta = objects(&subject, "urn:ext#x-acme-meta");
        let [meta @ Term::Blank(_)] = meta.as_slice() else {
            panic!("one blank node expected: {meta:?}")
        };
        assert_eq!(
            objects(meta, "urn:ext#score"),
            [Term::typed("1.5", XSD_DOUBLE)]
        );
        assert_eq!(
            objects(meta, "urn:ext#ok"),
            [Term::typed("true", XSD_BOOLEAN)]
        );
        assert!(objects(meta, "urn:ext#none").is_empty());
        let weight: Vec<&Triple> = triples
            .iter()
            .filter(|t| t.p == "urn:ext#x-acme-weight")
            .collect();
        assert_eq!(weight.len(), 1);
        assert!(matches!(weight[0].s, Term::Blank(_)));
        assert_eq!(weight[0].o, Term::typed("3", XSD_INTEGER));
        // Declared keys keep their schema predicates only.
        assert!(!triples.iter().any(|t| t.p == "urn:ext#title"
            || t.p == "urn:ext#type"
            || t.p == "urn:ext#sources"
            || t.p == "urn:ext#resource"));
    }

    #[test]
    fn doubles() {
        assert_eq!(double_lexical(1.0), "1.0");
        assert_eq!(double_lexical(f64::INFINITY), "INF");
    }

    #[test]
    fn compaction() {
        let mut p = TurtlePrefixes::default();
        p.add("okf", "https://w3id.org/okf/ns#");
        assert_eq!(p.iri("https://w3id.org/okf/ns#Concept"), "okf:Concept");
        assert_eq!(
            p.iri("https://w3id.org/okf/ns#a.b"),
            "<https://w3id.org/okf/ns#a.b>"
        );
    }
}
