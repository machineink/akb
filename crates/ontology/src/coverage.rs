// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Coverage of a bundle's types by ontology classes.

use std::collections::BTreeMap;

use akb_okf::bundle::{Bundle, Concept};
use akb_okf::rules::{self, RuleDef, Severity};
use akb_okf::validate::Finding;
use serde::Serialize;

use crate::manager::{CLASS_OVERRIDE_KEY, OntologyManager};

/// Rule: a type has no class mapping (Info).
pub const RULE_UNMAPPED_TYPE: &str = "okf/ontology/unmapped-type";
/// Rule: a mapping or override names a class no registered ontology defines (Warning).
pub const RULE_UNKNOWN_CLASS: &str = "okf/ontology/unknown-class";
/// Rule: a mapping or override names a deprecated class (Warning).
pub const RULE_DEPRECATED_CLASS: &str = "okf/ontology/deprecated-class";

/// The `okf/ontology/*` rules; register them with [`register_rules`].
pub static RULES: [RuleDef; 3] = [
    RuleDef {
        id: RULE_UNMAPPED_TYPE,
        v02: Severity::Info,
        v03: Severity::Info,
        description: "concept type is not mapped to an ontology class in .okf/ontology.yaml",
        suggestion: Some("Run `akb ontology suggest` and `akb ontology map <type> <class>`."),
    },
    RuleDef {
        id: RULE_UNKNOWN_CLASS,
        v02: Severity::Warning,
        v03: Severity::Warning,
        description: "type mapping or x-okf-class names a class that no registered ontology defines",
        suggestion: Some("Import the ontology that defines the class, or fix the CURIE."),
    },
    RuleDef {
        id: RULE_DEPRECATED_CLASS,
        v02: Severity::Warning,
        v03: Severity::Warning,
        description: "type mapping or x-okf-class names a class the ontology marks owl:deprecated",
        suggestion: Some("Map the type to the class that replaces the deprecated one."),
    },
];

/// Register the `okf/ontology/*` rules with `akb_okf::rules` (idempotent).
pub fn register_rules() {
    rules::register_extension_rules(&RULES);
}

/// Mapping status of a type or override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MappingStatus {
    /// Mapped to a current class of a registered ontology.
    Mapped,
    /// No mapping.
    Unmapped,
    /// Mapped to something that is not a class of any registered ontology.
    UnknownClass,
    /// Mapped to a deprecated class.
    DeprecatedClass,
}

/// Coverage of one type.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TypeCoverage {
    /// OKF type.
    #[serde(rename = "type")]
    pub type_name: String,
    /// Number of concepts.
    pub count: usize,
    /// The concepts of this type.
    pub concept_ids: Vec<String>,
    /// Mapped class as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mapped_class: Option<String>,
    /// Expanded class IRI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_iri: Option<String>,
    /// Status.
    pub status: MappingStatus,
}

/// A per-concept `x-okf-class` override.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OverrideCoverage {
    /// Concept ID.
    pub concept_id: String,
    /// Bundle-relative path.
    pub path: String,
    /// Class as written.
    pub class: String,
    /// Expanded class IRI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_iri: Option<String>,
    /// Status (`mapped`, `unknown-class` or `deprecated-class`).
    pub status: MappingStatus,
}

/// Coverage of a bundle's types.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoverageReport {
    /// One entry per type, sorted by type.
    pub types: Vec<TypeCoverage>,
    /// Concepts with `x-okf-class`.
    pub overrides: Vec<OverrideCoverage>,
    /// Types without a mapping.
    pub unmapped_count: usize,
    /// Share of types whose mapping names a known class (current or deprecated), in percent;
    /// 100 for a bundle without concepts.
    pub coverage_pct: f64,
}

impl OntologyManager {
    fn class_status(&self, class: &str) -> (Option<String>, MappingStatus) {
        let Some(iri) = self.expand(class) else {
            return (None, MappingStatus::UnknownClass);
        };
        let status = match self.lookup(&iri) {
            Some((_, t)) if t.is_class() && t.deprecated => MappingStatus::DeprecatedClass,
            Some((_, t)) if t.is_class() => MappingStatus::Mapped,
            _ => MappingStatus::UnknownClass,
        };
        (Some(iri), status)
    }

    /// Check how well the registered mappings cover `bundle`.
    pub fn check(&self, bundle: &Bundle) -> CoverageReport {
        let mut by_type: BTreeMap<String, Vec<&Concept>> = BTreeMap::new();
        for c in &bundle.concepts {
            by_type.entry(c.type_name()).or_default().push(c);
        }
        let types: Vec<TypeCoverage> = by_type
            .into_iter()
            .map(|(t, concepts)| {
                let mapped_class = self.mapped_class(&t).map(str::to_string);
                let (class_iri, status) = match &mapped_class {
                    Some(c) => self.class_status(c),
                    None => (None, MappingStatus::Unmapped),
                };
                TypeCoverage {
                    count: concepts.len(),
                    concept_ids: concepts.iter().map(|c| c.id.clone()).collect(),
                    type_name: t,
                    mapped_class,
                    class_iri,
                    status,
                }
            })
            .collect();
        let overrides = bundle
            .concepts
            .iter()
            .filter_map(|c| {
                let class = c.frontmatter.str(CLASS_OVERRIDE_KEY)?.trim().to_string();
                let (class_iri, status) = self.class_status(&class);
                Some(OverrideCoverage {
                    concept_id: c.id.clone(),
                    path: c.path.clone(),
                    class,
                    class_iri,
                    status,
                })
            })
            .collect();
        let unmapped_count = types
            .iter()
            .filter(|t| t.status == MappingStatus::Unmapped)
            .count();
        let covered = types
            .iter()
            .filter(|t| {
                matches!(
                    t.status,
                    MappingStatus::Mapped | MappingStatus::DeprecatedClass
                )
            })
            .count();
        let coverage_pct = if types.is_empty() {
            100.0
        } else {
            (covered as f64 * 1000.0 / types.len() as f64).round() / 10.0
        };
        CoverageReport {
            types,
            overrides,
            unmapped_count,
            coverage_pct,
        }
    }
}

fn finding(rule: &'static str, concept_id: &str, message: String) -> Finding {
    let def = RULES.iter().find(|d| d.id == rule);
    Finding {
        concept_id: concept_id.to_string(),
        path: if concept_id.is_empty() {
            String::new()
        } else {
            format!("{concept_id}.md")
        },
        rule: rule.to_string(),
        severity: def.map(|d| d.v03).unwrap_or(Severity::Warning),
        message,
        line: None,
        suggestion: def.and_then(|d| d.suggestion).map(str::to_string),
    }
}

impl CoverageReport {
    /// Findings: one per unmapped, unknown-class or deprecated-class type (reported on
    /// the type's first concept) and one per problematic override.
    pub fn findings(&self) -> Vec<Finding> {
        let mut out = Vec::new();
        for t in &self.types {
            let first = t
                .concept_ids
                .first()
                .map(String::as_str)
                .unwrap_or_default();
            let class = t.mapped_class.as_deref().unwrap_or_default();
            match t.status {
                MappingStatus::Mapped => {}
                MappingStatus::Unmapped => out.push(finding(
                    RULE_UNMAPPED_TYPE,
                    first,
                    format!("type `{}` ({} concepts) is not mapped to an ontology class", t.type_name, t.count),
                )),
                MappingStatus::UnknownClass => out.push(finding(
                    RULE_UNKNOWN_CLASS,
                    first,
                    format!("type `{}` is mapped to `{class}`, which no registered ontology defines as a class", t.type_name),
                )),
                MappingStatus::DeprecatedClass => out.push(finding(
                    RULE_DEPRECATED_CLASS,
                    first,
                    format!("type `{}` is mapped to deprecated class `{class}`", t.type_name),
                )),
            }
        }
        for o in &self.overrides {
            match o.status {
                MappingStatus::UnknownClass => out.push(finding(
                    RULE_UNKNOWN_CLASS,
                    &o.concept_id,
                    format!(
                        "{CLASS_OVERRIDE_KEY} `{}` is not a class of any registered ontology",
                        o.class
                    ),
                )),
                MappingStatus::DeprecatedClass => out.push(finding(
                    RULE_DEPRECATED_CLASS,
                    &o.concept_id,
                    format!("{CLASS_OVERRIDE_KEY} `{}` is deprecated", o.class),
                )),
                MappingStatus::Mapped | MappingStatus::Unmapped => {}
            }
        }
        out
    }
}
