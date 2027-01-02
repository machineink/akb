// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Extension tools (AI-XF, LinkML, SPARQL/SHACL, ontology, memory).

use akb_okf::envelope::OkfError;
use akb_okf::{Bundle, validate};

use crate::tools::Entry;

pub(crate) fn tools() -> Vec<Entry> {
    let mut v = vec![];
    v.extend(crate::memory_tools::tools());
    v.extend(linkml_tools());
    v.extend(aixf_tools());
    v.extend(rdf_tools());
    v
}

/// Merge AI-XF findings into an OKF report.
pub fn aixf_checks(
    b: &Bundle,
    opts: validate::Options,
    r: &mut validate::Report,
) -> Result<(), OkfError> {
    r.extend(akb_aixf::validate::validate(&aixf_bundle(b), opts));
    Ok(())
}

fn aixf_bundle(b: &Bundle) -> akb_aixf::identity::AixfBundle {
    let manifest =
        std::fs::read_to_string(std::path::Path::new(&b.root).join(akb_aixf::MANIFEST_FILE)).ok();
    let mut ab = akb_aixf::identity::AixfBundle::new(b.clone(), manifest.as_deref());
    ab.read_local_rels(&b.root);
    ab
}

fn aixf_tools() -> Vec<Entry> {
    use crate::tools::{ToolSpec, bundle_prop, flag, obj, req, s};
    use serde_json::json;
    vec![
        Entry {
            spec: ToolSpec {
                name: "aixf_level",
                title: "AI-XF conformance level",
                description: "AI-XF conformance level (0 OKF-compatible, 1 Core, 2 Full, 3 Federated) and what blocks the next level.",
                input_schema: obj(json!({"bundle": bundle_prop()}), &[]),
                read_only: true,
            },
            handler: |tb, a| {
                let ab = aixf_bundle(&tb.load(a)?);
                Ok(
                    json!({"namespace": ab.namespace, "report": akb_aixf::conformance::conformance_level(&ab)}),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "aixf_links",
                title: "Typed relationships",
                description: "AI-XF typed edges (declared, synthesized inverses, untyped body links) with rel, state for contradictions and edge trust tier. Filter by concept id to get its neighbourhood.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "id": {"type": "string"}, "rel": {"type": "string"}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let ab = aixf_bundle(&tb.load(a)?);
                let g = akb_aixf::links::typed_graph(&ab);
                let id = s(a, "id").map(|r| {
                    ab.concept_by_ref(&r)
                        .map(|h| akb_aixf::identity::identity(h.concept))
                        .unwrap_or(r)
                });
                let rel = s(a, "rel");
                let edges: Vec<_> = g
                    .edges
                    .iter()
                    .filter(|e| id.as_ref().is_none_or(|i| e.from == *i || matches!(&e.to, akb_aixf::links::EdgeEnd::Local { id: t } if t == i)))
                    .filter(|e| rel.as_ref().is_none_or(|r| serde_json::to_value(&e.rel).ok().and_then(|v| v.as_str().map(|x| x == r)).unwrap_or(false)))
                    .collect();
                Ok(json!({"edges": edges, "count": edges.len()}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "aixf_contradictions",
                title: "Contradictions",
                description: "Contradictions with their effective state (open/resolved), who resolved them and the outcome.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "open": {"type": "boolean"}, "human_only": {"type": "boolean", "description": "treat machine-only resolutions as open"}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let ab = aixf_bundle(&tb.load(a)?);
                let mut list = akb_aixf::contradictions::contradictions(
                    &ab,
                    akb_aixf::contradictions::ContradictionOptions {
                        machine_resolution_is_open: flag(a, "human_only"),
                    },
                );
                if flag(a, "open") {
                    list.retain(|c| {
                        serde_json::to_value(c.state)
                            .ok()
                            .and_then(|v| v.as_str().map(|s| s == "open"))
                            .unwrap_or(false)
                    });
                }
                Ok(json!({"contradictions": list, "count": list.len()}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "aixf_resolve",
                title: "Resolve across a federation",
                description: "Explain how a reference (id, namespace/id, ai-xf://namespace/id or path) resolves across a federation (federation.ai-xf.yaml or a directory of bundles), following AI-XF §9.2 exactly.",
                input_schema: obj(
                    json!({"federation": {"type": "string"}, "from": {"type": "string", "description": "namespace containing the reference"}, "reference": {"type": "string"}}),
                    &["federation", "from", "reference"],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let f = req(a, "federation")?;
                let p = tb.check_path(std::path::Path::new(&f))?;
                let p = p.as_path();
                let fed = if p.is_dir() {
                    akb_aixf::federation::Federation::discover(p)
                } else {
                    akb_aixf::federation::Federation::load(p)
                }
                .map_err(|e| OkfError::io(e.to_string()))?;
                let (from, r) = (req(a, "from")?, req(a, "reference")?);
                Ok(
                    json!({"resolution": fed.resolve(&from, "", &r), "explain": fed.explain(&from, "", &r)}),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "aixf_stats",
                title: "Curation health",
                description: "Curation health: ids, typed links per rel, contradictions, tombstones, trust and confidence distributions, staleness, log Update:Creation ratio.",
                input_schema: obj(json!({"bundle": bundle_prop()}), &[]),
                read_only: true,
            },
            handler: |tb, a| {
                Ok(json!(akb_aixf::stats::stats(
                    &aixf_bundle(&tb.load(a)?),
                    tb.now()
                )))
            },
        },
    ]
}

fn view_checked(
    tb: &crate::tools::Toolbox,
    spec: &str,
) -> Result<akb_linkml::SchemaView, OkfError> {
    if !matches!(spec, "okf" | "aixf" | "ai-xf") {
        tb.check_path(std::path::Path::new(spec))?;
    }
    view(spec)
}

fn view(spec: &str) -> Result<akb_linkml::SchemaView, OkfError> {
    let text = match spec {
        "okf" | "aixf" | "ai-xf" => spec.to_string(),
        p => {
            std::fs::read_to_string(p).map_err(|e| OkfError::io(format!("read schema {p}: {e}")))?
        }
    };
    akb_linkml::view_for(&text).map_err(|e| OkfError::validation(e.to_string()))
}

fn linkml_tools() -> Vec<Entry> {
    use crate::tools::{ToolSpec, bundle_prop, obj, s};
    use serde_json::json;
    vec![
        Entry {
            spec: ToolSpec {
                name: "linkml_validate",
                title: "LinkML validation",
                description: "Validate every concept's frontmatter against a LinkML schema: `okf` (OKF v0.3), `aixf` (AI-XF v0.6.2) or a schema file path. Defaults to aixf when the bundle has an AI-XF manifest.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "schema": {"type": "string"}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let spec = s(a, "schema").unwrap_or_else(|| {
                    if std::path::Path::new(&b.root)
                        .join("manifest.ai-xf.yaml")
                        .is_file()
                    {
                        "aixf".into()
                    } else {
                        "okf".into()
                    }
                });
                let mut view = view_checked(tb, &spec)?;
                view.add_declared_rels(aixf_bundle(&b).declared_rels);
                let mut r = akb_linkml::validate_bundle(&view, &b, b.spec_version());
                r.sort();
                Ok(
                    json!({"schema": spec, "valid": r.is_valid(), "errors": r.errors, "warnings": r.warnings, "findings": r.findings}),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "linkml_schema",
                title: "LinkML schema",
                description: "The OKF or AI-XF LinkML schema as YAML, JSON Schema, SHACL (Turtle), OWL (Turtle) or Markdown documentation.",
                input_schema: obj(
                    json!({"schema": {"type": "string", "enum": ["okf", "aixf"], "default": "okf"}, "format": {"type": "string", "enum": ["yaml", "json-schema", "shacl", "owl", "markdown"], "default": "markdown"}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |_tb, a| {
                let spec = s(a, "schema").unwrap_or_else(|| "okf".into());
                let v = view(&spec)?;
                Ok(match s(a, "format").as_deref().unwrap_or("markdown") {
                    "yaml" => {
                        json!({"text": if spec == "okf" { akb_linkml::okf_schema_source() } else { akb_linkml::aixf_schema_source() }})
                    }
                    "json-schema" => akb_linkml::to_json_schema(&v, None),
                    "shacl" => json!({"text": akb_linkml::to_shacl_turtle(&v)}),
                    "owl" => json!({"text": akb_linkml::to_owl_turtle(&v)}),
                    _ => json!({"text": akb_linkml::to_markdown(&v)}),
                })
            },
        },
    ]
}

fn projection(
    tb: &crate::tools::Toolbox,
    b: &Bundle,
    now: akb_okf::Instant,
    body: bool,
    schema: Option<&str>,
) -> Result<akb_rdf::project::Projection, OkfError> {
    use akb_rdf::project::{CustomSchema, SchemaChoice};
    let mut o = akb_rdf::project::ProjectOptions::at(now);
    match schema {
        None => {}
        Some("okf") => o.schema = SchemaChoice::Okf,
        Some("aixf" | "ai-xf") => o.schema = SchemaChoice::Aixf,
        Some(path) => o.custom_schema = Some(CustomSchema::new(view_checked(tb, path)?)),
    }
    o.include_body = body;
    let mut p =
        akb_rdf::project::project_bundle(b, &o).map_err(|e| OkfError::validation(e.to_string()))?;
    if let Ok(mgr) = akb_ontology::OntologyManager::open(&b.root) {
        akb_ontology::enrich_projection(&mgr, b, &mut p);
    }
    Ok(p)
}

fn onto(b: &Bundle) -> Result<akb_ontology::OntologyManager, OkfError> {
    akb_ontology::OntologyManager::open(&b.root).map_err(|e| OkfError::validation(e.to_string()))
}

fn rdf_tools() -> Vec<Entry> {
    use crate::tools::{ToolSpec, bundle_prop, flag, num, obj, req, s};
    use serde_json::json;
    vec![
        Entry {
            spec: ToolSpec {
                name: "sparql_query",
                title: "SPARQL query",
                description: "Run SPARQL 1.1 over the bundle's RDF projection (concepts typed okf:Concept/okf:AttestedComputation and mapped ontology classes; dcterms:title, okf:tags, okf:trustTier, okf:effectiveStatus, okf:stale, okf:linksTo and sub-properties, aixfrel:<rel> typed links, okf:body). Prefixes okf, aixf, aixfrel, dcterms, skos, rdf, rdfs, xsd, prov and registered ontology prefixes are predeclared. Returns SPARQL JSON results.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "query": {"type": "string"}, "engine": {"type": "string", "enum": ["oxigraph", "grafeo"], "default": "oxigraph"}, "with_ontologies": {"type": "boolean"}, "schema": {"type": "string", "description": "LinkML schema that maps frontmatter keys to properties: okf, aixf or a schema file path. Defaults to aixf when the bundle has an AI-XF manifest."}}),
                    &["query"],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let p = projection(tb, &b, tb.now(), true, s(a, "schema").as_deref())?;
                let mut q = req(a, "query")?;
                let mgr = onto(&b).ok();
                if let Some(m) = &mgr {
                    for o in m.list() {
                        if !q
                            .to_lowercase()
                            .contains(&format!("prefix {}:", o.prefix.to_lowercase()))
                            && q.contains(&format!("{}:", o.prefix))
                        {
                            q = format!("PREFIX {}: <{}>\n{q}", o.prefix, o.iri);
                        }
                    }
                }
                let extra = match (flag(a, "with_ontologies"), &mgr) {
                    (true, Some(m)) => akb_ontology::ontology_triples(m)
                        .map_err(|e| OkfError::validation(e.to_string()))?,
                    _ => vec![],
                };
                let engine = if s(a, "engine").as_deref() == Some("grafeo") {
                    akb_rdf::sparql::Engine::Grafeo
                } else {
                    akb_rdf::sparql::Engine::Oxigraph
                };
                let out = akb_rdf::sparql::query(engine, &p, &extra, &q)
                    .map_err(|e| OkfError::usage(format!("SPARQL: {e}")))?;
                serde_json::to_value(out).map_err(|e| OkfError::internal(e.to_string()))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "shacl_validate",
                title: "SHACL validation",
                description: "Validate the bundle's RDF projection with SHACL Core (Grafeo). Default shapes are generated from the LinkML schema; pass shapes (Turtle text) to use your own. Results map back to concept ids.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "shapes": {"type": "string", "description": "SHACL shapes in Turtle"}, "schema": {"type": "string", "description": "LinkML schema that maps frontmatter keys to properties: okf, aixf or a schema file path. Defaults to aixf when the bundle has an AI-XF manifest."}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let p = projection(tb, &b, tb.now(), false, s(a, "schema").as_deref())?;
                let shapes = match s(a, "shapes") {
                    Some(t) => t,
                    None => akb_rdf::shacl::shapes_with_rels(&p, aixf_bundle(&b).declared_rels)
                        .map_err(|e| OkfError::internal(e.to_string()))?,
                };
                let r = akb_rdf::shacl::validate(&p, &shapes)
                    .map_err(|e| OkfError::validation(e.to_string()))?;
                serde_json::to_value(r).map_err(|e| OkfError::internal(e.to_string()))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "rdf_export",
                title: "RDF export",
                description: "The bundle's RDF projection as Turtle.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "body": {"type": "boolean", "default": false}, "schema": {"type": "string", "description": "LinkML schema that maps frontmatter keys to properties: okf, aixf or a schema file path. Defaults to aixf when the bundle has an AI-XF manifest."}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let p = projection(tb, &b, tb.now(), flag(a, "body"), s(a, "schema").as_deref())?;
                Ok(
                    json!({"turtle": akb_rdf::project::to_turtle(&p).map_err(|e| OkfError::internal(e.to_string()))?, "triples": p.triples.len()}),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "ontology_terms",
                title: "Ontology terms",
                description: "Search classes and properties of registered and built-in ontologies (`akb ontology builtins` lists the built-ins) by label, local name or comment.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "search": {"type": "string"}, "prefix": {"type": "string"}, "classes": {"type": "boolean"}, "limit": {"type": "integer", "default": 25}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let m = onto(&tb.load(a)?)?;
                let t = m
                    .terms(
                        s(a, "prefix").as_deref(),
                        s(a, "search").as_deref(),
                        flag(a, "classes"),
                        num(a, "limit", 25),
                    )
                    .map_err(|e| OkfError::validation(e.to_string()))?;
                Ok(json!({"registered": m.list(), "terms": t}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "ontology_check",
                title: "Ontology coverage",
                description: "Which concept types are mapped to ontology classes, unmapped, or mapped to unknown/deprecated classes, plus suggestions for unmapped types.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "suggest": {"type": "boolean", "default": true}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let m = onto(&b)?;
                let rep = m.check(&b);
                let sugg = if a
                    .get("suggest")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true)
                {
                    json!(m.suggest(&b, None, 3))
                } else {
                    json!(null)
                };
                Ok(json!({"coverage": rep, "suggestions": sugg}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "ontology_map",
                title: "Map type to class",
                description: "Map an OKF concept type to an ontology class (CURIE or IRI), importing a built-in ontology first when its prefix is not registered (e.g. schema, prov, oslc_cm, cwe, stix, org; `akb ontology builtins` lists them). Stored in .okf/ontology.yaml.",
                input_schema: obj(
                    json!({"bundle": bundle_prop(), "type": {"type": "string"}, "class": {"type": "string"}, "force": {"type": "boolean", "description": "Map even when no registered ontology defines the class, or the term is a property."}}),
                    &["type", "class"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let mut m = onto(&b)?;
                let class = req(a, "class")?;
                if let Some((prefix, _)) = class.split_once(':')
                    && !class.contains("://")
                    && !m.list().iter().any(|o| o.prefix == prefix)
                {
                    let _ = m.import(prefix, Some(prefix), None);
                }
                let r = m
                    .map(
                        &req(a, "type")?,
                        &class,
                        a.get("force")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                    )
                    .map_err(|e| OkfError::validation(e.to_string()))?;
                Ok(json!({"mapping": r}))
            },
        },
    ]
}
