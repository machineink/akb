// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The bundle graph (OKF v0.3 §6.4): links and path fields that resolve to concepts.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::bundle::{Bundle, Concept};
use crate::markdown::{self, LinkKind};
use crate::model::FrontLink;

/// What produced an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EdgeKind {
    /// Markdown body link.
    Link,
    /// Frontmatter `links` string entry (okfcli convention).
    FrontmatterLink,
    /// `resource`.
    Resource,
    /// `sources[].resource` (derivation, §5.1).
    Source,
    /// `computation`.
    Computation,
    /// `executor.resource`.
    Executor,
    /// `attester.resource`.
    Attester,
    /// `superseded_by`.
    SupersededBy,
}

impl EdgeKind {
    fn of_field(field: &str) -> Self {
        match field {
            "resource" => EdgeKind::Resource,
            "computation" => EdgeKind::Computation,
            "executor.resource" => EdgeKind::Executor,
            "attester.resource" => EdgeKind::Attester,
            "superseded_by" => EdgeKind::SupersededBy,
            _ => EdgeKind::Source,
        }
    }
}

/// A node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Node {
    /// Concept ID.
    pub id: String,
    /// Concept type.
    #[serde(rename = "type")]
    pub type_name: String,
}

/// A directed edge, deduplicated by `(from, to)`; `kinds` lists every reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Edge {
    /// Source concept.
    pub from: String,
    /// Target concept.
    pub to: String,
    /// What produced the edge.
    pub kinds: Vec<EdgeKind>,
}

/// Summary statistics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Stats {
    /// Node count.
    pub node_count: usize,
    /// Edge count.
    pub edge_count: usize,
    /// Nodes with no edges.
    pub isolated: usize,
    /// Highest in-degree.
    pub max_backlinks: usize,
    /// `edges / (n·(n−1))` as a percentage.
    pub density_pct: f64,
}

/// The directed graph of a bundle.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Graph {
    /// Nodes sorted by ID.
    pub nodes: Vec<Node>,
    /// Edges sorted by `(from, to)`.
    pub edges: Vec<Edge>,
    /// Target ID → sorted source IDs.
    #[serde(skip)]
    pub backlinks: BTreeMap<String, Vec<String>>,
}

/// Resolved, non-self concept targets of one concept with the edge kind.
pub fn targets(b: &Bundle, c: &Concept) -> Vec<(String, EdgeKind)> {
    let mut out = vec![];
    let a = markdown::analyse(&c.body);
    for l in &a.links {
        if matches!(l.kind, LinkKind::Autolink | LinkKind::Image) {
            continue;
        }
        if let Some(id) = b.resolve_ref(&c.path, &l.target, false).concept_id() {
            out.push((id.to_string(), EdgeKind::Link));
        }
    }
    for fl in c.frontmatter.links() {
        if let FrontLink::Target { to } = fl
            && let Some(id) = b.resolve_ref(&c.path, &to, false).concept_id()
        {
            out.push((id.to_string(), EdgeKind::FrontmatterLink));
        }
    }
    for (field, value) in c.frontmatter.path_fields() {
        if let Some(id) = b.resolve_ref(&c.path, &value, true).concept_id() {
            out.push((id.to_string(), EdgeKind::of_field(&field)));
        }
    }
    out.retain(|(t, _)| *t != c.id);
    out
}

/// Build the graph.
pub fn build(b: &Bundle) -> Graph {
    let mut g = Graph::default();
    let mut edges: BTreeMap<(String, String), BTreeSet<EdgeKind>> = BTreeMap::new();
    for c in &b.concepts {
        g.nodes.push(Node {
            id: c.id.clone(),
            type_name: c.type_name(),
        });
        for (t, k) in targets(b, c) {
            edges.entry((c.id.clone(), t)).or_default().insert(k);
        }
    }
    for ((from, to), kinds) in edges {
        g.backlinks
            .entry(to.clone())
            .or_default()
            .push(from.clone());
        g.edges.push(Edge {
            from,
            to,
            kinds: kinds.into_iter().collect(),
        });
    }
    g
}

impl Graph {
    /// Summary statistics.
    pub fn stats(&self) -> Stats {
        let n = self.nodes.len();
        let mut degree: BTreeMap<&str, usize> = BTreeMap::new();
        for e in &self.edges {
            *degree.entry(&e.from).or_default() += 1;
            *degree.entry(&e.to).or_default() += 1;
        }
        let isolated = self
            .nodes
            .iter()
            .filter(|x| !degree.contains_key(x.id.as_str()))
            .count();
        let max_backlinks = self.backlinks.values().map(Vec::len).max().unwrap_or(0);
        let density_pct = if n > 1 && !self.edges.is_empty() {
            self.edges.len() as f64 / (n * (n - 1)) as f64 * 100.0
        } else {
            0.0
        };
        Stats {
            node_count: n,
            edge_count: self.edges.len(),
            isolated,
            max_backlinks,
            density_pct,
        }
    }

    /// Concepts linking to `id`, sorted.
    pub fn backlinks_of(&self, id: &str) -> Vec<String> {
        self.backlinks.get(id).cloned().unwrap_or_default()
    }
}

/// Concepts that reference `id` (deduplicated, sorted). `None` when `id` is not a concept.
pub fn backlinks(b: &Bundle, id: &str) -> Option<Vec<String>> {
    let target = b.get(id)?.id.clone();
    let mut out: BTreeSet<String> = BTreeSet::new();
    for c in &b.concepts {
        if targets(b, c).iter().any(|(t, _)| *t == target) {
            out.insert(c.id.clone());
        }
    }
    Some(out.into_iter().collect())
}

/// Follow `superseded_by` from `id` to the current successor, guarding against cycles.
/// Returns the chain including `id`.
pub fn successor_chain(b: &Bundle, id: &str) -> Vec<String> {
    let mut chain = vec![];
    let mut cur = match b.get(id) {
        Some(c) => c,
        None => return chain,
    };
    loop {
        chain.push(cur.id.clone());
        if cur.frontmatter.effective_status() != "deprecated" {
            break;
        }
        let Some(next) = cur.frontmatter.superseded_by().and_then(|s| {
            b.resolve_ref(&cur.path, &s, true)
                .concept_id()
                .map(str::to_string)
        }) else {
            break;
        };
        if chain.contains(&next) {
            break;
        }
        match b.get(&next) {
            Some(n) => cur = n,
            None => break,
        }
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::InputFile;

    #[test]
    fn edges_from_links_and_path_fields() {
        let b = Bundle::from_files(
            "m",
            [
                InputFile::text(
                    "metrics/rev.md",
                    "---\ntype: Metric\n---\nSee [c](../computations/rev.md) and [self](rev.md).\n",
                ),
                InputFile::text(
                    "computations/rev.md",
                    "---\ntype: Attested Computation\nexecutor: { resource: /skills/run.md }\nsources: [{ resource: ../metrics/old.md }]\n---\n",
                ),
                InputFile::text("skills/run.md", "---\ntype: Skill\n---\n"),
                InputFile::text(
                    "metrics/old.md",
                    "---\ntype: Metric\nstatus: deprecated\nsuperseded_by: rev.md\n---\n",
                ),
                InputFile::text("lonely.md", "---\ntype: X\n---\n"),
            ],
        );
        let g = build(&b);
        let e: Vec<_> = g
            .edges
            .iter()
            .map(|e| (e.from.as_str(), e.to.as_str()))
            .collect();
        assert_eq!(
            e,
            vec![
                ("computations/rev", "metrics/old"),
                ("computations/rev", "skills/run"),
                ("metrics/old", "metrics/rev"),
                ("metrics/rev", "computations/rev")
            ]
        );
        let s = g.stats();
        assert_eq!((s.node_count, s.edge_count, s.isolated), (5, 4, 1));
        assert_eq!(backlinks(&b, "metrics/rev").unwrap(), vec!["metrics/old"]);
        assert_eq!(
            successor_chain(&b, "metrics/old"),
            vec!["metrics/old", "metrics/rev"]
        );
        assert!(backlinks(&b, "nope").is_none());
    }
}
