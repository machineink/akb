// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! JSON-LD serialisation of the RDF projection.
//!
//! Every document embeds one `@context` with:
//!
//! - `@version: 1.1` and `@vocab` = [`vocab::OKF_EXT`], so an extension key
//!   `x-acme-owner` is written as the bare key `x-acme-owner`;
//! - the projection's prefixes ([`vocab::PREFIXES`], `bundle:` = the base,
//!   ontology prefixes added to the projection) and the LinkML schema's;
//! - the class terms of [`akb_linkml::to_jsonld_context`] (with their
//!   type-scoped slot terms) for the classes the document uses.
//!
//! A node typed with a LinkML class names that class as a term first in
//! `@type` (the rest of its `is_a` chain and other classes are compact IRIs),
//! so its frontmatter properties use the schema's keys (`title`, `type`,
//! `sources`, …). Other properties are compact IRIs (`okf:trustTier`,
//! `aixfrel:depends-on`), IRI objects are `{"@id": …}` references, and blank
//! nodes referenced once are embedded. Literals keep their exact lexical
//! form: plain strings are JSON strings, canonical integers (up to 2^53) and
//! booleans are JSON numbers and booleans, anything else is a value object;
//! under a coerced slot term the coerced datatype is written as a string.
//!
//! Expanding a document of [`to_jsonld`] to RDF gives back the projection's
//! graph (up to blank node labels).

use std::collections::{BTreeSet, HashMap, HashSet};

use akb_linkml::gen_jsonld_context::{JsonLdTerm, OKF_EXT_NAMESPACE, prefix_definition};
use akb_linkml::{SchemaView, class_terms, to_jsonld_context};
use akb_okf::bundle::Bundle;
use oxrdf::{Literal, NamedNode, NamedOrBlankNode, Term, Triple};
use serde_json::{Map, Value, json};

use crate::project::{ProjectOptions, Projection, project_bundle};
use crate::vocab::{self, *};
use crate::{RdfError, Result};

/// The largest integer every JSON parser reads exactly.
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

/// The projection as a JSON-LD document `{"@context": …, "@graph": [...]}`:
/// one node object per subject in order of first appearance, blank nodes
/// referenced once embedded where they are used. When the projection's
/// LinkML schema fails to load, properties are written as compact IRIs only.
pub fn to_jsonld(p: &Projection) -> Value {
    let view = p.view().ok();
    let mut w = Writer::new(p, view.as_deref(), &p.triples);
    let mut graph = Vec::new();
    for s in w.subjects.clone() {
        let embeddable = matches!(s, NamedOrBlankNode::BlankNode(_)) && w.ref_count(&s) == 1;
        if !embeddable && !w.emitted.contains(&s) {
            graph.push(Value::Object(w.node(&s, true)));
        }
    }
    // Blank nodes referenced once from a node never reached (a blank cycle).
    for s in w.subjects.clone() {
        if !w.emitted.contains(&s) {
            graph.push(Value::Object(w.node(&s, true)));
        }
    }
    let mut doc = Map::new();
    doc.insert("@context".into(), w.context());
    doc.insert("@graph".into(), Value::Array(graph));
    Value::Object(doc)
}

/// A JSON-LD document for concept `concept_id` of `bundle`, projected with
/// `opts`: the concept node with its frontmatter properties, derived facts
/// (`okf:trustTier`, `okf:effectiveStatus`, `okf:stale`, …) and outgoing
/// links as `{"@id": …}` references, nested values embedded, and an
/// embedded `@context`. `@type` is the concept's class term, the rest of
/// its `is_a` chain, then `ontology_types` (absolute IRIs, e.g. ontology
/// classes the concept's type maps to).
///
/// `None` when the bundle has no concept `concept_id`; an error when the
/// projection fails or an ontology type is not a valid IRI.
pub fn concept_jsonld(
    bundle: &Bundle,
    concept_id: &str,
    opts: &ProjectOptions,
    ontology_types: &[String],
) -> Result<Option<Value>> {
    let p = project_bundle(bundle, opts)?;
    let iri = p.concept_iri(concept_id);
    if !p.concepts.contains_key(&iri) {
        return Ok(None);
    }
    let node = NamedNode::new_unchecked(iri);
    let mut triples = p.triples.clone();
    for t in ontology_types {
        let class = NamedNode::new(t.trim()).map_err(|e| RdfError::InvalidIri {
            iri: t.clone(),
            message: e.to_string(),
        })?;
        let triple = Triple::new(node.clone(), NamedNode::new_unchecked(RDF_TYPE), class);
        if !triples.contains(&triple) {
            triples.push(triple);
        }
    }
    let view = p.view()?;
    let mut w = Writer::new(&p, Some(&view), &triples);
    let body = w.node(&node.into(), true);
    Ok(Some(document(w.context(), body)))
}

/// A JSON-LD document for the bundle node of `bundle` projected with `opts`:
/// `okf:Bundle` with its metadata (`dcterms:title`, `dcterms:description`,
/// `dcterms:license`, `okf:okfVersion`) and `okf:hasConcept` listing each
/// concept as an embedded node with its `@type`, `okf:conceptId`, `title` and
/// `type`.
pub fn bundle_jsonld(bundle: &Bundle, opts: &ProjectOptions) -> Result<Value> {
    let p = project_bundle(bundle, opts)?;
    let bundle_node: NamedOrBlankNode = NamedNode::new_unchecked(p.base.clone()).into();
    let summary = [RDF_TYPE, OKF_CONCEPT_ID, DCTERMS_TITLE, OKF_CONCEPT_TYPE];
    let triples: Vec<Triple> = p
        .triples
        .iter()
        .filter(|t| {
            t.subject == bundle_node
                || (matches!(&t.subject, NamedOrBlankNode::NamedNode(n) if p.concepts.contains_key(n.as_str()))
                    && summary.contains(&t.predicate.as_str()))
        })
        .cloned()
        .collect();
    let view = p.view()?;
    let mut w = Writer::new(&p, Some(&view), &triples);
    w.embed_iris = true;
    let body = w.node(&bundle_node, true);
    Ok(document(w.context(), body))
}

fn document(context: Value, body: Map<String, Value>) -> Value {
    let mut doc = Map::new();
    doc.insert("@context".into(), context);
    doc.extend(body);
    Value::Object(doc)
}

/// A LinkML class usable as a `@type` term.
struct ClassTerm {
    name: String,
    iri: String,
    /// IRIs of the class's `is_a` chain, self first.
    chain: Vec<String>,
    terms: Vec<JsonLdTerm>,
}

/// Writes node objects for the triples of one document.
struct Writer<'a> {
    /// `(prefix, namespace)` pairs of the context.
    prefixes: Vec<(String, String)>,
    /// The LinkML context's entries (prefixes and class terms).
    linkml_context: Map<String, Value>,
    classes: Vec<ClassTerm>,
    /// Every non-keyword key of the context (prefixes, class names).
    root_terms: HashSet<String>,
    subjects: Vec<NamedOrBlankNode>,
    by_subject: HashMap<NamedOrBlankNode, Vec<(&'a NamedNode, &'a Term)>>,
    blank_refs: HashMap<NamedOrBlankNode, usize>,
    emitted: HashSet<NamedOrBlankNode>,
    in_progress: HashSet<NamedOrBlankNode>,
    used_classes: BTreeSet<String>,
    /// Embed IRI objects that are subjects of the document (bundle summaries).
    embed_iris: bool,
}

impl<'a> Writer<'a> {
    fn new(p: &Projection, view: Option<&SchemaView>, triples: &'a [Triple]) -> Self {
        let mut prefixes: Vec<(String, String)> = Vec::new();
        let mut add = |name: &str, ns: &str| {
            if !name.is_empty()
                && !name.starts_with('@')
                && !name.contains(':')
                && !prefixes.iter().any(|(q, _)| q == name)
            {
                prefixes.push((name.to_string(), ns.to_string()));
            }
        };
        for (name, ns) in &p.prefixes {
            add(name, ns);
        }
        add("okfx", OKF_EXT_NAMESPACE);
        let mut linkml_context = Map::new();
        let mut classes = Vec::new();
        if let Some(view) = view
            && let Value::Object(mut doc) = to_jsonld_context(view)
            && let Some(Value::Object(ctx)) = doc.remove("@context")
        {
            let class_names: HashSet<&str> = view.all_classes().map(|c| c.name.as_str()).collect();
            for (key, value) in &ctx {
                if key.starts_with('@') || class_names.contains(key.as_str()) {
                    continue;
                }
                let ns = match value {
                    Value::String(ns) => Some(ns.as_str()),
                    Value::Object(def) => def.get("@id").and_then(Value::as_str),
                    _ => None,
                };
                if let Some(ns) = ns {
                    add(key, ns);
                }
            }
            for class in view.all_classes() {
                if prefixes.iter().any(|(q, _)| *q == class.name) {
                    continue;
                }
                let Some(iri) = view.class_uri(&class.name) else {
                    continue;
                };
                classes.push(ClassTerm {
                    name: class.name.clone(),
                    iri,
                    chain: view
                        .class_is_a_chain(&class.name)
                        .iter()
                        .filter_map(|c| view.class_uri(c))
                        .collect(),
                    terms: class_terms(view, &class.name),
                });
            }
            linkml_context = ctx;
        }
        let root_terms = prefixes
            .iter()
            .map(|(p, _)| p.clone())
            .chain(classes.iter().map(|c| c.name.clone()))
            .collect();

        let mut subjects = Vec::new();
        let mut by_subject: HashMap<NamedOrBlankNode, Vec<(&NamedNode, &Term)>> = HashMap::new();
        let mut blank_refs: HashMap<NamedOrBlankNode, usize> = HashMap::new();
        for t in triples {
            let entry = by_subject.entry(t.subject.clone()).or_insert_with(|| {
                subjects.push(t.subject.clone());
                Vec::new()
            });
            entry.push((&t.predicate, &t.object));
            if let Term::BlankNode(b) = &t.object {
                *blank_refs.entry(b.clone().into()).or_default() += 1;
            }
        }
        Self {
            prefixes,
            linkml_context,
            classes,
            root_terms,
            subjects,
            by_subject,
            blank_refs,
            emitted: HashSet::new(),
            in_progress: HashSet::new(),
            used_classes: BTreeSet::new(),
            embed_iris: false,
        }
    }

    fn ref_count(&self, node: &NamedOrBlankNode) -> usize {
        self.blank_refs.get(node).copied().unwrap_or(0)
    }

    /// The `@context` object: version, vocabulary, prefixes and the class
    /// terms used so far.
    fn context(&self) -> Value {
        let mut ctx = Map::new();
        ctx.insert("@version".into(), json!(1.1));
        ctx.insert("@vocab".into(), json!(vocab::OKF_EXT));
        for (p, ns) in &self.prefixes {
            ctx.insert(p.clone(), prefix_definition(ns));
        }
        for name in &self.used_classes {
            if let Some(def) = self.linkml_context.get(name) {
                ctx.insert(name.clone(), def.clone());
            }
        }
        Value::Object(ctx)
    }

    fn compact(&self, iri: &str) -> String {
        akb_linkml::gen_jsonld_context::compact_iri(iri, &self.prefixes)
    }

    /// The node or blank node identifier for `@id`.
    fn id(&self, node: &NamedOrBlankNode) -> String {
        match node {
            NamedOrBlankNode::NamedNode(n) => self.compact(n.as_str()),
            NamedOrBlankNode::BlankNode(b) => format!("_:{}", b.as_str()),
        }
    }

    /// The index of the class whose term types a node with `types`: the one
    /// with the longest `is_a` chain all of whose IRIs are among `types`.
    fn node_class(&self, types: &[&NamedNode]) -> Option<usize> {
        let has = |iri: &str| types.iter().any(|t| t.as_str() == iri);
        let mut best: Option<usize> = None;
        for (i, c) in self.classes.iter().enumerate() {
            if has(&c.iri)
                && c.chain.iter().all(|iri| has(iri))
                && best.is_none_or(|b| self.classes[b].chain.len() < c.chain.len())
            {
                best = Some(i);
            }
        }
        best
    }

    /// The key of `predicate` in a node of `class`: the class's slot term,
    /// a bare `@vocab`-relative extension key, else a compact IRI.
    fn key<'c>(
        &self,
        predicate: &str,
        class: Option<&'c ClassTerm>,
    ) -> (String, Option<&'c JsonLdTerm>) {
        if let Some(term) = class.and_then(|c| c.terms.iter().find(|t| t.iri == predicate)) {
            return (term.name.clone(), Some(term));
        }
        if let Some(local) = predicate.strip_prefix(OKF_EXT_NAMESPACE) {
            let is_term = |k: &str| {
                self.root_terms.contains(k)
                    || class.is_some_and(|c| c.terms.iter().any(|t| t.name == k))
            };
            if !local.is_empty()
                && local
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-._~%".contains(c))
                && !is_term(local)
            {
                return (local.to_string(), None);
            }
        }
        (self.compact(predicate), None)
    }

    /// The node object of `subject`; `with_id` adds `@id` (always for IRIs).
    fn node(&mut self, subject: &NamedOrBlankNode, with_id: bool) -> Map<String, Value> {
        self.emitted.insert(subject.clone());
        self.in_progress.insert(subject.clone());
        let pairs = self.by_subject.get(subject).cloned().unwrap_or_default();
        let mut out = Map::new();
        if with_id || matches!(subject, NamedOrBlankNode::NamedNode(_)) {
            out.insert("@id".into(), json!(self.id(subject)));
        }

        let types: Vec<&NamedNode> = pairs
            .iter()
            .filter(|(p, _)| p.as_str() == RDF_TYPE)
            .filter_map(|(_, o)| match o {
                Term::NamedNode(n) => Some(n),
                _ => None,
            })
            .collect();
        let class_index = self.node_class(&types);
        let mut type_values: Vec<String> = Vec::new();
        if let Some(i) = class_index {
            let name = self.classes[i].name.clone();
            self.used_classes.insert(name.clone());
            type_values.push(name);
        }
        let class_iri = class_index.map(|i| self.classes[i].iri.clone());
        for t in &types {
            if Some(t.as_str()) != class_iri.as_deref() {
                type_values.push(self.compact(t.as_str()));
            }
        }
        match type_values.len() {
            0 => {}
            1 => {
                out.insert("@type".into(), json!(type_values[0]));
            }
            _ => {
                out.insert("@type".into(), json!(type_values));
            }
        }

        let mut groups: Vec<(&NamedNode, Vec<&Term>)> = Vec::new();
        for (p, o) in &pairs {
            if p.as_str() == RDF_TYPE && matches!(o, Term::NamedNode(_)) {
                continue;
            }
            match groups.iter_mut().find(|(q, _)| q == p) {
                Some((_, objects)) => objects.push(o),
                None => groups.push((p, vec![o])),
            }
        }
        for (p, objects) in groups {
            let class = class_index.map(|i| &self.classes[i]);
            let (key, term) = self.key(p.as_str(), class);
            let datatype = term.and_then(|t| t.datatype);
            let multivalued = term.is_some_and(|t| t.multivalued);
            let values: Vec<Value> = objects
                .into_iter()
                .map(|o| self.value(o, datatype))
                .collect();
            let value = if values.len() == 1 && !multivalued {
                values.into_iter().next().unwrap_or(Value::Null)
            } else {
                Value::Array(values)
            };
            out.insert(key, value);
        }
        self.in_progress.remove(subject);
        out
    }

    fn value(&mut self, o: &Term, datatype: Option<&str>) -> Value {
        match o {
            Term::NamedNode(n) => {
                let node: NamedOrBlankNode = n.clone().into();
                if self.embed_iris
                    && self.by_subject.contains_key(&node)
                    && !self.emitted.contains(&node)
                {
                    Value::Object(self.node(&node, true))
                } else {
                    json!({ "@id": self.compact(n.as_str()) })
                }
            }
            Term::BlankNode(b) => {
                let node: NamedOrBlankNode = b.clone().into();
                if self.by_subject.contains_key(&node)
                    && !self.emitted.contains(&node)
                    && !self.in_progress.contains(&node)
                {
                    let with_id = self.ref_count(&node) != 1;
                    Value::Object(self.node(&node, with_id))
                } else {
                    json!({ "@id": format!("_:{}", b.as_str()) })
                }
            }
            Term::Literal(l) => self.literal(l, datatype),
        }
    }

    /// A literal under a term coerced to `coercion` (or not coerced).
    fn literal(&self, l: &Literal, coercion: Option<&str>) -> Value {
        let lex = l.value();
        if let Some(lang) = l.language() {
            return json!({ "@value": lex, "@language": lang });
        }
        let dt = l.datatype().as_str();
        let native = || -> Option<Value> {
            match dt {
                XSD_INTEGER => lex
                    .parse::<i64>()
                    .ok()
                    .filter(|n| n.to_string() == lex && n.abs() <= MAX_SAFE_INTEGER)
                    .map(|n| json!(n)),
                XSD_BOOLEAN => match lex {
                    "true" => Some(json!(true)),
                    "false" => Some(json!(false)),
                    _ => None,
                },
                _ => None,
            }
        };
        match coercion {
            Some(c) if c == dt => native().unwrap_or_else(|| json!(lex)),
            Some(_) if dt == XSD_STRING => json!({ "@value": lex }),
            Some(_) => json!({ "@value": lex, "@type": self.compact(dt) }),
            None if dt == XSD_STRING => json!(lex),
            None => native().unwrap_or_else(|| json!({ "@value": lex, "@type": self.compact(dt) })),
        }
    }
}
