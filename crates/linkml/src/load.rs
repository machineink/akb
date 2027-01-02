// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Loading LinkML schemas from YAML, the embedded OKF / AI-XF schemas, the
//! built-in `linkml:types`, and import resolution.

use crate::LinkmlError;
use crate::model::{SchemaDefinition, TypeDefinition};

const OKF_SCHEMA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/schemas/okf.linkml.yaml"
));
const AIXF_SCHEMA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/schemas/aixf.linkml.yaml"
));

/// IRI of the LinkML built-in types schema.
pub const LINKML_TYPES_ID: &str = "https://w3id.org/linkml/types";
/// IRI of the OKF schema.
pub const OKF_SCHEMA_ID: &str = "https://w3id.org/okf/schema";
/// IRI of the AI-XF schema.
pub const AIXF_SCHEMA_ID: &str = "https://w3id.org/ai-xf/schema";

/// The YAML source of the embedded OKF v0.3 schema (`schemas/okf.linkml.yaml`).
pub fn okf_schema_source() -> &'static str {
    OKF_SCHEMA
}

/// The YAML source of the embedded AI-XF v0.6.2 schema (`schemas/aixf.linkml.yaml`).
pub fn aixf_schema_source() -> &'static str {
    AIXF_SCHEMA
}

/// One LinkML built-in type: name, datatype CURIE, and Python base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinType {
    /// Type name in `linkml:types` (`string`, `integer`, …).
    pub name: &'static str,
    /// Datatype CURIE (`xsd:string`, …).
    pub uri: &'static str,
    /// Python base type name from the LinkML metamodel.
    pub base: &'static str,
}

/// The LinkML built-in types (`linkml:types`, metamodel 1.9.x) with their XSD datatypes.
pub const BUILTIN_TYPES: &[BuiltinType] = &[
    BuiltinType {
        name: "string",
        uri: "xsd:string",
        base: "str",
    },
    BuiltinType {
        name: "integer",
        uri: "xsd:integer",
        base: "int",
    },
    BuiltinType {
        name: "boolean",
        uri: "xsd:boolean",
        base: "Bool",
    },
    BuiltinType {
        name: "float",
        uri: "xsd:float",
        base: "float",
    },
    BuiltinType {
        name: "double",
        uri: "xsd:double",
        base: "float",
    },
    BuiltinType {
        name: "decimal",
        uri: "xsd:decimal",
        base: "Decimal",
    },
    BuiltinType {
        name: "time",
        uri: "xsd:time",
        base: "XSDTime",
    },
    BuiltinType {
        name: "date",
        uri: "xsd:date",
        base: "XSDDate",
    },
    BuiltinType {
        name: "datetime",
        uri: "xsd:dateTime",
        base: "XSDDateTime",
    },
    BuiltinType {
        name: "date_or_datetime",
        uri: "linkml:DateOrDatetime",
        base: "str",
    },
    BuiltinType {
        name: "uriorcurie",
        uri: "xsd:anyURI",
        base: "URIorCURIE",
    },
    BuiltinType {
        name: "curie",
        uri: "xsd:string",
        base: "Curie",
    },
    BuiltinType {
        name: "uri",
        uri: "xsd:anyURI",
        base: "URI",
    },
    BuiltinType {
        name: "ncname",
        uri: "xsd:string",
        base: "NCName",
    },
    BuiltinType {
        name: "objectidentifier",
        uri: "shex:iri",
        base: "ElementIdentifier",
    },
    BuiltinType {
        name: "nodeidentifier",
        uri: "shex:nonLiteral",
        base: "NodeIdentifier",
    },
    BuiltinType {
        name: "jsonpointer",
        uri: "xsd:string",
        base: "str",
    },
    BuiltinType {
        name: "jsonpath",
        uri: "xsd:string",
        base: "str",
    },
    BuiltinType {
        name: "sparqlpath",
        uri: "xsd:string",
        base: "str",
    },
];

/// The built-in types as [`TypeDefinition`]s (from schema `linkml:types`).
pub fn builtin_types() -> Vec<TypeDefinition> {
    BUILTIN_TYPES
        .iter()
        .map(|b| TypeDefinition {
            name: b.name.to_string(),
            from_schema: Some("types".to_string()),
            uri: Some(b.uri.to_string()),
            base: Some(b.base.to_string()),
            description: Some(format!("LinkML built-in type `{}` ({}).", b.name, b.uri)),
            ..Default::default()
        })
        .collect()
}

/// YAML text of the `linkml:types` schema, generated from [`BUILTIN_TYPES`].
pub fn linkml_types_source() -> String {
    let mut out = String::from(
        "id: https://w3id.org/linkml/types\nname: types\ndescription: LinkML built-in types (subset of metamodel 1.9.x).\n\
         prefixes:\n  linkml: https://w3id.org/linkml/\n  xsd: http://www.w3.org/2001/XMLSchema#\n  shex: http://www.w3.org/ns/shex#\n\
         default_prefix: linkml\ntypes:\n",
    );
    for b in BUILTIN_TYPES {
        out.push_str(&format!(
            "  {}:\n    uri: {}\n    base: {}\n",
            b.name, b.uri, b.base
        ));
    }
    out
}

/// Resolves a schema import (as written in `imports`) to YAML text.
pub trait ImportResolver {
    /// The YAML source for `import`, or `None` when it is unknown.
    fn resolve(&self, import: &str) -> Option<String>;
}

/// Resolver for the built-in schemas: `linkml:types`, the OKF schema
/// (`okf`, `okf.linkml`, `./okf.linkml`, `https://w3id.org/okf/schema`) and
/// the AI-XF schema (`aixf`, `aixf.linkml`, `./aixf.linkml`,
/// `https://w3id.org/ai-xf/schema`).
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultImportResolver;

impl ImportResolver for DefaultImportResolver {
    fn resolve(&self, import: &str) -> Option<String> {
        let trimmed = import.trim().trim_start_matches("./");
        let trimmed = trimmed.strip_suffix(".yaml").unwrap_or(trimmed);
        match trimmed {
            "linkml:types" | LINKML_TYPES_ID | "types" => Some(linkml_types_source()),
            "okf" | "okf.linkml" | OKF_SCHEMA_ID => Some(OKF_SCHEMA.to_string()),
            "aixf" | "aixf.linkml" | AIXF_SCHEMA_ID => Some(AIXF_SCHEMA.to_string()),
            _ => None,
        }
    }
}

/// A resolver that knows no imports (every import fails to resolve).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoImports;

impl ImportResolver for NoImports {
    fn resolve(&self, _import: &str) -> Option<String> {
        None
    }
}

impl SchemaDefinition {
    /// Parse a LinkML schema from YAML text.
    ///
    /// Element `name` / `from_schema` fields are filled from the map keys.
    /// Imports are not resolved here; see [`crate::SchemaView::new`].
    pub fn from_yaml_str(src: &str) -> Result<Self, LinkmlError> {
        let value = akb_okf::yaml::parse_value(src)?;
        if !value.is_object() {
            return Err(LinkmlError::NotASchema(
                "the schema document must be a YAML mapping".into(),
            ));
        }
        let mut schema: SchemaDefinition =
            serde_json::from_value(value).map_err(|e| LinkmlError::Metamodel(e.to_string()))?;
        if schema.name.is_empty() {
            return Err(LinkmlError::NotASchema("the schema has no `name`".into()));
        }
        schema.fill_element_names();
        Ok(schema)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linkml_types_source_parses() {
        let s = SchemaDefinition::from_yaml_str(&linkml_types_source()).expect("types");
        assert_eq!(s.types.len(), BUILTIN_TYPES.len());
        assert_eq!(
            s.types.get("integer").and_then(|t| t.uri.as_deref()),
            Some("xsd:integer")
        );
    }

    #[test]
    fn default_resolver_knows_builtins() {
        let r = DefaultImportResolver;
        for name in [
            "linkml:types",
            "okf",
            "okf.linkml",
            OKF_SCHEMA_ID,
            "aixf",
            AIXF_SCHEMA_ID,
        ] {
            assert!(r.resolve(name).is_some(), "{name}");
        }
        assert!(r.resolve("nope").is_none());
    }

    #[test]
    fn rejects_non_mapping() {
        assert!(SchemaDefinition::from_yaml_str("- a\n- b\n").is_err());
    }
}
