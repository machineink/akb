// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Extension command implementations.

use akb_okf::envelope::{OkfError, exit};
use akb_okf::{Bundle, Instant, validate};
use serde_json::Value;

use crate::cli::CheckArgs;
use crate::ext::*;
use crate::out::CmdResult;

pub fn register_extension_rules() {
    akb_linkml::register_rules();
    akb_aixf::validate::register_rules();
    akb_rdf::shacl::register_rules();
    akb_ontology::register_rules();
}

/// Actor recorded on memory reads that open a store without `--actor` (`akb/<version>`).
const DEFAULT_ACTOR: &str = concat!("akb/", env!("CARGO_PKG_VERSION"));

fn rdf_err(e: impl std::fmt::Display) -> OkfError {
    OkfError::validation(e.to_string())
}

/// Whether a `--linkml` value names an embedded schema rather than a file.
fn is_builtin_schema(spec: &str) -> bool {
    matches!(spec, "okf" | "aixf" | "ai-xf")
}

/// Project a bundle to RDF, adding `rdf:type` for ontology-mapped types. `linkml` is the
/// schema that maps frontmatter keys to properties (default: chosen from the bundle).
pub fn projection(
    b: &Bundle,
    base: Option<String>,
    body: bool,
    now: Instant,
    linkml: Option<&str>,
) -> Result<akb_rdf::project::Projection, OkfError> {
    use akb_rdf::project::{CustomSchema, SchemaChoice};
    let mut opts = akb_rdf::project::ProjectOptions::at(now);
    match linkml {
        None => {}
        Some("okf") => opts.schema = SchemaChoice::Okf,
        Some(spec) if is_builtin_schema(spec) => opts.schema = SchemaChoice::Aixf,
        Some(path) => opts.custom_schema = Some(CustomSchema::new(linkml_view(path)?)),
    }
    opts.base = base.unwrap_or_default();
    opts.include_body = body;
    let mut p = akb_rdf::project::project_bundle(b, &opts).map_err(rdf_err)?;
    if let Ok(mgr) = akb_ontology::OntologyManager::open(&b.root) {
        akb_ontology::enrich_projection(&mgr, b, &mut p);
    }
    Ok(p)
}

/// The JSON-LD document of concept `c` (with its body), typed with the class its
/// `x-okf-class` override or type maps to in the bundle's ontology registry.
pub fn concept_jsonld(b: &Bundle, c: &akb_okf::Concept, now: Instant) -> Result<Value, OkfError> {
    let mut opts = akb_rdf::project::ProjectOptions::at(now);
    opts.include_body = true;
    let ontology_types: Vec<String> = akb_ontology::OntologyManager::open(&b.root)
        .ok()
        .and_then(|mgr| mgr.class_iri_for_concept(c))
        .into_iter()
        .collect();
    akb_rdf::jsonld::concept_jsonld(b, &c.id, &opts, &ontology_types)
        .map_err(rdf_err)?
        .ok_or_else(|| OkfError::validation(format!("concept not found: {}", c.id)))
}

fn shacl_report(
    b: &Bundle,
    shapes: Option<&str>,
    base: Option<String>,
    now: Instant,
    linkml: Option<&str>,
) -> Result<akb_rdf::shacl::ShaclReport, OkfError> {
    let p = projection(b, base, false, now, linkml)?;
    let shapes = match shapes {
        None | Some("generated") => {
            akb_rdf::shacl::shapes_with_rels(&p, aixf_bundle(b).declared_rels).map_err(rdf_err)?
        }
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| OkfError::io(format!("read shapes {path}: {e}")))?,
    };
    akb_rdf::shacl::validate(&p, &shapes).map_err(rdf_err)
}

/// AI-XF view of an already-loaded OKF bundle.
pub fn aixf_bundle(b: &Bundle) -> akb_aixf::identity::AixfBundle {
    let manifest =
        std::fs::read_to_string(std::path::Path::new(&b.root).join(akb_aixf::MANIFEST_FILE)).ok();
    let mut ab = akb_aixf::identity::AixfBundle::new(b.clone(), manifest.as_deref());
    ab.read_local_rels(&b.root);
    ab
}

fn load_aixf(path: &str) -> Result<akb_aixf::identity::AixfBundle, OkfError> {
    akb_aixf::identity::AixfBundle::load(path)
        .map_err(|e| OkfError::io(format!("load bundle {path}: {e}")))
}

/// A federation from a `federation.ai-xf.yaml` or, for a directory, the bundles found under it.
/// An unreadable file is an I/O error (exit 2); a manifest that does not parse is a validation
/// error (exit 1).
fn load_federation(path: &str) -> Result<akb_aixf::federation::Federation, OkfError> {
    use akb_aixf::{AixfError, federation::Federation};
    let p = std::path::Path::new(path);
    let fed = if p.is_dir() {
        Federation::discover(p)
    } else {
        Federation::load(p)
    };
    fed.map_err(|e| match e {
        AixfError::Manifest { .. } => OkfError::validation(e.to_string()),
        _ => OkfError::io(e.to_string()),
    })
}

/// The concept `r` names in one bundle: a concept ID (the path, with or without `.md`), an
/// AI-XF id or alias, or either qualified with the bundle's own namespace (`namespace/id`,
/// `ai-xf://namespace/id`), the form `akb prime` and the MCP tools print.
fn lookup_concept<'a>(
    ab: &'a akb_aixf::identity::AixfBundle,
    r: &str,
) -> Option<&'a akb_okf::Concept> {
    let r = r.trim();
    let r = r.strip_prefix("ai-xf://").unwrap_or(r);
    let direct = |r: &str| {
        ab.okf
            .get(r)
            .or_else(|| r.strip_suffix(".md").and_then(|p| ab.okf.get(p)))
            .or_else(|| ab.concept_by_ref(r).map(|h| h.concept))
    };
    direct(r).or_else(|| {
        let rest = r
            .strip_prefix(ab.namespace.as_deref()?)?
            .strip_prefix('/')?;
        direct(rest)
    })
}

/// The error for a reference that names no concept (exit 1).
pub fn concept_not_found(r: &str) -> OkfError {
    OkfError::validation(format!("concept not found: {r}"))
        .with_hint("list concept IDs with akb list <bundle>")
}

/// The concept ID (path without `.md`) that `r` names in `b`; see [`lookup_concept`].
pub fn concept_id(b: &Bundle, r: &str) -> Result<String, OkfError> {
    if b.get(r).is_some() {
        return Ok(r.to_string());
    }
    lookup_concept(&aixf_bundle(b), r)
        .map(|c| c.id.clone())
        .ok_or_else(|| concept_not_found(r))
}

fn find_concept<'a>(
    ab: &'a akb_aixf::identity::AixfBundle,
    r: &str,
) -> Result<&'a akb_okf::Concept, OkfError> {
    lookup_concept(ab, r).ok_or_else(|| concept_not_found(r))
}

/// Load a LinkML view from `okf`, `aixf` or a file path.
pub fn linkml_view(spec: &str) -> Result<akb_linkml::SchemaView, OkfError> {
    let text = match spec {
        "okf" | "aixf" | "ai-xf" => spec.to_string(),
        path => std::fs::read_to_string(path)
            .map_err(|e| OkfError::io(format!("read schema {path}: {e}")))?,
    };
    akb_linkml::view_for(&text)
        .map_err(|e| OkfError::validation(format!("LinkML schema {spec}: {e}")))
}

fn has_manifest(b: &Bundle) -> bool {
    std::path::Path::new(&b.root)
        .join("manifest.ai-xf.yaml")
        .is_file()
}

pub fn extra_checks(
    b: &Bundle,
    c: &CheckArgs,
    opts: validate::Options,
    r: &mut validate::Report,
) -> Result<(), OkfError> {
    let v = r.spec_version.unwrap_or_else(|| b.spec_version());
    if let Some(spec) = &c.linkml {
        let mut view = linkml_view(spec)?;
        view.add_declared_rels(aixf_bundle(b).declared_rels);
        r.extend(akb_linkml::validate_bundle(&view, b, v));
    }
    if c.aixf {
        r.extend(akb_aixf::validate::validate(&aixf_bundle(b), opts));
    }
    if let Some(shapes) = &c.shacl {
        // A schema file given to --linkml also projects the data and generates the shapes;
        // the embedded schemas keep the choice made from the bundle.
        let custom = c.linkml.as_deref().filter(|s| !is_builtin_schema(s));
        let rep = shacl_report(b, Some(shapes), None, opts.now, custom)?;
        for f in akb_rdf::shacl::to_findings(&rep) {
            r.add(v, &f.concept_id, &f.path, &f.rule, f.message, f.line);
        }
    }
    let _ = opts;
    Ok(())
}

pub fn typed_edges(b: &Bundle) -> Result<Vec<Value>, OkfError> {
    let ab = aixf_bundle(b);
    let g = akb_aixf::links::typed_graph(&ab);
    // Map AI-XF identities back to concept IDs for graph output.
    let to_cid = |ident: &str| {
        ab.concept_by_ref(ident)
            .map(|h| h.concept.id.clone())
            .unwrap_or_else(|| ident.to_string())
    };
    Ok(g.edges
        .iter()
        .map(|e| {
            let mut v = serde_json::to_value(e).unwrap_or(Value::Null);
            v["from"] = Value::String(to_cid(&e.from));
            if let akb_aixf::links::EdgeEnd::Local { id } = &e.to {
                v["to"] = Value::String(to_cid(id));
            } else if let akb_aixf::links::EdgeEnd::Remote { namespace, id } = &e.to {
                v["to"] = Value::String(format!("{namespace}/{id}"));
            }
            v["rel"] = serde_json::to_value(&e.rel).unwrap_or(Value::Null);
            v
        })
        .collect())
}

pub fn aixf(c: AixfCmd, now: Instant) -> CmdResult {
    use akb_aixf::{canonical, conformance, contradictions, stats};
    use serde_json::json;
    let out = crate::out::json;
    match c {
        AixfCmd::Level {
            bundle,
            write_manifest,
        } => {
            let ab = load_aixf(&bundle)?;
            if write_manifest {
                let level = conformance::conformance_level(&ab)
                    .level
                    .ok_or_else(|| OkfError::validation("the bundle is not even Level 0"))?;
                let m = akb_okf::fs::read_file(&ab.okf.root, akb_aixf::MANIFEST_FILE)
                    .map_err(|e| OkfError::io(e.to_string()))?;
                let m = akb_okf::edit::set_in_front(&m, "conformance", &json!(level))
                    .map_err(|e| OkfError::validation(e.to_string()))?;
                akb_okf::fs::write_file(&ab.okf.root, akb_aixf::MANIFEST_FILE, &m)
                    .map_err(|e| OkfError::io(e.to_string()))?;
            }
            let ab = load_aixf(&bundle)?;
            let report = conformance::conformance_level(&ab);
            // `report.unmet` keeps its `[level, reason]` pairs; `unmet` has the same as objects.
            let unmet: Vec<Value> = report
                .unmet
                .iter()
                .map(|(level, reason)| json!({"level": level, "reason": reason}))
                .collect();
            out(
                &json!({"command": "aixf level", "bundle": ab.okf.root, "namespace": ab.namespace, "level": report.level, "unmet": unmet, "report": report}),
            )
        }
        AixfCmd::Validate {
            bundle,
            promote,
            exit_zero,
        } => {
            register_extension_rules();
            let promoted = crate::core::check_promote(&promote, "aixf validate")?;
            let ab = load_aixf(&bundle)?;
            let opts = validate::Options::at(now);
            let mut r = validate::validate(&ab.okf, opts);
            r.extend(akb_aixf::validate::validate(&ab, opts));
            r.sort();
            crate::core::report_out(
                "aixf validate",
                &ab.okf.root,
                r,
                true,
                exit_zero,
                &promoted,
                crate::cli::ReportFormat::Json,
            )
        }
        AixfCmd::Canon {
            bundle,
            concept,
            write,
        } => {
            let ab = load_aixf(&bundle)?;
            let cpt = find_concept(&ab, &concept)?;
            let text = canonical::canonicalize(&cpt.frontmatter.raw, &cpt.body);
            let hash = canonical::content_hash(&cpt.frontmatter.raw, &cpt.body);
            let path = std::path::Path::new(&ab.okf.root).join(&cpt.path);
            let current = std::fs::read_to_string(&path).unwrap_or_default();
            let changed = current != text;
            if write && changed {
                akb_okf::fs::write_file(&ab.okf.root, &cpt.path, &text)
                    .map_err(|e| OkfError::io(e.to_string()))?;
            }
            out(
                &json!({"command": "aixf canon", "bundle": ab.okf.root, "concept_id": cpt.id, "hash": hash, "canonical": !changed, "written": write && changed, "text": text}),
            )
        }
        AixfCmd::Hash { bundle, concept } => {
            let ab = load_aixf(&bundle)?;
            let items: Vec<Value> = match concept {
                Some(r) => vec![find_concept(&ab, &r)?],
                None => ab.okf.concepts.iter().collect(),
            }
            .into_iter()
            .map(|c| json!({"concept_id": c.id, "id": akb_aixf::identity::identity(c), "hash": canonical::concept_hash(c)}))
            .collect();
            out(
                &json!({"command": "aixf hash", "bundle": ab.okf.root, "hashes": items, "count": items.len()}),
            )
        }
        AixfCmd::Resolve {
            federation,
            from,
            reference,
        } => {
            if is_http_url(&federation) {
                return resolve_remote(&federation, &from, &reference);
            }
            let fed = load_federation(&federation)?;
            let r = fed.resolve(&from, "", &reference);
            let explain = fed.explain(&from, "", &reference);
            let failed = r.error.is_some();
            out(
                &json!({"command": "aixf resolve", "order": fed.federation_order(Some(&from)), "resolution": r, "explain": explain}),
            )?;
            Ok(if failed { exit::VALIDATION } else { exit::OK })
        }
        AixfCmd::Federation { manifest } => {
            let fed = load_federation(&manifest)?;
            let mut bundles = vec![];
            for ns in fed.federation_order(None) {
                bundles.push(json!({"namespace": ns, "level": akb_aixf::conformance::conformance_level_federated(&fed, ns)}));
            }
            let errors = fed
                .issues
                .iter()
                .filter(|i| i.severity == akb_okf::rules::Severity::Error)
                .count();
            out(
                &json!({"command": "aixf federation", "manifest": manifest, "order": fed.federation_order(None), "bundles": bundles, "issues": fed.issues, "not_held": fed.not_held, "errors": errors, "valid": errors == 0}),
            )?;
            Ok(if errors > 0 {
                exit::VALIDATION
            } else {
                exit::OK
            })
        }
        AixfCmd::Contradictions {
            bundle,
            open,
            human_only,
        } => {
            let ab = load_aixf(&bundle)?;
            let mut list = contradictions::contradictions(
                &ab,
                contradictions::ContradictionOptions {
                    machine_resolution_is_open: human_only,
                },
            );
            if open {
                list.retain(|c| {
                    serde_json::to_value(c.state)
                        .ok()
                        .and_then(|v| v.as_str().map(|s| s == "open"))
                        .unwrap_or(false)
                });
            }
            out(
                &json!({"command": "aixf contradictions", "bundle": ab.okf.root, "contradictions": list, "count": list.len()}),
            )
        }
        AixfCmd::Vocab {
            bundle,
            write,
            force,
        } => aixf_vocab(&bundle, write, force),
        AixfCmd::Stats { bundle } => {
            let ab = load_aixf(&bundle)?;
            out(
                &json!({"command": "aixf stats", "bundle": ab.okf.root, "stats": stats::stats(&ab, now)}),
            )
        }
    }
}
pub fn linkml(c: LinkmlCmd) -> CmdResult {
    use serde_json::json;
    match c {
        LinkmlCmd::Schema {
            schema,
            format,
            class,
        } => {
            let view = linkml_view(&schema)?;
            match format {
                SchemaFormat::Yaml => crate::out::text(&match schema.as_str() {
                    "okf" => akb_linkml::okf_schema_source().to_string(),
                    "aixf" | "ai-xf" => akb_linkml::aixf_schema_source().to_string(),
                    p => std::fs::read_to_string(p).map_err(|e| OkfError::io(e.to_string()))?,
                }),
                SchemaFormat::JsonSchema => {
                    crate::out::json(&akb_linkml::to_json_schema(&view, class.as_deref()))
                }
                SchemaFormat::Shacl => crate::out::text(&akb_linkml::to_shacl_turtle(&view)),
                SchemaFormat::Owl => crate::out::text(&akb_linkml::to_owl_turtle(&view)),
                SchemaFormat::Markdown => crate::out::text(&akb_linkml::to_markdown(&view)),
                SchemaFormat::JsonldContext => {
                    crate::out::json(&akb_linkml::to_jsonld_context(&view))
                }
            }
        }
        LinkmlCmd::Classes { schema } => {
            let view = linkml_view(&schema)?;
            let classes: Vec<Value> = view
                .all_classes()
                .map(|cl| {
                    let slots: Vec<Value> = view.induced_slots(&cl.name).iter().map(|s| json!({"name": s.name, "range": s.range, "required": s.required, "recommended": s.recommended, "multivalued": s.multivalued})).collect();
                    json!({"name": cl.name, "description": cl.description, "is_a": cl.is_a, "abstract": cl.abstract_, "uri": view.class_uri(&cl.name), "slots": slots})
                })
                .collect();
            let enums: Vec<Value> = view
                .all_enums()
                .map(|e| json!({"name": e.name, "values": view.permissible_values(&e.name)}))
                .collect();
            crate::out::json(
                &json!({"command": "linkml classes", "schema": schema, "classes": classes, "enums": enums}),
            )
        }
        LinkmlCmd::Validate { bundle, schema } => {
            register_extension_rules();
            let b = crate::core::load(&bundle)?;
            let spec = schema.unwrap_or_else(|| {
                if has_manifest(&b) {
                    "aixf".into()
                } else {
                    "okf".into()
                }
            });
            let mut view = linkml_view(&spec)?;
            view.add_declared_rels(aixf_bundle(&b).declared_rels);
            let mut r = akb_linkml::validate_bundle(&view, &b, b.spec_version());
            r.sort();
            let code = if r.is_valid() { 0 } else { 1 };
            crate::out::json(
                &json!({"command": "linkml validate", "bundle": b.root, "schema": spec, "valid": r.is_valid(), "errors": r.errors, "warnings": r.warnings, "findings": r.findings}),
            )?;
            Ok(code)
        }
    }
}
pub fn rdf(c: RdfCmd, now: Instant) -> CmdResult {
    match c {
        RdfCmd::Export {
            bundle,
            format,
            base,
            linkml,
        } => {
            let b = crate::core::load(&bundle)?;
            let p = projection(&b, base, true, now, linkml.as_deref())?;
            match format {
                RdfFormat::Turtle => {
                    crate::out::text(&akb_rdf::project::to_turtle(&p).map_err(rdf_err)?)
                }
                RdfFormat::Ntriples => crate::out::text(&akb_rdf::project::to_ntriples(&p)),
                RdfFormat::Jsonld => crate::out::json(&akb_rdf::jsonld::to_jsonld(&p)),
            }
        }
    }
}

pub fn sparql(a: SparqlArgs, now: Instant) -> CmdResult {
    let query = match a.query.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| OkfError::io(format!("read query {path}: {e}")))?,
        None => a.query.clone(),
    };
    let b = crate::core::load(&a.bundle)?;
    let p = projection(&b, a.base, true, now, a.linkml.as_deref())?;
    // Declare prefixes of registered ontologies that the query uses but does not declare.
    let mut query = query;
    if let Ok(mgr) = akb_ontology::OntologyManager::open(&b.root) {
        let lower = query.to_lowercase();
        for o in mgr.list() {
            let decl = format!("prefix {}:", o.prefix.to_lowercase());
            if !lower.contains(&decl) && query.contains(&format!("{}:", o.prefix)) {
                query = format!("PREFIX {}: <{}>\n{query}", o.prefix, o.iri);
            }
        }
    }
    let extra = if a.with_ontologies {
        let mgr = akb_ontology::OntologyManager::open(&b.root).map_err(rdf_err)?;
        akb_ontology::ontology_triples(&mgr).map_err(rdf_err)?
    } else {
        vec![]
    };
    let engine = match a.engine {
        Engine::Oxigraph => akb_rdf::sparql::Engine::Oxigraph,
        Engine::Grafeo => akb_rdf::sparql::Engine::Grafeo,
    };
    let out = akb_rdf::sparql::query(engine, &p, &extra, &query)
        .map_err(|e| OkfError::usage(format!("SPARQL: {e}")))?;
    crate::out::json(&out)
}

pub fn shacl(a: ShaclArgs, now: Instant) -> CmdResult {
    let b = crate::core::load(&a.bundle)?;
    let rep = shacl_report(&b, a.shapes.as_deref(), a.base, now, a.linkml.as_deref())?;
    let failed = rep.violations > 0;
    crate::out::json(&serde_json::json!({"command": "shacl", "bundle": b.root, "report": rep}))?;
    Ok(if failed && !a.exit_zero { 1 } else { 0 })
}

pub fn ontology(c: OntologyCmd, now: Instant) -> CmdResult {
    use akb_ontology::OntologyManager;
    use serde_json::json;
    let out = crate::out::json;
    let open = |b: &str| OntologyManager::open(b).map_err(rdf_err);
    match c {
        OntologyCmd::List { bundle } => out(
            &json!({"command": "ontology list", "bundle": bundle, "ontologies": open(&bundle)?.list(), "type_map": open(&bundle)?.config().type_map}),
        ),
        OntologyCmd::Builtins => out(
            &json!({"command": "ontology builtins", "builtins": &akb_ontology::BUILTINS[..], "count": akb_ontology::BUILTINS.len()}),
        ),
        OntologyCmd::Import {
            bundle,
            source,
            prefix,
            iri,
        } => {
            let mut m = open(&bundle)?;
            let s = m
                .import_at(&source, prefix.as_deref(), iri.as_deref(), now)
                .map_err(rdf_err)?;
            out(&json!({"command": "ontology import", "bundle": bundle, "ontology": s}))
        }
        OntologyCmd::Remove { bundle, prefix } => {
            let mut m = open(&bundle)?;
            out(
                &json!({"command": "ontology remove", "bundle": bundle, "result": m.remove(&prefix).map_err(rdf_err)?}),
            )
        }
        OntologyCmd::Show { bundle, prefix } => out(
            &json!({"command": "ontology show", "bundle": bundle, "ontology": open(&bundle)?.show(&prefix).map_err(rdf_err)?}),
        ),
        OntologyCmd::Terms {
            bundle,
            prefix,
            search,
            classes,
            limit,
        } => {
            let t = open(&bundle)?
                .terms(prefix.as_deref(), search.as_deref(), classes, limit)
                .map_err(rdf_err)?;
            out(
                &json!({"command": "ontology terms", "bundle": bundle, "terms": t, "count": t.len()}),
            )
        }
        OntologyCmd::Map {
            bundle,
            type_name,
            class,
            force,
        } => {
            let mut m = open(&bundle)?;
            let mapping = m.map(&type_name, &class, force).map_err(|e| {
                let hint = match &e {
                    akb_ontology::OntologyError::UnknownPrefix(_) => Some(format!(
                        "register the ontology first, e.g. akb ontology import {bundle} schema (built-ins: {})",
                        akb_ontology::builtin::builtin_names()
                    )),
                    _ => None,
                };
                let err = rdf_err(e);
                match hint {
                    Some(h) => err.with_hint(h),
                    None => err,
                }
            })?;
            out(&json!({"command": "ontology map", "bundle": bundle, "mapping": mapping}))
        }
        OntologyCmd::Unmap { bundle, type_name } => {
            let mut m = open(&bundle)?;
            out(
                &json!({"command": "ontology unmap", "bundle": bundle, "type": type_name, "removed": m.unmap(&type_name).map_err(rdf_err)?}),
            )
        }
        OntologyCmd::Suggest {
            bundle,
            type_name,
            limit,
        } => {
            let b = crate::core::load(&bundle)?;
            out(
                &json!({"command": "ontology suggest", "bundle": bundle, "suggestions": open(&bundle)?.suggest(&b, type_name.as_deref(), limit)}),
            )
        }
        OntologyCmd::Check { bundle } => {
            register_extension_rules();
            let b = crate::core::load(&bundle)?;
            let rep = open(&bundle)?.check(&b);
            out(
                &json!({"command": "ontology check", "bundle": bundle, "coverage": rep, "findings": rep.findings()}),
            )
        }
        OntologyCmd::Export { bundle, format } => {
            let b = crate::core::load(&bundle)?;
            let m = open(&bundle)?;
            crate::out::text(
                &match format {
                    OntologyExport::Skos => m.export_skos(&b),
                    OntologyExport::Owl => m.export_owl(&b),
                }
                .map_err(rdf_err)?,
            )
        }
        OntologyCmd::Diff { old, new } => {
            let read = |p: &str| {
                std::fs::read_to_string(p).map_err(|e| OkfError::io(format!("read {p}: {e}")))
            };
            let (o, n) = (read(&old)?, read(&new)?);
            let fmt = akb_ontology::OntologyFormat::detect(std::path::Path::new(&new), &n);
            out(
                &json!({"command": "ontology diff", "diff": akb_ontology::diff(&o, &n, fmt).map_err(rdf_err)?}),
            )
        }
    }
}
fn read_content(c: String) -> Result<String, OkfError> {
    if c == "-" {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)
            .map_err(|e| OkfError::io(e.to_string()))?;
        Ok(s)
    } else {
        Ok(c)
    }
}

/// `@`, `@<scope>`: the scoped layers (and the layer a write goes to); anything else is a path.
fn at_scope(bundle: &str) -> Result<Option<Option<akb_memory::federation::Scope>>, OkfError> {
    use akb_memory::federation::Scope;
    let Some(rest) = bundle.strip_prefix('@') else {
        return Ok(None);
    };
    if rest.is_empty() {
        return Ok(Some(None));
    }
    Scope::parse(rest).map(|s| Some(Some(s))).ok_or_else(|| {
        OkfError::usage(format!(
            "unknown scope @{rest}: use @session, @agent, @user or @global"
        ))
    })
}

/// The scoped layers for the CLI. People run the CLI, so it may write the global layer.
pub fn memory_layers(
    sa: &ScopeArgs,
    actor: &str,
) -> Result<akb_memory::federation::MemoryFederation, OkfError> {
    let cfg = scope_config(sa)?;
    let cwd = std::env::current_dir().map_err(|e| OkfError::io(e.to_string()))?;
    let mut f = akb_memory::federation::MemoryFederation::open(cfg, actor, &cwd)?;
    f.allow_global_writes = true;
    Ok(f)
}

/// Resolve `memory.yaml` + environment, then the flags.
pub fn scope_config(sa: &ScopeArgs) -> Result<akb_memory::federation::MemoryConfig, OkfError> {
    use akb_memory::federation::MemoryConfig;
    let cwd = std::env::current_dir().map_err(|e| OkfError::io(e.to_string()))?;
    let mut hook_session = None;
    let mut cwd = cwd;
    if sa.hook_stdin {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
            .map_err(|e| OkfError::io(e.to_string()))?;
        let v: Value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| {
                    OkfError::usage(format!(
                        "--hook-stdin: expected the hook's JSON object on stdin, got {:?}",
                        text.chars().take(80).collect::<String>()
                    ))
                })?
        };
        hook_session = v["session_id"]
            .as_str()
            .or(v["sessionId"].as_str())
            .map(str::to_string);
        if let Some(d) = v["cwd"]
            .as_str()
            .filter(|d| std::path::Path::new(d).is_dir())
        {
            cwd = std::path::PathBuf::from(d);
            let _ = std::env::set_current_dir(&cwd);
        }
    }
    let mut cfg =
        MemoryConfig::resolve(sa.memory_config.as_deref().map(std::path::Path::new), &cwd)?;
    for w in std::mem::take(&mut cfg.warnings) {
        eprintln!("akb: warning: {w}");
    }
    cfg.merge(MemoryConfig {
        agent: sa.agent.clone(),
        session: sa.session.clone().or(hook_session),
        parent_session: sa.parent_session.clone(),
        ..Default::default()
    });
    Ok(cfg)
}

/// `--if-match`, refusing a blank etag: it would silently turn the check off.
fn non_blank(if_match: Option<String>) -> Result<Option<String>, OkfError> {
    match if_match {
        Some(e) if e.trim().is_empty() => Err(OkfError::usage(
            "--if-match is empty; pass the etag from `akb memory get`, or leave it out",
        )),
        e => Ok(e),
    }
}

fn parse_scopes(v: &[String]) -> Result<Option<Vec<akb_memory::federation::Scope>>, OkfError> {
    if v.is_empty() {
        return Ok(None);
    }
    v.iter()
        .map(|x| {
            akb_memory::federation::Scope::parse(x)
                .ok_or_else(|| OkfError::usage(format!("unknown scope {x:?}")))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

pub fn memory(args: MemoryArgs, now: Instant) -> CmdResult {
    use akb_memory::{LinkSpec, MemoryStore, Remember, Update, harness};
    use serde_json::json;
    let out = crate::out::json;
    let sa = args.scope;
    let open = |b: &str, actor: &str| MemoryStore::open(b, actor);
    let fed = |actor: &str, if_match: Option<String>| {
        memory_layers(&sa, actor).map(|f| f.with_if_match(if_match))
    };
    match args.cmd {
        MemoryCmd::Init { bundle, namespace } => {
            let written =
                MemoryStore::init(std::path::Path::new(&bundle), namespace.as_deref(), now)?;
            out(&json!({"command": "memory init", "bundle": bundle, "written": written}))
        }
        MemoryCmd::Remember {
            bundle,
            title,
            content,
            type_name,
            tags,
            description,
            sources,
            links,
            id,
            confidence,
            stale_after,
            applies_to,
            shared,
            actor,
        } => {
            let links = links
                .iter()
                .map(|l| {
                    LinkSpec::parse(l).ok_or_else(|| {
                        OkfError::usage(format!("--link {l:?}: expected rel:target"))
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut extra = serde_json::Map::new();
            if shared {
                extra.insert(akb_memory::SHARED.into(), json!(true));
            }
            let req = Remember {
                title,
                content: read_content(content)?,
                type_name: Some(type_name),
                description,
                tags,
                sources,
                links,
                id,
                confidence,
                stale_after,
                status: None,
                applies_to,
                extra,
            };
            if let Some(scope) = at_scope(&bundle)? {
                let (rec, similar) = fed(&actor, None)?.remember(&req, scope, now)?;
                return out(
                    &json!({"command": "memory remember", "bundle": bundle, "memory": rec, "similar": similar}),
                );
            }
            let store = MemoryStore::open_or_init(&bundle, actor, None, now)?;
            let (rec, similar) = store.remember(&req, now)?;
            out(
                &json!({"command": "memory remember", "bundle": bundle, "memory": rec, "similar": similar}),
            )
        }
        MemoryCmd::Recall {
            bundle,
            query,
            limit,
            tag,
            all,
            scopes,
            applies_to,
            archived,
        } => {
            let hits = if let Some(None) = at_scope(&bundle)? {
                let at = (!applies_to.is_empty()).then_some(applies_to);
                json!(fed(DEFAULT_ACTOR, None)?.recall(
                    &query,
                    limit,
                    tag,
                    all,
                    parse_scopes(&scopes)?.as_deref(),
                    at.as_deref(),
                    archived,
                    now
                )?)
            } else if bundle.starts_with('@') {
                // `@user` etc.: one layer.
                let s = at_scope(&bundle)?.flatten().map(|s| vec![s]);
                json!(fed(DEFAULT_ACTOR, None)?.recall(
                    &query,
                    limit,
                    tag,
                    all,
                    s.as_deref(),
                    None,
                    archived,
                    now
                )?)
            } else {
                json!(open(&bundle, DEFAULT_ACTOR)?.recall(&query, limit, tag, all, now)?)
            };
            let count = hits.as_array().map_or(0, Vec::len);
            out(
                &json!({"command": "memory recall", "bundle": bundle, "query": query, "results": hits, "count": count}),
            )
        }
        MemoryCmd::Get {
            bundle,
            id,
            archived,
        } => {
            let m = if at_scope(&bundle)?.is_some() {
                json!(fed(DEFAULT_ACTOR, None)?.get_in(&id, archived)?)
            } else {
                json!(open(&bundle, DEFAULT_ACTOR)?.get(&id)?)
            };
            out(&json!({"command": "memory get", "bundle": bundle, "memory": m}))
        }
        MemoryCmd::Update {
            bundle,
            id,
            content,
            append,
            title,
            tags,
            actor,
            if_match,
        } => {
            let u = Update {
                content: content.map(read_content).transpose()?,
                append,
                title,
                tags: (!tags.is_empty()).then_some(tags),
                description: None,
            };
            let m = if at_scope(&bundle)?.is_some() {
                json!(fed(&actor, non_blank(if_match)?)?.update(&id, &u, now)?)
            } else {
                json!(
                    open(&bundle, &actor)?
                        .with_if_match(non_blank(if_match)?)
                        .update(&id, &u, now)?
                )
            };
            out(&json!({"command": "memory update", "bundle": bundle, "memory": m}))
        }
        MemoryCmd::Verify {
            bundle,
            id,
            by,
            if_match,
        } => {
            let m = if at_scope(&bundle)?.is_some() {
                json!(fed(&by, non_blank(if_match)?)?.verify(&id, &by, now)?)
            } else {
                json!(
                    open(&bundle, &by)?
                        .with_if_match(non_blank(if_match)?)
                        .verify(&id, &by, now)?
                )
            };
            out(&json!({"command": "memory verify", "bundle": bundle, "memory": m}))
        }
        MemoryCmd::Link {
            bundle,
            from,
            rel,
            to,
            note,
            actor,
            if_match,
        } => {
            let m = if at_scope(&bundle)?.is_some() {
                json!(fed(&actor, non_blank(if_match)?)?.link(
                    &from,
                    &rel,
                    &to,
                    note.as_deref(),
                    now
                )?)
            } else {
                json!(
                    open(&bundle, &actor)?
                        .with_if_match(non_blank(if_match)?)
                        .link(&from, &rel, &to, note.as_deref(), now)?
                )
            };
            out(&json!({"command": "memory link", "bundle": bundle, "memory": m}))
        }
        MemoryCmd::Contradict {
            bundle,
            a,
            b,
            note,
            actor,
            if_match,
        } => {
            let m = if at_scope(&bundle)?.is_some() {
                json!(fed(&actor, non_blank(if_match)?)?.contradict(
                    &a,
                    &b,
                    note.as_deref(),
                    now
                )?)
            } else {
                json!(
                    open(&bundle, &actor)?
                        .with_if_match(non_blank(if_match)?)
                        .contradict(&a, &b, note.as_deref(), now)?
                )
            };
            out(&json!({"command": "memory contradict", "bundle": bundle, "memory": m}))
        }
        MemoryCmd::Resolve {
            bundle,
            a,
            b,
            outcome,
            by,
            if_match,
        } => {
            let m = if at_scope(&bundle)?.is_some() {
                json!(fed(&by, non_blank(if_match)?)?.resolve(&a, &b, &outcome, &by, now)?)
            } else {
                json!(
                    open(&bundle, &by)?
                        .with_if_match(non_blank(if_match)?)
                        .resolve(&a, &b, &outcome, &by, now)?
                )
            };
            out(&json!({"command": "memory resolve", "bundle": bundle, "memory": m}))
        }
        MemoryCmd::Forget {
            bundle,
            id,
            reason,
            successor,
            merged,
            actor,
            if_match,
        } => {
            let m = if at_scope(&bundle)?.is_some() {
                json!(fed(&actor, non_blank(if_match)?)?.forget(
                    &id,
                    reason.as_deref(),
                    successor.as_deref(),
                    merged,
                    now
                )?)
            } else {
                json!(
                    open(&bundle, &actor)?
                        .with_if_match(non_blank(if_match)?)
                        .forget(&id, reason.as_deref(), successor.as_deref(), merged, now)?
                )
            };
            out(&json!({"command": "memory forget", "bundle": bundle, "memory": m}))
        }
        MemoryCmd::Context {
            bundle,
            query,
            budget,
            raw,
            scopes,
        } => {
            let md = match at_scope(&bundle)? {
                Some(one) => {
                    let s = match one {
                        Some(s) => Some(vec![s]),
                        None => parse_scopes(&scopes)?,
                    };
                    fed(DEFAULT_ACTOR, None)?.context(
                        query.as_deref(),
                        budget,
                        s.as_deref(),
                        now,
                    )?
                }
                None => open(&bundle, DEFAULT_ACTOR)?.context(query.as_deref(), budget, now)?,
            };
            if raw {
                crate::out::text(&md)
            } else {
                out(&json!({"command": "memory context", "bundle": bundle, "markdown": md}))
            }
        }
        MemoryCmd::Stats { bundle } => {
            if at_scope(&bundle)?.is_some() {
                let f = fed(DEFAULT_ACTOR, None)?;
                let mut layers = vec![];
                for l in f.layers.iter().filter(|l| l.exists()) {
                    let mut v = MemoryStore::open(&l.path, DEFAULT_ACTOR)?.stats(now)?;
                    v["scope"] = json!(l.scope);
                    layers.push(v);
                }
                return out(
                    &json!({"command": "memory stats", "bundle": bundle, "layers": layers}),
                );
            }
            let mut v = open(&bundle, DEFAULT_ACTOR)?.stats(now)?;
            v["command"] = json!("memory stats");
            v["bundle"] = json!(bundle);
            out(&v)
        }
        MemoryCmd::Promote {
            bundle,
            id,
            to,
            reason,
            actor,
            if_match,
        } => {
            if at_scope(&bundle)?.is_none() {
                return Err(OkfError::usage("promote works on the scoped layers: use @"));
            }
            let v = fed(&actor, non_blank(if_match)?)?.promote(&id, &to, reason.as_deref(), now)?;
            out(
                &json!({"command": "memory promote", "bundle": bundle, "promoted": v["promoted"], "retired": v["retired"]}),
            )
        }
        MemoryCmd::Session {
            cmd: SessionCmd::End { actor },
        } => {
            let mut v = fed(&actor, None)?.end_session(now)?;
            v["command"] = json!("memory session end");
            out(&v)
        }
        MemoryCmd::Layers => {
            let mut v = fed(DEFAULT_ACTOR, None)?.describe();
            v["command"] = json!("memory layers");
            out(&v)
        }
        MemoryCmd::Serve {
            idle_secs,
            session_grace_secs,
            keep_sessions,
            poll_ms,
        } => {
            let opts = akb_mcp::daemon::ServeOptions {
                dir: akb_mcp::remote::runtime_dir(),
                idle: std::time::Duration::from_secs(idle_secs),
                session_grace: (!keep_sessions)
                    .then(|| std::time::Duration::from_secs(session_grace_secs)),
                poll: std::time::Duration::from_millis(poll_ms.max(10)),
            };
            let rt =
                tokio::runtime::Runtime::new().map_err(|e| OkfError::internal(e.to_string()))?;
            rt.block_on(akb_mcp::daemon::serve(opts))
                .map_err(|e| OkfError::io(e.to_string()))?;
            Ok(0)
        }
        MemoryCmd::Daemon { cmd } => {
            use akb_mcp::remote::{
                ConnectError, RemoteClient, is_other_build, read_token, replace_daemon,
                runtime_dir, spawn_daemon,
            };
            let dir = runtime_dir();
            let hello = |dir: &std::path::Path| {
                let token = read_token(dir).unwrap_or_default();
                RemoteClient::connect_raw(
                    dir,
                    json!({"protocol": akb_mcp::remote::PROTOCOL, "akb_version": env!("CARGO_PKG_VERSION"), "token": token, "config": {}}),
                )
            };
            if matches!(cmd, DaemonCmd::Start) {
                let exe = std::env::current_exe().map_err(|e| OkfError::io(e.to_string()))?;
                let wait = std::time::Duration::from_secs(5);
                let start = || {
                    spawn_daemon(&exe, &dir, wait)
                        .map_err(|e| OkfError::io(format!("start daemon: {e}")))
                };
                start()?;
                // A daemon of another akb build (or an older protocol) would run that build's
                // memory tools; clients such as pi-akb-memory rely on `start` to replace it.
                let stale = match hello(&dir) {
                    Ok(c) => is_other_build(&c.info),
                    Err(ConnectError::Incompatible { protocol, .. }) => {
                        protocol < akb_mcp::remote::PROTOCOL
                    }
                    Err(_) => false,
                };
                if stale {
                    replace_daemon(&dir, wait);
                    start()?;
                }
            }
            let c = match hello(&dir) {
                Ok(c) => c,
                Err(e) => {
                    return out(
                        &json!({"command": "memory daemon", "running": false, "dir": dir.display().to_string(), "reason": e.to_string()}),
                    );
                }
            };
            let (name, method) = match cmd {
                DaemonCmd::Status | DaemonCmd::Start => ("status", "status"),
                DaemonCmd::Stop => ("stop", "shutdown"),
            };
            let mut v = c.request(method, json!({}))?;
            v["command"] = json!(format!("memory daemon {name}"));
            v["running"] = json!(true);
            v["dir"] = json!(dir.display().to_string());
            v["endpoint"] = json!(akb_mcp::remote::endpoint(&dir).display().to_string());
            out(&v)
        }
        MemoryCmd::Doctor { bundle } => {
            use akb_memory::doctor;
            let mut checks = vec![];
            let mut extra = json!({"command": "memory doctor"});
            if at_scope(&bundle)?.is_some() {
                match memory_layers(&sa, "akb-doctor") {
                    Ok(f) => {
                        checks.extend(doctor::check_federation(&f));
                        extra["layers"] = f.describe()["layers"].clone();
                    }
                    Err(e) => checks.push(doctor::Check {
                        name: "layers".into(),
                        status: doctor::Status::Error,
                        message: e.message,
                    }),
                }
            } else if !std::path::Path::new(&bundle).is_dir() {
                // A named bundle must exist; only scoped layers are created on first write.
                checks.push(doctor::Check {
                    name: format!("{bundle}: exists"),
                    status: doctor::Status::Error,
                    message: format!(
                        "{bundle} is not a directory; create it with akb memory init {bundle}"
                    ),
                });
            } else {
                checks.extend(doctor::check_bundle(
                    &bundle,
                    std::path::Path::new(&bundle),
                    true,
                ));
            }
            checks.push(daemon_check());
            let v = doctor::report(&checks, extra);
            let ok = v["ok"] == true;
            out(&v)?;
            Ok(if ok { 0 } else { 1 })
        }
        MemoryCmd::Install { bundle, harness: h } => {
            let abs = if bundle.starts_with('@') {
                bundle
            } else {
                std::fs::canonicalize(&bundle)
                    .map(|p| p.display().to_string())
                    .unwrap_or(bundle)
            };
            // From an akb checkout, point pi at the package next to the binary.
            let pi_src = std::env::var("AKB_PI_EXTENSION").ok().or_else(|| {
                std::env::current_exe().ok().and_then(|e| {
                    e.ancestors()
                        .map(|a| a.join(harness::PI_PACKAGE))
                        .find(|p| p.join("package.json").is_file())
                        .map(|p| p.display().to_string())
                })
            });
            out(&harness::install_with(&h, &abs, pi_src)
                .ok_or_else(|| OkfError::usage(format!("unknown harness {h}")))?)
        }
    }
}
/// `akb prime`: a re-orientation briefing for the working directory.
pub fn prime(a: PrimeArgs, now: Instant) -> CmdResult {
    use akb_memory::prime;
    // Resolve memory first: with --hook-stdin it reads the hook payload and moves to its cwd.
    let memory = if a.no_memory {
        None
    } else {
        memory_layers(&a.scope, "akb-prime").ok()
    };
    let cwd = std::env::current_dir().map_err(|e| OkfError::io(e.to_string()))?;
    let canonical = |b: &String| std::fs::canonicalize(b).unwrap_or_else(|_| cwd.join(b));
    let bundles = (!a.bundles.is_empty()).then(|| a.bundles.iter().map(canonical).collect());
    let b = prime::brief(
        &cwd,
        prime::PrimeOptions {
            query: a.query,
            bundles,
            bundles_optional: a.bundle_optional,
            no_knowledge: a.no_knowledge,
            exclude: a.exclude.iter().map(canonical).collect(),
            memory,
            limit: a.limit,
        },
        now,
    )?;
    for w in &b.warnings {
        eprintln!("warning: could not read bundle {w}");
    }
    if a.json {
        let mut v = serde_json::to_value(&b).map_err(|e| OkfError::internal(e.to_string()))?;
        v["command"] = serde_json::json!("prime");
        return crate::out::json(&v);
    }
    crate::out::text(&prime::render(&b, a.budget))
}

/// The daemon's state for `akb memory doctor`.
fn daemon_check() -> akb_memory::doctor::Check {
    use akb_mcp::remote::{ConnectError, PROTOCOL, RemoteClient, read_token, runtime_dir};
    use akb_memory::doctor::{Check, Status};
    let dir = runtime_dir();
    let mode = std::env::var("AKB_DAEMON").unwrap_or_else(|_| "auto".into());
    let token = read_token(&dir).unwrap_or_default();
    let hello = serde_json::json!({"protocol": PROTOCOL, "akb_version": env!("CARGO_PKG_VERSION"), "token": token, "config": {}});
    let (status, message) = match RemoteClient::connect_raw(&dir, hello) {
        Ok(c) if akb_mcp::remote::is_other_build(&c.info) => (
            Status::Warn,
            format!(
                "running daemon is akb {}; this is akb {}. `akb mcp` and `akb memory daemon start` replace it",
                c.info["akb_version"].as_str().unwrap_or("?"),
                env!("CARGO_PKG_VERSION")
            ),
        ),
        Ok(c) => (
            Status::Ok,
            format!(
                "running in {} (pid {}, akb {}); mode {mode}",
                dir.display(),
                c.info["pid"],
                c.info["akb_version"].as_str().unwrap_or("?")
            ),
        ),
        Err(ConnectError::Incompatible {
            protocol,
            akb_version,
        }) => (
            Status::Warn,
            format!(
                "running daemon speaks protocol {protocol} (akb {akb_version}); this akb speaks {PROTOCOL}. `akb mcp` replaces an older daemon and uses direct mode with a newer one"
            ),
        ),
        Err(e) if mode == "required" => (Status::Error, format!("{e}; AKB_DAEMON=required")),
        Err(_) => (
            Status::Ok,
            format!(
                "not running; mode {mode} (`akb mcp` starts it on demand unless off; correctness does not depend on it)"
            ),
        ),
    };
    Check {
        name: "daemon".into(),
        status,
        message,
    }
}

/// Proxy mode: connect to (or start) the memory daemon. `auto` falls back to direct mode,
/// `required` fails, `off` never tries.
fn connect_daemon(
    cfg: &akb_mcp::Config,
    mode: &str,
) -> Result<Option<akb_mcp::remote::RemoteClient>, OkfError> {
    use akb_mcp::remote::{
        ConnectError, PROTOCOL, RemoteClient, is_other_build, replace_daemon, runtime_dir,
        spawn_daemon,
    };
    match mode {
        "off" => return Ok(None),
        "auto" | "required" => {}
        m => {
            return Err(OkfError::usage(format!(
                "AKB_DAEMON={m}: use auto, required or off"
            )));
        }
    }
    let dir = runtime_dir();
    let wait = std::time::Duration::from_secs(5);
    let exe = std::env::current_exe().map_err(|e| OkfError::io(e.to_string()))?;
    let mut last = String::new();
    for attempt in 0..3 {
        match RemoteClient::connect(&dir, cfg) {
            // A daemon of another akb build would run that build's memory tools: replace it.
            Ok(c) if is_other_build(&c.info) => {
                let version = c.info["akb_version"].as_str().unwrap_or("?").to_string();
                drop(c);
                if attempt > 0 {
                    last = format!("a daemon of akb {version} is still running");
                    break;
                }
                replace_daemon(&dir, wait);
                last = format!("daemon of akb {version} replaced");
            }
            Ok(c) => return Ok(Some(c)),
            Err(ConnectError::Incompatible { protocol, .. })
                if protocol < PROTOCOL && attempt == 0 =>
            {
                // Older daemon: ask it to drain and exit, then start ours.
                replace_daemon(&dir, wait);
                last = format!("daemon protocol {protocol} replaced");
            }
            Err(ConnectError::Incompatible {
                protocol,
                akb_version,
            }) => {
                last = format!("daemon speaks protocol {protocol} (akb {akb_version})");
                break;
            }
            Err(e @ ConnectError::Rejected(_)) => {
                last = e.to_string();
                break;
            }
            Err(e) => {
                last = e.to_string();
                if let Err(e) = spawn_daemon(&exe, &dir, wait) {
                    last = format!("start daemon: {e}");
                    break;
                }
            }
        }
    }
    if mode == "required" {
        return Err(OkfError::io(format!("memory daemon: {last}")));
    }
    eprintln!("akb mcp: memory daemon unavailable ({last}); using direct mode");
    Ok(None)
}

/// `akb mcp`. `now` is the pinned clock (`--now` / `AKB_NOW`), if any.
pub fn mcp(a: McpArgs, now: Option<Instant>) -> CmdResult {
    // Scoped layers unless one memory bundle is named (ADR 0001: --memory keeps today's
    // single-bundle behavior).
    let scoped =
        a.memory.is_none() && (a.scoped || a.scope.memory_config.is_some() || a.bundle.is_none());
    let scopes = if scoped {
        Some(scope_config(&a.scope)?)
    } else {
        None
    };
    // `--tools ' okf_get , okf_list '`: names around the commas may carry spaces.
    let trim = |v: Vec<String>| -> Vec<String> {
        v.into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect()
    };
    let cfg = akb_mcp::Config {
        bundle: a.bundle.map(Into::into),
        memory: a.memory.map(Into::into),
        read_only: a.read_only,
        actor: a.actor,
        allow_human_actor: a.allow_human_actor,
        unrestricted: a.unrestricted,
        tools: a.tools.map(trim),
        deny_tools: trim(a.deny_tools),
        scopes,
        cwd: std::env::current_dir().ok(),
        now,
    };
    // A misspelt --tools entry would silently hide a tool, so it is an error. A --deny-tools
    // entry may name a tool of a newer akb, so it is a warning.
    let probe = akb_mcp::Toolbox::new(cfg.clone());
    let (unknown_allow, unknown_deny): (Vec<&str>, Vec<&str>) = probe
        .unknown_tools()
        .into_iter()
        .partition(|t| cfg.tools.iter().flatten().any(|a| a == t));
    if !unknown_allow.is_empty() {
        return Err(OkfError::usage(format!(
            "--tools: no such tool: {} (see `akb mcp --list-tools`)",
            unknown_allow.join(", ")
        )));
    }
    if !unknown_deny.is_empty() {
        eprintln!(
            "akb mcp: --deny-tools: no such tool: {} (ignored; see `akb mcp --list-tools`)",
            unknown_deny.join(", ")
        );
    }
    if a.print_config {
        return crate::out::json(&serde_json::to_value(&cfg).unwrap_or_default());
    }
    if let Some(tool) = &a.call {
        let args: serde_json::Map<String, Value> = serde_json::from_str(&a.args)
            .map_err(|e| OkfError::usage(format!("--args: expected a JSON object: {e}")))?;
        let tb = akb_mcp::Toolbox::new(cfg);
        return crate::out::json(&tb.call_local(tool, &args)?);
    }
    let daemon_mode = std::env::var("AKB_DAEMON")
        .ok()
        .or_else(|| cfg.scopes.as_ref().and_then(|s| s.daemon.clone()))
        .unwrap_or_else(|| "auto".into());
    // The daemon serves memory_* tools only: do not start one for a server without them.
    let remote = if a.list_tools || !probe.uses_memory_daemon() {
        None
    } else {
        connect_daemon(&cfg, &daemon_mode)?
    };
    let mut tb = akb_mcp::Toolbox::new(cfg);
    tb.remote = remote.map(std::sync::Arc::new);
    if a.list_tools {
        let tools: Vec<Value> = tb.list().iter().map(|t| serde_json::json!({"name": t.name, "title": t.title, "description": t.description, "read_only": t.read_only, "input_schema": t.input_schema})).collect();
        return crate::out::json(
            &serde_json::json!({"command": "mcp", "tools": tools, "count": tools.len()}),
        );
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| OkfError::internal(e.to_string()))?;
    rt.block_on(akb_mcp::serve_stdio(tb))
        .map_err(|e| OkfError::internal(format!("mcp server: {e}")))?;
    Ok(0)
}

/// Arguments of `akb new`.
pub struct NewArgs {
    pub bundle: String,
    pub path: String,
    pub type_name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub id: Option<String>,
    pub status: Option<String>,
    pub resource: Option<String>,
    pub sources: Vec<String>,
    pub links: Vec<String>,
    pub set: Vec<String>,
    pub body: Option<String>,
    pub by: String,
    pub force: bool,
}

/// Body of a type's template (`akb template`), without the frontmatter.
fn template_body(type_name: &str) -> Result<String, OkfError> {
    let md = akb_okf::authoring::template(type_name).map_err(|e| OkfError::usage(e.to_string()))?;
    Ok(match akb_okf::bundle::split_frontmatter(&md) {
        akb_okf::bundle::Split::Parts { body, .. } => body,
        _ => String::new(),
    })
}

/// `akb new`: create a concept in canonical AI-XF form and report findings for it.
pub fn new_concept(a: NewArgs, now: Instant) -> CmdResult {
    use serde_json::{Map, json};
    let mut path = a
        .path
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string();
    if !path.ends_with(".md") {
        path.push_str(".md");
    }
    if let Some(i) = &a.id {
        let i = i.trim();
        if i.is_empty() || i.contains('/') || i.chars().any(char::is_whitespace) {
            return Err(OkfError::usage(format!(
                "--id {i:?}: an AI-XF id is one word or kebab-case words without `/` or spaces (AI-XF §5.2)"
            )));
        }
    }
    let name = path.rsplit('/').next().unwrap_or(&path).to_lowercase();
    if akb_okf::bundle::RESERVED.contains(&name.as_str()) {
        return Err(OkfError::usage(format!("{name} is reserved (OKF §3.1)")));
    }
    if akb_okf::model::ActorKind::of(&a.by) == akb_okf::model::ActorKind::Unknown {
        return Err(OkfError::usage(format!(
            "--by {:?}: use <producer>/<version> or <scheme>:<id> (OKF §7)",
            a.by
        )));
    }
    let root = std::path::Path::new(&a.bundle);
    let target = akb_okf::fs::safe_path(root, &path).map_err(|e| OkfError::usage(e.to_string()))?;
    let existed = target.exists();
    if existed && !a.force {
        return Err(OkfError::validation(format!(
            "{path} exists; pass --force to replace it"
        )));
    }
    let b = crate::core::load(&a.bundle)?;
    let ab = aixf_bundle(&b);
    let stem = path
        .rsplit('/')
        .next()
        .unwrap_or(&path)
        .trim_end_matches(".md")
        .to_string();
    let id =
        a.id.as_deref()
            .map(|i| i.trim().to_string())
            .or_else(|| ab.manifest.is_some().then(|| akb_memory::slugify(&stem)));
    if let Some(i) = &id
        && ab.concept_by_ref(i).is_some_and(|h| h.concept.path != path)
    {
        return Err(OkfError::validation(format!(
            "id {i} is already used in this bundle (AI-XF §5.2)"
        ))
        .with_hint("pass --id with another id; by default the id is the file name"));
    }
    let title = a
        .title
        .clone()
        .unwrap_or_else(|| stem.replace(['-', '_'], " "));

    let mut fm = Map::new();
    fm.insert("type".into(), json!(a.type_name.trim()));
    if let Some(i) = &id {
        fm.insert("id".into(), json!(i));
    }
    fm.insert("title".into(), json!(title));
    if let Some(d) = &a.description {
        fm.insert("description".into(), json!(d));
    }
    if let Some(r) = &a.resource {
        fm.insert("resource".into(), json!(r));
    }
    if !a.tags.is_empty() {
        fm.insert("tags".into(), json!(a.tags));
    }
    fm.insert(
        "generated".into(),
        json!({"by": a.by, "at": now.to_rfc3339()}),
    );
    if let Some(s) = &a.status {
        fm.insert("status".into(), json!(s));
    }
    if !a.sources.is_empty() {
        let srcs: Vec<Value> = a
            .sources
            .iter()
            .enumerate()
            .map(|(i, s)| json!({"id": format!("s{}", i + 1), "resource": s}))
            .collect();
        fm.insert("sources".into(), Value::Array(srcs));
    }

    for kv in &a.set {
        let (k, v) = kv
            .split_once('=')
            .map(|(k, v)| (k.trim(), v))
            .filter(|(k, _)| !k.is_empty())
            .ok_or_else(|| OkfError::usage(format!("--set {kv:?}: expected key=<YAML value>")))?;
        if matches!(k, "type" | "id" | "generated" | "links") {
            return Err(OkfError::usage(format!(
                "--set {k}: use the dedicated flag"
            )));
        }
        let value = akb_okf::yaml::parse_value(v)
            .map_err(|e| OkfError::usage(format!("--set {k}: {e}")))?;
        fm.insert(k.to_string(), value);
    }
    let mut body = match a.body {
        Some(b) if b == "-" => {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)
                .map_err(|e| OkfError::io(e.to_string()))?;
            s
        }
        Some(b) => b,
        None => template_body(&a.type_name)?,
    }
    .trim()
    .to_string();
    if !a.sources.is_empty() {
        let cites: String = (1..=a.sources.len()).map(|i| format!("[^s{i}]")).collect();
        body.push_str(&format!(" {cites}\n\n"));
        for (i, s) in a.sources.iter().enumerate() {
            body.push_str(&format!("[^s{}]: {s}\n", i + 1));
        }
    }
    let mut links = vec![];
    let mut mirrors = vec![];
    for l in &a.links {
        let (rel, to) = l
            .split_once(':')
            .map(|(r, t)| (r.trim(), t.trim()))
            .filter(|(r, t)| !r.is_empty() && !t.is_empty())
            .ok_or_else(|| OkfError::usage(format!("--link {l:?}: expected rel:target-id")))?;
        if !rel.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
            return Err(OkfError::usage(format!(
                "--link {l:?}: rel must be lowercase kebab-case"
            )));
        }
        let hit = ab
            .concept_by_ref(to)
            .map(|h| h.concept)
            .or_else(|| b.get(to))
            .ok_or_else(|| {
                OkfError::validation(format!(
                    "--link {l:?}: no concept {to} in the bundle (create it first)"
                ))
            })?;
        let to_id = akb_aixf::identity::identity(hit);
        let mut e = Map::new();
        e.insert("rel".into(), json!(rel));
        e.insert("to".into(), json!(to_id));
        e.insert("by".into(), json!(a.by));
        e.insert("at".into(), json!(now.to_rfc3339()));
        if rel == "contradicts" {
            e.insert("state".into(), json!("open"));
        }
        links.push(Value::Object(e));
        mirrors.push(format!(
            "- {rel}: [{}]({})",
            hit.display_title().replace(['[', ']'], ""),
            akb_memory::relative_path(&path, &hit.path)
        ));
    }
    if !links.is_empty() {
        fm.insert("links".into(), Value::Array(links));
        let (prose, related) = akb_memory::split_related(&body);
        let related = match related {
            Some(r) => format!("{}\n{}\n", r.trim_end(), mirrors.join("\n")),
            None => format!("## Related\n\n{}\n", mirrors.join("\n")),
        };
        body = format!("{}\n\n{related}", prose.trim_end());
    }
    let text = akb_aixf::canonical::canonicalize(&fm, &body);
    akb_okf::fs::write_file(&a.bundle, &path, &text).map_err(|e| OkfError::io(e.to_string()))?;
    // AI-XF §10.2: one log entry per concept affected, read-then-add.
    if let Ok(log) = akb_okf::fs::read_file(&a.bundle, "log.md") {
        let word = if existed { "Update" } else { "Creation" };
        let entry = format!(
            "[{}]({path}) by {}",
            title.replace(['[', ']', '\n'], " "),
            a.by
        );
        let updated = akb_memory::append_log(&log, &now.to_date_string(), word, &entry);
        akb_okf::fs::write_file(&a.bundle, "log.md", &updated)
            .map_err(|e| OkfError::io(e.to_string()))?;
    }

    register_extension_rules();
    let b = crate::core::load(&a.bundle)?;
    let opts = validate::Options::at(now);
    let mut r = validate::validate(&b, opts);
    if ab.manifest.is_some() {
        r.extend(akb_aixf::validate::validate(&aixf_bundle(&b), opts));
    }
    let findings: Vec<_> = r.findings.into_iter().filter(|f| f.path == path).collect();
    let errors = findings
        .iter()
        .filter(|f| f.severity == akb_okf::rules::Severity::Error)
        .count();
    crate::out::json(
        &json!({"command": "new", "bundle": b.root, "path": path, "id": id, "hash": akb_aixf::canonical::content_hash(&fm, &body), "findings": findings, "errors": errors, "valid": errors == 0}),
    )?;
    // The file stays written, like a file `validate` reports on; exit 1 flags the errors.
    Ok(if errors > 0 {
        exit::VALIDATION
    } else {
        exit::OK
    })
}

/// One-line definitions of the AI-XF core and registered rels (§6.2).
fn rel_definition(rel: &str) -> &'static str {
    match rel {
        "relates-to" => "Generic association (symmetric).",
        "part-of" => "Composition or containment: the source is part of the target.",
        "has-part" => "The source contains the target.",
        "depends-on" => "The source requires the target to function.",
        "depended-on-by" => "The target requires the source.",
        "references" => "The source cites or points at the target.",
        "referenced-by" => "The target cites the source.",
        "derived-from" => "The source was produced from the target.",
        "source-of" => "The target was produced from the source.",
        "supersedes" => "The source replaces the target (the target is deprecated).",
        "superseded-by" => "The source is replaced by the target.",
        "contradicts" => "Known conflict (symmetric), with an open/resolved lifecycle.",
        "supports" => "The source is evidence for the target.",
        "supported-by" => "The target is evidence for the source.",
        "merged-into" => "The source was absorbed by the target and is a tombstone.",
        "merged-from" => "The target was absorbed by the source.",
        "split-from" => "The source was carved out of the target.",
        "split-into" => "The target was carved out of the source.",
        "imported" => {
            "The source is a copy of the target in another bundle; trust is not inherited."
        }
        "exported-to" => "The target is a copy of the source in another bundle.",
        "authored-by" => "Attribution to a person or agent concept.",
        "author-of" => "The source authored the target.",
        "describes" => "The source explains or documents the target.",
        "described-by" => "The target explains or documents the source.",
        "implements" => "The source realises the specification or design named by the target.",
        "implemented-by" => "The target realises the source.",
        _ => "Custom relationship used in this bundle.",
    }
}

/// `akb aixf vocab`.
pub fn aixf_vocab(bundle: &str, write: bool, force: bool) -> CmdResult {
    use serde_json::json;
    use std::collections::BTreeMap;
    let b = crate::core::load(bundle)?;
    let ab = aixf_bundle(&b);
    let mgr = akb_ontology::OntologyManager::open(&b.root).ok();
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    for c in &b.concepts {
        *types.entry(c.type_name()).or_default() += 1;
    }
    let type_values: Vec<Value> = types
        .iter()
        .map(|(t, n)| {
            let class = mgr
                .as_ref()
                .and_then(|m| m.mapped_class(t).map(str::to_string));
            let term = class.as_ref().and_then(|cl| {
                mgr.as_ref().and_then(|m| m.expand(cl)).and_then(|iri| {
                    mgr.as_ref()
                        .and_then(|m| m.lookup(&iri).map(|(_, t)| t.clone()))
                })
            });
            let definition = term
                .as_ref()
                .and_then(|t| t.comment().map(str::to_string))
                .unwrap_or_else(|| format!("{n} concept(s) of type {t} in this bundle."));
            let mut v = json!({"name": t, "definition": definition, "count": n});
            if let Some(cl) = class {
                v["class"] = json!(cl);
            }
            v
        })
        .collect();
    let mut rels: BTreeMap<String, usize> = BTreeMap::new();
    for e in akb_aixf::links::typed_graph(&ab)
        .edges
        .iter()
        .filter(|e| matches!(e.origin, akb_aixf::links::EdgeOrigin::Declared))
    {
        *rels.entry(e.rel.as_str().to_string()).or_default() += 1;
    }
    for core in [
        "relates-to",
        "part-of",
        "depends-on",
        "references",
        "derived-from",
        "supersedes",
        "contradicts",
        "supports",
        "describes",
    ] {
        rels.entry(core.to_string()).or_default();
    }
    let rel_values: Vec<Value> = rels
        .iter()
        .map(|(r, n)| {
            let parsed = akb_aixf::links::Rel::parse(r);
            json!({"name": r, "inverse": parsed.inverse().as_str(), "definition": rel_definition(r), "count": n})
        })
        .collect();
    let types_doc = json!({"version": 1, "values": type_values});
    let rels_doc = json!({"version": 1, "values": rel_values});
    let generated = json!({"types": VOCAB_TYPES, "rels": VOCAB_RELS});
    // The manifest's current `vocabularies`, when it points anywhere but the generated files.
    let replaced = ab
        .manifest
        .as_ref()
        .and_then(|m| m.vocabularies.as_ref())
        .map(|v| json!(v))
        .filter(|v| *v != generated && *v != json!({}));
    let mut files = vec![];
    if write {
        if let Some(old) = replaced.as_ref().filter(|_| !force) {
            return Err(OkfError::validation(format!(
                "{} already declares vocabularies {old}; --write would replace them",
                akb_aixf::MANIFEST_FILE
            ))
            .with_hint("pass --force to replace them, or run without --write to preview"));
        }
        let io = |e: std::io::Error| OkfError::io(e.to_string());
        let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap_or_default() + "\n";
        let m = akb_okf::fs::read_file(&b.root, akb_aixf::MANIFEST_FILE).map_err(|e| {
            OkfError::io(format!(
                "{}: {e} (create it with akb init --aixf)",
                akb_aixf::MANIFEST_FILE
            ))
        })?;
        let m = akb_okf::edit::set_in_front(&m, "vocabularies", &generated)
            .map_err(|e| OkfError::validation(e.to_string()))?;
        akb_okf::fs::write_file(&b.root, VOCAB_TYPES, &pretty(&types_doc)).map_err(io)?;
        akb_okf::fs::write_file(&b.root, VOCAB_RELS, &pretty(&rels_doc)).map_err(io)?;
        akb_okf::fs::write_file(&b.root, akb_aixf::MANIFEST_FILE, &m).map_err(io)?;
        files = vec![VOCAB_TYPES, VOCAB_RELS, akb_aixf::MANIFEST_FILE];
    }
    crate::out::json(
        &json!({"command": "aixf vocab", "bundle": b.root, "written": write, "files": files, "vocabularies": generated, "replaced": replaced, "types": types_doc, "rels": rels_doc}),
    )
}

/// Where `akb aixf vocab --write` puts the vocabularies (bundle-relative).
const VOCAB_TYPES: &str = "vocab/types.json";
const VOCAB_RELS: &str = "vocab/rels.json";

// ---------------------------------------------------------------------------------------------
// OCI distribution: push, pull, federation pull, get (akb-oci; AI-XF Appendix C, §9.5, §9.8).

fn runtime() -> Result<tokio::runtime::Runtime, OkfError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| OkfError::internal(e.to_string()))
}

fn oci_err(e: akb_oci::OciError) -> OkfError {
    use akb_oci::OciError as E;
    match e {
        E::Reference(_) | E::DigestForm(_) => OkfError::usage(e.to_string()),
        E::Refused(_) => OkfError::usage(e.to_string()),
        E::Digest(_) | E::Invalid(_) => OkfError::validation(e.to_string()),
        E::Registry { status: 400, .. } => OkfError::validation(e.to_string()),
        E::Unauthorized { .. } | E::Registry { status: 401, .. } => OkfError::auth(e.to_string())
            .with_hint(
                "set AKB_REGISTRY_TOKEN, or AKB_REGISTRY_USERNAME and AKB_REGISTRY_PASSWORD",
            ),
        E::Registry {
            status: 403 | 405, ..
        } => OkfError::auth(e.to_string()).with_hint(
            "the credentials lack this scope, or the registry refuses the operation (read-only)",
        ),
        _ => OkfError::io(e.to_string()),
    }
}

fn ref_config(r: &RegistryArgs) -> akb_oci::RefConfig {
    akb_oci::RefConfig::new(r.registry.as_deref(), Some(&r.repo_prefix))
}

fn client_options(r: &RegistryArgs) -> akb_oci::ClientOptions {
    let plain = r.insecure || ref_config(r).plain_http;
    akb_oci::ClientOptions::from_env(plain)
}

fn parse_reference(s: &str, r: &RegistryArgs) -> Result<akb_oci::Reference, OkfError> {
    akb_oci::Reference::parse_with(s, &ref_config(r)).map_err(|e| {
        OkfError::usage(e.to_string())
            .with_hint("write host[:port]/repository[:tag], or set --registry / AKB_REGISTRY")
    })
}

fn is_http_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

/// The akb-server base URL: an `http(s)://` URL as given (minus a trailing `/akb/v1/...`), or
/// a `host[:port]` with `http` for loopback hosts and --insecure, else `https`.
fn server_base(s: &str, insecure: bool) -> String {
    let s = s.trim_end_matches('/');
    let s = match s.find("/akb/v1") {
        Some(i) if is_http_url(s) => &s[..i],
        _ => s,
    };
    if is_http_url(s) {
        return s.to_string();
    }
    let scheme = if insecure || akb_oci::reference::is_loopback_host(s) {
        "http"
    } else {
        "https"
    };
    format!("{scheme}://{s}")
}

/// GET an akb-server JSON endpoint; server envelopes become CLI errors.
fn server_json(url: &str, insecure: bool) -> Result<Value, OkfError> {
    let client = akb_oci::RegistryClient::new(akb_oci::ClientOptions::from_env(insecure))
        .map_err(oci_err)?;
    let (status, _, body) = runtime()?
        .block_on(client.get_raw(url, "application/json"))
        .map_err(oci_err)?;
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(v);
    }
    let msg = v["error"]["message"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| format!("{url}: HTTP {status}"));
    Err(match status.as_u16() {
        400 | 404 => OkfError::validation(msg),
        401 | 403 | 405 => OkfError::auth(msg).with_hint(
            "set AKB_REGISTRY_TOKEN, or AKB_REGISTRY_USERNAME and AKB_REGISTRY_PASSWORD, with pull access",
        ),
        _ => OkfError::io(msg),
    })
}

fn query_encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// `akb aixf resolve http(s)://server …`: resolution by the server's held federation.
fn resolve_remote(server: &str, from: &str, reference: &str) -> CmdResult {
    use serde_json::json;
    let base = server_base(server, false);
    let v = server_json(
        &format!(
            "{base}/akb/v1/resolve?from={}&ref={}",
            query_encode(from),
            query_encode(reference)
        ),
        false,
    )?;
    crate::out::json(&json!({
        "command": "aixf resolve",
        "server": base,
        "order": v["order"],
        "resolution": v["resolution"],
        "explain": v["explain"],
        "concept": v["concept"],
    }))
}

/// `key=value` annotations of `--annotation`.
fn parse_annotations(
    kvs: &[String],
) -> Result<std::collections::BTreeMap<String, String>, OkfError> {
    let mut annotations = std::collections::BTreeMap::new();
    for kv in kvs {
        let (k, v) = kv
            .split_once('=')
            .filter(|(k, _)| !k.is_empty())
            .ok_or_else(|| OkfError::usage(format!("--annotation {kv:?}: expected key=value")))?;
        annotations.insert(k.to_string(), v.to_string());
    }
    Ok(annotations)
}

/// The report's referrer as CLI output.
fn attached_json(a: &akb_oci::Attached) -> Value {
    serde_json::json!({
        "reference": a.reference,
        "digest": a.descriptor.digest,
        "artifactType": a.descriptor.artifact_type,
        "annotations": a.descriptor.annotations,
        "source": a.source,
        "referrers_tag": a.referrers_tag,
    })
}

/// `akb push`.
pub fn push(a: PushArgs, now: Instant) -> CmdResult {
    use serde_json::json;
    let reference = parse_reference(&a.reference, &a.registry)?;
    let annotations = parse_annotations(&a.annotations)?;
    if !std::path::Path::new(&a.bundle).is_dir() {
        return Err(OkfError::io(format!(
            "bundle {} is not a directory",
            a.bundle
        )));
    }
    let digest_algorithm = akb_oci::Algorithm::parse(&a.digest_algorithm).ok_or_else(|| {
        OkfError::usage(format!(
            "--digest-algorithm {:?}: expected sha256 or sha512",
            a.digest_algorithm
        ))
    })?;
    let opts = akb_oci::PushOptions {
        client: client_options(&a.registry),
        digest_algorithm,
        annotations,
        revision: a.revision,
        source: a.source,
        mount_from: None,
    };
    let rt = runtime()?;
    let r = rt
        .block_on(akb_oci::push_bundle(&a.bundle, &reference, &opts))
        .map_err(oci_err)?;
    let report = if a.attach_report {
        let report = akb_oci::build_report(
            &a.bundle,
            &r.manifest_digest,
            akb_oci::ReportTool {
                name: "akb".into(),
                version: env!("CARGO_PKG_VERSION").into(),
            },
            now,
        )
        .map_err(|e| OkfError::validation(format!("validation report: {e}")))?;
        let client = akb_oci::RegistryClient::new(opts.client.clone()).map_err(oci_err)?;
        let pinned = reference.with_digest(r.manifest_digest.clone());
        let attached = rt
            .block_on(client.attach(&pinned, &report.attach_request()))
            .map_err(oci_err)?;
        let mut v = attached_json(&attached);
        v["summary"] = json!(report.summary);
        v["aixf_level"] = json!(report.aixf_level);
        v
    } else {
        Value::Null
    };
    crate::out::json(&json!({
        "command": "push",
        "bundle": a.bundle,
        "reference": r.reference,
        "digest": r.manifest_digest,
        "layer_digest": r.layer_digest,
        "size": r.size,
        "files": r.files,
        "layer_uploaded": r.layer_uploaded,
        "skipped_symlinks": r.skipped_symlinks,
        "skipped_hidden": r.skipped_hidden,
        "annotations": r.annotations,
        "report": report,
    }))
}

/// `akb attach`.
pub fn attach(a: AttachArgs) -> CmdResult {
    use serde_json::json;
    let reference = parse_reference(&a.reference, &a.registry)?;
    let annotations = parse_annotations(&a.annotations)?;
    let mut files = vec![];
    for f in &a.files {
        let (path, media_type) = match f.rsplit_once(':') {
            Some((p, mt)) if !p.is_empty() && mt.contains('/') => (p, mt),
            _ => (f.as_str(), akb_oci::types::MEDIA_TYPE_ATTACHED_FILE),
        };
        let bytes = std::fs::read(path).map_err(|e| OkfError::io(format!("read {path}: {e}")))?;
        let name = std::path::Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string());
        files.push(akb_oci::ArtifactFile {
            name,
            media_type: media_type.to_string(),
            bytes: bytes.into(),
        });
    }
    let request = akb_oci::AttachRequest {
        artifact_type: a.artifact_type.clone(),
        files,
        annotations,
    };
    let client = akb_oci::RegistryClient::new(client_options(&a.registry)).map_err(oci_err)?;
    let attached = runtime()?
        .block_on(client.attach(&reference, &request))
        .map_err(oci_err)?;
    let mut v = attached_json(&attached);
    v["command"] = json!("attach");
    v["subject"] = json!({
        "reference": reference.with_digest(attached.subject.digest.clone()).to_string(),
        "digest": attached.subject.digest,
        "mediaType": attached.subject.media_type,
        "size": attached.subject.size,
    });
    v["files"] = json!(
        request
            .files
            .iter()
            .map(|f| json!({"name": f.name, "mediaType": f.media_type, "size": f.bytes.len()}))
            .collect::<Vec<_>>()
    );
    crate::out::json(&v)
}

/// `akb discover`.
pub fn discover(a: DiscoverArgs) -> CmdResult {
    use serde_json::json;
    let reference = parse_reference(&a.reference, &a.registry)?;
    let client = akb_oci::RegistryClient::new(client_options(&a.registry)).map_err(oci_err)?;
    let d = runtime()?
        .block_on(client.discover(&reference, a.artifact_type.as_deref()))
        .map_err(oci_err)?;
    crate::out::json(&json!({
        "command": "discover",
        "reference": d.reference,
        "subject": d.subject,
        "artifactType": a.artifact_type,
        "source": d.source,
        "referrers": d.referrers,
        "count": d.referrers.len(),
    }))
}

/// `akb pull`.
pub fn pull(a: PullArgs) -> CmdResult {
    use serde_json::json;
    let reference = parse_reference(&a.reference, &a.registry)?;
    let opts = akb_oci::PullOptions {
        client: client_options(&a.registry),
        force: a.force,
        ..Default::default()
    };
    let r = runtime()?
        .block_on(akb_oci::pull_bundle(&reference, &a.dir, &opts))
        .map_err(oci_err)?;
    crate::out::json(&json!({
        "command": "pull",
        "reference": r.reference,
        "digest": r.manifest_digest,
        "layer_digest": r.layer_digest,
        "size": r.size,
        "files": r.files,
        "dir": r.dest,
        "removed": r.removed,
        "annotations": r.annotations,
    }))
}

/// `akb federation …`.
pub fn federation(c: FederationCmd) -> CmdResult {
    match c {
        FederationCmd::Pull {
            manifest,
            cache,
            require_report,
            max_errors,
            min_level,
            registry,
        } => {
            let policy = require_report.then_some(ReportPolicy {
                max_errors,
                min_level,
            });
            federation_pull(&manifest, cache.as_deref(), policy, &registry)
        }
    }
}

/// `akb federation pull --require-report [--max-errors N] [--min-level N]`.
#[derive(Debug, Clone, Copy)]
struct ReportPolicy {
    max_errors: Option<usize>,
    min_level: Option<u8>,
}

/// The outcome of [`check_reports`] for one bundle.
enum ReportCheck {
    /// At least one verified report, and every verified report passes the thresholds.
    Passed(Vec<Value>),
    /// Refused: why, the verified reports, and the referrers that failed verification.
    Refused {
        reason: String,
        reports: Vec<Value>,
        invalid: Vec<Value>,
    },
    /// The registry could not be asked.
    Unreachable(String),
}

/// Discover the validation reports of `pinned`, verify each and apply the thresholds.
fn check_reports(
    rt: &tokio::runtime::Runtime,
    client: &akb_oci::RegistryClient,
    pinned: &akb_oci::Reference,
    policy: ReportPolicy,
) -> ReportCheck {
    use akb_oci::types::ARTIFACT_TYPE_VALIDATION_REPORT;
    use serde_json::json;
    let found = match rt.block_on(client.discover(pinned, Some(ARTIFACT_TYPE_VALIDATION_REPORT))) {
        Ok(f) => f,
        Err(e) => return ReportCheck::Unreachable(e.to_string()),
    };
    let (mut reports, mut invalid, mut failures) = (vec![], vec![], vec![]);
    for r in &found.referrers {
        match rt.block_on(akb_oci::report::fetch_validation_report(client, pinned, r)) {
            Ok(v) => {
                let fails = v.failures(policy.max_errors, policy.min_level);
                failures.extend(fails.iter().map(|f| format!("{}: {f}", r.digest)));
                reports.push(json!({
                    "digest": r.digest,
                    "producer": v.tool.name,
                    "tool_version": v.tool.version,
                    "errors": v.summary.counts.errors,
                    "warnings": v.summary.counts.warnings,
                    "aixf_level": v.aixf_level,
                    "passes": fails.is_empty(),
                }));
            }
            Err(e) => invalid.push(json!({"digest": r.digest, "error": e.to_string()})),
        }
    }
    let reason = if found.referrers.is_empty() {
        Some(format!(
            "no {ARTIFACT_TYPE_VALIDATION_REPORT} referrer (attach one with `akb push --attach-report`, or run akb-server --attach-reports)"
        ))
    } else if reports.is_empty() {
        Some("no validation report referrer could be verified".to_string())
    } else if !failures.is_empty() {
        Some(failures.join("; "))
    } else {
        None
    };
    match reason {
        Some(reason) => ReportCheck::Refused {
            reason,
            reports,
            invalid,
        },
        None => ReportCheck::Passed(reports),
    }
}

fn federation_pull(
    source: &str,
    cache: Option<&str>,
    report_policy: Option<ReportPolicy>,
    reg: &RegistryArgs,
) -> CmdResult {
    use akb_aixf::manifest::{BundleSource, FederationManifest};
    use serde_json::json;
    use std::path::{Path, PathBuf};
    // Read the manifest and decide where the cache and the offline manifest live.
    let (text, root, manifest_path): (String, PathBuf, PathBuf) = if is_http_url(source) {
        let url = if source.contains("/akb/v1/") {
            source.to_string()
        } else {
            format!("{}/akb/v1/federation", server_base(source, reg.insecure))
        };
        let client = akb_oci::RegistryClient::new(client_options(reg)).map_err(oci_err)?;
        let (status, _, body) = runtime()?
            .block_on(client.get_raw(&url, "application/yaml"))
            .map_err(oci_err)?;
        if !status.is_success() {
            return Err(OkfError::io(format!("{url}: HTTP {status}")));
        }
        let root = PathBuf::from(cache.unwrap_or("."));
        let text = String::from_utf8_lossy(&body).to_string();
        (text, root.clone(), root.join(akb_aixf::FEDERATION_FILE))
    } else {
        let p = Path::new(source);
        let text =
            std::fs::read_to_string(p).map_err(|e| OkfError::io(format!("read {source}: {e}")))?;
        let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        let dir = if dir.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            dir
        };
        match cache {
            Some(c) if Path::new(c) != dir => {
                let root = PathBuf::from(c);
                (text, root.clone(), root.join(akb_aixf::FEDERATION_FILE))
            }
            _ => (text, dir, p.to_path_buf()),
        }
    };
    let manifest = FederationManifest::parse(&text)
        .map_err(|e| OkfError::validation(format!("federation manifest {source}: {e}")))?;
    std::fs::create_dir_all(&root)
        .map_err(|e| OkfError::io(format!("create {}: {e}", root.display())))?;
    if manifest_path.parent() == Some(root.as_path())
        && std::fs::read_to_string(&manifest_path).ok().as_deref() != Some(text.as_str())
        && (is_http_url(source) || cache.is_some())
    {
        akb_okf::fs::write_file(&root, akb_aixf::FEDERATION_FILE, &text)
            .map_err(|e| OkfError::io(format!("write {}: {e}", manifest_path.display())))?;
    }
    let cfg = ref_config(reg);
    let opts = akb_oci::PullOptions {
        client: client_options(reg),
        ..Default::default()
    };
    let rt = runtime()?;
    let client = akb_oci::RegistryClient::new(client_options(reg)).map_err(oci_err)?;
    let mut results = vec![];
    let (mut pulled, mut cached, mut failed, mut skipped, mut refused) = (0, 0, 0, 0, 0);
    for e in &manifest.bundles {
        let mut item = json!({"namespace": e.namespace, "source": e.source.as_str(), "ref": e.ref_, "digest": e.digest});
        if e.source != BundleSource::Oci {
            skipped += 1;
            item["status"] = json!("skipped");
            item["reason"] = json!("not an OCI source");
            results.push(item);
            continue;
        }
        let target = (|| {
            let r = e.ref_.as_deref().ok_or_else(|| "no `ref`".to_string())?;
            let d = e.digest.as_deref().ok_or_else(|| {
                "no `digest`: an OCI entry is pulled and verified by digest (§9.5)".to_string()
            })?;
            let reference = akb_oci::Reference::parse_with(r, &cfg).map_err(|e| e.to_string())?;
            let digest = akb_oci::Digest::parse(d).map_err(|e| e.to_string())?;
            Ok::<_, String>((reference, digest))
        })();
        if let (Some(policy), Ok((reference, digest))) = (report_policy, &target) {
            match check_reports(&rt, &client, &reference.with_digest(digest.clone()), policy) {
                ReportCheck::Passed(reports) => item["reports"] = json!(reports),
                ReportCheck::Refused {
                    reason,
                    reports,
                    invalid,
                } => {
                    refused += 1;
                    item["status"] = json!("refused");
                    item["reason"] = json!(reason);
                    item["reports"] = json!(reports);
                    if !invalid.is_empty() {
                        item["invalid_reports"] = json!(invalid);
                    }
                    results.push(item);
                    continue;
                }
                ReportCheck::Unreachable(msg) => {
                    failed += 1;
                    item["status"] = json!("failed");
                    item["error"] = json!(format!("discover validation reports: {msg}"));
                    results.push(item);
                    continue;
                }
            }
        }
        let outcome = target.and_then(|(reference, digest)| {
            rt.block_on(akb_oci::bundle::pull_to_cache(
                &reference, &digest, &root, &opts,
            ))
            .map_err(|e| e.to_string())
        });
        match outcome {
            Ok(c) => {
                if c.cached {
                    cached += 1;
                } else {
                    pulled += 1;
                }
                item["status"] = json!(if c.cached { "cached" } else { "pulled" });
                item["layer_digest"] = json!(c.layer_digest);
                item["size"] = json!(c.size);
                item["files"] = json!(c.files);
                item["bundle_dir"] = json!(c.bundle_dir);
                match akb_aixf::identity::AixfBundle::load(&c.bundle_dir) {
                    Ok(b) if b.namespace.as_deref() != Some(e.namespace.as_str()) => {
                        item["warning"] = json!(format!(
                            "the bundle declares namespace `{}`; the entry says `{}` (§9.5)",
                            b.namespace.as_deref().unwrap_or(""),
                            e.namespace
                        ));
                    }
                    _ => {}
                }
            }
            Err(msg) => {
                failed += 1;
                item["status"] = json!("failed");
                item["error"] = json!(msg);
            }
        }
        results.push(item);
    }
    crate::out::json(&json!({
        "command": "federation pull",
        "manifest": manifest_path.display().to_string(),
        "cache": root.join(akb_aixf::federation::OCI_CACHE_DIR).display().to_string(),
        "bundles": results,
        "pulled": pulled,
        "cached": cached,
        "failed": failed,
        "skipped": skipped,
        "refused": refused,
        "require_report": report_policy.map(|p| json!({"max_errors": p.max_errors, "min_level": p.min_level})),
    }))?;
    Ok(if failed > 0 {
        akb_okf::envelope::exit::IO
    } else if refused > 0 {
        akb_okf::envelope::exit::VALIDATION
    } else {
        0
    })
}

/// `akb get ai-xf://<namespace>/<id>`.
pub fn get(a: GetArgs) -> CmdResult {
    use serde_json::json;
    let cref = akb_oci::ConceptRef::parse(&a.reference)
        .map_err(|e| OkfError::usage(e.to_string()).with_hint("write ai-xf://<namespace>/<id>"))?;
    let registry = a.registry.registry.as_deref().ok_or_else(|| {
        OkfError::usage("no akb-server: pass --registry <url> or set AKB_REGISTRY")
    })?;
    let base = server_base(registry, a.registry.insecure);
    let v = server_json(
        &format!(
            "{base}/akb/v1/concepts/{}/{}",
            query_encode(&cref.namespace),
            query_encode(&cref.id)
        ),
        a.registry.insecure,
    )?;
    crate::out::json(
        &json!({"command": "get", "reference": cref.to_string(), "server": base, "concept": v}),
    )
}
