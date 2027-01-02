// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! LinkML schemas for the Open Knowledge Format (OKF v0.3) and AI-XF v0.6.2.
//!
//! LinkML is the schema language for OKF / AI-XF frontmatter. This crate
//! embeds `schemas/okf.linkml.yaml` and `schemas/aixf.linkml.yaml`, loads a
//! subset of the LinkML metamodel ([`model`], [`load`]), merges imports and
//! computes induced slots ([`view`]), validates instances ([`validate`]),
//! projects instances to RDF ([`rdf`]), and generates JSON Schema
//! ([`gen_jsonschema`]), SHACL Core shapes ([`gen_shacl`]), an OWL
//! ontology ([`gen_owl`]), a JSON-LD context ([`gen_jsonld_context`]) and
//! Markdown docs ([`docs`]).
//!
//! The crate does no I/O and compiles for `wasm32-unknown-unknown`.
//!
//! ```
//! let view = akb_linkml::okf_view().expect("embedded schema");
//! let fm = serde_json::json!({ "type": "Attested Computation", "title": "Revenue" });
//! let (class, issues) = akb_linkml::validate_okf_frontmatter(&view, fm.as_object().unwrap());
//! assert_eq!(class, "AttestedComputation");
//! assert!(issues.iter().any(|i| i.slot.as_deref() == Some("runtime")));
//! ```

#![warn(missing_docs)]

pub mod docs;
pub mod gen_jsonld_context;
pub mod gen_jsonschema;
pub mod gen_owl;
pub mod gen_shacl;
pub mod load;
pub mod model;
pub mod okf_bundle;
pub mod rdf;
pub mod validate;
pub mod view;

pub use docs::to_markdown;
pub use gen_jsonld_context::{JsonLdTerm, class_terms, to_jsonld_context};
pub use gen_jsonschema::to_json_schema;
pub use gen_owl::to_owl_turtle;
pub use gen_shacl::to_shacl_turtle;
pub use load::{
    AIXF_SCHEMA_ID, BUILTIN_TYPES, BuiltinType, DefaultImportResolver, ImportResolver,
    LINKML_TYPES_ID, NoImports, OKF_SCHEMA_ID, aixf_schema_source, builtin_types,
    linkml_types_source, okf_schema_source,
};
pub use model::{
    Annotations, AnonymousSlotExpression, ClassDefinition, EnumDefinition, NamedMap,
    PermissibleValue, SchemaDefinition, SlotDefinition, TypeDefinition,
};
pub use okf_bundle::{register_rules, validate_bundle, view_for};
pub use rdf::{Term, Triple, project_instance, to_ntriples};
pub use validate::{Issue, Severity, is_absent, validate_instance, validate_okf_frontmatter};
pub use view::{BaseType, REL_ENUM, RangeKind, SchemaView};

/// Errors from loading schemas and building views.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LinkmlError {
    /// The schema YAML did not parse.
    #[error(transparent)]
    Yaml(#[from] akb_okf::yaml::YamlError),
    /// The document is not a LinkML schema (not a mapping, no name).
    #[error("not a LinkML schema: {0}")]
    NotASchema(String),
    /// A metamodel value has the wrong shape.
    #[error("invalid LinkML metamodel value: {0}")]
    Metamodel(String),
    /// An import could not be resolved.
    #[error("cannot resolve import `{0}`")]
    UnresolvedImport(String),
    /// A reference to a class, slot, type or enum does not resolve.
    #[error("unresolved schema reference: {0}")]
    Unresolved(String),
    /// A `pattern` is not a valid regular expression.
    #[error("invalid pattern `{pattern}`: {message}")]
    InvalidPattern {
        /// The pattern.
        pattern: String,
        /// The regex compiler's message.
        message: String,
    },
}

/// A view of the embedded OKF v0.3 schema (with `linkml:types`).
pub fn okf_view() -> Result<SchemaView, LinkmlError> {
    SchemaView::new(
        SchemaDefinition::from_yaml_str(okf_schema_source())?,
        &DefaultImportResolver,
    )
}

/// A view of the embedded AI-XF v0.6.2 schema (with OKF and `linkml:types` imported).
pub fn aixf_view() -> Result<SchemaView, LinkmlError> {
    SchemaView::new(
        SchemaDefinition::from_yaml_str(aixf_schema_source())?,
        &DefaultImportResolver,
    )
}
