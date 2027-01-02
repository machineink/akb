// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Parsing ontology documents and extracting their terms.
//!
//! Formats: Turtle, N-Triples and RDF/XML (through `oxigraph::io`).
//!
//! Terms are IRI subjects typed as
//!
//! - classes: `owl:Class`, `rdfs:Class`, and `skos:Concept` (concepts of a
//!   concept scheme are treated as class-like, unless they are also declared
//!   properties);
//! - properties: `owl:ObjectProperty`, `owl:DatatypeProperty`,
//!   `owl:AnnotationProperty`, `rdf:Property`.
//!
//! with labels (`rdfs:label`, `skos:prefLabel`; English or untagged first),
//! comments (`rdfs:comment`, `skos:definition`, `dcterms:description`), parents
//! (`rdfs:subClassOf`, `skos:broader`, `rdfs:subPropertyOf`; IRIs only),
//! deprecation (`owl:deprecated true`), `rdfs:domain` and `rdfs:range`.
//! Ontology metadata comes from the first `owl:Ontology` subject.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use oxigraph::io::{RdfFormat, RdfParser};
use oxrdf::{NamedOrBlankNode, Term, Triple};
use serde::{Deserialize, Serialize};

use crate::{OntologyError, Result};

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
const OWL: &str = "http://www.w3.org/2002/07/owl#";
const SKOS: &str = "http://www.w3.org/2004/02/skos/core#";
const DCTERMS: &str = "http://purl.org/dc/terms/";
const DC11: &str = "http://purl.org/dc/elements/1.1/";

/// A serialisation of an ontology document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OntologyFormat {
    /// Turtle (`.ttl`).
    Turtle,
    /// N-Triples (`.nt`).
    NTriples,
    /// RDF/XML (`.rdf`, `.owl`, `.xml`).
    RdfXml,
}

impl OntologyFormat {
    /// The file extension used for stored copies.
    pub fn extension(self) -> &'static str {
        match self {
            OntologyFormat::Turtle => "ttl",
            OntologyFormat::NTriples => "nt",
            OntologyFormat::RdfXml => "rdf",
        }
    }

    /// Parse a format name: `turtle`/`ttl`, `ntriples`/`nt`/`n-triples`, `rdfxml`/`rdf-xml`/`xml`/`rdf`/`owl`.
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "turtle" | "ttl" => Some(OntologyFormat::Turtle),
            "ntriples" | "n-triples" | "nt" => Some(OntologyFormat::NTriples),
            "rdfxml" | "rdf-xml" | "rdf/xml" | "xml" | "rdf" | "owl" => {
                Some(OntologyFormat::RdfXml)
            }
            _ => None,
        }
    }

    /// Detect the format from a file name and its text: `.ttl` and `.nt` by
    /// extension; otherwise RDF/XML when the text starts like XML, else Turtle.
    pub fn detect(path: &Path, text: &str) -> Self {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("ttl") | Some("turtle") => OntologyFormat::Turtle,
            Some("nt") => OntologyFormat::NTriples,
            _ if text
                .trim_start_matches('\u{feff}')
                .trim_start()
                .starts_with('<')
                && (text.contains("<?xml")
                    || text.contains("rdf:RDF")
                    || text.contains("<RDF")) =>
            {
                OntologyFormat::RdfXml
            }
            _ => OntologyFormat::Turtle,
        }
    }

    fn rdf_format(self) -> RdfFormat {
        match self {
            OntologyFormat::Turtle => RdfFormat::Turtle,
            OntologyFormat::NTriples => RdfFormat::NTriples,
            OntologyFormat::RdfXml => RdfFormat::RdfXml,
        }
    }
}

/// Parse a document into triples.
pub fn parse_triples(text: &str, format: OntologyFormat) -> Result<Vec<Triple>> {
    RdfParser::from_format(format.rdf_format())
        .without_named_graphs()
        .for_slice(text.as_bytes())
        .map(|q| {
            q.map(|q| Triple::new(q.subject, q.predicate, q.object))
                .map_err(|e| OntologyError::Parse(e.to_string()))
        })
        .collect()
}

/// Whether a term is a class or a property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TermKind {
    /// A class (or a class-like `skos:Concept`).
    Class,
    /// A property.
    Property,
}

/// One term defined by an ontology.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OntologyTerm {
    /// IRI.
    pub iri: String,
    /// Class or property.
    pub kind: Option<TermKind>,
    /// The declaring `rdf:type` IRIs (`owl:Class`, `rdf:Property`, …).
    pub declared_as: Vec<String>,
    /// Labels, preferred first.
    pub labels: Vec<String>,
    /// Comments and definitions, preferred first.
    pub comments: Vec<String>,
    /// Superclasses, broader concepts or super-properties (IRIs).
    pub parents: Vec<String>,
    /// `owl:deprecated true`.
    pub deprecated: bool,
    /// `rdfs:domain` IRIs.
    pub domain: Vec<String>,
    /// `rdfs:range` IRIs.
    pub range: Vec<String>,
}

impl OntologyTerm {
    /// The preferred label.
    pub fn label(&self) -> Option<&str> {
        self.labels.first().map(String::as_str)
    }
    /// The preferred comment.
    pub fn comment(&self) -> Option<&str> {
        self.comments.first().map(String::as_str)
    }
    /// The part after the last `#` or `/`.
    pub fn local_name(&self) -> &str {
        local_name(&self.iri)
    }
    /// `true` for classes.
    pub fn is_class(&self) -> bool {
        self.kind == Some(TermKind::Class)
    }
}

/// The part of an IRI after its last `#` or `/` (or `:` for URNs).
pub fn local_name(iri: &str) -> &str {
    let trimmed = iri.trim_end_matches(['#', '/']);
    trimmed.rsplit(['#', '/', ':']).next().unwrap_or(trimmed)
}

/// The namespace of an IRI: everything up to and including its last `#` or `/`.
pub fn namespace_of(iri: &str) -> &str {
    match iri.rfind(['#', '/']) {
        Some(i) => &iri[..=i],
        None => iri,
    }
}

/// A parsed ontology.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OntologyInfo {
    /// The `owl:Ontology` IRI.
    pub ontology_iri: Option<String>,
    /// `dcterms:title`, `dc:title` or `rdfs:label` of the ontology.
    pub title: Option<String>,
    /// `dcterms:description`, `dc:description` or `rdfs:comment` of the ontology.
    pub description: Option<String>,
    /// `owl:versionInfo`.
    pub version: Option<String>,
    /// `owl:versionIRI`.
    pub version_iri: Option<String>,
    /// Classes and properties by IRI.
    pub terms: BTreeMap<String, OntologyTerm>,
    /// Every triple of the document.
    pub triples: Vec<Triple>,
}

impl OntologyInfo {
    /// Classes, sorted by IRI.
    pub fn classes(&self) -> impl Iterator<Item = &OntologyTerm> {
        self.terms
            .values()
            .filter(|t| t.kind == Some(TermKind::Class))
    }
    /// Properties, sorted by IRI.
    pub fn properties(&self) -> impl Iterator<Item = &OntologyTerm> {
        self.terms
            .values()
            .filter(|t| t.kind == Some(TermKind::Property))
    }
    /// The most frequent namespace among defined terms (ties: shortest, then alphabetical).
    pub fn detected_namespace(&self) -> Option<String> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for t in self.terms.values() {
            let ns = namespace_of(&t.iri);
            if ns.len() < t.iri.len() {
                *counts.entry(ns).or_default() += 1;
            }
        }
        counts
            .into_iter()
            .max_by(|a, b| {
                a.1.cmp(&b.1)
                    .then(b.0.len().cmp(&a.0.len()))
                    .then(b.0.cmp(a.0))
            })
            .map(|(ns, _)| ns.to_string())
    }
}

fn owl_or_rdfs_class(iri: &str) -> bool {
    iri == format!("{OWL}Class") || iri == format!("{RDFS}Class")
}

fn class_type(iri: &str) -> bool {
    owl_or_rdfs_class(iri) || iri == format!("{SKOS}Concept")
}

fn property_type(iri: &str) -> bool {
    iri == format!("{RDF}Property")
        || iri == format!("{OWL}ObjectProperty")
        || iri == format!("{OWL}DatatypeProperty")
        || iri == format!("{OWL}AnnotationProperty")
}

/// `(priority, text)`: untagged and English literals first.
fn literal_text(t: &Term) -> Option<(u8, String)> {
    match t {
        Term::Literal(l) => {
            let prio = match l.language() {
                None => 0,
                Some(lang)
                    if lang.eq_ignore_ascii_case("en")
                        || lang.to_ascii_lowercase().starts_with("en-") =>
                {
                    0
                }
                Some(_) => 1,
            };
            Some((prio, l.value().to_string()))
        }
        _ => None,
    }
}

fn push_sorted(list: &mut Vec<(u8, String)>, item: (u8, String)) {
    if !list.iter().any(|(_, s)| *s == item.1) {
        list.push(item);
    }
}

fn finish(list: Vec<(u8, String)>) -> Vec<String> {
    let mut l = list;
    l.sort_by_key(|(p, _)| *p);
    l.into_iter().map(|(_, s)| s).collect()
}

#[derive(Default)]
struct Raw {
    types: BTreeSet<String>,
    labels: Vec<(u8, String)>,
    comments: Vec<(u8, String)>,
    parents: Vec<String>,
    deprecated: bool,
    domain: Vec<String>,
    range: Vec<String>,
    titles: Vec<(u8, String)>,
    descriptions: Vec<(u8, String)>,
    version: Option<String>,
    version_iri: Option<String>,
}

/// Parse an ontology document and extract its terms and metadata.
pub fn parse_ontology(text: &str, format: OntologyFormat) -> Result<OntologyInfo> {
    let triples = parse_triples(text, format)?;
    let mut raw: BTreeMap<String, Raw> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for t in &triples {
        let NamedOrBlankNode::NamedNode(s) = &t.subject else {
            continue;
        };
        let s = s.as_str().to_string();
        if !raw.contains_key(&s) {
            order.push(s.clone());
        }
        let r = raw.entry(s).or_default();
        let p = t.predicate.as_str();
        let obj_iri = match &t.object {
            Term::NamedNode(n) => Some(n.as_str().to_string()),
            _ => None,
        };
        let text = literal_text(&t.object);
        let (ns, local) = p.split_at(namespace_of(p).len());
        match (ns, local) {
            (RDF, "type") => r.types.extend(obj_iri),
            (RDFS, "label") | (SKOS, "prefLabel") => {
                text.into_iter().for_each(|l| push_sorted(&mut r.labels, l))
            }
            (SKOS, "definition") => text
                .into_iter()
                .for_each(|l| push_sorted(&mut r.comments, l)),
            (RDFS, "comment") | (DCTERMS, "description") => {
                if let Some(l) = text {
                    push_sorted(&mut r.comments, l.clone());
                    push_sorted(&mut r.descriptions, l);
                }
            }
            (DC11, "description") => text
                .into_iter()
                .for_each(|l| push_sorted(&mut r.descriptions, l)),
            (DCTERMS, "title") | (DC11, "title") => {
                text.into_iter().for_each(|l| push_sorted(&mut r.titles, l))
            }
            (RDFS, "subClassOf") | (RDFS, "subPropertyOf") | (SKOS, "broader") => {
                if let Some(o) = obj_iri
                    && !r.parents.contains(&o)
                {
                    r.parents.push(o);
                }
            }
            (OWL, "deprecated") => {
                r.deprecated |= text.is_some_and(|(_, v)| matches!(v.trim(), "true" | "1"))
            }
            (RDFS, "domain") => r.domain.extend(obj_iri),
            (RDFS, "range") => r.range.extend(obj_iri),
            (OWL, "versionInfo") => {
                if let Some((_, v)) = text {
                    r.version.get_or_insert(v);
                }
            }
            (OWL, "versionIRI") => {
                if let Some(o) = obj_iri {
                    r.version_iri.get_or_insert(o);
                }
            }
            _ => {}
        }
    }

    let mut info = OntologyInfo::default();
    let owl_ontology = format!("{OWL}Ontology");
    if let Some(iri) = order
        .iter()
        .find(|s| raw.get(*s).is_some_and(|r| r.types.contains(&owl_ontology)))
    {
        info.ontology_iri = Some(iri.clone());
    }
    for (iri, r) in raw {
        if info.ontology_iri.as_deref() == Some(iri.as_str()) {
            let mut titles = finish(r.titles);
            titles.extend(finish(r.labels.clone()));
            info.title = titles.into_iter().next();
            info.description = finish(r.descriptions).into_iter().next();
            info.version = r.version;
            info.version_iri = r.version_iri;
            continue;
        }
        // A term declared both a property and a `skos:Concept` (ODRL does this for
        // every term) is a property.
        let kind = if r.types.iter().any(|t| owl_or_rdfs_class(t)) {
            Some(TermKind::Class)
        } else if r.types.iter().any(|t| property_type(t)) {
            Some(TermKind::Property)
        } else if r.types.iter().any(|t| class_type(t)) {
            Some(TermKind::Class)
        } else {
            None
        };
        if kind.is_none() {
            continue;
        }
        let declared_as = r
            .types
            .into_iter()
            .filter(|t| class_type(t) || property_type(t))
            .collect();
        info.terms.insert(
            iri.clone(),
            OntologyTerm {
                iri,
                kind,
                declared_as,
                labels: finish(r.labels),
                comments: finish(r.comments),
                parents: r.parents,
                deprecated: r.deprecated,
                domain: r.domain,
                range: r.range,
            },
        );
    }
    info.triples = triples;
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_terms_and_metadata() {
        let ttl = r#"@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
@prefix ex: <http://ex.org/o#> .
<http://ex.org/o> a owl:Ontology ; rdfs:label "Ex" ; owl:versionInfo "1.2" .
ex:A a owl:Class ; rdfs:label "A thing"@fr , "A"@en ; rdfs:comment "An A." .
ex:B a owl:Class ; rdfs:subClassOf ex:A , [ a owl:Restriction ] ; owl:deprecated true .
ex:p a owl:ObjectProperty ; rdfs:domain ex:A ; rdfs:range ex:B .
ex:q a rdf:Property , skos:Concept .
ex:C a skos:Concept .
"#;
        let info = parse_ontology(ttl, OntologyFormat::Turtle).expect("parse");
        assert_eq!(info.ontology_iri.as_deref(), Some("http://ex.org/o"));
        assert_eq!(info.title.as_deref(), Some("Ex"));
        assert_eq!(info.version.as_deref(), Some("1.2"));
        assert_eq!(info.classes().count(), 3);
        assert!(!info.terms["http://ex.org/o#q"].is_class());
        assert!(info.terms["http://ex.org/o#C"].is_class());
        let a = &info.terms["http://ex.org/o#A"];
        assert_eq!(a.label(), Some("A"));
        let b = &info.terms["http://ex.org/o#B"];
        assert!(b.deprecated);
        assert_eq!(b.parents, vec!["http://ex.org/o#A"]);
        assert_eq!(
            info.terms["http://ex.org/o#p"].domain,
            vec!["http://ex.org/o#A"]
        );
        assert_eq!(
            info.detected_namespace().as_deref(),
            Some("http://ex.org/o#")
        );
    }

    #[test]
    fn rdf_xml_is_supported() {
        let xml = r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#" xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Class rdf:about="http://ex.org/x#Thing"><rdfs:label>Thing</rdfs:label></owl:Class>
</rdf:RDF>"#;
        assert_eq!(
            OntologyFormat::detect(Path::new("x.owl"), xml),
            OntologyFormat::RdfXml
        );
        let info = parse_ontology(xml, OntologyFormat::RdfXml).expect("parse");
        assert_eq!(info.terms["http://ex.org/x#Thing"].label(), Some("Thing"));
        assert!(parse_ontology("not turtle", OntologyFormat::Turtle).is_err());
    }
}
