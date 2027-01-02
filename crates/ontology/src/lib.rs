// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Ontology tooling for OKF bundles.
//!
//! A bundle's ontology state lives in the repository next to the bundle, in
//! dot paths that are not part of the OKF bundle itself (OKF v0.3 §3.2 rule 4):
//!
//! - `.okf/ontology.yaml`: the registry ([`OntologyConfig`]): registered
//!   ontologies (`prefix`, `iri`, `file`, `title`, `version`, `imported_at`),
//!   `type_map` (OKF `type` → class CURIE or IRI) and an optional `tag_map`;
//! - `.okf/ontologies/<prefix>.<ext>`: copies of imported ontology files.
//!
//! A concept may override its type's class with the frontmatter extension key
//! `x-okf-class` ([`CLASS_OVERRIDE_KEY`]).
//!
//! [`OntologyManager`] imports ontologies (files in Turtle, N-Triples or
//! RDF/XML, or one of the [built-in](builtin) ontologies), searches their terms, maps
//! types to classes, suggests mappings, checks coverage
//! ([`OntologyManager::check`]), exports the bundle's types and tags as SKOS
//! or OWL, and adds mapped classes to an RDF projection
//! ([`enrich_projection`]). [`diff()`] compares two versions of an ontology.

#![warn(missing_docs)]

pub mod builtin;
pub mod coverage;
pub mod diff;
pub mod export;
pub mod manager;
pub mod parse;
pub mod synonyms;

pub use builtin::{BUILTINS, Builtin, BuiltinOrigin};
pub use coverage::{CoverageReport, MappingStatus, OverrideCoverage, TypeCoverage, register_rules};
pub use diff::{HierarchyChange, OntologyDiff, Relabel, diff};
pub use export::{enrich_projection, ontology_triples};
pub use manager::{
    CLASS_OVERRIDE_KEY, CONFIG_PATH, Candidate, Mapping, ONTOLOGIES_DIR, OntologyConfig,
    OntologyDetails, OntologyEntry, OntologyManager, OntologySummary, RemoveOutcome, TermSummary,
    TypeSuggestions,
};
pub use parse::{OntologyFormat, OntologyInfo, OntologyTerm, TermKind, parse_ontology};

/// Errors of this crate.
#[derive(Debug, thiserror::Error)]
pub enum OntologyError {
    /// Reading or writing a file failed.
    #[error("{path}: {source}")]
    Io {
        /// The path.
        path: String,
        /// The error.
        source: std::io::Error,
    },
    /// `.okf/ontology.yaml` is malformed.
    #[error("invalid ontology config: {0}")]
    Config(String),
    /// An ontology document did not parse.
    #[error("ontology parse error: {0}")]
    Parse(String),
    /// The import source is neither a file nor a built-in ontology.
    #[error("no file or built-in ontology named `{0}` (built-ins: {names})", names = builtin::builtin_names())]
    SourceNotFound(String),
    /// A prefix is not a valid Turtle prefix name.
    #[error("invalid prefix `{0}`: use a letter followed by letters, digits, `_` or `-`")]
    InvalidPrefix(String),
    /// An IRI is not valid.
    #[error("invalid IRI `{iri}`: {message}")]
    InvalidIri {
        /// The IRI.
        iri: String,
        /// Why.
        message: String,
    },
    /// The namespace IRI could not be detected; pass it explicitly.
    #[error("cannot detect the namespace of `{0}`; pass the namespace IRI explicitly")]
    NoNamespace(String),
    /// No ontology is registered under this prefix.
    #[error("no ontology registered with prefix `{0}`")]
    UnknownOntology(String),
    /// A registered ontology could not be loaded.
    #[error("ontology `{prefix}` could not be loaded: {message}")]
    Unloadable {
        /// The prefix.
        prefix: String,
        /// Why.
        message: String,
    },
    /// A CURIE uses a prefix that is not registered.
    #[error("`{0}` is neither an IRI nor a CURIE with a registered prefix")]
    UnknownPrefix(String),
    /// The class is not defined by any registered ontology.
    #[error(
        "`{0}` is not a class of any registered ontology (map it anyway with `--force`, or `force: true` in ontology_map)"
    )]
    UnknownClass(String),
    /// The term exists but is a property, not a class.
    #[error(
        "`{0}` is a property, not a class (map it anyway with `--force`, or `force: true` in ontology_map)"
    )]
    NotAClass(String),
    /// An empty OKF type name.
    #[error("the OKF type name is empty")]
    EmptyType,
    /// An RDF serialisation error.
    #[error(transparent)]
    Rdf(#[from] akb_rdf::RdfError),
    /// An embedded LinkML schema failed to load.
    #[error(transparent)]
    Linkml(#[from] akb_linkml::LinkmlError),
}

/// Result alias.
pub type Result<T, E = OntologyError> = std::result::Result<T, E>;
