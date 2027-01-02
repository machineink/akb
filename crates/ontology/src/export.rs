// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! SKOS / OWL exports of a bundle's types and tags, and RDF projection enrichment.

use std::collections::BTreeMap;

use akb_okf::bundle::{Bundle, Concept};
use akb_rdf::project::{Projection, default_base, tag_iri, triples_to_turtle};
use akb_rdf::vocab::{DCTERMS, OWL, RDF, RDF_TYPE, RDFS, SKOS, XSD};
use oxrdf::{Literal, NamedNode, Term, Triple};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::manager::OntologyManager;
use crate::{OntologyError, Result};

const SEGMENT_ESCAPE: &AsciiSet = &CONTROLS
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
    .add(b'}')
    .add(b'/')
    .add(b':');

fn iri(s: &str) -> NamedNode {
    NamedNode::new_unchecked(s)
}

fn lit(s: &str) -> Term {
    Literal::new_simple_literal(s).into()
}

fn t(s: &str, p: &str, o: impl Into<Term>) -> Triple {
    Triple::new(iri(s), iri(p), o)
}

fn valid(iri: &str) -> Option<NamedNode> {
    NamedNode::new(iri).ok()
}

fn by_type(bundle: &Bundle) -> BTreeMap<String, Vec<&Concept>> {
    let mut m: BTreeMap<String, Vec<&Concept>> = BTreeMap::new();
    for c in &bundle.concepts {
        m.entry(c.type_name()).or_default().push(c);
    }
    m
}

fn prefixes(mgr: &OntologyManager, base: &str, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = extra
        .iter()
        .map(|(p, n)| (p.to_string(), n.to_string()))
        .collect();
    for e in &mgr.config().ontologies {
        if !out.iter().any(|(p, n)| *p == e.prefix || *n == e.iri) {
            out.push((e.prefix.clone(), e.iri.clone()));
        }
    }
    out.push(("bundle".into(), base.to_string()));
    out
}

fn bundle_label(bundle: &Bundle, base: &str) -> String {
    bundle.metadata.title.clone().unwrap_or_else(|| {
        base.trim_end_matches('/')
            .rsplit([':', '/'])
            .next()
            .unwrap_or(base)
            .to_string()
    })
}

impl OntologyManager {
    /// The IRI of the SKOS concept / OWL class for an OKF type under `base`.
    pub fn type_iri(base: &str, type_name: &str) -> String {
        format!(
            "{base}type/{}",
            utf8_percent_encode(type_name, SEGMENT_ESCAPE)
        )
    }

    /// Export the bundle's types and tags as a SKOS concept scheme (Turtle).
    ///
    /// - scheme `<base>scheme`, a `skos:ConceptScheme` titled after the bundle;
    /// - per type `<base>type/<type>`: `skos:prefLabel`, `skos:topConceptOf`,
    ///   `skos:exactMatch` its mapped class, and the concept count as `skos:note`;
    /// - per tag `<base>tag/<tag>` (the IRI the RDF projection uses):
    ///   `skos:prefLabel`, `skos:inScheme`, `skos:exactMatch` its `tag_map` entry,
    ///   and the concept count as `skos:note`.
    ///
    /// `base` is [`default_base`] of the bundle.
    pub fn export_skos(&self, bundle: &Bundle) -> Result<String> {
        let base = default_base(bundle);
        let scheme = format!("{base}scheme");
        let mut out = vec![
            t(&scheme, RDF_TYPE, iri(&format!("{SKOS}ConceptScheme"))),
            t(
                &scheme,
                &format!("{SKOS}prefLabel"),
                lit(&bundle_label(bundle, &base)),
            ),
        ];
        if let Some(d) = &bundle.metadata.description {
            out.push(t(&scheme, &format!("{DCTERMS}description"), lit(d)));
        }
        for (ty, concepts) in by_type(bundle) {
            let node = Self::type_iri(&base, &ty);
            out.push(t(&node, RDF_TYPE, iri(&format!("{SKOS}Concept"))));
            out.push(t(&node, &format!("{SKOS}prefLabel"), lit(&ty)));
            out.push(t(&node, &format!("{SKOS}inScheme"), iri(&scheme)));
            out.push(t(&node, &format!("{SKOS}topConceptOf"), iri(&scheme)));
            out.push(t(&scheme, &format!("{SKOS}hasTopConcept"), iri(&node)));
            out.push(t(
                &node,
                &format!("{SKOS}note"),
                lit(&format!("concept count: {}", concepts.len())),
            ));
            if let Some(class) = self.class_iri_for_type(&ty).and_then(|c| valid(&c)) {
                out.push(t(&node, &format!("{SKOS}exactMatch"), class));
            }
        }
        let mut tags: BTreeMap<String, usize> = BTreeMap::new();
        for c in &bundle.concepts {
            for tag in c.frontmatter.tags() {
                *tags.entry(tag).or_default() += 1;
            }
        }
        for (tag, n) in tags {
            let node = tag_iri(&base, &tag);
            out.push(t(&node, RDF_TYPE, iri(&format!("{SKOS}Concept"))));
            out.push(t(&node, &format!("{SKOS}prefLabel"), lit(&tag)));
            out.push(t(&node, &format!("{SKOS}inScheme"), iri(&scheme)));
            out.push(t(
                &node,
                &format!("{SKOS}note"),
                lit(&format!("concept count: {n}")),
            ));
            if let Some(m) = self
                .config()
                .tag_map
                .get(&tag)
                .and_then(|c| self.expand(c))
                .and_then(|c| valid(&c))
            {
                out.push(t(&node, &format!("{SKOS}exactMatch"), m));
            }
        }
        Ok(triples_to_turtle(
            &out,
            &prefixes(
                self,
                &base,
                &[("skos", SKOS), ("dcterms", DCTERMS), ("rdf", RDF)],
            ),
        )?)
    }

    /// Export the bundle's types as an OWL ontology (Turtle): `<base>ontology` is the
    /// `owl:Ontology`; per type an `owl:Class` `<base>type/<type>` with `rdfs:label`,
    /// `rdfs:subClassOf` its mapped class and the concept count as `rdfs:comment`.
    pub fn export_owl(&self, bundle: &Bundle) -> Result<String> {
        let base = default_base(bundle);
        let onto = format!("{base}ontology");
        let mut out = vec![
            t(&onto, RDF_TYPE, iri(&format!("{OWL}Ontology"))),
            t(
                &onto,
                &format!("{RDFS}label"),
                lit(&bundle_label(bundle, &base)),
            ),
        ];
        for (ty, concepts) in by_type(bundle) {
            let node = Self::type_iri(&base, &ty);
            out.push(t(&node, RDF_TYPE, iri(&format!("{OWL}Class"))));
            out.push(t(&node, &format!("{RDFS}label"), lit(&ty)));
            out.push(t(
                &node,
                &format!("{RDFS}comment"),
                lit(&format!("OKF type `{ty}` ({} concepts)", concepts.len())),
            ));
            out.push(t(&node, &format!("{RDFS}isDefinedBy"), iri(&onto)));
            if let Some(class) = self.class_iri_for_type(&ty).and_then(|c| valid(&c)) {
                out.push(t(&node, &format!("{RDFS}subClassOf"), class));
            }
        }
        Ok(triples_to_turtle(
            &out,
            &prefixes(
                self,
                &base,
                &[("owl", OWL), ("rdfs", RDFS), ("rdf", RDF), ("xsd", XSD)],
            ),
        )?)
    }
}

/// Turtle texts of every registered ontology (for `akb sparql --with-ontologies`).
/// Fails when a registered ontology cannot be loaded.
pub fn ontology_triples(mgr: &OntologyManager) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for e in &mgr.config().ontologies {
        let info = mgr.ontology(&e.prefix)?;
        out.push(
            triples_to_turtle(&info.triples, &[(e.prefix.clone(), e.iri.clone())])
                .map_err(OntologyError::from)?,
        );
    }
    Ok(out)
}

/// Add `<concept> rdf:type <class>` to `projection` for every concept whose
/// `x-okf-class` override or type mapping expands to a valid IRI. Returns the
/// number of triples added.
pub fn enrich_projection(
    mgr: &OntologyManager,
    bundle: &Bundle,
    projection: &mut Projection,
) -> usize {
    let before = projection.triples.len();
    let added: Vec<Triple> = bundle
        .concepts
        .iter()
        .filter_map(|c| {
            let class = valid(&mgr.class_iri_for_concept(c)?)?;
            Some(Triple::new(
                iri(&projection.concept_iri(&c.id)),
                iri(RDF_TYPE),
                class,
            ))
        })
        .collect();
    projection.extend(added);
    for e in &mgr.config().ontologies {
        if !projection
            .prefixes
            .iter()
            .any(|(p, n)| *p == e.prefix || *n == e.iri)
        {
            projection.prefixes.push((e.prefix.clone(), e.iri.clone()));
        }
    }
    projection.triples.len() - before
}
