// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `bundle.typeHierarchy()`: concept types with their mapped classes, and the SKOS `broader`
//! structure of the bundle's own Turtle files.
//!
//! Everything comes from the bundle's files; nothing is fetched:
//!
//! - the class of a type: the `type_map` of the ontology registry `.okf/ontology.yaml`
//!   (exact, then case-insensitive match, as akb-ontology maps), else the `class` of the
//!   type's entry in the manifest's local `vocabularies.types` document; per-concept
//!   `x-okf-class` overrides are listed with their type;
//! - CURIEs expand with the registry's `ontologies[].prefix`/`iri`, then the `@prefix`
//!   declarations of the Turtle files;
//! - the SKOS tree: `skos:broader` and `skos:narrower` triples between IRIs in the Turtle
//!   files under `.okf/ontologies/` and `ontology/`, labelled by `skos:prefLabel`, else
//!   `rdfs:label` (English or untagged first). A file that does not parse is reported in
//!   `sources` and contributes nothing.

use std::collections::{BTreeMap, BTreeSet};

use akb_aixf::identity::{AixfBundle, identity};
use oxrdf::{NamedOrBlankNode, Term};
use oxttl::TurtleParser;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::ext::aixf_of;
use crate::{WasmBundle, to_js};

const REGISTRY_PATH: &str = ".okf/ontology.yaml";
const CLASS_OVERRIDE_KEY: &str = "x-okf-class";
const TURTLE_DIRS: [&str; 2] = [".okf/ontologies/", "ontology/"];
const SKOS: &str = "http://www.w3.org/2004/02/skos/core#";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
/// Most nodes emitted in the SKOS tree; a node under several parents is emitted under each.
const MAX_TREE_NODES: usize = 20_000;

/// Prefix → namespace IRI, in precedence order (first declaration of a prefix wins).
#[derive(Default)]
struct Prefixes(Vec<(String, String)>);

impl Prefixes {
    fn add(&mut self, prefix: &str, iri: &str) {
        if !prefix.is_empty() && !iri.is_empty() && !self.0.iter().any(|(p, _)| p == prefix) {
            self.0.push((prefix.to_string(), iri.to_string()));
        }
    }

    /// Expand a CURIE; `<iri>`, absolute IRIs and `urn:` IRIs are returned as they are.
    fn expand(&self, curie: &str) -> Option<String> {
        let s = curie.trim();
        if let Some(inner) = s.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
            return Some(inner.to_string());
        }
        if s.contains("://") || s.starts_with("urn:") {
            return Some(s.to_string());
        }
        let (prefix, local) = s.split_once(':')?;
        self.0
            .iter()
            .find(|(p, _)| p == prefix)
            .map(|(_, iri)| format!("{iri}{local}"))
    }

    /// Compact an IRI with the longest matching namespace; the IRI itself when none matches.
    fn compact(&self, iri: &str) -> String {
        self.0
            .iter()
            .filter(|(_, ns)| {
                iri.len() > ns.len() && iri.starts_with(ns.as_str()) && {
                    let local = &iri[ns.len()..];
                    !local.contains(['/', '#'])
                }
            })
            .max_by_key(|(_, ns)| ns.len())
            .map(|(p, ns)| format!("{p}:{}", &iri[ns.len()..]))
            .unwrap_or_else(|| iri.to_string())
    }
}

fn text_of<'a>(files: &'a [(String, Option<String>)], path: &str) -> Option<&'a str> {
    files
        .iter()
        .find(|(p, _)| p == path)
        .and_then(|(_, t)| t.as_deref())
}

/// The class mapped to `type_name` in a `type → class` table: exact, then case-insensitive.
fn lookup<'a>(table: &'a BTreeMap<String, String>, type_name: &str) -> Option<&'a str> {
    table
        .get(type_name)
        .or_else(|| {
            table
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(type_name))
                .map(|(_, v)| v)
        })
        .map(String::as_str)
}

/// `.okf/ontology.yaml`: its prefixes and `type_map`.
fn read_registry(text: &str, prefixes: &mut Prefixes) -> BTreeMap<String, String> {
    let Ok(v) = akb_okf::yaml::parse_value(text) else {
        return BTreeMap::new();
    };
    for o in v["ontologies"].as_array().into_iter().flatten() {
        if let (Some(p), Some(iri)) = (o["prefix"].as_str(), o["iri"].as_str()) {
            prefixes.add(p, iri);
        }
    }
    v["type_map"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, c)| Some((k.clone(), c.as_str()?.to_string())))
        .collect()
}

/// The manifest's local `vocabularies.types` document as `name → class`.
fn read_type_vocabulary(
    b: &AixfBundle,
    files: &[(String, Option<String>)],
) -> BTreeMap<String, String> {
    let types = b
        .manifest
        .as_ref()
        .and_then(|m| m.vocabularies.as_ref())
        .and_then(|v| v.types.as_deref());
    let Some(akb_okf::paths::Resolved::InBundle { path, .. }) =
        types.map(akb_okf::paths::resolve_from_root)
    else {
        return BTreeMap::new();
    };
    let Some(Ok(doc)) = text_of(files, &path).map(serde_json::from_str::<Value>) else {
        return BTreeMap::new();
    };
    doc["values"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            Some((
                e["name"].as_str()?.to_string(),
                e["class"].as_str()?.to_string(),
            ))
        })
        .collect()
}

/// `broader` edges (child → parents) and labels read from the Turtle files.
#[derive(Default)]
struct Skos {
    parents: BTreeMap<String, BTreeSet<String>>,
    nodes: BTreeSet<String>,
    /// IRI → (rank, label); lower rank wins.
    labels: BTreeMap<String, (u8, String)>,
}

impl Skos {
    fn broader(&mut self, child: &str, parent: &str) {
        self.nodes.insert(child.to_string());
        self.nodes.insert(parent.to_string());
        self.parents
            .entry(child.to_string())
            .or_default()
            .insert(parent.to_string());
    }

    /// Parse one Turtle document; returns its triple count.
    fn read(&mut self, text: &str, prefixes: &mut Prefixes) -> Result<usize, String> {
        let mut parser = TurtleParser::new().for_slice(text);
        let mut triples = vec![];
        for t in parser.by_ref() {
            triples.push(t.map_err(|e| e.to_string())?);
        }
        for (p, iri) in parser.prefixes() {
            prefixes.add(p, iri);
        }
        for t in &triples {
            let NamedOrBlankNode::NamedNode(s) = &t.subject else {
                continue;
            };
            let p = t.predicate.as_str();
            match (&t.object, p.strip_prefix(SKOS)) {
                (Term::NamedNode(o), Some("broader")) => self.broader(s.as_str(), o.as_str()),
                (Term::NamedNode(o), Some("narrower")) => self.broader(o.as_str(), s.as_str()),
                (Term::Literal(l), label) if label == Some("prefLabel") || p == RDFS_LABEL => {
                    let lang_rank = match l.language() {
                        None | Some("en") => 0,
                        Some(l) if l.starts_with("en-") => 1,
                        Some(_) => 2,
                    };
                    let rank = lang_rank + if p == RDFS_LABEL { 3 } else { 0 };
                    let slot = self.labels.entry(s.as_str().to_string());
                    let best = slot.or_insert((u8::MAX, String::new()));
                    if rank < best.0 {
                        *best = (rank, l.value().to_string());
                    }
                }
                _ => {}
            }
        }
        Ok(triples.len())
    }

    /// The forest: roots are nodes without a parent (then any node a cycle left out), sorted
    /// by IRI; children sorted by IRI. Returns the trees and whether the budget cut them.
    fn forest(&self, prefixes: &Prefixes) -> (Vec<Value>, bool) {
        let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (child, parents) in &self.parents {
            for p in parents {
                children.entry(p).or_default().push(child);
            }
        }
        let mut walk = Walk {
            skos: self,
            prefixes,
            children: &children,
            seen: BTreeSet::new(),
            budget: MAX_TREE_NODES,
        };
        let mut roots = vec![];
        for n in self.nodes.iter().filter(|n| !self.parents.contains_key(*n)) {
            roots.extend(walk.node(n, &mut vec![]));
        }
        for n in &self.nodes {
            if !walk.seen.contains(n.as_str()) {
                roots.extend(walk.node(n, &mut vec![]));
            }
        }
        (roots, walk.budget == 0)
    }
}

struct Walk<'a> {
    skos: &'a Skos,
    prefixes: &'a Prefixes,
    children: &'a BTreeMap<&'a str, Vec<&'a str>>,
    seen: BTreeSet<&'a str>,
    budget: usize,
}

impl<'a> Walk<'a> {
    /// `{iri, curie, label?, children}`; `path` holds the ancestors, so a cycle stops.
    fn node(&mut self, iri: &'a str, path: &mut Vec<&'a str>) -> Option<Value> {
        if self.budget == 0 {
            return None;
        }
        self.budget -= 1;
        self.seen.insert(iri);
        path.push(iri);
        let mut kids = vec![];
        for &c in self.children.get(iri).into_iter().flatten() {
            if !path.contains(&c) {
                kids.extend(self.node(c, path));
            }
        }
        path.pop();
        let mut n = json!({"iri": iri, "curie": self.prefixes.compact(iri)});
        if let Some((_, label)) = self.skos.labels.get(iri) {
            n["label"] = json!(label);
        }
        n["children"] = json!(kids);
        Some(n)
    }
}

/// `{types, skos, sources, truncated}`: see the module documentation.
pub(crate) fn type_hierarchy(b: &AixfBundle, files: &[(String, Option<String>)]) -> Value {
    let mut prefixes = Prefixes::default();
    let registry = text_of(files, REGISTRY_PATH)
        .map(|t| read_registry(t, &mut prefixes))
        .unwrap_or_default();
    let vocabulary = read_type_vocabulary(b, files);

    let mut skos = Skos::default();
    let mut sources = vec![];
    let mut turtle: Vec<&(String, Option<String>)> = files
        .iter()
        .filter(|(p, _)| p.ends_with(".ttl") && TURTLE_DIRS.iter().any(|d| p.starts_with(d)))
        .collect();
    turtle.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, text) in turtle {
        let read = match text {
            Some(t) => skos.read(t, &mut prefixes),
            None => Err("not UTF-8".to_string()),
        };
        sources.push(match read {
            Ok(n) => json!({"path": path, "triples": n}),
            Err(e) => json!({"path": path, "error": e}),
        });
    }

    let mut by_type: BTreeMap<String, Vec<&akb_okf::Concept>> = BTreeMap::new();
    for c in &b.okf.concepts {
        by_type.entry(c.type_name()).or_default().push(c);
    }
    let types: Vec<Value> = by_type
        .iter()
        .map(|(t, concepts)| {
            let mut v = json!({"type": t, "count": concepts.len()});
            let mapped = lookup(&registry, t)
                .map(|c| (c, "ontology-registry"))
                .or_else(|| lookup(&vocabulary, t).map(|c| (c, "type-vocabulary")));
            if let Some((class, source)) = mapped {
                v["class"] = json!(class);
                v["classIri"] = json!(prefixes.expand(class));
                v["classSource"] = json!(source);
            }
            let overrides: Vec<Value> = concepts
                .iter()
                .filter_map(|c| {
                    let class = c.frontmatter.str(CLASS_OVERRIDE_KEY)?;
                    Some(json!({
                        "id": identity(c),
                        "classIri": prefixes.expand(&class),
                        "class": class,
                    }))
                })
                .collect();
            v["overrides"] = json!(overrides);
            v
        })
        .collect();

    let (trees, truncated) = skos.forest(&prefixes);
    json!({"types": types, "skos": trees, "sources": sources, "truncated": truncated})
}

#[wasm_bindgen(js_class = Bundle)]
impl WasmBundle {
    /// Concept types with counts and mapped classes, and the SKOS `broader` forest of the
    /// bundle's Turtle files: `{types: [{type, count, class?, classIri?, classSource?,
    /// overrides: [{id, class, classIri}]}], skos: [{iri, curie, label?, children}],
    /// sources: [{path, triples} | {path, error}], truncated}`.
    #[wasm_bindgen(js_name = typeHierarchy)]
    pub fn type_hierarchy(&self) -> Result<JsValue, JsError> {
        to_js(&type_hierarchy(&aixf_of(self), &self.files))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(extra: &[(&str, &str)]) -> Vec<(String, Option<String>)> {
        let base = [
            ("index.md", "---\nokf_version: \"0.3\"\n---\n"),
            (
                "manifest.ai-xf.yaml",
                "ai-xf: \"0.6\"\nnamespace: t\nvocabularies:\n  types: vocab/types.json\n",
            ),
            (
                "vocab/types.json",
                r#"{"values": [{"name": "Term", "class": "skos:Concept"}, {"name": "Table", "class": "ex:Table"}]}"#,
            ),
            (
                ".okf/ontology.yaml",
                "ontologies:\n  - prefix: ex\n    iri: \"https://example.org/ns#\"\ntype_map:\n  table: ex:DataTable\n",
            ),
            ("a.md", "---\ntype: Table\n---\n"),
            (
                "b.md",
                "---\ntype: Table\nid: bee\nx-okf-class: ex:View\n---\n",
            ),
            ("c.md", "---\ntype: Term\n---\n"),
            ("d.md", "---\ntype: Other\n---\n"),
        ];
        base.iter()
            .chain(extra)
            .map(|(p, t)| (p.to_string(), Some(t.to_string())))
            .collect()
    }

    fn hierarchy(files: &[(String, Option<String>)]) -> Value {
        let inputs = files
            .iter()
            .map(|(p, t)| akb_okf::InputFile::text(p.clone(), t.clone().unwrap()));
        type_hierarchy(&AixfBundle::from_files("b", inputs), files)
    }

    #[test]
    fn types_carry_counts_mapped_classes_and_overrides() {
        let h = hierarchy(&files(&[]));
        assert_eq!(
            h["types"],
            json!([
                {"type": "Other", "count": 1, "overrides": []},
                {"type": "Table", "count": 2, "class": "ex:DataTable",
                 "classIri": "https://example.org/ns#DataTable", "classSource": "ontology-registry",
                 "overrides": [{"id": "bee", "class": "ex:View", "classIri": "https://example.org/ns#View"}]},
                {"type": "Term", "count": 1, "class": "skos:Concept", "classIri": null,
                 "classSource": "type-vocabulary", "overrides": []},
            ])
        );
        assert_eq!(h["skos"], json!([]));
        assert_eq!(h["truncated"], false);
    }

    #[test]
    fn skos_forest_comes_from_the_bundle_turtle_files() {
        let ttl = r#"@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix t: <https://example.org/tax/> .
t:animal skos:prefLabel "Animal"@en , "Tier"@de ; skos:narrower t:bird .
t:dog skos:broader t:mammal ; rdfs:label "Dog" .
t:mammal skos:broader t:animal .
t:loop1 skos:broader t:loop2 . t:loop2 skos:broader t:loop1 .
"#;
        let h = hierarchy(&files(&[
            ("ontology/tax.skos.ttl", ttl),
            (".okf/ontologies/bad.ttl", "this is not turtle"),
            ("other/ignored.ttl", "t:x skos:broader t:y ."),
        ]));
        let sources = &h["sources"];
        assert_eq!(sources[0]["path"], ".okf/ontologies/bad.ttl");
        assert!(sources[0]["error"].is_string());
        assert_eq!(
            sources[1],
            json!({"path": "ontology/tax.skos.ttl", "triples": 8})
        );
        assert_eq!(sources.as_array().unwrap().len(), 2);
        let animal = &h["skos"][0];
        assert_eq!(animal["curie"], "t:animal");
        assert_eq!(animal["label"], "Animal");
        let kids: Vec<&str> = animal["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["curie"].as_str().unwrap())
            .collect();
        assert_eq!(kids, ["t:bird", "t:mammal"]);
        assert_eq!(animal["children"][1]["children"][0]["label"], "Dog");
        // A cycle with no root still shows, once around.
        let lp = &h["skos"][1];
        assert_eq!(lp["curie"], "t:loop1");
        assert_eq!(lp["children"][0]["curie"], "t:loop2");
        assert_eq!(lp["children"][0]["children"], json!([]));
        assert_eq!(h["skos"].as_array().unwrap().len(), 2);
    }
}
