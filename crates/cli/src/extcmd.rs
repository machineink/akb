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
pub fn mcp(_a: McpArgs) -> CmdResult { todo("mcp") }
