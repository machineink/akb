// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Projection of a bundle to RDF.
//!
//! Per concept (IRI = base + percent-encoded concept ID):
//!
//! - the frontmatter, projected through the LinkML schema of the chosen
//!   [`SchemaChoice`] with [`akb_linkml::project_instance`]: `rdf:type` the
//!   class chosen by `type` (and its `is_a` chain), one triple per schema slot,
//!   nested values as blank nodes; with [`ProjectOptions::include_extensions`]
//!   (the default) also the extension keys, see [below](#extension-keys);
//! - `okf:conceptId`, `okf:path`, optionally `okf:body`;
//! - derived facts: `okf:trustTier`, `okf:effectiveStatus`, `okf:stale` (at
//!   [`ProjectOptions::now`]);
//! - tags: `okf:taggedWith` a `skos:Concept` node `base + "tag/" + tag` (the tag
//!   literals are the schema's `okf:tags`);
//! - with [`ProjectOptions::include_graph`]: one `okf:linksTo` triple per bundle
//!   graph edge plus one sub-property triple per [`EdgeKind`] (see
//!   [`vocab::edge_kind_property`]), and for each AI-XF typed link whose `to`
//!   names a concept of the bundle (by `id`, path or alias) a direct
//!   `<from> aixfrel:<rel> <to>` triple. The edge properties used are declared
//!   as `rdf:Property` sub-properties of `okf:linksTo`.
//!
//! The bundle node (IRI = base) is an `okf:Bundle` with `dcterms:title`,
//! `dcterms:description`, `dcterms:license`, `okf:okfVersion` and one
//! `okf:hasConcept` per concept.
//!
//! # Extension keys
//!
//! A frontmatter key the schema does not define (OKF §4.1; conventionally
//! `x-<producer>-<name>`) is projected, unless
//! [`ProjectOptions::include_extensions`] is off, as a property in the
//! extension namespace [`vocab::OKF_EXT`] `https://w3id.org/okf/ext#`
//! (prefix `okfx:`):
//!
//! - **IRI**: [`extension_iri`] = `okfx:` + the key, percent-encoded: every
//!   UTF-8 byte other than ASCII letters, digits, `-`, `.`, `_` and `~` (the
//!   RFC 3986 unreserved characters) becomes `%XX` (upper-case hex), so the
//!   mapping is injective. `x-acme-owner` is
//!   `https://w3id.org/okf/ext#x-acme-owner` (`okfx:x-acme-owner`),
//!   `x-acme:a b` is `okfx:x-acme%3Aa%20b`.
//! - **Which keys**: a key of a mapping projected as LinkML class `C` is an
//!   extension key when no induced slot of `C` has it as its key. This holds
//!   at every nesting level: top-level frontmatter keys (class chosen by
//!   `type`) and keys inside defined mappings such as `sources[]` or AI-XF
//!   `links[]` entries (their range class).
//! - **Subject**: the node of the containing mapping: the concept IRI for
//!   top-level keys, the entry's blank node for nested ones (e.g.
//!   `sources: [{resource: r, x-acme-weight: 3}]` gives
//!   `_:s okf:resource "r" ; okfx:x-acme-weight 3`).
//! - **Values**, by YAML/JSON type: strings are `xsd:string` literals (so are
//!   timestamps, which stay their text), integers `xsd:integer`, other numbers
//!   `xsd:double`, booleans `xsd:boolean`; null is skipped; a list gives one
//!   triple per item (nested lists are flattened, null items skipped); a
//!   mapping is a fresh blank node, the object of the key's triple, whose own
//!   keys are all extension keys projected the same way (`okfx:<key>`).
//!
//! With [`ProjectOptions::custom_schema`], "the schema" is that schema: the keys it
//! defines get its slot IRIs and are not extension keys.
//!
//! Bundle-level keys (`index.md`) are not projected. The generated SHACL
//! shapes are open (not `sh:closed`), so extension properties never cause
//! violations.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use akb_linkml::SchemaView;
use akb_okf::bundle::Bundle;
use akb_okf::graph::{self, EdgeKind};
use akb_okf::model::{FrontLink, list_items, scalar_str};
use akb_okf::time::Instant;
use oxrdf::{BlankNode, Literal, NamedNode, NamedOrBlankNode, Term, Triple};
use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::vocab::{self, *};
use crate::{RdfError, Result};

/// File name of the AI-XF bundle manifest (AI-XF §10.3).
pub const AIXF_MANIFEST: &str = "manifest.ai-xf.yaml";

/// Which LinkML schema projects frontmatter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SchemaChoice {
    /// The OKF v0.3 schema.
    Okf,
    /// The AI-XF v0.6.2 schema (a superset of OKF).
    Aixf,
    /// AI-XF when the bundle root has `manifest.ai-xf.yaml`, else OKF.
    #[default]
    Auto,
}

impl SchemaChoice {
    /// The concrete schema for `bundle` (`Auto` resolved).
    pub fn resolve(self, bundle: &Bundle) -> SchemaChoice {
        match self {
            SchemaChoice::Auto if bundle.assets.contains(AIXF_MANIFEST) => SchemaChoice::Aixf,
            SchemaChoice::Auto => SchemaChoice::Okf,
            other => other,
        }
    }

    /// The LinkML view of this schema (`Auto` is AI-XF, the superset).
    pub fn view(self) -> Result<SchemaView> {
        Ok(match self {
            SchemaChoice::Okf => akb_linkml::okf_view()?,
            SchemaChoice::Aixf | SchemaChoice::Auto => akb_linkml::aixf_view()?,
        })
    }
}

/// A LinkML schema other than the built-in ones, usually one that imports `aixf.linkml`
/// or `okf.linkml` and adds classes and slots. Cheap to clone; two values are equal when
/// they share the same view.
#[derive(Debug, Clone)]
pub struct CustomSchema(Arc<SchemaView>);

impl CustomSchema {
    /// Wrap a loaded view.
    pub fn new(view: SchemaView) -> Self {
        Self(Arc::new(view))
    }

    /// The view.
    pub fn view(&self) -> &SchemaView {
        &self.0
    }
}

impl PartialEq for CustomSchema {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

fn effective_view(schema: SchemaChoice, custom: Option<&CustomSchema>) -> Result<Arc<SchemaView>> {
    match custom {
        Some(c) => Ok(Arc::clone(&c.0)),
        None => schema.view().map(Arc::new),
    }
}

/// Options of [`project_bundle`].
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectOptions {
    /// Base IRI; concept IRIs are `base + percent-encoded ID`. Empty means
    /// [`default_base`] of the bundle.
    pub base: String,
    /// Built-in schema used for frontmatter.
    pub schema: SchemaChoice,
    /// A schema to use for frontmatter instead of the built-in [`schema`](Self::schema).
    pub custom_schema: Option<CustomSchema>,
    /// Add `okf:body` literals.
    pub include_body: bool,
    /// Add bundle-graph edges and AI-XF typed-link triples.
    pub include_graph: bool,
    /// Project frontmatter extension keys as `okfx:` properties (see
    /// [Extension keys](crate::project#extension-keys)).
    pub include_extensions: bool,
    /// The instant at which `okf:stale` is evaluated.
    pub now: Instant,
}

impl ProjectOptions {
    /// Defaults at `now`: automatic base and schema, graph edges, extension
    /// keys, no bodies.
    pub fn at(now: Instant) -> Self {
        Self {
            base: String::new(),
            schema: SchemaChoice::Auto,
            custom_schema: None,
            include_body: false,
            include_graph: true,
            include_extensions: true,
            now,
        }
    }
}

/// The RDF projection of a bundle.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Projection {
    /// Triples, deduplicated, in a stable order.
    pub triples: Vec<Triple>,
    /// `(prefix, namespace)` pairs for serialisation.
    pub prefixes: Vec<(String, String)>,
    /// The base IRI (also the bundle node IRI).
    pub base: String,
    /// The built-in schema chosen (`Okf` or `Aixf`); unused when `custom_schema` is set.
    pub schema: SchemaChoice,
    /// The custom schema used, if any.
    pub custom_schema: Option<CustomSchema>,
    /// Concept IRI → concept ID.
    pub concepts: BTreeMap<String, String>,
}

impl Projection {
    /// The LinkML view that projected the frontmatter.
    pub fn view(&self) -> Result<Arc<SchemaView>> {
        effective_view(self.schema, self.custom_schema.as_ref())
    }

    /// The IRI of concept `id` under this projection's base.
    pub fn concept_iri(&self, id: &str) -> String {
        concept_iri(&self.base, id)
    }

    /// The concept ID of a concept IRI.
    pub fn concept_id_of(&self, iri: &str) -> Option<&str> {
        self.concepts.get(iri).map(String::as_str)
    }

    /// Add triples, skipping ones already present.
    pub fn extend(&mut self, triples: impl IntoIterator<Item = Triple>) {
        let mut seen: HashSet<Triple> = self.triples.iter().cloned().collect();
        for t in triples {
            if seen.insert(t.clone()) {
                self.triples.push(t);
            }
        }
    }
}

/// Characters escaped in concept IDs (the `/` separators stay).
const ID_ESCAPE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b']')
    .add(b'\\')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');
/// Characters escaped in single segments (tags, rels, base names).
const SEGMENT_ESCAPE: &AsciiSet = &ID_ESCAPE.add(b'/').add(b':');
/// Characters escaped in extension keys: all but RFC 3986 unreserved.
const EXTENSION_KEY_ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// `base + percent-encoded concept ID`.
pub fn concept_iri(base: &str, id: &str) -> String {
    format!("{base}{}", utf8_percent_encode(id, ID_ESCAPE))
}

/// The IRI of the `skos:Concept` node for a tag: `base + "tag/" + percent-encoded tag`.
pub fn tag_iri(base: &str, tag: &str) -> String {
    format!("{base}tag/{}", utf8_percent_encode(tag, SEGMENT_ESCAPE))
}

/// The predicate IRI of an AI-XF relationship: `aixfrel:<rel>`.
pub fn rel_iri(rel: &str) -> String {
    format!("{AIXF_REL}{}", utf8_percent_encode(rel, SEGMENT_ESCAPE))
}

/// The predicate IRI of a frontmatter extension key: `okfx:` + the key with
/// every byte outside `[A-Za-z0-9._~-]` percent-encoded (see
/// [Extension keys](crate::project#extension-keys)).
pub fn extension_iri(key: &str) -> String {
    format!(
        "{OKF_EXT}{}",
        utf8_percent_encode(key, EXTENSION_KEY_ESCAPE)
    )
}

/// The AI-XF `namespace` from the bundle's `manifest.ai-xf.yaml`, read from disk
/// when the bundle root is a directory.
pub fn bundle_namespace(bundle: &Bundle) -> Option<String> {
    if !bundle.assets.contains(AIXF_MANIFEST) {
        return None;
    }
    let text = std::fs::read_to_string(Path::new(&bundle.root).join(AIXF_MANIFEST)).ok()?;
    let (map, _) = akb_okf::yaml::parse_mapping(&text).ok()?;
    map.get("namespace")
        .and_then(scalar_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// `urn:okf:<namespace-or-dir-name>/`.
pub fn default_base(bundle: &Bundle) -> String {
    let name = bundle_namespace(bundle).unwrap_or_else(|| {
        let root = bundle.root.trim_end_matches(['/', '\\']);
        Path::new(root)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "bundle".to_string())
    });
    format!("urn:okf:{}/", utf8_percent_encode(&name, SEGMENT_ESCAPE))
}

fn iri(s: &str) -> NamedNode {
    NamedNode::new_unchecked(s)
}

fn string_lit(s: &str) -> Term {
    Literal::new_simple_literal(s).into()
}

fn bool_lit(b: bool) -> Term {
    Literal::new_typed_literal(b.to_string(), iri(XSD_BOOLEAN)).into()
}

/// Convert a `akb-linkml` term.
fn from_linkml_term(t: &akb_linkml::Term) -> Term {
    match t {
        akb_linkml::Term::Iri(i) => iri(i).into(),
        akb_linkml::Term::Blank(b) => BlankNode::new_unchecked(b.clone()).into(),
        akb_linkml::Term::Literal {
            value,
            datatype,
            lang,
        } => match (lang, datatype) {
            (Some(l), _) => Literal::new_language_tagged_literal(value.clone(), l.clone())
                .unwrap_or_else(|_| Literal::new_simple_literal(value.clone()))
                .into(),
            (None, Some(dt)) if dt != XSD_STRING => {
                Literal::new_typed_literal(value.clone(), iri(dt)).into()
            }
            _ => string_lit(value),
        },
    }
}

fn from_linkml_subject(t: &akb_linkml::Term) -> Option<NamedOrBlankNode> {
    match t {
        akb_linkml::Term::Iri(i) => Some(iri(i).into()),
        akb_linkml::Term::Blank(b) => Some(BlankNode::new_unchecked(b.clone()).into()),
        akb_linkml::Term::Literal { .. } => None,
    }
}

struct Builder {
    triples: Vec<Triple>,
    seen: HashSet<Triple>,
}

impl Builder {
    fn push(&mut self, s: impl Into<NamedOrBlankNode>, p: &str, o: impl Into<Term>) {
        let t = Triple::new(s, iri(p), o);
        if self.seen.insert(t.clone()) {
            self.triples.push(t);
        }
    }
}

/// Lookup of AI-XF link targets: frontmatter `id`s, then paths, then `aliases`.
struct LinkTargets<'a> {
    bundle: &'a Bundle,
    ids: BTreeMap<String, String>,
    aliases: BTreeMap<String, String>,
    namespace: Option<String>,
}

impl<'a> LinkTargets<'a> {
    fn new(bundle: &'a Bundle, namespace: Option<String>) -> Self {
        let mut ids = BTreeMap::new();
        let mut aliases = BTreeMap::new();
        for c in &bundle.concepts {
            if let Some(id) = c.frontmatter.str("id") {
                ids.entry(id.trim().to_string())
                    .or_insert_with(|| c.id.clone());
            }
            for a in list_items(c.frontmatter.get("aliases"))
                .into_iter()
                .filter_map(scalar_str)
            {
                aliases
                    .entry(a.trim().to_string())
                    .or_insert_with(|| c.id.clone());
            }
        }
        Self {
            bundle,
            ids,
            aliases,
            namespace,
        }
    }

    fn resolve(&self, from_path: &str, to: &str) -> Option<String> {
        let mut key = to.trim();
        key = key.strip_prefix("ai-xf://").unwrap_or(key);
        if let Some(ns) = &self.namespace
            && let Some(rest) = key
                .strip_prefix(ns.as_str())
                .and_then(|r| r.strip_prefix('/'))
        {
            key = rest;
        }
        if let Some(id) = self.ids.get(key) {
            return Some(id.clone());
        }
        if let Some(id) = self.bundle.resolve_ref(from_path, key, false).concept_id() {
            return Some(id.to_string());
        }
        self.aliases.get(key).cloned()
    }
}

/// Project `bundle` to RDF.
pub fn project_bundle(bundle: &Bundle, opts: &ProjectOptions) -> Result<Projection> {
    let base = if opts.base.trim().is_empty() {
        default_base(bundle)
    } else {
        opts.base.trim().to_string()
    };
    NamedNode::new(&base).map_err(|e| RdfError::InvalidIri {
        iri: base.clone(),
        message: e.to_string(),
    })?;
    let schema = opts.schema.resolve(bundle);
    let view = effective_view(schema, opts.custom_schema.as_ref())?;
    let mut b = Builder {
        triples: Vec::new(),
        seen: HashSet::new(),
    };
    let mut concepts = BTreeMap::new();
    let bundle_node = iri(&base);

    b.push(bundle_node.clone(), RDF_TYPE, iri(OKF_BUNDLE));
    let meta = &bundle.metadata;
    if let Some(t) = &meta.title {
        b.push(bundle_node.clone(), DCTERMS_TITLE, string_lit(t));
    }
    if let Some(d) = &meta.description {
        b.push(bundle_node.clone(), DCTERMS_DESCRIPTION, string_lit(d));
    }
    if let Some(l) = &meta.license {
        b.push(bundle_node.clone(), DCTERMS_LICENSE, string_lit(l));
    }
    if let Some(v) = &meta.okf_version {
        b.push(bundle_node.clone(), OKF_OKF_VERSION, string_lit(v));
    }

    let mut blank_counter = 0usize;
    let mut tags_seen: BTreeSet<String> = BTreeSet::new();
    for c in &bundle.concepts {
        let c_iri = concept_iri(&base, &c.id);
        concepts.insert(c_iri.clone(), c.id.clone());
        let node = iri(&c_iri);
        b.push(bundle_node.clone(), OKF_HAS_CONCEPT, node.clone());

        let fm = &c.frontmatter;
        if let Some(class) = view.class_for_okf_type(&c.type_name()) {
            let mut lt = Vec::new();
            let value = Value::Object(fm.raw.clone());
            let subject = akb_linkml::Term::Iri(c_iri.clone());
            if opts.include_extensions {
                akb_linkml::rdf::project_instance_with_extensions(
                    &view,
                    &class,
                    subject,
                    &value,
                    &mut lt,
                    &mut blank_counter,
                    &extension_iri,
                );
            } else {
                akb_linkml::project_instance(
                    &view,
                    &class,
                    subject,
                    &value,
                    &mut lt,
                    &mut blank_counter,
                );
            }
            for t in &lt {
                if let Some(s) = from_linkml_subject(&t.s) {
                    b.push(s, &t.p, from_linkml_term(&t.o));
                }
            }
        }
        b.push(node.clone(), OKF_CONCEPT_ID, string_lit(&c.id));
        b.push(node.clone(), OKF_PATH, string_lit(&c.path));
        if opts.include_body {
            b.push(node.clone(), OKF_BODY, string_lit(&c.body));
        }
        b.push(
            node.clone(),
            OKF_TRUST_TIER,
            string_lit(fm.trust_tier().as_str()),
        );
        b.push(
            node.clone(),
            OKF_EFFECTIVE_STATUS,
            string_lit(&fm.effective_status()),
        );
        b.push(node.clone(), OKF_STALE, bool_lit(fm.is_stale(opts.now)));
        for tag in fm.tags() {
            let t_iri = iri(&tag_iri(&base, &tag));
            b.push(node.clone(), OKF_TAGGED_WITH, t_iri.clone());
            if tags_seen.insert(tag.clone()) {
                b.push(t_iri.clone(), RDF_TYPE, iri(SKOS_CONCEPT));
                b.push(t_iri, SKOS_PREF_LABEL, string_lit(&tag));
            }
        }
    }

    if opts.include_graph {
        let mut kinds_used: BTreeSet<EdgeKind> = BTreeSet::new();
        let g = graph::build(bundle);
        for e in &g.edges {
            let from = iri(&concept_iri(&base, &e.from));
            let to = iri(&concept_iri(&base, &e.to));
            b.push(from.clone(), OKF_LINKS_TO, to.clone());
            for k in &e.kinds {
                kinds_used.insert(*k);
                b.push(from.clone(), vocab::edge_kind_property(*k), to.clone());
            }
        }
        let targets = LinkTargets::new(bundle, bundle_namespace(bundle));
        let mut rels_used: BTreeSet<String> = BTreeSet::new();
        for c in &bundle.concepts {
            for link in c.frontmatter.links() {
                let FrontLink::Typed {
                    rel: Some(rel),
                    to: Some(to),
                    ..
                } = link
                else {
                    continue;
                };
                let rel = rel.trim();
                let Some(target) = targets.resolve(&c.path, &to) else {
                    continue;
                };
                if rel.is_empty() {
                    continue;
                }
                let p = rel_iri(rel);
                b.push(
                    iri(&concept_iri(&base, &c.id)),
                    &p,
                    iri(&concept_iri(&base, &target)),
                );
                rels_used.insert(rel.to_string());
            }
        }
        if !kinds_used.is_empty() || !rels_used.is_empty() {
            b.push(iri(OKF_LINKS_TO), RDF_TYPE, iri(RDF_PROPERTY));
            b.push(iri(OKF_LINKS_TO), RDFS_LABEL, string_lit("links to"));
        }
        for k in kinds_used {
            let p = iri(vocab::edge_kind_property(k));
            b.push(p.clone(), RDF_TYPE, iri(RDF_PROPERTY));
            b.push(p.clone(), RDFS_SUB_PROPERTY_OF, iri(OKF_LINKS_TO));
            b.push(p, RDFS_LABEL, string_lit(vocab::edge_kind_label(k)));
        }
        for rel in rels_used {
            let p = iri(&rel_iri(&rel));
            b.push(p.clone(), RDF_TYPE, iri(RDF_PROPERTY));
            b.push(p.clone(), RDFS_SUB_PROPERTY_OF, iri(OKF_LINKS_TO));
            b.push(p, RDFS_LABEL, string_lit(&rel));
        }
    }

    let mut prefixes: Vec<(String, String)> = vocab::PREFIXES
        .iter()
        .map(|(p, n)| (p.to_string(), n.to_string()))
        .collect();
    if let Some(custom) = &opts.custom_schema {
        for (p, ns) in custom.view().prefixes().iter() {
            if !prefixes.iter().any(|(q, n)| q == p || n == ns) {
                prefixes.push((p.to_string(), ns.clone()));
            }
        }
    }
    prefixes.push(("bundle".into(), base.clone()));
    Ok(Projection {
        triples: b.triples,
        prefixes,
        base,
        schema,
        custom_schema: opts.custom_schema.clone(),
        concepts,
    })
}

/// Serialise as Turtle with the projection's prefixes.
pub fn to_turtle(p: &Projection) -> Result<String> {
    triples_to_turtle(&p.triples, &p.prefixes)
}

/// Serialise triples as Turtle with `prefixes` (invalid namespaces are skipped).
/// Triples are grouped by subject, in order of first appearance.
pub fn triples_to_turtle(triples: &[Triple], prefixes: &[(String, String)]) -> Result<String> {
    let mut ser = oxttl::TurtleSerializer::new();
    for (p, ns) in prefixes {
        if let Ok(s) = ser.clone().with_prefix(p.as_str(), ns.as_str()) {
            ser = s;
        }
    }
    let mut order: std::collections::HashMap<&NamedOrBlankNode, usize> =
        std::collections::HashMap::new();
    for t in triples {
        let n = order.len();
        order.entry(&t.subject).or_insert(n);
    }
    let mut grouped: Vec<&Triple> = triples.iter().collect();
    grouped.sort_by_key(|t| order.get(&t.subject).copied().unwrap_or(usize::MAX));
    let mut w = ser.for_writer(Vec::new());
    for t in grouped {
        w.serialize_triple(t)
            .map_err(|e| RdfError::Serialize(e.to_string()))?;
    }
    let bytes = w.finish().map_err(|e| RdfError::Serialize(e.to_string()))?;
    String::from_utf8(bytes).map_err(|e| RdfError::Serialize(e.to_string()))
}

/// Serialise as N-Triples, one triple per line.
pub fn to_ntriples(p: &Projection) -> String {
    triples_to_ntriples(&p.triples)
}

/// Serialise triples as N-Triples, one triple per line.
pub fn triples_to_ntriples(triples: &[Triple]) -> String {
    let mut out = String::new();
    for t in triples {
        out.push_str(&t.to_string());
        out.push_str(" .\n");
    }
    out
}

/// Parse Turtle into triples (blank nodes keep fresh labels).
pub fn parse_turtle(text: &str) -> Result<Vec<Triple>> {
    oxttl::TurtleParser::new()
        .for_slice(text.as_bytes())
        .map(|r| r.map_err(|e| RdfError::Parse(e.to_string())))
        .collect()
}
