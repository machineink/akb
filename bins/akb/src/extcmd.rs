//! Extension command implementations.

use akb_okf::envelope::OkfError;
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

fn rdf_err(e: impl std::fmt::Display) -> OkfError {
    OkfError::validation(e.to_string())
}

/// Project a bundle to RDF, adding `rdf:type` for ontology-mapped types.
pub fn projection(
    b: &Bundle,
    base: Option<String>,
    body: bool,
    now: Instant,
) -> Result<akb_rdf::project::Projection, OkfError> {
    let mut opts = akb_rdf::project::ProjectOptions::at(now);
    opts.base = base.unwrap_or_default();
    opts.include_body = body;
    let mut p = akb_rdf::project::project_bundle(b, &opts).map_err(rdf_err)?;
    if let Ok(mgr) = akb_ontology::OntologyManager::open(&b.root) {
        akb_ontology::enrich_projection(&mgr, b, &mut p);
    }
    Ok(p)
}

fn shacl_report(
    b: &Bundle,
    shapes: Option<&str>,
    base: Option<String>,
    now: Instant,
) -> Result<akb_rdf::shacl::ShaclReport, OkfError> {
    let p = projection(b, base, false, now)?;
    let shapes = match shapes {
        None | Some("generated") => akb_rdf::shacl::default_shapes(p.schema).map_err(rdf_err)?,
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| OkfError::io(format!("read shapes {path}: {e}")))?,
    };
    akb_rdf::shacl::validate(&p, &shapes).map_err(rdf_err)
}

/// AI-XF view of an already-loaded OKF bundle.
pub fn aixf_bundle(b: &Bundle) -> akb_aixf::identity::AixfBundle {
    let manifest =
        std::fs::read_to_string(std::path::Path::new(&b.root).join(akb_aixf::MANIFEST_FILE)).ok();
    akb_aixf::identity::AixfBundle::new(b.clone(), manifest.as_deref())
}

fn load_aixf(path: &str) -> Result<akb_aixf::identity::AixfBundle, OkfError> {
    akb_aixf::identity::AixfBundle::load(path)
        .map_err(|e| OkfError::io(format!("load bundle {path}: {e}")))
}

fn find_concept<'a>(
    ab: &'a akb_aixf::identity::AixfBundle,
    r: &str,
) -> Result<&'a akb_okf::Concept, OkfError> {
    ab.concept_by_ref(r)
        .map(|h| h.concept)
        .or_else(|| ab.okf.get(r))
        .ok_or_else(|| OkfError::validation(format!("concept not found: {r}")))
}

/// Load a LinkML view from `akb`, `aixf` or a file path.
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
        let view = linkml_view(spec)?;
        r.extend(akb_linkml::validate_bundle(&view, b, v));
    }
    if c.aixf {
        r.extend(akb_aixf::validate::validate(&aixf_bundle(b), opts));
    }
    if let Some(shapes) = &c.shacl {
        let rep = shacl_report(b, Some(shapes), None, opts.now)?;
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
    use akb_aixf::{canonical, conformance, contradictions, federation::Federation, stats};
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
            out(
                &json!({"command": "aixf level", "bundle": ab.okf.root, "namespace": ab.namespace, "report": conformance::conformance_level(&ab)}),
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
                &json!({"command": "aixf canon", "concept_id": cpt.id, "hash": hash, "canonical": !changed, "written": write && changed, "text": text}),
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
            out(&json!({"command": "aixf hash", "hashes": items, "count": items.len()}))
        }
        AixfCmd::Resolve {
            federation,
            from,
            reference,
        } => {
            let p = std::path::Path::new(&federation);
            let fed = if p.is_dir() {
                Federation::discover(p)
            } else {
                Federation::load(p)
            }
            .map_err(|e| OkfError::io(e.to_string()))?;
            let r = fed.resolve(&from, "", &reference);
            let explain = fed.explain(&from, "", &reference);
            out(
                &json!({"command": "aixf resolve", "order": fed.federation_order(Some(&from)), "resolution": r, "explain": explain}),
            )
        }
        AixfCmd::Federation { manifest } => {
            let fed = Federation::load(&manifest).map_err(|e| OkfError::io(e.to_string()))?;
            let mut bundles = vec![];
            for ns in fed.federation_order(None) {
                bundles.push(json!({"namespace": ns, "level": akb_aixf::conformance::conformance_level_federated(&fed, ns)}));
            }
            out(
                &json!({"command": "aixf federation", "manifest": manifest, "order": fed.federation_order(None), "bundles": bundles}),
            )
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
                &json!({"command": "aixf contradictions", "contradictions": list, "count": list.len()}),
            )
        }
        AixfCmd::Vocab { bundle, write } => aixf_vocab(&bundle, write),
        AixfCmd::Stats { bundle } => {
            let ab = load_aixf(&bundle)?;
            out(&json!({"command": "aixf stats", "stats": stats::stats(&ab, now)}))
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
            let view = linkml_view(&spec)?;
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
        } => {
            let b = crate::core::load(&bundle)?;
            let p = projection(&b, base, true, now)?;
            match format {
                RdfFormat::Turtle => {
                    crate::out::text(&akb_rdf::project::to_turtle(&p).map_err(rdf_err)?)
                }
                RdfFormat::Ntriples => crate::out::text(&akb_rdf::project::to_ntriples(&p)),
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
    let p = projection(&b, a.base, true, now)?;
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
    let rep = shacl_report(&b, a.shapes.as_deref(), a.base, now)?;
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
            &json!({"command": "ontology list", "ontologies": open(&bundle)?.list(), "type_map": open(&bundle)?.config().type_map}),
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
            out(&json!({"command": "ontology import", "ontology": s}))
        }
        OntologyCmd::Remove { bundle, prefix } => {
            let mut m = open(&bundle)?;
            out(
                &json!({"command": "ontology remove", "result": m.remove(&prefix).map_err(rdf_err)?}),
            )
        }
        OntologyCmd::Show { bundle, prefix } => out(
            &json!({"command": "ontology show", "ontology": open(&bundle)?.show(&prefix).map_err(rdf_err)?}),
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
            out(&json!({"command": "ontology terms", "terms": t, "count": t.len()}))
        }
        OntologyCmd::Map {
            bundle,
            type_name,
            class,
        } => {
            let mut m = open(&bundle)?;
            out(
                &json!({"command": "ontology map", "mapping": m.map(&type_name, &class, false).map_err(rdf_err)?}),
            )
        }
        OntologyCmd::Unmap { bundle, type_name } => {
            let mut m = open(&bundle)?;
            out(
                &json!({"command": "ontology unmap", "type": type_name, "removed": m.unmap(&type_name).map_err(rdf_err)?}),
            )
        }
        OntologyCmd::Suggest {
            bundle,
            type_name,
            limit,
        } => {
            let b = crate::core::load(&bundle)?;
            out(
                &json!({"command": "ontology suggest", "suggestions": open(&bundle)?.suggest(&b, type_name.as_deref(), limit)}),
            )
        }
        OntologyCmd::Check { bundle } => {
            register_extension_rules();
            let b = crate::core::load(&bundle)?;
            let rep = open(&bundle)?.check(&b);
            out(&json!({"command": "ontology check", "coverage": rep, "findings": rep.findings()}))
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

pub fn memory(c: MemoryCmd, now: Instant) -> CmdResult {
    use akb_memory::{LinkSpec, MemoryStore, Remember, Update, harness};
    use serde_json::json;
    let out = crate::out::json;
    let open = |b: &str, actor: &str| MemoryStore::open(b, actor);
    match c {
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
            actor,
        } => {
            let store = MemoryStore::open_or_init(&bundle, actor, None, now)?;
            let links = links
                .iter()
                .map(|l| {
                    LinkSpec::parse(l).ok_or_else(|| {
                        OkfError::usage(format!("--link {l:?}: expected rel:target"))
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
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
            };
            let (rec, similar) = store.remember(&req, now)?;
            out(&json!({"command": "memory remember", "memory": rec, "similar": similar}))
        }
        MemoryCmd::Recall {
            bundle,
            query,
            limit,
            tag,
            all,
        } => {
            let hits = open(&bundle, "akb/0.1.0")?.recall(&query, limit, tag, all, now)?;
            out(
                &json!({"command": "memory recall", "query": query, "results": hits, "count": hits.len()}),
            )
        }
        MemoryCmd::Get { bundle, id } => {
            out(&json!({"command": "memory get", "memory": open(&bundle, "akb/0.1.0")?.get(&id)?}))
        }
        MemoryCmd::Update {
            bundle,
            id,
            content,
            append,
            title,
            tags,
            actor,
        } => {
            let u = Update {
                content: content.map(read_content).transpose()?,
                append,
                title,
                tags: (!tags.is_empty()).then_some(tags),
                description: None,
            };
            out(
                &json!({"command": "memory update", "memory": open(&bundle, &actor)?.update(&id, &u, now)?}),
            )
        }
        MemoryCmd::Verify { bundle, id, by } => out(
            &json!({"command": "memory verify", "memory": open(&bundle, &by)?.verify(&id, &by, now)?}),
        ),
        MemoryCmd::Link {
            bundle,
            from,
            rel,
            to,
            note,
            actor,
        } => out(
            &json!({"command": "memory link", "memory": open(&bundle, &actor)?.link(&from, &rel, &to, note.as_deref(), now)?}),
        ),
        MemoryCmd::Contradict {
            bundle,
            a,
            b,
            note,
            actor,
        } => out(
            &json!({"command": "memory contradict", "memory": open(&bundle, &actor)?.contradict(&a, &b, note.as_deref(), now)?}),
        ),
        MemoryCmd::Resolve {
            bundle,
            a,
            b,
            outcome,
            by,
        } => out(
            &json!({"command": "memory resolve", "memory": open(&bundle, &by)?.resolve(&a, &b, &outcome, &by, now)?}),
        ),
        MemoryCmd::Forget {
            bundle,
            id,
            reason,
            successor,
            merged,
            actor,
        } => out(
            &json!({"command": "memory forget", "memory": open(&bundle, &actor)?.forget(&id, reason.as_deref(), successor.as_deref(), merged, now)?}),
        ),
        MemoryCmd::Context {
            bundle,
            query,
            budget,
            raw,
        } => {
            let md = open(&bundle, "akb/0.1.0")?.context(query.as_deref(), budget, now)?;
            if raw {
                crate::out::text(&md)
            } else {
                out(&json!({"command": "memory context", "markdown": md}))
            }
        }
        MemoryCmd::Stats { bundle } => out(&open(&bundle, "akb/0.1.0")?.stats(now)?),
        MemoryCmd::Install { bundle, harness: h } => {
            let abs = std::fs::canonicalize(&bundle)
                .map(|p| p.display().to_string())
                .unwrap_or(bundle);
            out(&harness::install(&h, &abs)
                .ok_or_else(|| OkfError::usage(format!("unknown harness {h}")))?)
        }
    }
}
pub fn mcp(a: McpArgs) -> CmdResult {
    let cfg = akb_mcp::Config {
        bundle: a.bundle.map(Into::into),
        memory: a.memory.map(Into::into),
        read_only: a.read_only,
        actor: a.actor,
        allow_human_actor: a.allow_human_actor,
        unrestricted: a.unrestricted,
    };
    let tb = akb_mcp::Toolbox::new(cfg);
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
    let path = a
        .path
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string();
    if !path.ends_with(".md") {
        return Err(OkfError::usage(format!(
            "{path}: a concept path ends in .md"
        )));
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
        a.id.clone()
            .or_else(|| ab.manifest.is_some().then(|| akb_memory::slugify(&stem)));
    if let Some(i) = &id
        && ab.concept_by_ref(i).is_some_and(|h| h.concept.path != path)
    {
        return Err(OkfError::validation(format!(
            "id {i} is already used in this bundle (AI-XF §5.2)"
        )));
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
    crate::out::json(
        &json!({"command": "new", "bundle": b.root, "path": path, "id": id, "hash": akb_aixf::canonical::content_hash(&fm, &body), "findings": findings}),
    )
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
pub fn aixf_vocab(bundle: &str, write: bool) -> CmdResult {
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
    if write {
        let io = |e: std::io::Error| OkfError::io(e.to_string());
        let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap_or_default() + "\n";
        akb_okf::fs::write_file(&b.root, "vocab/types.json", &pretty(&types_doc)).map_err(io)?;
        akb_okf::fs::write_file(&b.root, "vocab/rels.json", &pretty(&rels_doc)).map_err(io)?;
        let m = akb_okf::fs::read_file(&b.root, akb_aixf::MANIFEST_FILE).map_err(|e| {
            OkfError::io(format!(
                "{}: {e} (create it with akb init --aixf)",
                akb_aixf::MANIFEST_FILE
            ))
        })?;
        let m = akb_okf::edit::set_in_front(
            &m,
            "vocabularies",
            &json!({"types": "vocab/types.json", "rels": "vocab/rels.json"}),
        )
        .map_err(|e| OkfError::validation(e.to_string()))?;
        akb_okf::fs::write_file(&b.root, akb_aixf::MANIFEST_FILE, &m).map_err(io)?;
    }
    crate::out::json(
        &json!({"command": "aixf vocab", "written": write, "types": types_doc, "rels": rels_doc}),
    )
}
