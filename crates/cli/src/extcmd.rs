//! Extension command implementations.

use rusalka_okf::envelope::OkfError;
use rusalka_okf::{validate, Bundle, Instant};
use serde_json::Value;

use crate::cli::CheckArgs;
use crate::ext::*;
use crate::out::CmdResult;

fn todo(what: &str) -> CmdResult {
    Err(OkfError::internal(format!("{what} is not available in this build yet")))
}

pub fn register_extension_rules() {
    rusalka_linkml::register_rules();
    rusalka_aixf::validate::register_rules();
}

/// AI-XF view of an already-loaded OKF bundle.
pub fn aixf_bundle(b: &Bundle) -> rusalka_aixf::identity::AixfBundle {
    let manifest = std::fs::read_to_string(std::path::Path::new(&b.root).join(rusalka_aixf::MANIFEST_FILE)).ok();
    rusalka_aixf::identity::AixfBundle::new(b.clone(), manifest.as_deref())
}

fn load_aixf(path: &str) -> Result<rusalka_aixf::identity::AixfBundle, OkfError> {
    rusalka_aixf::identity::AixfBundle::load(path).map_err(|e| OkfError::io(format!("load bundle {path}: {e}")))
}

fn find_concept<'a>(ab: &'a rusalka_aixf::identity::AixfBundle, r: &str) -> Result<&'a rusalka_okf::Concept, OkfError> {
    ab.concept_by_ref(r).map(|h| h.concept).or_else(|| ab.okf.get(r)).ok_or_else(|| OkfError::validation(format!("concept not found: {r}")))
}

/// Load a LinkML view from `okf`, `aixf` or a file path.
pub fn linkml_view(spec: &str) -> Result<rusalka_linkml::SchemaView, OkfError> {
    let text = match spec {
        "okf" | "aixf" | "ai-xf" => spec.to_string(),
        path => std::fs::read_to_string(path).map_err(|e| OkfError::io(format!("read schema {path}: {e}")))?,
    };
    rusalka_linkml::view_for(&text).map_err(|e| OkfError::validation(format!("LinkML schema {spec}: {e}")))
}

fn has_manifest(b: &Bundle) -> bool {
    std::path::Path::new(&b.root).join("manifest.ai-xf.yaml").is_file()
}

pub fn extra_checks(b: &Bundle, c: &CheckArgs, opts: validate::Options, r: &mut validate::Report) -> Result<(), OkfError> {
    let v = r.spec_version.unwrap_or_else(|| b.spec_version());
    if let Some(spec) = &c.linkml {
        let view = linkml_view(spec)?;
        r.extend(rusalka_linkml::validate_bundle(&view, b, v));
    }
    if c.aixf {
        r.extend(rusalka_aixf::validate::validate(&aixf_bundle(b), opts));
    }
    if c.shacl.is_some() {
        return Err(OkfError::internal("--shacl checks are not available in this build yet"));
    }
    let _ = opts;
    Ok(())
}

pub fn typed_edges(b: &Bundle) -> Result<Vec<Value>, OkfError> {
    let ab = aixf_bundle(b);
    let g = rusalka_aixf::links::typed_graph(&ab);
    // Map AI-XF identities back to concept IDs for graph output.
    let to_cid = |ident: &str| ab.concept_by_ref(ident).map(|h| h.concept.id.clone()).unwrap_or_else(|| ident.to_string());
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
            out(&json!({"command": "aixf level", "bundle": ab.okf.root, "namespace": ab.namespace, "report": conformance::conformance_level(&ab)}))
        }
        AixfCmd::Validate { bundle, promote, exit_zero } => {
            register_extension_rules();
            let promoted = crate::core::check_promote(&promote, "aixf validate")?;
            let ab = load_aixf(&bundle)?;
            let opts = validate::Options::at(now);
            let mut r = validate::validate(&ab.okf, opts);
            r.extend(rusalka_aixf::validate::validate(&ab, opts));
            r.sort();
            crate::core::report_out("aixf validate", &ab.okf.root, r, true, exit_zero, &promoted, crate::cli::ReportFormat::Json)
        }
        AixfCmd::Canon { bundle, concept, write } => {
            let ab = load_aixf(&bundle)?;
            let cpt = find_concept(&ab, &concept)?;
            let text = canonical::canonicalize(&cpt.frontmatter.raw, &cpt.body);
            let hash = canonical::content_hash(&cpt.frontmatter.raw, &cpt.body);
            let path = std::path::Path::new(&ab.okf.root).join(&cpt.path);
            let current = std::fs::read_to_string(&path).unwrap_or_default();
            let changed = current != text;
            if write && changed {
                std::fs::write(&path, &text).map_err(|e| OkfError::io(e.to_string()))?;
            }
            out(&json!({"command": "aixf canon", "concept_id": cpt.id, "hash": hash, "canonical": !changed, "written": write && changed, "text": text}))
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
        AixfCmd::Resolve { federation, from, reference } => {
            let p = std::path::Path::new(&federation);
            let fed = if p.is_dir() { Federation::discover(p) } else { Federation::load(p) }.map_err(|e| OkfError::io(e.to_string()))?;
            let r = fed.resolve(&from, "", &reference);
            let explain = fed.explain(&from, "", &reference);
            out(&json!({"command": "aixf resolve", "order": fed.federation_order(Some(&from)), "resolution": r, "explain": explain}))
        }
        AixfCmd::Federation { manifest } => {
            let fed = Federation::load(&manifest).map_err(|e| OkfError::io(e.to_string()))?;
            let mut bundles = vec![];
            for ns in fed.federation_order(None) {
                bundles.push(json!({"namespace": ns, "level": rusalka_aixf::conformance::conformance_level_federated(&fed, ns)}));
            }
            out(&json!({"command": "aixf federation", "manifest": manifest, "order": fed.federation_order(None), "bundles": bundles}))
        }
        AixfCmd::Contradictions { bundle, open, human_only } => {
            let ab = load_aixf(&bundle)?;
            let mut list = contradictions::contradictions(&ab, contradictions::ContradictionOptions { machine_resolution_is_open: human_only });
            if open {
                list.retain(|c| serde_json::to_value(&c.state).ok().and_then(|v| v.as_str().map(|s| s == "open")).unwrap_or(false));
            }
            out(&json!({"command": "aixf contradictions", "contradictions": list, "count": list.len()}))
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
        LinkmlCmd::Schema { schema, format, class } => {
            let view = linkml_view(&schema)?;
            match format {
                SchemaFormat::Yaml => crate::out::text(&match schema.as_str() {
                    "okf" => rusalka_linkml::okf_schema_source().to_string(),
                    "aixf" | "ai-xf" => rusalka_linkml::aixf_schema_source().to_string(),
                    p => std::fs::read_to_string(p).map_err(|e| OkfError::io(e.to_string()))?,
                }),
                SchemaFormat::JsonSchema => crate::out::json(&rusalka_linkml::to_json_schema(&view, class.as_deref())),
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
            let enums: Vec<Value> = view.all_enums().map(|e| json!({"name": e.name, "values": view.permissible_values(&e.name)})).collect();
            crate::out::json(&json!({"command": "linkml classes", "schema": schema, "classes": classes, "enums": enums}))
        }
        LinkmlCmd::Validate { bundle, schema } => {
            register_extension_rules();
            let b = crate::core::load(&bundle)?;
            let spec = schema.unwrap_or_else(|| if has_manifest(&b) { "aixf".into() } else { "okf".into() });
            let view = linkml_view(&spec)?;
            let mut r = rusalka_linkml::validate_bundle(&view, &b, b.spec_version());
            r.sort();
            let code = if r.is_valid() { 0 } else { 1 };
            crate::out::json(&json!({"command": "linkml validate", "bundle": b.root, "schema": spec, "valid": r.is_valid(), "errors": r.errors, "warnings": r.warnings, "findings": r.findings}))?;
            Ok(code)
        }
    }
}
pub fn rdf(_c: RdfCmd) -> CmdResult { todo("rdf") }
pub fn sparql(_a: SparqlArgs) -> CmdResult { todo("sparql") }
pub fn shacl(_a: ShaclArgs) -> CmdResult { todo("shacl") }
pub fn ontology(_c: OntologyCmd) -> CmdResult { todo("ontology") }
fn read_content(c: String) -> Result<String, OkfError> {
    if c == "-" {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| OkfError::io(e.to_string()))?;
        Ok(s)
    } else {
        Ok(c)
    }
}

pub fn memory(c: MemoryCmd, now: Instant) -> CmdResult {
    use rusalka_memory::{harness, LinkSpec, MemoryStore, Remember, Update};
    use serde_json::json;
    let out = crate::out::json;
    let open = |b: &str, actor: &str| MemoryStore::open(b, actor);
    match c {
        MemoryCmd::Init { bundle, namespace } => {
            let written = MemoryStore::init(std::path::Path::new(&bundle), namespace.as_deref(), now)?;
            out(&json!({"command": "memory init", "bundle": bundle, "written": written}))
        }
        MemoryCmd::Remember { bundle, title, content, type_name, tags, description, sources, links, id, confidence, stale_after, actor } => {
            let store = MemoryStore::open_or_init(&bundle, actor, None, now)?;
            let links = links.iter().map(|l| LinkSpec::parse(l).ok_or_else(|| OkfError::usage(format!("--link {l:?}: expected rel:target")))).collect::<Result<Vec<_>, _>>()?;
            let req = Remember { title, content: read_content(content)?, type_name: Some(type_name), description, tags, sources, links, id, confidence, stale_after, status: None };
            let (rec, similar) = store.remember(&req, now)?;
            out(&json!({"command": "memory remember", "memory": rec, "similar": similar}))
        }
        MemoryCmd::Recall { bundle, query, limit, tag, all } => {
            let hits = open(&bundle, "okf")?.recall(&query, limit, tag, all, now)?;
            out(&json!({"command": "memory recall", "query": query, "results": hits, "count": hits.len()}))
        }
        MemoryCmd::Get { bundle, id } => out(&json!({"command": "memory get", "memory": open(&bundle, "okf")?.get(&id)?})),
        MemoryCmd::Update { bundle, id, content, append, title, tags, actor } => {
            let u = Update { content: content.map(read_content).transpose()?, append, title, tags: (!tags.is_empty()).then_some(tags), description: None };
            out(&json!({"command": "memory update", "memory": open(&bundle, &actor)?.update(&id, &u, now)?}))
        }
        MemoryCmd::Verify { bundle, id, by } => out(&json!({"command": "memory verify", "memory": open(&bundle, &by)?.verify(&id, &by, now)?})),
        MemoryCmd::Link { bundle, from, rel, to, note, actor } => out(&json!({"command": "memory link", "memory": open(&bundle, &actor)?.link(&from, &rel, &to, note.as_deref(), now)?})),
        MemoryCmd::Contradict { bundle, a, b, note, actor } => out(&json!({"command": "memory contradict", "memory": open(&bundle, &actor)?.contradict(&a, &b, note.as_deref(), now)?})),
        MemoryCmd::Resolve { bundle, a, b, outcome, by } => out(&json!({"command": "memory resolve", "memory": open(&bundle, &by)?.resolve(&a, &b, &outcome, &by, now)?})),
        MemoryCmd::Forget { bundle, id, reason, successor, merged, actor } => {
            out(&json!({"command": "memory forget", "memory": open(&bundle, &actor)?.forget(&id, reason.as_deref(), successor.as_deref(), merged, now)?}))
        }
        MemoryCmd::Context { bundle, query, budget, raw } => {
            let md = open(&bundle, "okf")?.context(query.as_deref(), budget, now)?;
            if raw { crate::out::text(&md) } else { out(&json!({"command": "memory context", "markdown": md})) }
        }
        MemoryCmd::Stats { bundle } => out(&open(&bundle, "okf")?.stats(now)?),
        MemoryCmd::Install { bundle, harness: h } => {
            let abs = std::fs::canonicalize(&bundle).map(|p| p.display().to_string()).unwrap_or(bundle);
            out(&harness::install(&h, &abs).ok_or_else(|| OkfError::usage(format!("unknown harness {h}")))?)
        }
    }
}
pub fn mcp(a: McpArgs) -> CmdResult {
    let cfg = rusalka_mcp::Config { bundle: a.bundle.map(Into::into), memory: a.memory.map(Into::into), read_only: a.read_only, actor: a.actor };
    let tb = rusalka_mcp::Toolbox::new(cfg);
    if a.list_tools {
        let tools: Vec<Value> = tb.list().iter().map(|t| serde_json::json!({"name": t.name, "title": t.title, "description": t.description, "read_only": t.read_only, "input_schema": t.input_schema})).collect();
        return crate::out::json(&serde_json::json!({"command": "mcp", "tools": tools, "count": tools.len()}));
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| OkfError::internal(e.to_string()))?;
    rt.block_on(rusalka_mcp::serve_stdio(tb)).map_err(|e| OkfError::internal(format!("mcp server: {e}")))?;
    Ok(0)
}
