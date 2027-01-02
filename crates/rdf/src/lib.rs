// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! RDF projection of OKF v0.3 / AI-XF bundles, with SPARQL and SHACL backends.
//!
//! - [`project`]: turn a [`akb_okf::Bundle`] into RDF triples. Frontmatter goes
//!   through the LinkML schemas of `akb-linkml` (the same IRIs its SHACL and OWL
//!   generators use); derived facts (trust tier, effective status, staleness), the
//!   bundle graph, tags and AI-XF typed links are added on top. See [`vocab`] for
//!   the IRIs this crate introduces.
//! - [`jsonld`]: serialise a projection, one concept or the bundle node as
//!   JSON-LD 1.1 with an embedded `@context` built from the projection's
//!   prefixes and the LinkML schema's JSON-LD context.
//! - [`sparql`]: run SPARQL over a projection with Oxigraph or Grafeo, producing
//!   SPARQL-JSON-like output (features `oxigraph` and `grafeo`).
//! - [`shacl`]: validate a projection against SHACL shapes with Grafeo (feature
//!   `grafeo`), mapping results back to concept IDs and OKF findings.
//!
//! ```
//! use akb_okf::{bundle::{Bundle, InputFile}, time::Instant};
//! use akb_rdf::project::{project_bundle, to_turtle, ProjectOptions};
//! let b = Bundle::from_files("demo", [
//!     InputFile::text("tables/orders.md", "---\ntype: Table\ntitle: Orders\n---\n# Schema\n"),
//! ]);
//! let p = project_bundle(&b, &ProjectOptions::at(Instant::from_secs(0))).unwrap();
//! assert!(to_turtle(&p).unwrap().contains("Orders"));
//! ```
//!
//! # Extension keys
//!
//! Frontmatter keys the schema does not define (OKF §4.1, conventionally
//! `x-<producer>-<name>`) are projected by default
//! ([`project::ProjectOptions::include_extensions`]) in the namespace
//! `https://w3id.org/okf/ext#` ([`vocab::OKF_EXT`], prefix `okfx:`, declared in
//! Turtle output and in SPARQL queries that do not declare it):
//!
//! - predicate: `okfx:` + the key percent-encoded outside `[A-Za-z0-9._~-]`
//!   ([`project::extension_iri`]): `x-acme-owner` is `okfx:x-acme-owner`;
//! - subject: the node of the mapping holding the key: the concept for
//!   top-level keys, the blank node of a defined nested mapping (a `sources[]`
//!   or `links[]` entry, …) for nested ones;
//! - object: `xsd:string` for strings (timestamps included), `xsd:integer`,
//!   `xsd:double`, `xsd:boolean`; null is skipped; lists give repeated
//!   triples; mappings give blank nodes with their own `okfx:` properties.
//!
//! See [`project`](project#extension-keys) for the precise rules.
//!
//! ```
//! use akb_okf::{bundle::{Bundle, InputFile}, time::Instant};
//! use akb_rdf::project::{extension_iri, project_bundle, ProjectOptions};
//! let b = Bundle::from_files("demo", [
//!     InputFile::text("tables/orders.md", "---\ntype: Table\nx-acme-owner: team:x\n---\n"),
//! ]);
//! let p = project_bundle(&b, &ProjectOptions::at(Instant::from_secs(0))).unwrap();
//! assert_eq!(extension_iri("x-acme-owner"), "https://w3id.org/okf/ext#x-acme-owner");
//! assert!(p.triples.iter().any(|t| t.predicate.as_str() == extension_iri("x-acme-owner")));
//! ```
#![warn(missing_docs)]

pub mod jsonld;
pub mod project;
#[cfg(feature = "grafeo")]
pub mod shacl;
#[cfg(any(feature = "oxigraph", feature = "grafeo"))]
pub mod sparql;
pub mod vocab;

/// Errors of this crate.
#[derive(Debug, thiserror::Error)]
pub enum RdfError {
    /// An embedded LinkML schema failed to load.
    #[error("LinkML schema: {0}")]
    Linkml(#[from] akb_linkml::LinkmlError),
    /// An IRI (base IRI, prefix namespace) is not valid.
    #[error("invalid IRI `{iri}`: {message}")]
    InvalidIri {
        /// The IRI.
        iri: String,
        /// Why it is invalid.
        message: String,
    },
    /// RDF text did not parse.
    #[error("RDF parse error: {0}")]
    Parse(String),
    /// Serialisation failed.
    #[error("RDF serialisation error: {0}")]
    Serialize(String),
    /// The SPARQL query is not supported or did not parse.
    #[error("SPARQL query error: {0}")]
    Query(String),
    /// A backend (Oxigraph, Grafeo) failed.
    #[error("{engine} error: {message}")]
    Engine {
        /// Backend name.
        engine: &'static str,
        /// Message.
        message: String,
    },
}

/// Result alias.
pub type Result<T, E = RdfError> = std::result::Result<T, E>;
