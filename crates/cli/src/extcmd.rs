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
pub fn memory(_c: MemoryCmd, _now: Instant) -> CmdResult { todo("memory") }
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
