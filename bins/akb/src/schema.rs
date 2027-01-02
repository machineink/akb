// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `akb schema`: machine-readable CLI metadata. Commands, flags, types and defaults come from
//! the clap definition; output formats, exit codes and file effects come from the tables
//! below, which `tests/cli_consistency.rs` checks against the commands' behaviour.

use akb_okf::envelope::{EXIT_CODES, exit};
use clap::{ArgAction, Command, CommandFactory};
use serde_json::{Value, json};

use crate::cli::Cli;

/// File effects of commands that write.
fn side_effects(path: &str) -> Option<Value> {
    let v = match path {
        "init" => {
            json!({"writes_files": true, "overwrites_existing": false, "targets": ["<bundle>/"]})
        }
        "index" => {
            json!({"writes_files": true, "overwrites_existing": true, "targets": ["index.md", "**/index.md"], "unless": "--dry-run", "preserves": "bundle-root index.md frontmatter"})
        }
        "new" => {
            json!({"writes_files": true, "overwrites_existing": false, "targets": ["<bundle>/<path>.md", "<bundle>/log.md (an entry is added when the file exists)"], "unless": "the file exists (use --force)"})
        }
        "aixf vocab" => {
            json!({"writes_files": true, "overwrites_existing": true, "targets": ["vocab/types.json", "vocab/rels.json", "manifest.ai-xf.yaml (the `vocabularies` key)"], "unless": "no --write; refused when the manifest declares other vocabularies, unless --force (the output lists them under `replaced`)"})
        }
        "aixf level" => {
            json!({"writes_files": true, "overwrites_existing": true, "targets": ["manifest.ai-xf.yaml"], "unless": "no --write-manifest"})
        }
        "aixf canon" => {
            json!({"writes_files": true, "overwrites_existing": true, "targets": ["<concept>.md"], "unless": "no --write"})
        }
        "ontology import" | "ontology remove" | "ontology map" | "ontology unmap" => {
            json!({"writes_files": true, "overwrites_existing": true, "targets": [".okf/ontology.yaml", ".okf/ontologies/*"]})
        }
        "memory init" => {
            json!({"writes_files": true, "overwrites_existing": false, "targets": ["<bundle>/index.md", "<bundle>/log.md", "<bundle>/manifest.ai-xf.yaml"]})
        }
        "memory remember" | "memory update" | "memory verify" | "memory link"
        | "memory contradict" | "memory resolve" | "memory forget" => {
            json!({"writes_files": true, "overwrites_existing": true, "targets": ["<bundle>/memories/*.md", "<bundle>/log.md"], "deletes_files": false})
        }
        "memory promote" => {
            json!({"writes_files": true, "overwrites_existing": true, "targets": ["<target layer>/memories/*.md (the copy, derived-from the original)", "<source layer>/memories/<id>.md (tombstoned)", "<layer>/log.md"], "deletes_files": false})
        }
        "memory session end" => {
            json!({"writes_files": true, "moves_files": true, "targets": ["<sessions>/<id>/ moved to <sessions>/archive/<yyyy-mm>/<id>/"], "deletes_files": false})
        }
        "pull" => {
            json!({"writes_files": true, "overwrites_existing": false, "targets": ["<dir>/"], "unless": "the directory is not empty (use --force, which replaces files with the same paths)"})
        }
        "attach" => {
            json!({"writes_files": false, "writes_registry": true, "overwrites_existing": false, "targets": ["<registry>/<repository>@<artifact digest> (manifest with subject, layers)", "<registry>/<repository>:<alg>-<hex> (referrers tag index, only when the registry has no referrers API)"]})
        }
        "federation pull" => {
            json!({"writes_files": true, "overwrites_existing": false, "targets": ["<cache>/.akb/oci/<algorithm>/<hex>/manifest.json", "<cache>/.akb/oci/<algorithm>/<hex>/bundle/", "<cache>/federation.ai-xf.yaml"], "notes": "the manifest is written only for URL sources or a --cache outside the manifest's directory; verified cache entries are reused"})
        }
        _ => return None,
    };
    Some(v)
}

/// Commands that take a bundle lock, so they can fail with `busy` (exit 6). `mcp` runs memory
/// tools (`--call`).
const LOCKING: &[&str] = &[
    "memory init",
    "memory remember",
    "memory update",
    "memory verify",
    "memory link",
    "memory contradict",
    "memory resolve",
    "memory forget",
    "memory promote",
    "memory session end",
    "mcp",
];

/// `if_match` checks can fail with `conflict` (exit 5): commands with `--if-match`, and `mcp`.
fn exit_codes(path: &str, has_if_match: bool) -> Vec<i32> {
    let mut codes = match path {
        "version" => vec![exit::OK],
        "schema" | "template" => vec![exit::OK, exit::USAGE],
        // Commands that talk to a registry or akb-server can be refused (kind `auth`).
        "push" | "pull" | "attach" | "discover" | "get" | "federation pull" | "aixf resolve" => {
            vec![
                exit::OK,
                exit::VALIDATION,
                exit::IO,
                exit::INTERNAL,
                exit::USAGE,
                exit::AUTH,
            ]
        }
        _ => vec![
            exit::OK,
            exit::VALIDATION,
            exit::IO,
            exit::INTERNAL,
            exit::USAGE,
        ],
    };
    if has_if_match || path == "mcp" {
        codes.push(exit::CONFLICT);
    }
    if LOCKING.contains(&path) {
        codes.push(exit::BUSY);
    }
    codes
}

/// JSON type of a flag's value, from its clap action and value parser.
fn flag_type(a: &clap::Arg) -> &'static str {
    use std::any::TypeId;
    match a.get_action() {
        ArgAction::SetTrue | ArgAction::SetFalse => return "bool",
        ArgAction::Count => return "count",
        _ => {}
    }
    let t = a.get_value_parser().type_id();
    let integers = [
        TypeId::of::<usize>(),
        TypeId::of::<u64>(),
        TypeId::of::<u32>(),
        TypeId::of::<u16>(),
        TypeId::of::<u8>(),
        TypeId::of::<i64>(),
        TypeId::of::<i32>(),
    ];
    if integers.iter().any(|i| t == *i) {
        "integer"
    } else {
        "string"
    }
}

fn stdout_format(path: &str) -> &'static str {
    match path {
        "validate" | "lint" => "json|sarif",
        "graph" => "json|dot|mermaid",
        "show" => "json|jsonld",
        "linkml schema" => "yaml|json|jsonld|turtle|markdown",
        "rdf export" => "turtle|ntriples|jsonld",
        "ontology export" => "turtle",
        "memory context" => "json|markdown",
        "prime" => "markdown|json",
        "mcp" => "mcp-jsonrpc",
        _ => "json",
    }
}

fn describe(cmd: &Command, prefix: &str) -> Value {
    let name = cmd.get_name();
    let path = if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix} {name}")
    };
    let has_if_match = cmd.get_arguments().any(|a| a.get_id() == "if_match");
    let mut flags = vec![];
    let mut args = vec![];
    for a in cmd.get_arguments() {
        let id = a.get_id().as_str();
        if matches!(id, "help" | "version" | "now") {
            continue;
        }
        let values: Vec<String> = a
            .get_possible_values()
            .iter()
            .map(|p| p.get_name().to_string())
            .collect();
        let help = a.get_help().map(|h| h.to_string()).unwrap_or_default();
        if a.is_positional() {
            args.push(json!({"name": id.replace('_', "-"), "required": a.is_required_set(), "description": help}));
            continue;
        }
        let ty = flag_type(a);
        let default = a
            .get_default_values()
            .iter()
            .map(|v| v.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(",");
        // Typed defaults: `false` for switches, a number (or null) for integers; strings stay
        // strings, `""` when there is none.
        let default = match ty {
            "bool" => json!(default == "true"),
            "count" => json!(default.parse::<u64>().unwrap_or(0)),
            "integer" => default
                .parse::<u64>()
                .map(|n| json!(n))
                .unwrap_or(Value::Null),
            _ => json!(default),
        };
        let mut f = json!({
            "name": a.get_long().unwrap_or(id),
            "type": ty,
            "default": default,
            "description": help,
        });
        if let Some(s) = a.get_short() {
            f["short"] = json!(s.to_string());
        }
        if matches!(a.get_action(), ArgAction::Append) {
            f["repeatable"] = json!(true);
        }
        if !values.is_empty() && ty != "bool" {
            f["values"] = json!(values);
        }
        if a.get_long() == Some("promote") {
            f["values"] = json!(akb_okf::rules::ids());
        }
        if let Some(env) = a.get_env() {
            f["env"] = json!(env.to_string_lossy());
        }
        flags.push(f);
    }
    let mut o = json!({
        "name": path,
        "short": cmd.get_about().map(|s| s.to_string()).unwrap_or_default(),
        "flags": flags,
        "args": args,
        "stdout": stdout_format(&path),
        "exit_codes": exit_codes(&path, has_if_match),
    });
    if let Some(l) = cmd.get_long_about() {
        o["long"] = json!(l.to_string());
    }
    if let Some(se) = side_effects(&path) {
        o["side_effects"] = se;
    }
    let subs: Vec<Value> = cmd
        .get_subcommands()
        .filter(|s| s.get_name() != "help")
        .map(|s| describe(s, &path))
        .collect();
    if !subs.is_empty() {
        o["subcommands"] = json!(subs);
    }
    o
}

/// Every top-level command.
pub fn commands() -> Vec<Value> {
    let root = Cli::command();
    root.get_subcommands()
        .filter(|s| s.get_name() != "help")
        .map(|s| describe(s, ""))
        .collect()
}

/// The whole schema document.
pub fn root() -> Value {
    json!({
        "name": "akb",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Rust toolkit for the Open Knowledge Format (OKF v0.3) with AI-XF, LinkML, SPARQL/SHACL, ontology and agent-memory extensions",
        "okf_version": akb_okf::bundle::LATEST_VERSION,
        "global_flags": [{"name": "now", "type": "string", "env": "AKB_NOW", "description": "evaluate staleness at this RFC 3339 instant"}],
        "commands": commands(),
        "exit_codes": EXIT_CODES.iter().map(|(c, d)| json!({"code": c, "description": d})).collect::<Vec<_>>(),
    })
}

/// Find one command by name or space-separated path (`aixf level`).
pub fn find(name: &str) -> Option<Value> {
    fn walk(v: &Value, name: &str) -> Option<Value> {
        if v["name"] == name {
            return Some(v.clone());
        }
        v["subcommands"]
            .as_array()?
            .iter()
            .find_map(|s| walk(s, name))
    }
    commands().iter().find_map(|c| walk(c, name))
}
