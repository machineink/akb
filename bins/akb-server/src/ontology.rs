// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The ontology view of a held bundle (`GET /akb/v1/bundles/<namespace>/ontology`), computed
//! once when the bundle is loaded from its unpacked directory:
//!
//! - `ontologies`: the ontologies registered in `.okf/ontology.yaml`;
//! - `mappings`: every type of the bundle with a mapped class, and its concept count;
//! - `coverage`: the [`akb_ontology::CoverageReport`];
//! - `trees.owl`: the `rdfs:subClassOf` tree over the classes in use (type mappings and
//!   `x-okf-class` overrides) and their ancestors defined as classes by a registered ontology;
//! - `trees.skos`: the `skos:broader`/`skos:narrower` tree of the SKOS concepts found in the
//!   registered ontologies and the bundle's own RDF files (`.ttl`, `.nt`, `.rdf`, `.owl`).
//!   Concept schemes are roots; a concept with no broader concept sits under the schemes it is
//!   a top concept of or, failing that, in.
//!
//! A node with several parents appears under each; its children are listed at its first
//! occurrence (depth first) and later occurrences carry `repeated: true` instead, so the tree
//! stays finite on cycles and small on polyhierarchies.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use akb_aixf::identity::AixfBundle;
use akb_ontology::parse::parse_triples;
use akb_ontology::{OntologyFormat, OntologyManager};
use akb_rdf::vocab::{RDF_TYPE, RDFS, RDFS_LABEL, SKOS, SKOS_PREF_LABEL};
use oxrdf::{NamedOrBlankNode, Term, Triple};
use serde_json::{Value, json};

/// Extensions of the bundle files read as RDF for the SKOS tree.
const RDF_EXTENSIONS: [&str; 4] = ["ttl", "nt", "rdf", "owl"];

/// What loading a bundle computes about its ontologies.
#[derive(Debug, Clone, Default)]
pub struct BundleOntology {
    /// Ontology class IRI per concept ID: the `x-okf-class` override or the type mapping of
    /// `.okf/ontology.yaml` (empty without one).
    pub classes: BTreeMap<String, String>,
    /// The ontology view, without `namespace`.
    pub view: Value,
}

/// Compute the ontology classes and view of the bundle unpacked at `dir`.
pub fn bundle_ontology(dir: &Path, bundle: &AixfBundle) -> BundleOntology {
    let rdf_files = rdf_file_triples(dir, bundle);
    let mgr = match OntologyManager::open(dir) {
        Ok(mgr) => mgr,
        Err(e) => {
            tracing::warn!(error = %e, "unreadable ontology registry; serving JSON-LD without ontology types");
            let skos = skos_tree(rdf_files.iter().map(Vec::as_slice), &|iri: &str| {
                iri.to_string()
            });
            return BundleOntology {
                classes: BTreeMap::new(),
                view: json!({
                    "error": e.to_string(),
                    "ontologies": [],
                    "mappings": [],
                    "coverage": null,
                    "trees": {"owl": [], "skos": skos},
                }),
            };
        }
    };
    let classes = if dir.join(akb_ontology::manager::CONFIG_PATH).is_file() {
        bundle
            .okf
            .concepts
            .iter()
            .filter_map(|c| Some((c.id.clone(), mgr.class_iri_for_concept(c)?)))
            .collect()
    } else {
        BTreeMap::new()
    };
    let compact = |iri: &str| mgr.compact(iri);
    let label = |iri: &str| {
        mgr.lookup(iri)
            .and_then(|(_, t)| t.label().map(str::to_string))
    };
    let ontologies: Vec<Value> = mgr
        .list()
        .into_iter()
        .map(|o| {
            let mut v = json!({
                "prefix": o.prefix,
                "iri": o.iri,
                "title": o.title,
                "version": o.version,
                "classes": o.classes,
                "properties": o.properties,
            });
            if let Some(e) = o.error {
                v["error"] = json!(e);
            }
            v
        })
        .collect();
    let coverage = mgr.check(&bundle.okf);
    let mappings: Vec<Value> = coverage
        .types
        .iter()
        .filter_map(|t| {
            let written = t.mapped_class.as_deref()?;
            let class = t.class_iri.as_deref().unwrap_or(written);
            let mut v = json!({
                "type": t.type_name,
                "class": class,
                "curie": t.class_iri.as_deref().map_or_else(|| written.to_string(), compact),
                "concepts": t.count,
            });
            if let Some(l) = label(class) {
                v["label"] = json!(l);
            }
            Some(v)
        })
        .collect();
    let in_use: BTreeSet<String> = coverage
        .types
        .iter()
        .filter_map(|t| t.class_iri.clone())
        .chain(
            coverage
                .overrides
                .iter()
                .filter_map(|o| o.class_iri.clone()),
        )
        .collect();
    let owl = owl_tree(&mgr, &in_use);
    let registered: Vec<&[Triple]> = mgr.loaded().map(|(_, i)| i.triples.as_slice()).collect();
    let skos = skos_tree(
        registered
            .into_iter()
            .chain(rdf_files.iter().map(Vec::as_slice)),
        &compact,
    );
    BundleOntology {
        classes,
        view: json!({
            "ontologies": ontologies,
            "mappings": mappings,
            "coverage": coverage,
            "trees": {"owl": owl, "skos": skos},
        }),
    }
}

/// The triples of every RDF file of the bundle (by extension; unparsable files are skipped).
fn rdf_file_triples(dir: &Path, bundle: &AixfBundle) -> Vec<Vec<Triple>> {
    bundle
        .okf
        .assets
        .iter()
        .filter(|p| {
            Path::new(p.as_str())
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| RDF_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        })
        .filter_map(|p| {
            let path = dir.join(p);
            let text = std::fs::read_to_string(&path).ok()?;
            match parse_triples(&text, OntologyFormat::detect(&path, &text)) {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::debug!(file = %p, error = %e, "RDF file skipped in the SKOS tree");
                    None
                }
            }
        })
        .collect()
}

/// Parent → children edges and labels of a hierarchy.
#[derive(Default)]
struct Hierarchy {
    nodes: BTreeSet<String>,
    parents: BTreeMap<String, BTreeSet<String>>,
    labels: BTreeMap<String, String>,
}

impl Hierarchy {
    fn edge(&mut self, child: &str, parent: &str) {
        if child == parent {
            return;
        }
        self.nodes.insert(child.to_string());
        self.nodes.insert(parent.to_string());
        self.parents
            .entry(child.to_string())
            .or_default()
            .insert(parent.to_string());
    }

    /// The forest: roots are nodes without a parent.
    fn forest(&self, compact: &dyn Fn(&str) -> String) -> Vec<Value> {
        let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (child, parents) in &self.parents {
            for p in parents {
                children.entry(p).or_default().push(child);
            }
        }
        let key = |iri: &str| {
            let shown = self
                .labels
                .get(iri)
                .cloned()
                .unwrap_or_else(|| compact(iri));
            (shown.to_lowercase(), iri.to_string())
        };
        for list in children.values_mut() {
            list.sort_by_cached_key(|iri| key(iri));
        }
        let mut roots: Vec<&str> = self
            .nodes
            .iter()
            .filter(|n| self.parents.get(*n).is_none_or(BTreeSet::is_empty))
            .map(String::as_str)
            .collect();
        roots.sort_by_cached_key(|iri| key(iri));
        let mut expanded: BTreeSet<&str> = BTreeSet::new();
        let mut out: Vec<Value> = roots
            .iter()
            .map(|r| self.node(r, &children, &mut expanded, compact))
            .collect();
        // Nodes only reachable through a cycle have no root: start at the first of each.
        for n in &self.nodes {
            if !expanded.contains(n.as_str()) {
                out.push(self.node(n, &children, &mut expanded, compact));
            }
        }
        out
    }

    fn node<'a>(
        &'a self,
        iri: &'a str,
        children: &BTreeMap<&'a str, Vec<&'a str>>,
        expanded: &mut BTreeSet<&'a str>,
        compact: &dyn Fn(&str) -> String,
    ) -> Value {
        let mut v = json!({"iri": iri, "curie": compact(iri)});
        if let Some(l) = self.labels.get(iri) {
            v["label"] = json!(l);
        }
        if !expanded.insert(iri) {
            v["children"] = json!([]);
            v["repeated"] = json!(true);
            return v;
        }
        let kids: Vec<Value> = children
            .get(iri)
            .map(|list| {
                list.iter()
                    .map(|c| self.node(c, children, expanded, compact))
                    .collect()
            })
            .unwrap_or_default();
        v["children"] = json!(kids);
        v
    }
}

/// The `rdfs:subClassOf` tree over the classes in use and their ancestors that a registered
/// ontology defines as classes.
fn owl_tree(mgr: &OntologyManager, in_use: &BTreeSet<String>) -> Vec<Value> {
    let sub_class_of = format!("{RDFS}subClassOf");
    let mut supers: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (_, info) in mgr.loaded() {
        for t in &info.triples {
            if t.predicate.as_str() != sub_class_of {
                continue;
            }
            if let (Some(s), Some(o)) = (subject_iri(t), object_iri(t)) {
                supers.entry(s).or_default().insert(o);
            }
        }
    }
    let is_class = |iri: &str| mgr.lookup(iri).is_some_and(|(_, t)| t.is_class());
    let mut h = Hierarchy::default();
    let mut todo: Vec<&str> = in_use.iter().map(String::as_str).collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    while let Some(c) = todo.pop() {
        if !seen.insert(c) {
            continue;
        }
        h.nodes.insert(c.to_string());
        for &p in supers.get(c).into_iter().flatten() {
            if is_class(p) {
                h.edge(c, p);
                todo.push(p);
            }
        }
    }
    for n in &h.nodes {
        if let Some(l) = mgr.lookup(n).and_then(|(_, t)| t.label()) {
            h.labels.insert(n.clone(), l.to_string());
        }
    }
    h.forest(&|iri: &str| mgr.compact(iri))
}

/// The SKOS concept tree of these triple sets (see the module documentation).
fn skos_tree<'a>(
    sets: impl Iterator<Item = &'a [Triple]>,
    compact: &dyn Fn(&str) -> String,
) -> Vec<Value> {
    let p = |local: &str| format!("{SKOS}{local}");
    let (concept, scheme) = (p("Concept"), p("ConceptScheme"));
    let (broader, narrower) = (p("broader"), p("narrower"));
    let (top_of, has_top, in_scheme) = (p("topConceptOf"), p("hasTopConcept"), p("inScheme"));
    let mut h = Hierarchy::default();
    let mut schemes: BTreeSet<String> = BTreeSet::new();
    let mut tops: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut member_of: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    // (priority, label): prefLabel before rdfs:label, untagged and English first.
    let mut labels: BTreeMap<String, (u8, String)> = BTreeMap::new();
    for t in sets.flatten() {
        let Some(s) = subject_iri(t) else { continue };
        let pred = t.predicate.as_str();
        let o = object_iri(t);
        match (pred, o) {
            (RDF_TYPE, Some(o)) if o == concept => {
                h.nodes.insert(s.to_string());
            }
            (RDF_TYPE, Some(o)) if o == scheme => {
                h.nodes.insert(s.to_string());
                schemes.insert(s.to_string());
            }
            (_, Some(o)) if pred == broader => h.edge(s, o),
            (_, Some(o)) if pred == narrower => h.edge(o, s),
            (_, Some(o)) if pred == top_of => {
                tops.entry(s.to_string()).or_default().insert(o.to_string());
            }
            (_, Some(o)) if pred == has_top => {
                tops.entry(o.to_string()).or_default().insert(s.to_string());
            }
            (_, Some(o)) if pred == in_scheme => {
                member_of
                    .entry(s.to_string())
                    .or_default()
                    .insert(o.to_string());
            }
            (SKOS_PREF_LABEL | RDFS_LABEL, None) => {
                let Term::Literal(l) = &t.object else {
                    continue;
                };
                let english = l
                    .language()
                    .is_none_or(|g| g.eq_ignore_ascii_case("en") || g.starts_with("en-"));
                let prio = u8::from(pred == RDFS_LABEL) * 2 + u8::from(!english);
                let slot = labels
                    .entry(s.to_string())
                    .or_insert((u8::MAX, String::new()));
                if prio < slot.0 {
                    *slot = (prio, l.value().to_string());
                }
            }
            _ => {}
        }
    }
    let orphans: Vec<String> = h
        .nodes
        .iter()
        .filter(|n| !schemes.contains(*n) && !h.parents.contains_key(*n))
        .cloned()
        .collect();
    for n in orphans {
        let under = tops
            .get(&n)
            .filter(|s| !s.is_empty())
            .or_else(|| member_of.get(&n))
            .cloned()
            .unwrap_or_default();
        for s in under.iter().filter(|s| schemes.contains(*s)) {
            h.edge(&n, s);
        }
    }
    h.labels = labels
        .into_iter()
        .filter(|(iri, _)| h.nodes.contains(iri))
        .map(|(iri, (_, l))| (iri, l))
        .collect();
    h.forest(compact)
}

fn subject_iri(t: &Triple) -> Option<&str> {
    match &t.subject {
        NamedOrBlankNode::NamedNode(n) => Some(n.as_str()),
        _ => None,
    }
}

fn object_iri(t: &Triple) -> Option<&str> {
    match &t.object {
        Term::NamedNode(n) => Some(n.as_str()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(ttl: &str) -> Vec<Value> {
        let triples = parse_triples(ttl, OntologyFormat::Turtle).unwrap();
        skos_tree(std::iter::once(triples.as_slice()), &|iri: &str| {
            iri.trim_start_matches("http://ex.org/").to_string()
        })
    }

    fn outline(nodes: &[Value], depth: usize, out: &mut Vec<String>) {
        for n in nodes {
            let repeated = if n["repeated"] == true {
                " (repeated)"
            } else {
                ""
            };
            out.push(format!(
                "{}{}{repeated}",
                "  ".repeat(depth),
                n["curie"].as_str().unwrap()
            ));
            outline(n["children"].as_array().unwrap(), depth + 1, out);
        }
    }

    #[test]
    fn skos_tree_groups_by_scheme_and_lists_shared_children_once() {
        let nodes = tree(
            r#"@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
@prefix ex: <http://ex.org/> .
ex:s a skos:ConceptScheme ; skos:prefLabel "Scheme" ; skos:hasTopConcept ex:a .
ex:a a skos:Concept ; skos:prefLabel "A"@en , "Ah"@fr .
ex:b a skos:Concept ; skos:broader ex:a ; skos:inScheme ex:s .
ex:c a skos:Concept ; skos:inScheme ex:s .
ex:a skos:narrower ex:d .
ex:d skos:broader ex:c ; skos:narrower ex:e .
ex:x skos:broader ex:y . ex:y skos:broader ex:x .
"#,
        );
        let mut out = vec![];
        outline(&nodes, 0, &mut out);
        assert_eq!(
            out,
            [
                "s",
                "  a",
                "    b",
                "    d",
                "      e",
                "  c",
                "    d (repeated)",
                "x",
                "  y",
                "    x (repeated)",
            ],
            "{out:#?}"
        );
        assert_eq!(nodes[0]["label"], "Scheme");
        assert_eq!(nodes[0]["children"][0]["label"], "A");
        assert!(
            nodes[0]["children"][0]["children"][1]
                .get("label")
                .is_none()
        );
    }
}
