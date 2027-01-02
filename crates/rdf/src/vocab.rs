// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Namespaces and the IRIs the projection introduces beyond the LinkML schemas.
//!
//! Frontmatter keys keep the IRIs of the LinkML schemas (`okf:conceptType`,
//! `dcterms:title`, `okf:tags`, `okf:sources`, …). This module names the
//! derived facts, graph edges and bundle node that are not frontmatter, and
//! the [`OKF_EXT`] namespace of frontmatter extension keys (see
//! [`crate::project`], section *Extension keys*).

use akb_okf::graph::EdgeKind;

/// OKF namespace.
pub const OKF: &str = "https://w3id.org/okf/ns#";
/// Namespace of frontmatter extension keys (OKF §4.1), prefix `okfx:`:
/// key `x-acme-owner` is predicate `okfx:x-acme-owner`. See
/// [`crate::project::extension_iri`].
pub const OKF_EXT: &str = "https://w3id.org/okf/ext#";
/// AI-XF namespace.
pub const AIXF: &str = "https://w3id.org/ai-xf/ns#";
/// Namespace of AI-XF typed link relationships: `aixfrel:depends-on` etc.
pub const AIXF_REL: &str = "https://w3id.org/ai-xf/rel#";
/// Dublin Core terms.
pub const DCTERMS: &str = "http://purl.org/dc/terms/";
/// SKOS.
pub const SKOS: &str = "http://www.w3.org/2004/02/skos/core#";
/// RDF.
pub const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
/// RDFS.
pub const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
/// XML Schema datatypes.
pub const XSD: &str = "http://www.w3.org/2001/XMLSchema#";
/// PROV-O.
pub const PROV: &str = "http://www.w3.org/ns/prov#";
/// OWL.
pub const OWL: &str = "http://www.w3.org/2002/07/owl#";

/// Well-known prefixes: used in Turtle output and prepended to SPARQL queries
/// that do not declare them.
pub const PREFIXES: [(&str, &str); 10] = [
    ("okf", OKF),
    ("okfx", OKF_EXT),
    ("aixf", AIXF),
    ("aixfrel", AIXF_REL),
    ("dcterms", DCTERMS),
    ("skos", SKOS),
    ("rdf", RDF),
    ("rdfs", RDFS),
    ("xsd", XSD),
    ("prov", PROV),
];

/// `rdf:type`.
pub const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
/// `rdf:Property`.
pub const RDF_PROPERTY: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#Property";
/// `rdfs:label`.
pub const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
/// `rdfs:comment`.
pub const RDFS_COMMENT: &str = "http://www.w3.org/2000/01/rdf-schema#comment";
/// `rdfs:subPropertyOf`.
pub const RDFS_SUB_PROPERTY_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subPropertyOf";
/// `skos:Concept`.
pub const SKOS_CONCEPT: &str = "http://www.w3.org/2004/02/skos/core#Concept";
/// `skos:prefLabel`.
pub const SKOS_PREF_LABEL: &str = "http://www.w3.org/2004/02/skos/core#prefLabel";
/// `dcterms:title`.
pub const DCTERMS_TITLE: &str = "http://purl.org/dc/terms/title";
/// `dcterms:description`.
pub const DCTERMS_DESCRIPTION: &str = "http://purl.org/dc/terms/description";
/// `dcterms:license`.
pub const DCTERMS_LICENSE: &str = "http://purl.org/dc/terms/license";
/// `xsd:boolean`.
pub const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";
/// `xsd:integer`.
pub const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";
/// `xsd:string`.
pub const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

/// `okf:Bundle`: the class of the bundle node (IRI = the projection base).
pub const OKF_BUNDLE: &str = "https://w3id.org/okf/ns#Bundle";
/// `okf:hasConcept`: bundle node → concept.
pub const OKF_HAS_CONCEPT: &str = "https://w3id.org/okf/ns#hasConcept";
/// `okf:okfVersion`: the bundle's declared `okf_version`.
pub const OKF_OKF_VERSION: &str = "https://w3id.org/okf/ns#okfVersion";
/// `okf:conceptId`: the concept ID (path without `.md`).
pub const OKF_CONCEPT_ID: &str = "https://w3id.org/okf/ns#conceptId";
/// `okf:conceptType`: the frontmatter `type` (the LinkML schemas' `type`
/// slot of a concept).
pub const OKF_CONCEPT_TYPE: &str = "https://w3id.org/okf/ns#conceptType";
/// `okf:path`: the bundle-relative file path.
pub const OKF_PATH: &str = "https://w3id.org/okf/ns#path";
/// `okf:body`: the Markdown body (only with `include_body`).
pub const OKF_BODY: &str = "https://w3id.org/okf/ns#body";
/// `okf:trustTier`: derived trust tier (`unverified`, `machine-confirmed`, `human-reviewed`).
pub const OKF_TRUST_TIER: &str = "https://w3id.org/okf/ns#trustTier";
/// `okf:effectiveStatus`: `status`, with absent read as `stable`.
pub const OKF_EFFECTIVE_STATUS: &str = "https://w3id.org/okf/ns#effectiveStatus";
/// `okf:stale`: `true` unless fresh at the projection instant.
pub const OKF_STALE: &str = "https://w3id.org/okf/ns#stale";
/// `okf:taggedWith`: concept → tag node (a `skos:Concept`).
pub const OKF_TAGGED_WITH: &str = "https://w3id.org/okf/ns#taggedWith";
/// `okf:linksTo`: any bundle-graph edge between two concepts (super-property of the edge kinds).
pub const OKF_LINKS_TO: &str = "https://w3id.org/okf/ns#linksTo";

/// The sub-property of `okf:linksTo` for one graph edge kind.
pub fn edge_kind_property(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Link => "https://w3id.org/okf/ns#bodyLink",
        EdgeKind::FrontmatterLink => "https://w3id.org/okf/ns#frontmatterLink",
        EdgeKind::Resource => "https://w3id.org/okf/ns#resourceConcept",
        EdgeKind::Source => "https://w3id.org/okf/ns#derivedFromSource",
        EdgeKind::Computation => "https://w3id.org/okf/ns#computationConcept",
        EdgeKind::Executor => "https://w3id.org/okf/ns#executorConcept",
        EdgeKind::Attester => "https://w3id.org/okf/ns#attesterConcept",
        EdgeKind::SupersededBy => "https://w3id.org/okf/ns#supersededBy",
    }
}

/// A human label for an edge-kind property.
pub fn edge_kind_label(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Link => "links to (Markdown body link)",
        EdgeKind::FrontmatterLink => "links to (frontmatter links entry)",
        EdgeKind::Resource => "resource is concept",
        EdgeKind::Source => "derived from source concept",
        EdgeKind::Computation => "computation file is concept",
        EdgeKind::Executor => "executor is concept",
        EdgeKind::Attester => "attester is concept",
        EdgeKind::SupersededBy => "superseded by",
    }
}

/// Every edge kind, in declaration order.
pub const EDGE_KINDS: [EdgeKind; 8] = [
    EdgeKind::Link,
    EdgeKind::FrontmatterLink,
    EdgeKind::Resource,
    EdgeKind::Source,
    EdgeKind::Computation,
    EdgeKind::Executor,
    EdgeKind::Attester,
    EdgeKind::SupersededBy,
];
