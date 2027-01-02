// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! SHACL validation of a projection with Grafeo.
//!
//! [`validate`] loads the projection into the default graph of an in-memory
//! Grafeo database and the shapes into a named graph, then maps every result
//! back to the concept it is about: a focus node that is a concept IRI gives
//! its ID directly, a blank node (a nested `sources` entry, `executor`, …) is
//! followed up to the concept that holds it.
//!
//! Blank nodes of the projection are loaded as skolem IRIs
//! (`urn:akb:bnode:<label>`, see [`SKOLEM_PREFIX`]) so results can be
//! traced back; they are shown as `_:<label>` in reports. Shapes that require
//! `sh:nodeKind sh:BlankNode` therefore do not apply to projected nodes (the
//! generated shapes use `sh:BlankNodeOrIRI`).

use std::collections::{BTreeMap, HashMap};

use akb_okf::rules::{self, RuleDef, Severity};
use akb_okf::validate::Finding;
use oxrdf::{NamedNode, NamedOrBlankNode, Term, Triple};
use serde::Serialize;

use crate::project::{Projection, SchemaChoice, triples_to_ntriples};
use crate::{RdfError, Result};

/// Prefix of the skolem IRIs that stand for projection blank nodes during validation.
pub const SKOLEM_PREFIX: &str = "urn:akb:bnode:";
const SHAPES_GRAPH: &str = "urn:akb:shapes";
const SH: &str = "http://www.w3.org/ns/shacl#";

/// Rule ID of findings from `sh:Violation` results.
pub const RULE_VIOLATION: &str = "okf/shacl/violation";
/// Rule ID of findings from `sh:Warning` results.
pub const RULE_WARNING: &str = "okf/shacl/warning";
/// Rule ID of findings from `sh:Info` results.
pub const RULE_INFO: &str = "okf/shacl/info";

/// The rules of SHACL findings; register them with [`register_rules`].
pub static RULES: [RuleDef; 3] = [
    RuleDef {
        id: RULE_VIOLATION,
        v02: Severity::Error,
        v03: Severity::Error,
        description: "the RDF projection violates a SHACL shape (sh:Violation)",
        suggestion: Some(
            "Fix the frontmatter value named by the result path, or adjust the shapes.",
        ),
    },
    RuleDef {
        id: RULE_WARNING,
        v02: Severity::Warning,
        v03: Severity::Warning,
        description: "the RDF projection triggers a SHACL warning (sh:Warning)",
        suggestion: None,
    },
    RuleDef {
        id: RULE_INFO,
        v02: Severity::Info,
        v03: Severity::Info,
        description: "the RDF projection triggers a SHACL informational result (sh:Info)",
        suggestion: None,
    },
];

/// Register the `okf/shacl/*` rules with `akb_okf::rules` (idempotent).
pub fn register_rules() {
    rules::register_extension_rules(&RULES);
}

/// SHACL result severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ShaclSeverity {
    /// `sh:Violation`.
    Violation,
    /// `sh:Warning`.
    Warning,
    /// `sh:Info`.
    Info,
}

/// One SHACL validation result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShaclResult {
    /// Focus node: an IRI or `_:<label>`.
    pub focus_node: String,
    /// Result path: a predicate IRI, or a debug rendering of a complex path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Offending value: an IRI, `_:<label>`, or an N-Triples literal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Severity.
    pub severity: ShaclSeverity,
    /// `sh:resultMessage`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Source constraint component IRI.
    pub constraint: String,
    /// Source shape IRI; `null` for an anonymous (blank-node) shape, whose label the shapes
    /// parser picks anew on every run.
    pub source_shape: Option<String>,
    /// The concept the focus node belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concept_id: Option<String>,
}

/// A SHACL validation report.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ShaclReport {
    /// `sh:conforms`.
    pub conforms: bool,
    /// Results.
    pub results: Vec<ShaclResult>,
    /// Number of violations.
    pub violations: usize,
    /// Number of warnings.
    pub warnings: usize,
    /// Number of informational results.
    pub infos: usize,
}

/// The SHACL shapes generated from the LinkML schema of `schema` (`Auto` is AI-XF,
/// whose shapes include the OKF ones).
pub fn default_shapes(schema: SchemaChoice) -> Result<String> {
    Ok(akb_linkml::to_shacl_turtle(&schema.view()?))
}

/// The SHACL shapes generated from the schema that projected `projection`, so shapes and
/// data always use the same property IRIs (also with a custom schema).
pub fn shapes_for(projection: &Projection) -> Result<String> {
    shapes_with_rels(projection, std::iter::empty::<String>())
}

/// [`shapes_for`] that also knows the `rels` the bundle declares in its own vocabulary
/// (see [`akb_linkml::SchemaView::add_declared_rels`]).
pub fn shapes_with_rels(
    projection: &Projection,
    rels: impl IntoIterator<Item = impl Into<String>>,
) -> Result<String> {
    let mut view = projection.view()?;
    std::sync::Arc::make_mut(&mut view).add_declared_rels(rels);
    Ok(akb_linkml::to_shacl_turtle(&view))
}

fn skolem(n: &NamedOrBlankNode) -> NamedOrBlankNode {
    match n {
        NamedOrBlankNode::BlankNode(b) => {
            NamedNode::new_unchecked(format!("{SKOLEM_PREFIX}{}", b.as_str())).into()
        }
        other => other.clone(),
    }
}

fn skolem_term(t: &Term) -> Term {
    match t {
        Term::BlankNode(b) => {
            NamedNode::new_unchecked(format!("{SKOLEM_PREFIX}{}", b.as_str())).into()
        }
        other => other.clone(),
    }
}

fn term_str(t: &grafeo::rdf::Term) -> String {
    use grafeo::rdf::Term as G;
    match t {
        G::Iri(i) => match i.as_str().strip_prefix(SKOLEM_PREFIX) {
            Some(label) => format!("_:{label}"),
            None => i.as_str().to_string(),
        },
        G::BlankNode(b) => format!("_:{}", b.id()),
        _ => t.to_ntriples(),
    }
}

/// Validate the projection against `shapes_turtle`.
pub fn validate(projection: &Projection, shapes_turtle: &str) -> Result<ShaclReport> {
    let err = |e: &dyn std::fmt::Display| RdfError::Engine {
        engine: "grafeo",
        message: e.to_string(),
    };
    let skolemized: Vec<Triple> = projection
        .triples
        .iter()
        .map(|t| {
            Triple::new(
                skolem(&t.subject),
                t.predicate.clone(),
                skolem_term(&t.object),
            )
        })
        .collect();
    let db = grafeo::GrafeoDB::new_in_memory();
    db.load_rdf_text(
        &triples_to_ntriples(&skolemized),
        grafeo::RdfFormat::NTriples,
        None,
    )
    .map_err(|e| err(&e))?;
    db.load_rdf_text(shapes_turtle, grafeo::RdfFormat::Turtle, Some(SHAPES_GRAPH))
        .map_err(|e| RdfError::Parse(format!("shapes: {e}")))?;
    let report = db.validate_shacl(SHAPES_GRAPH).map_err(|e| err(&e))?;

    // Blank node label → holder (subject of the triple whose object it is).
    let mut parent: HashMap<String, NamedOrBlankNode> = HashMap::new();
    for t in &projection.triples {
        if let Term::BlankNode(b) = &t.object {
            parent
                .entry(b.as_str().to_string())
                .or_insert_with(|| t.subject.clone());
        }
    }
    let concept_of = |focus: &str| -> Option<String> {
        let mut cur = focus.to_string();
        for _ in 0..64 {
            if let Some(label) = cur.strip_prefix("_:") {
                match parent.get(label)? {
                    NamedOrBlankNode::NamedNode(n) => cur = n.as_str().to_string(),
                    NamedOrBlankNode::BlankNode(b) => cur = format!("_:{}", b.as_str()),
                }
            } else {
                return projection.concept_id_of(&cur).map(str::to_string);
            }
        }
        None
    };

    // Severity and simple paths from the report's RDF form (result nodes are `_:result_<i>`).
    let mut severities: BTreeMap<usize, ShaclSeverity> = BTreeMap::new();
    let mut paths: BTreeMap<usize, String> = BTreeMap::new();
    for t in report.to_triples() {
        let Some(idx) = t
            .subject()
            .as_blank_node()
            .and_then(|b| b.id().strip_prefix("result_"))
            .and_then(|i| i.parse::<usize>().ok())
        else {
            continue;
        };
        let Some(p) = t.predicate().as_iri().map(|i| i.as_str().to_string()) else {
            continue;
        };
        if p == format!("{SH}resultSeverity") {
            let sev = match t
                .object()
                .as_iri()
                .map(|i| i.as_str().trim_start_matches(SH).to_string())
                .as_deref()
            {
                Some("Warning") => ShaclSeverity::Warning,
                Some("Info") => ShaclSeverity::Info,
                _ => ShaclSeverity::Violation,
            };
            severities.insert(idx, sev);
        } else if p == format!("{SH}resultPath")
            && let Some(i) = t.object().as_iri()
        {
            paths.insert(idx, i.as_str().to_string());
        }
    }

    let mut out = ShaclReport {
        conforms: report.conforms,
        ..Default::default()
    };
    for (i, r) in report.results.iter().enumerate() {
        let focus_node = term_str(&r.focus_node);
        let severity = severities
            .get(&i)
            .copied()
            .unwrap_or(ShaclSeverity::Violation);
        match severity {
            ShaclSeverity::Violation => out.violations += 1,
            ShaclSeverity::Warning => out.warnings += 1,
            ShaclSeverity::Info => out.infos += 1,
        }
        let path = paths
            .get(&i)
            .cloned()
            .or_else(|| r.result_path.as_ref().map(|p| format!("{p:?}")));
        out.results.push(ShaclResult {
            concept_id: concept_of(&focus_node),
            focus_node,
            path,
            value: r.value.as_ref().map(term_str),
            severity,
            message: r.message.clone(),
            constraint: r.source_constraint_component.clone(),
            source_shape: match &r.source_shape {
                grafeo::rdf::Term::BlankNode(_) => None,
                t => Some(term_str(t)),
            },
        });
    }
    // The engine returns results in no fixed order; sort them so equal input gives equal output.
    out.results.sort_by(|a, b| {
        let key = |r: &ShaclResult| {
            (
                r.concept_id.clone(),
                r.path.clone(),
                r.constraint.clone(),
                r.message.clone(),
                r.value.clone(),
                r.focus_node.clone(),
                r.severity,
                r.source_shape.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
    Ok(out)
}

fn local_name(iri: &str) -> &str {
    iri.rsplit(['#', '/']).next().unwrap_or(iri)
}

/// Convert SHACL results to OKF findings with rule IDs `okf/shacl/violation|warning|info`.
///
/// Results without a concept get an empty `concept_id` and `path`. Call
/// [`register_rules`] so the rule IDs appear in the rule catalog.
pub fn to_findings(report: &ShaclReport) -> Vec<Finding> {
    report
        .results
        .iter()
        .map(|r| {
            let (rule, severity) = match r.severity {
                ShaclSeverity::Violation => (RULE_VIOLATION, Severity::Error),
                ShaclSeverity::Warning => (RULE_WARNING, Severity::Warning),
                ShaclSeverity::Info => (RULE_INFO, Severity::Info),
            };
            let mut message = r
                .message
                .clone()
                .unwrap_or_else(|| format!("{} failed", local_name(&r.constraint)));
            if let Some(p) = &r.path {
                message.push_str(&format!(" (path {p}"));
                if let Some(v) = &r.value {
                    message.push_str(&format!(", value {v}"));
                }
                message.push(')');
            } else if let Some(v) = &r.value {
                message.push_str(&format!(" (value {v})"));
            }
            let concept_id = r.concept_id.clone().unwrap_or_default();
            let path = if concept_id.is_empty() {
                String::new()
            } else {
                format!("{concept_id}.md")
            };
            Finding {
                concept_id,
                path,
                rule: rule.to_string(),
                severity,
                message,
                line: None,
                suggestion: rules::rule(rule)
                    .or_else(|| RULES.iter().find(|d| d.id == rule))
                    .and_then(|d| d.suggestion)
                    .map(str::to_string),
            }
        })
        .collect()
}
