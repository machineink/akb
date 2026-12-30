//! Extension command implementations.

use rusalka_okf::envelope::OkfError;
use rusalka_okf::{Bundle, Instant, validate};
use serde_json::Value;

use crate::cli::CheckArgs;
use crate::ext::*;
use crate::out::CmdResult;

pub fn register_extension_rules() {
    rusalka_linkml::register_rules();
    rusalka_aixf::validate::register_rules();
    rusalka_rdf::shacl::register_rules();
    rusalka_ontology::register_rules();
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
) -> Result<rusalka_rdf::project::Projection, OkfError> {
    let mut opts = rusalka_rdf::project::ProjectOptions::at(now);
    opts.base = base.unwrap_or_default();
    opts.include_body = body;
    let mut p = rusalka_rdf::project::project_bundle(b, &opts).map_err(rdf_err)?;
    if let Ok(mgr) = rusalka_ontology::OntologyManager::open(&b.root) {
        rusalka_ontology::enrich_projection(&mgr, b, &mut p);
    }
    Ok(p)
}

fn shacl_report(
    b: &Bundle,
    shapes: Option<&str>,
    base: Option<String>,
    now: Instant,
) -> Result<rusalka_rdf::shacl::ShaclReport, OkfError> {
    let p = projection(b, base, false, now)?;
    let shapes = match shapes {
        None | Some("generated") => {
            rusalka_rdf::shacl::default_shapes(p.schema).map_err(rdf_err)?
        }
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| OkfError::io(format!("read shapes {path}: {e}")))?,
    };
    rusalka_rdf::shacl::validate(&p, &shapes).map_err(rdf_err)
}

/// AI-XF view of an already-loaded OKF bundle.
pub fn aixf_bundle(b: &Bundle) -> rusalka_aixf::identity::AixfBundle {
    let manifest =
        std::fs::read_to_string(std::path::Path::new(&b.root).join(rusalka_aixf::MANIFEST_FILE))
            .ok();
    rusalka_aixf::identity::AixfBundle::new(b.clone(), manifest.as_deref())
}

fn load_aixf(path: &str) -> Result<rusalka_aixf::identity::AixfBundle, OkfError> {
    rusalka_aixf::identity::AixfBundle::load(path)
        .map_err(|e| OkfError::io(format!("load bundle {path}: {e}")))
}

fn find_concept<'a>(
    ab: &'a rusalka_aixf::identity::AixfBundle,
    r: &str,
) -> Result<&'a rusalka_okf::Concept, OkfError> {
    ab.concept_by_ref(r)
        .map(|h| h.concept)
        .or_else(|| ab.okf.get(r))
        .ok_or_else(|| OkfError::validation(format!("concept not found: {r}")))
}

/// Load a LinkML view from `okf`, `aixf` or a file path.
pub fn linkml_view(spec: &str) -> Result<rusalka_linkml::SchemaView, OkfError> {
    let text = match spec {
        "okf" | "aixf" | "ai-xf" => spec.to_string(),
        path => std::fs::read_to_string(path)
            .map_err(|e| OkfError::io(format!("read schema {path}: {e}")))?,
    };
    rusalka_linkml::view_for(&text)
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
        r.extend(rusalka_linkml::validate_bundle(&view, b, v));
    }
    if c.aixf {
        r.extend(rusalka_aixf::validate::validate(&aixf_bundle(b), opts));
    }
    if let Some(shapes) = &c.shacl {
        let rep = shacl_report(b, Some(shapes), None, opts.now)?;
        for f in rusalka_rdf::shacl::to_findings(&rep) {
            r.add(v, &f.concept_id, &f.path, &f.rule, f.message, f.line);
        }
    }
    let _ = opts;
    Ok(())
}

pub fn typed_edges(b: &Bundle) -> Result<Vec<Value>, OkfError> {
    let ab = aixf_bundle(b);
    let g = rusalka_aixf::links::typed_graph(&ab);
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
            if let rusalka_aixf::links::EdgeEnd::Local { id } = &e.to {
                v["to"] = Value::String(to_cid(id));
            } else if let rusalka_aixf::links::EdgeEnd::Remote { namespace, id } = &e.to {
                v["to"] = Value::String(format!("{namespace}/{id}"));
            }
            v["rel"] = serde_json::to_value(&e.rel).unwrap_or(Value::Null);
            v
        })
        .collect())
}

pub fn aixf(c: AixfCmd, now: Instant) -> CmdResult {
    use rusalka_aixf::{canonical, conformance, contradictions, federation::Federation, stats};
    use serde_json::json;
    let out = crate::out::json;
    match c {
        AixfCmd::Level { bundle } => {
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
            r.extend(rusalka_aixf::validate::validate(&ab, opts));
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
                rusalka_okf::fs::write_file(&ab.okf.root, &cpt.path, &text)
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
            .map(|c| json!({"concept_id": c.id, "id": rusalka_aixf::identity::identity(c), "hash": canonical::concept_hash(c)}))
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
                bundles.push(json!({"namespace": ns, "level": rusalka_aixf::conformance::conformance_level_federated(&fed, ns)}));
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
                    "okf" => rusalka_linkml::okf_schema_source().to_string(),
                    "aixf" | "ai-xf" => rusalka_linkml::aixf_schema_source().to_string(),
                    p => std::fs::read_to_string(p).map_err(|e| OkfError::io(e.to_string()))?,
                }),
                SchemaFormat::JsonSchema => {
                    crate::out::json(&rusalka_linkml::to_json_schema(&view, class.as_deref()))
                }
                SchemaFormat::Shacl => crate::out::text(&rusalka_linkml::to_shacl_turtle(&view)),
                SchemaFormat::Owl => crate::out::text(&rusalka_linkml::to_owl_turtle(&view)),
                SchemaFormat::Markdown => crate::out::text(&rusalka_linkml::to_markdown(&view)),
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
            let mut r = rusalka_linkml::validate_bundle(&view, &b, b.spec_version());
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
                    crate::out::text(&rusalka_rdf::project::to_turtle(&p).map_err(rdf_err)?)
                }
                RdfFormat::Ntriples => crate::out::text(&rusalka_rdf::project::to_ntriples(&p)),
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
    if let Ok(mgr) = rusalka_ontology::OntologyManager::open(&b.root) {
        let lower = query.to_lowercase();
        for o in mgr.list() {
            let decl = format!("prefix {}:", o.prefix.to_lowercase());
            if !lower.contains(&decl) && query.contains(&format!("{}:", o.prefix)) {
                query = format!("PREFIX {}: <{}>\n{query}", o.prefix, o.iri);
            }
        }
    }
    let extra = if a.with_ontologies {
        let mgr = rusalka_ontology::OntologyManager::open(&b.root).map_err(rdf_err)?;
        rusalka_ontology::ontology_triples(&mgr).map_err(rdf_err)?
    } else {
        vec![]
    };
    let engine = match a.engine {
        Engine::Oxigraph => rusalka_rdf::sparql::Engine::Oxigraph,
        Engine::Grafeo => rusalka_rdf::sparql::Engine::Grafeo,
    };
    let out = rusalka_rdf::sparql::query(engine, &p, &extra, &query)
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

pub fn ontology(c: OntologyCmd) -> CmdResult {
    use rusalka_ontology::OntologyManager;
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
                .import(&source, prefix.as_deref(), iri.as_deref())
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
            let fmt = rusalka_ontology::OntologyFormat::detect(std::path::Path::new(&new), &n);
            out(
                &json!({"command": "ontology diff", "diff": rusalka_ontology::diff(&o, &n, fmt).map_err(rdf_err)?}),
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
    use rusalka_memory::{LinkSpec, MemoryStore, Remember, Update, harness};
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
            let hits = open(&bundle, "okf")?.recall(&query, limit, tag, all, now)?;
            out(
                &json!({"command": "memory recall", "query": query, "results": hits, "count": hits.len()}),
            )
        }
        MemoryCmd::Get { bundle, id } => {
            out(&json!({"command": "memory get", "memory": open(&bundle, "okf")?.get(&id)?}))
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
            let md = open(&bundle, "okf")?.context(query.as_deref(), budget, now)?;
            if raw {
                crate::out::text(&md)
            } else {
                out(&json!({"command": "memory context", "markdown": md}))
            }
        }
        MemoryCmd::Stats { bundle } => out(&open(&bundle, "okf")?.stats(now)?),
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
    let cfg = rusalka_mcp::Config {
        bundle: a.bundle.map(Into::into),
        memory: a.memory.map(Into::into),
        read_only: a.read_only,
        actor: a.actor,
        allow_human_actor: a.allow_human_actor,
        unrestricted: a.unrestricted,
    };
    let tb = rusalka_mcp::Toolbox::new(cfg);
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
    rt.block_on(rusalka_mcp::serve_stdio(tb))
        .map_err(|e| OkfError::internal(format!("mcp server: {e}")))?;
    Ok(0)
}
