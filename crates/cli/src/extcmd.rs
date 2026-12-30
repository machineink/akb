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
    if c.aixf || c.shacl.is_some() {
        return Err(OkfError::internal("--aixf/--shacl checks are not available in this build yet"));
    }
    let _ = opts;
    Ok(())
}

pub fn typed_edges(_b: &Bundle) -> Result<Vec<Value>, OkfError> {
    Ok(vec![])
}

pub fn aixf(_c: AixfCmd, _now: Instant) -> CmdResult { todo("aixf") }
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
