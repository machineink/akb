//! RDF projection of OKF v0.3 / AI-XF bundles, with SPARQL and SHACL backends.
//!
//! - [`project`]: turn a [`rusalka_okf::Bundle`] into RDF triples. Frontmatter goes
//!   through the LinkML schemas of `rusalka-linkml` (the same IRIs its SHACL and OWL
//!   generators use); derived facts (trust tier, effective status, staleness), the
//!   bundle graph, tags and AI-XF typed links are added on top. See [`vocab`] for
//!   the IRIs this crate introduces.
//! - [`sparql`]: run SPARQL over a projection with Oxigraph or Grafeo, producing
//!   SPARQL-JSON-like output (features `oxigraph` and `grafeo`).
//! - [`shacl`]: validate a projection against SHACL shapes with Grafeo (feature
//!   `grafeo`), mapping results back to concept IDs and OKF findings.
//!
//! ```
//! use rusalka_okf::{bundle::{Bundle, InputFile}, time::Instant};
//! use rusalka_rdf::project::{project_bundle, to_turtle, ProjectOptions};
//! let b = Bundle::from_files("demo", [
//!     InputFile::text("tables/orders.md", "---\ntype: Table\ntitle: Orders\n---\n# Schema\n"),
//! ]);
//! let p = project_bundle(&b, &ProjectOptions::at(Instant::from_secs(0))).unwrap();
//! assert!(to_turtle(&p).unwrap().contains("Orders"));
//! ```
#![warn(missing_docs)]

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
    Linkml(#[from] rusalka_linkml::LinkmlError),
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
