// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `bundle.neighborhood(id, depth)`: the part of the typed graph within `depth` edges of one
//! concept.

use std::collections::{BTreeMap, HashMap, VecDeque};

use akb_aixf::identity::{AixfBundle, identity};
use akb_aixf::links::{EdgeEnd, typed_graph};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::ext::aixf_of;
use crate::{WasmBundle, to_js};

/// The concept `reference` names (identity, alias or OKF path ID), by identity.
fn resolve(b: &AixfBundle, reference: &str) -> Option<String> {
    b.concept_by_ref(reference)
        .map(|hit| hit.concept)
        .or_else(|| b.concept_by_path_id(reference))
        .map(identity)
}

/// `{nodes, edges}` within `depth` typed edges of `reference`, following edges in both
/// directions; `None` when no concept matches. Nodes are the local concepts reached, with
/// their distance, ordered by distance then identity. Edges are typed-graph edges (shape of
/// `typedGraph().edges`, in its order) between two nodes, plus edges from a node closer than
/// `depth` to a remote or unresolved end.
pub(crate) fn neighborhood(b: &AixfBundle, reference: &str, depth: u32) -> Option<Value> {
    let start = resolve(b, reference)?;
    let graph = typed_graph(b);
    let mut adjacent: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &graph.edges {
        if let Some(to) = e.to.local_id() {
            adjacent.entry(e.from.as_str()).or_default().push(to);
            adjacent.entry(to).or_default().push(e.from.as_str());
        }
    }
    let mut distance: BTreeMap<&str, u32> = BTreeMap::from([(start.as_str(), 0)]);
    let mut queue = VecDeque::from([start.as_str()]);
    while let Some(id) = queue.pop_front() {
        let d = distance[id];
        if d == depth {
            continue;
        }
        for &next in adjacent.get(id).into_iter().flatten() {
            if !distance.contains_key(next) {
                distance.insert(next, d + 1);
                queue.push_back(next);
            }
        }
    }
    let mut nodes: Vec<(&str, u32)> = distance.iter().map(|(id, d)| (*id, *d)).collect();
    nodes.sort_by_key(|&(id, d)| (d, id));
    let nodes: Vec<Value> = nodes
        .into_iter()
        .map(|(id, d)| {
            let c = b.concept_by_id(id);
            let fm = c.map(|c| &c.frontmatter);
            json!({
                "id": id,
                "path": c.map(|c| c.path.as_str()),
                "type": c.map(|c| c.type_name()),
                "title": c.map(|c| c.display_title()),
                "status": fm.map(|f| f.effective_status()),
                "trustTier": fm.map(|f| f.trust_tier()),
                "depth": d,
            })
        })
        .collect();
    let edges: Vec<&_> = graph
        .edges
        .iter()
        .filter(|e| match (distance.get(e.from.as_str()), &e.to) {
            (None, _) => false,
            (Some(_), EdgeEnd::Local { id }) => distance.contains_key(id.as_str()),
            (Some(&d), _) => d < depth,
        })
        .collect();
    Some(json!({"nodes": nodes, "edges": edges}))
}

#[wasm_bindgen(js_class = Bundle)]
impl WasmBundle {
    /// The subgraph within `depth` typed edges (either direction) of concept `id` (identity,
    /// alias or OKF path ID): `{nodes: [{id, path, type, title, status, trustTier, depth}],
    /// edges}` with edges shaped as in `typedGraph()`. `undefined` when no concept matches.
    pub fn neighborhood(&self, id: &str, depth: u32) -> Result<JsValue, JsError> {
        match neighborhood(&aixf_of(self), id, depth) {
            Some(v) => to_js(&v),
            None => Ok(JsValue::UNDEFINED),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akb_okf::InputFile;

    fn bundle() -> AixfBundle {
        let c = |path: &str, text: &str| InputFile::text(path, text);
        AixfBundle::from_files(
            "b",
            [
                c("index.md", "---\nokf_version: \"0.3\"\n---\n"),
                c(
                    "a.md",
                    "---\ntype: Note\nid: a\nlinks:\n  - rel: depends-on\n    to: b\n  - rel: references\n    to: other/x\n---\n",
                ),
                c(
                    "b.md",
                    "---\ntype: Note\nid: b\naliases: [bee]\nlinks:\n  - rel: part-of\n    to: c\n---\n",
                ),
                c("c.md", "---\ntype: Note\nid: c\n---\n"),
                c("d.md", "---\ntype: Note\nid: d\n---\nSee [a](a.md).\n"),
            ],
        )
    }

    fn ids(v: &Value, key: &str) -> Vec<String> {
        v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| match key {
                "nodes" => format!("{}@{}", n["id"].as_str().unwrap(), n["depth"]),
                _ => format!(
                    "{}-{}->{}",
                    n["from"].as_str().unwrap(),
                    n["rel"].as_str().unwrap(),
                    n["to"]["id"].as_str().unwrap()
                ),
            })
            .collect()
    }

    #[test]
    fn neighborhood_follows_edges_both_ways_up_to_depth() {
        let b = bundle();
        let one = neighborhood(&b, "b", 1).unwrap();
        assert_eq!(ids(&one, "nodes"), ["b@0", "a@1", "c@1"]);
        assert_eq!(
            ids(&one, "edges"),
            [
                "a-depends-on->b",
                "b-part-of->c",
                "b-depended-on-by->a",
                "c-has-part->b"
            ]
        );
        assert_eq!(one["edges"][0]["origin"], "declared");
        // Depth 2 reaches d through its body link to a, and a's remote reference.
        let two = neighborhood(&b, "bee", 2).unwrap();
        assert_eq!(ids(&two, "nodes"), ["b@0", "a@1", "c@1", "d@2"]);
        assert!(ids(&two, "edges").contains(&"a-references->x".to_string()));
        assert!(ids(&two, "edges").contains(&"d-relates-to->a".to_string()));
        let zero = neighborhood(&b, "b", 0).unwrap();
        assert_eq!(ids(&zero, "nodes"), ["b@0"]);
        assert!(zero["edges"].as_array().unwrap().is_empty());
        assert_eq!(zero["nodes"][0]["path"], "b.md");
        assert!(neighborhood(&b, "nope", 1).is_none());
    }
}
