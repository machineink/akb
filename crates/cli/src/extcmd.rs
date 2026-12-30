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

pub fn register_extension_rules() {}

pub fn extra_checks(_b: &Bundle, c: &CheckArgs, _opts: validate::Options, _r: &mut validate::Report) -> Result<(), OkfError> {
    if c.aixf || c.linkml.is_some() || c.shacl.is_some() {
        return Err(OkfError::internal("extension checks are not available in this build yet"));
    }
    Ok(())
}

pub fn typed_edges(_b: &Bundle) -> Result<Vec<Value>, OkfError> {
    Ok(vec![])
}

pub fn aixf(_c: AixfCmd, _now: Instant) -> CmdResult { todo("aixf") }
pub fn linkml(_c: LinkmlCmd) -> CmdResult { todo("linkml") }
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
