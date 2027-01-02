// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Contradiction lifecycle (§6.5).
//!
//! A `contradicts` edge with no `state` is open. The state lives on the declaring side; when
//! both sides declare the edge and their states disagree, the contradiction is open. A consumer
//! MAY treat a contradiction resolved only by non-`human:` actors as still open.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::identity::{self, AixfBundle};
use crate::links::{
    ContradictionResolution, EdgeEnd, LinkState, TypedLink, concept_links, edge_end,
};

/// Options for [`contradictions`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ContradictionOptions {
    /// Read a contradiction resolved only by non-`human:` actors as open (§6.5 MAY).
    pub machine_resolution_is_open: bool,
}

/// One side's declaration of a `contradicts` edge.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Declaration {
    /// Identity of the declaring concept.
    pub from: String,
    /// Bundle-relative path of the declaring concept.
    pub path: String,
    /// The link object.
    pub link: TypedLink,
    /// The declared state read as §6.5 says: absent or invalid is open.
    pub state: LinkState,
}

/// Why a contradiction has its effective state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StateReason {
    /// Every declaration says `open`, or writes no state.
    Declared,
    /// Every declaration says `resolved`.
    DeclaredResolved,
    /// Both sides declare the edge and disagree, so it is open.
    SidesDisagree,
    /// Declared resolved, but no `human:` actor resolved it and the option treats that as open.
    MachineOnlyResolution,
}

/// A contradiction between two concepts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Contradiction {
    /// Identity of the first declaring concept.
    pub a: String,
    /// The other end.
    pub b: EdgeEnd,
    /// Every declaration of this pair, in concept order.
    pub declarations: Vec<Declaration>,
    /// Effective state.
    pub state: LinkState,
    /// Why.
    pub reason: StateReason,
    /// The resolution (from the first declaration carrying one) when resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<ContradictionResolution>,
    /// Declared resolved, and some `resolved.by` is a `human:` actor.
    pub resolved_by_human: bool,
}

impl Contradiction {
    /// `resolved.outcome` when resolved.
    pub fn outcome(&self) -> Option<&str> {
        self.resolution.as_ref().and_then(|r| r.outcome.as_deref())
    }

    /// Declared resolved but not by a person (the `resolved_machine_only` bucket of `--stats`).
    pub fn is_machine_only_resolution(&self) -> bool {
        self.declarations
            .iter()
            .all(|d| d.state == LinkState::Resolved)
            && !self.resolved_by_human
    }
}

/// Every contradiction in the bundle, keyed by the unordered pair of concepts.
pub fn contradictions(b: &AixfBundle, opts: ContradictionOptions) -> Vec<Contradiction> {
    let mut pairs: BTreeMap<(String, String), Contradiction> = BTreeMap::new();
    let key_of = |e: &EdgeEnd| match e {
        EdgeEnd::Local { id } => id.clone(),
        EdgeEnd::Remote { namespace, id } => format!("{namespace}/{id}"),
        EdgeEnd::Unresolved { to } => format!("?{to}"),
    };
    for c in &b.okf.concepts {
        let me = identity::identity(c);
        for l in concept_links(c).typed() {
            if !l.is_contradiction() {
                continue;
            }
            let Some(to) = l.to.as_deref() else { continue };
            let end = edge_end(b, c, to);
            let other = key_of(&end);
            let key = if me <= other {
                (me.clone(), other)
            } else {
                (other, me.clone())
            };
            let decl = Declaration {
                from: me.clone(),
                path: c.path.clone(),
                link: l.clone(),
                state: l.effective_state().unwrap_or(LinkState::Open),
            };
            pairs
                .entry(key)
                .or_insert_with(|| Contradiction {
                    a: me.clone(),
                    b: end,
                    declarations: vec![],
                    state: LinkState::Open,
                    reason: StateReason::Declared,
                    resolution: None,
                    resolved_by_human: false,
                })
                .declarations
                .push(decl);
        }
    }
    let mut out: Vec<Contradiction> = pairs.into_values().collect();
    for k in &mut out {
        let all_resolved = k
            .declarations
            .iter()
            .all(|d| d.state == LinkState::Resolved);
        let all_open = k.declarations.iter().all(|d| d.state == LinkState::Open);
        k.resolution = k.declarations.iter().find_map(|d| d.link.resolved.clone());
        k.resolved_by_human = all_resolved
            && k.declarations.iter().any(|d| {
                d.link
                    .resolved
                    .as_ref()
                    .is_some_and(ContradictionResolution::by_human)
            });
        (k.state, k.reason) = if all_open {
            (LinkState::Open, StateReason::Declared)
        } else if !all_resolved {
            (LinkState::Open, StateReason::SidesDisagree)
        } else if opts.machine_resolution_is_open && !k.resolved_by_human {
            (LinkState::Open, StateReason::MachineOnlyResolution)
        } else {
            (LinkState::Resolved, StateReason::DeclaredResolved)
        };
        if k.state == LinkState::Open {
            k.resolution = None;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use akb_okf::bundle::InputFile;

    fn b(files: &[(&str, &str)]) -> AixfBundle {
        AixfBundle::from_files("m", files.iter().map(|(p, t)| InputFile::text(*p, *t)))
    }

    #[test]
    fn state_rules() {
        let x = b(&[
            (
                "a.md",
                "---\ntype: Claim\nid: a\nlinks:\n  - rel: contradicts\n    to: b\n---\n",
            ),
            ("b.md", "---\ntype: Claim\nid: b\n---\n"),
            (
                "c.md",
                "---\ntype: Claim\nid: c\nlinks:\n  - rel: contradicts\n    to: d\n    state: resolved\n    resolved: { by: curator/1.0, outcome: reconciled }\n---\n",
            ),
            (
                "d.md",
                "---\ntype: Claim\nid: d\nlinks:\n  - rel: contradicts\n    to: c\n    state: open\n---\n",
            ),
            (
                "e.md",
                "---\ntype: Claim\nid: e\nlinks:\n  - rel: contradicts\n    to: f\n    state: resolved\n    resolved: { by: curator/1.0, outcome: both-stand }\n---\n",
            ),
            ("f.md", "---\ntype: Claim\nid: f\n---\n"),
        ]);
        let ks = contradictions(&x, ContradictionOptions::default());
        assert_eq!(ks.len(), 3);
        assert_eq!(
            (ks[0].state, ks[0].reason),
            (LinkState::Open, StateReason::Declared)
        );
        assert_eq!(
            (ks[1].state, ks[1].reason, ks[1].declarations.len()),
            (LinkState::Open, StateReason::SidesDisagree, 2)
        );
        assert_eq!(
            (ks[2].state, ks[2].outcome()),
            (LinkState::Resolved, Some("both-stand"))
        );
        assert!(ks[2].is_machine_only_resolution());
        let strict = contradictions(
            &x,
            ContradictionOptions {
                machine_resolution_is_open: true,
            },
        );
        assert_eq!(
            (strict[2].state, strict[2].reason),
            (LinkState::Open, StateReason::MachineOnlyResolution)
        );
    }
}
