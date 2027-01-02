// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Merge, split, retirement and redirects (§6.6).
//!
//! A deprecated concept names its successor with OKF's `superseded_by` (a path) and/or a
//! `superseded-by` / `merged-into` edge. When they disagree `superseded_by` wins and
//! validators warn. Successor chains are followed with a cycle guard.

use serde::Serialize;

use crate::federation::resolve_path;
use crate::identity::{self, AixfBundle};
use crate::links::{EdgeEnd, Rel, concept_links, edge_end};
use crate::log::{self, LogWord};

/// A successor edge of a concept.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuccessorEdge {
    /// `superseded-by` or `merged-into`.
    pub rel: Rel,
    /// `to` as written.
    pub to: String,
    /// Where it resolves.
    pub target: EdgeEnd,
    /// Index of the `links` entry.
    pub link_index: usize,
}

/// What a concept says about its successor.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuccessorInfo {
    /// Identity of the concept.
    pub id: String,
    /// `status: deprecated`.
    pub deprecated: bool,
    /// `superseded_by` as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Where `superseded_by` resolves (as a path, §6.1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_target: Option<EdgeEnd>,
    /// Successor edges in order.
    pub edges: Vec<SuccessorEdge>,
    /// The one successor the concept names: `superseded_by` when it resolves, else the target
    /// of its successor edges when they all name the same concept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub successor: Option<EdgeEnd>,
    /// `superseded_by` and the edges name different concepts (`superseded_by` wins).
    pub disagreement: bool,
    /// No usable `superseded_by` and the edges name different concepts: no single successor.
    pub ambiguous: bool,
}

impl SuccessorInfo {
    /// The successor a consumer surfaces for a deprecated concept (§6.6 redirects).
    pub fn redirect(&self) -> Option<&EdgeEnd> {
        if self.deprecated {
            self.successor.as_ref()
        } else {
            None
        }
    }

    /// `true` when the concept names any successor at all (field or edge).
    pub fn names_successor(&self) -> bool {
        self.field.is_some() || !self.edges.is_empty()
    }
}

fn is_deprecated(c: &akb_okf::Concept) -> bool {
    c.frontmatter.effective_status() == "deprecated"
}

/// Read what a concept says about its successor.
pub fn successor(b: &AixfBundle, c: &akb_okf::Concept) -> SuccessorInfo {
    let field = c.frontmatter.superseded_by();
    let field_target = field
        .as_deref()
        .map(|sb| match resolve_path(b, &c.path, sb) {
            akb_okf::bundle::TargetKind::Concept { id } => match b.concept_by_path_id(&id) {
                Some(t) => EdgeEnd::Local {
                    id: identity::identity(t),
                },
                None => EdgeEnd::Unresolved { to: sb.to_string() },
            },
            _ => EdgeEnd::Unresolved { to: sb.to_string() },
        });
    let edges: Vec<SuccessorEdge> = concept_links(c)
        .typed()
        .filter_map(|l| {
            let rel = l.rel_kind().filter(Rel::is_successor)?;
            let to = l.to.clone()?;
            Some(SuccessorEdge {
                target: edge_end(b, c, &to),
                rel,
                to,
                link_index: l.index,
            })
        })
        .collect();
    let mut distinct: Vec<&EdgeEnd> = vec![];
    for e in &edges {
        if !distinct.contains(&&e.target) {
            distinct.push(&e.target);
        }
    }
    let field_ok = field_target.as_ref().filter(|t| t.local_id().is_some());
    let disagreement = match field_ok {
        Some(f) => {
            let local: Vec<&EdgeEnd> = distinct
                .iter()
                .copied()
                .filter(|t| t.local_id().is_some())
                .collect();
            !local.is_empty() && !local.contains(&f)
        }
        None => false,
    };
    let (successor, ambiguous) = match field_ok {
        Some(f) => (Some(f.clone()), false),
        None if distinct.len() == 1 => (Some(distinct[0].clone()), false),
        None => (None, distinct.len() > 1),
    };
    SuccessorInfo {
        id: identity::identity(c),
        deprecated: is_deprecated(c),
        field,
        field_target,
        edges,
        successor,
        disagreement,
        ambiguous,
    }
}

/// A followed successor chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuccessorChain {
    /// Identities from the start to the current successor.
    pub ids: Vec<String>,
    /// The chain looped back on itself and was cut.
    pub cycle: bool,
    /// The chain leaves the bundle or ends at an unresolved successor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<EdgeEnd>,
}

/// Follow redirects from concept `id` (identity) while concepts are deprecated and name one
/// successor, guarding against cycles (§6.6, §11.1). Empty when `id` is unknown.
pub fn successor_chain(b: &AixfBundle, id: &str) -> SuccessorChain {
    let mut chain = SuccessorChain {
        ids: vec![],
        cycle: false,
        exit: None,
    };
    let Some(mut cur) = b.concept_by_id(id) else {
        return chain;
    };
    loop {
        chain.ids.push(identity::identity(cur));
        let info = successor(b, cur);
        let Some(next) = info.redirect() else { break };
        match next {
            EdgeEnd::Local { id } => {
                if chain.ids.contains(id) {
                    chain.cycle = true;
                    break;
                }
                match b.concept_by_id(id) {
                    Some(n) => cur = n,
                    None => break,
                }
            }
            other => {
                chain.exit = Some(other.clone());
                break;
            }
        }
    }
    chain
}

/// What kind of tombstone a deprecated concept is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TombstoneKind {
    /// It has a `merged-into` edge.
    Merged,
    /// It names a successor by `superseded_by` or a `superseded-by` edge.
    Superseded,
    /// It names no successor: simply retired, which is valid.
    Retired,
}

/// A deprecated concept.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tombstone {
    /// Identity.
    pub id: String,
    /// Path.
    pub path: String,
    /// Kind.
    pub kind: TombstoneKind,
    /// The successor to surface, if exactly one is named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub successor: Option<EdgeEnd>,
    /// The root `log.md` has a `Deprecation` or `Merge` entry mentioning the id.
    pub logged: bool,
}

/// Every deprecated concept, in path order.
pub fn tombstones(b: &AixfBundle) -> Vec<Tombstone> {
    let log = b.okf.reserved_file("log.md").map(|r| log::parse(&r.body));
    b.okf
        .concepts
        .iter()
        .filter(|c| is_deprecated(c))
        .map(|c| {
            let info = successor(b, c);
            let kind = if info.edges.iter().any(|e| e.rel == Rel::MergedInto) {
                TombstoneKind::Merged
            } else if info.names_successor() {
                TombstoneKind::Superseded
            } else {
                TombstoneKind::Retired
            };
            let logged = log
                .as_ref()
                .is_some_and(|l| l.mentions(&[LogWord::Deprecation, LogWord::Merge], &info.id));
            Tombstone {
                id: info.id.clone(),
                path: c.path.clone(),
                kind,
                successor: info.successor,
                logged,
            }
        })
        .collect()
}

/// Kinds of [`RetirementIssue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RetirementIssueKind {
    /// `superseded_by` and the successor edge name different concepts.
    SuccessorDisagreement,
    /// Deprecated with a successor edge but no `superseded_by`: OKF-only consumers cannot follow it.
    SuccessorFieldMissing,
    /// Several successor edges naming different concepts and no `superseded_by`.
    SuccessorAmbiguous,
    /// The successor chain loops.
    SuccessorCycle,
    /// Something replaces the concept but it is not `status: deprecated`.
    ReplacedNotDeprecated,
    /// A tombstone with no `Deprecation` or `Merge` entry in `log.md`.
    NotLogged,
}

/// A retirement problem.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RetirementIssue {
    /// Kind.
    pub kind: RetirementIssueKind,
    /// Identity of the concept concerned.
    pub id: String,
    /// Path of the concept concerned.
    pub path: String,
    /// Explanation.
    pub message: String,
}

/// Retirement checks over the bundle (§6.6).
pub fn retirement_issues(b: &AixfBundle) -> Vec<RetirementIssue> {
    let mut out = vec![];
    let has_log = b.okf.reserved_file("log.md").is_some();
    let tombs = tombstones(b);
    let mut replaced: Vec<(String, String)> = vec![];
    for c in &b.okf.concepts {
        let info = successor(b, c);
        let id = info.id.clone();
        let push = |out: &mut Vec<RetirementIssue>, kind, message: String| {
            out.push(RetirementIssue {
                kind,
                id: id.clone(),
                path: c.path.clone(),
                message,
            })
        };
        let edge_names = || {
            info.edges
                .iter()
                .map(|e| e.to.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        if info.disagreement {
            let f = info
                .field_target
                .as_ref()
                .and_then(EdgeEnd::local_id)
                .unwrap_or_default();
            push(
                &mut out,
                RetirementIssueKind::SuccessorDisagreement,
                format!(
                    "`superseded_by` names `{f}` but the successor edge names `{}`; OKF consumers follow `superseded_by`, which wins (§6.6)",
                    edge_names()
                ),
            );
        }
        if info.deprecated && info.field.is_none() && !info.edges.is_empty() {
            push(&mut out, RetirementIssueKind::SuccessorFieldMissing, "deprecated with a successor edge but no `superseded_by`; OKF-only consumers cannot find the replacement (§6.6, OKF v0.3 §5.4)".into());
        }
        if info.deprecated && info.ambiguous {
            push(
                &mut out,
                RetirementIssueKind::SuccessorAmbiguous,
                format!(
                    "successor edges name different concepts ({}) and there is no `superseded_by`, so no successor can be surfaced (§6.6)",
                    edge_names()
                ),
            );
        }
        if info.deprecated && info.redirect().is_some() && successor_chain(b, &id).cycle {
            push(
                &mut out,
                RetirementIssueKind::SuccessorCycle,
                "the successor chain loops back to a concept already visited (§6.6)".into(),
            );
        }
        if !info.edges.is_empty() && !info.deprecated {
            replaced.push((id.clone(), c.path.clone()));
        }
        for l in concept_links(c).typed() {
            if matches!(l.rel_kind(), Some(Rel::Supersedes | Rel::MergedFrom))
                && let Some(to) = l.to.as_deref()
                && let EdgeEnd::Local { id: t } = edge_end(b, c, to)
                && let Some(tc) = b.concept_by_id(&t)
                && !is_deprecated(tc)
            {
                replaced.push((t, tc.path.clone()));
            }
        }
    }
    replaced.sort();
    replaced.dedup();
    for (id, path) in replaced {
        out.push(RetirementIssue {
            kind: RetirementIssueKind::ReplacedNotDeprecated,
            id,
            path,
            message: "another concept replaces this one (or it names a successor) but it is not `status: deprecated` (§6.2, §6.6)".into(),
        });
    }
    if has_log {
        for t in tombs.iter().filter(|t| !t.logged) {
            out.push(RetirementIssue {
                kind: RetirementIssueKind::NotLogged,
                id: t.id.clone(),
                path: t.path.clone(),
                message: format!(
                    "log.md has no Deprecation or Merge entry mentioning `{}` (§6.6)",
                    t.id
                ),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use akb_okf::bundle::InputFile;

    #[test]
    fn successors_and_cycles() {
        let b = AixfBundle::from_files(
            "m",
            [
                InputFile::text(
                    "log.md",
                    "# Log\n\n## 2026-01-01\n\n- **Merge** — `old` merged into `new`.\n",
                ),
                InputFile::text(
                    "old.md",
                    "---\ntype: X\nid: old\nstatus: deprecated\nsuperseded_by: ./new.md\nlinks:\n  - rel: merged-into\n    to: other\n---\n",
                ),
                InputFile::text("new.md", "---\ntype: X\nid: new\n---\n"),
                InputFile::text("other.md", "---\ntype: X\nid: other\n---\n"),
                InputFile::text(
                    "loop-a.md",
                    "---\ntype: X\nid: loop-a\nstatus: deprecated\nlinks:\n  - rel: superseded-by\n    to: loop-b\n---\n",
                ),
                InputFile::text(
                    "loop-b.md",
                    "---\ntype: X\nid: loop-b\nstatus: deprecated\nsuperseded_by: loop-a.md\n---\n",
                ),
            ],
        );
        let old = successor(&b, b.concept_by_id("old").unwrap());
        assert!(old.disagreement);
        assert_eq!(old.redirect(), Some(&EdgeEnd::Local { id: "new".into() }));
        let chain = successor_chain(&b, "loop-a");
        assert_eq!(
            (chain.ids.clone(), chain.cycle),
            (vec!["loop-a".to_string(), "loop-b".to_string()], true)
        );
        let tombs = tombstones(&b);
        assert_eq!(
            tombs
                .iter()
                .map(|t| (t.id.as_str(), t.kind, t.logged))
                .collect::<Vec<_>>(),
            vec![
                ("loop-a", TombstoneKind::Superseded, false),
                ("loop-b", TombstoneKind::Superseded, false),
                ("old", TombstoneKind::Merged, true)
            ]
        );
        let kinds: Vec<_> = retirement_issues(&b)
            .into_iter()
            .map(|i| (i.kind, i.id))
            .collect();
        assert!(kinds.contains(&(RetirementIssueKind::SuccessorDisagreement, "old".into())));
        assert!(kinds.contains(&(RetirementIssueKind::SuccessorFieldMissing, "loop-a".into())));
        assert!(kinds.contains(&(RetirementIssueKind::SuccessorCycle, "loop-a".into())));
        assert!(kinds.contains(&(RetirementIssueKind::NotLogged, "loop-b".into())));
    }
}
