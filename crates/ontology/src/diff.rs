// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Differences between two versions of an ontology.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::Result;
use crate::parse::{OntologyFormat, OntologyInfo, TermKind, parse_ontology};

/// A changed preferred label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Relabel {
    /// Term IRI.
    pub iri: String,
    /// Old preferred label.
    pub old: Option<String>,
    /// New preferred label.
    pub new: Option<String>,
}

/// Changed parents of a term.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HierarchyChange {
    /// Term IRI.
    pub iri: String,
    /// Parents only in the new version.
    pub added_parents: Vec<String>,
    /// Parents only in the old version.
    pub removed_parents: Vec<String>,
}

/// What changed between two versions of an ontology. Term lists are sorted IRIs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OntologyDiff {
    /// Classes only in the new version.
    pub added_classes: Vec<String>,
    /// Classes only in the old version.
    pub removed_classes: Vec<String>,
    /// Properties only in the new version.
    pub added_properties: Vec<String>,
    /// Properties only in the old version.
    pub removed_properties: Vec<String>,
    /// Terms in both versions whose preferred label changed.
    pub relabelled: Vec<Relabel>,
    /// Terms in both versions that became `owl:deprecated`.
    pub newly_deprecated: Vec<String>,
    /// Terms in both versions whose parents changed.
    pub hierarchy_changes: Vec<HierarchyChange>,
}

impl OntologyDiff {
    /// `true` when nothing changed.
    pub fn is_empty(&self) -> bool {
        self == &OntologyDiff::default()
    }
}

fn of_kind(info: &OntologyInfo, kind: TermKind) -> BTreeSet<&str> {
    info.terms
        .values()
        .filter(|t| t.kind == Some(kind))
        .map(|t| t.iri.as_str())
        .collect()
}

fn minus(a: &BTreeSet<&str>, b: &BTreeSet<&str>) -> Vec<String> {
    a.difference(b).map(|s| s.to_string()).collect()
}

/// Compare two versions of an ontology, both in `format`.
pub fn diff(old_text: &str, new_text: &str, format: OntologyFormat) -> Result<OntologyDiff> {
    let old = parse_ontology(old_text, format)?;
    let new = parse_ontology(new_text, format)?;
    Ok(diff_parsed(&old, &new))
}

/// Compare two parsed ontologies.
pub fn diff_parsed(old: &OntologyInfo, new: &OntologyInfo) -> OntologyDiff {
    let (oc, nc) = (of_kind(old, TermKind::Class), of_kind(new, TermKind::Class));
    let (op, np) = (
        of_kind(old, TermKind::Property),
        of_kind(new, TermKind::Property),
    );
    let mut d = OntologyDiff {
        added_classes: minus(&nc, &oc),
        removed_classes: minus(&oc, &nc),
        added_properties: minus(&np, &op),
        removed_properties: minus(&op, &np),
        ..Default::default()
    };
    for (iri, o) in &old.terms {
        let Some(n) = new.terms.get(iri) else {
            continue;
        };
        if o.label() != n.label() {
            d.relabelled.push(Relabel {
                iri: iri.clone(),
                old: o.label().map(str::to_string),
                new: n.label().map(str::to_string),
            });
        }
        if n.deprecated && !o.deprecated {
            d.newly_deprecated.push(iri.clone());
        }
        let op: BTreeSet<&String> = o.parents.iter().collect();
        let np: BTreeSet<&String> = n.parents.iter().collect();
        if op != np {
            d.hierarchy_changes.push(HierarchyChange {
                iri: iri.clone(),
                added_parents: np.difference(&op).map(|s| s.to_string()).collect(),
                removed_parents: op.difference(&np).map(|s| s.to_string()).collect(),
            });
        }
    }
    d
}
