// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `akb`: agentic-first CLI for the Open Knowledge Format.

mod cli;
mod core;
mod ext;
mod extcmd;
mod out;
mod schema;

use akb_okf::envelope::{OkfError, exit};
use akb_okf::{Instant, SpecVersion, search};
use clap::Parser;
use serde_json::json;

use crate::cli::{Cli, Command};
use crate::out::CmdResult;

fn main() {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            use clap::error::ErrorKind;
            match e.kind() {
                ErrorKind::DisplayHelp
                | ErrorKind::DisplayVersion
                | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
                    let _ = e.print();
                    std::process::exit(exit::OK);
                }
                _ => {
                    let err = OkfError::usage(usage_message(&e.to_string())).with_hint(
                        "run akb schema for the machine-readable command surface, or akb --help",
                    );
                    std::process::exit(out::fail(&err));
                }
            }
        }
    };
    let code = match run(cli) {
        Ok(c) => c,
        Err(e) => out::fail(&e),
    };
    std::process::exit(code);
}

/// One line from clap's error text: the `error:` line plus the indented lines under it (the
/// missing arguments, possible values, tips), without the `Usage:` and `For more
/// information` trailer.
fn usage_message(rendered: &str) -> String {
    let mut lines = rendered.lines();
    let first = lines
        .next()
        .unwrap_or("usage error")
        .trim_start_matches("error: ")
        .trim_end();
    let details: Vec<&str> = lines
        .take_while(|l| !l.is_empty())
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if details.is_empty() {
        return first.to_string();
    }
    let sep = if first.ends_with(':') { ", " } else { " " };
    format!("{first} {}", details.join(sep))
}

/// `AKB_LOCK_TIMEOUT_MS` must be a whole number of milliseconds; the memory store would
/// otherwise fall back to its default without a word.
fn check_lock_timeout() -> Result<(), OkfError> {
    match std::env::var("AKB_LOCK_TIMEOUT_MS") {
        Ok(v) if v.parse::<u64>().is_err() => Err(OkfError::usage(format!(
            "AKB_LOCK_TIMEOUT_MS={v:?}: expected a whole number of milliseconds"
        ))),
        _ => Ok(()),
    }
}

fn now(cli_now: Option<&str>) -> Result<Instant, OkfError> {
    match cli_now {
        None => Ok(Instant::now()),
        Some(s) => Instant::parse_okf(s)
            .map(|(t, _)| t)
            .map_err(|e| OkfError::usage(format!("--now {s:?}: {e}"))),
    }
}

fn run(cli: Cli) -> CmdResult {
    let now = now(cli.now.as_deref())?;
    let pinned = cli.now.is_some();
    let Some(cmd) = cli.command else {
        use clap::CommandFactory;
        let _ = Cli::command().print_help();
        return Ok(exit::OK);
    };
    match cmd {
        Command::Prime(a) => extcmd::prime(a, now),
        Command::Version => out::json(
            &json!({"command": "version", "name": "akb", "version": env!("CARGO_PKG_VERSION"), "okf_version": akb_okf::bundle::LATEST_VERSION, "aixf_version": "0.6.2"}),
        ),
        Command::Schema { topic, okf_version } => {
            extcmd::register_extension_rules();
            match topic.as_deref() {
                None => out::json(&schema::root()),
                Some("concept") => out::json(&akb_okf::authoring::concept_schema()),
                Some("rules") => {
                    let v = core::spec(okf_version).unwrap_or(SpecVersion::V03);
                    out::json(&json!({"spec_version": v, "rules": akb_okf::rules::catalog(v)}))
                }
                Some(name) => match schema::find(name) {
                    Some(v) => out::json(&v),
                    None => Err(OkfError::usage(format!("unknown command {name:?}"))),
                },
            }
        }
        Command::Describe { bundle } => core::describe(&bundle),
        Command::Template { type_name } => core::template(&type_name),
        Command::Init {
            bundle,
            title,
            description,
            license,
            dirs,
            log,
            aixf,
            bundle_version,
        } => core::init(
            &bundle,
            title,
            description,
            license,
            dirs,
            log,
            aixf,
            bundle_version,
            now,
        ),
        Command::New {
            bundle,
            path,
            type_name,
            title,
            description,
            tags,
            id,
            status,
            resource,
            sources,
            links,
            set,
            body,
            by,
            force,
        } => extcmd::new_concept(
            extcmd::NewArgs {
                bundle,
                path,
                type_name,
                title,
                description,
                tags,
                id,
                status,
                resource,
                sources,
                links,
                set,
                body,
                by,
                force,
            },
            now,
        ),
        Command::Validate { check, exit_zero } => core::check(&check, true, exit_zero, now),
        Command::Lint { check } => core::check(&check, false, false, now),
        Command::Index { bundle, dry_run } => core::index_cmd(&bundle, dry_run),
        Command::List { bundle } => core::list(&bundle, now),
        Command::Show {
            bundle,
            concept_id,
            format,
        } => core::show(&bundle, &concept_id, format, now),
        Command::Search {
            bundle,
            tag,
            type_name,
            text,
            status,
            stale,
            trust,
            current,
            prefix,
            query,
            limit,
        } => {
            let f = search::Filters {
                tag,
                type_name,
                text,
                status,
                stale,
                min_trust: core::parse_trust(trust),
                current,
                prefix,
            };
            core::search_cmd(&bundle, f, query, limit, now)
        }
        Command::Backlinks { bundle, concept_id } => core::backlinks(&bundle, &concept_id),
        Command::Graph {
            bundle,
            format,
            typed,
        } => core::graph_cmd(&bundle, format, typed),
        Command::Aixf(c) => extcmd::aixf(c, now),
        Command::Linkml(c) => extcmd::linkml(c),
        Command::Rdf(c) => extcmd::rdf(c, now),
        Command::Sparql(a) => extcmd::sparql(a, now),
        Command::Shacl(a) => extcmd::shacl(a, now),
        Command::Ontology(c) => extcmd::ontology(c, now),
        Command::Memory(c) => {
            check_lock_timeout()?;
            extcmd::memory(c, now)
        }
        Command::Mcp(a) => {
            check_lock_timeout()?;
            extcmd::mcp(a, pinned.then_some(now))
        }
        Command::Push(a) => extcmd::push(a, now),
        Command::Pull(a) => extcmd::pull(a),
        Command::Attach(a) => extcmd::attach(a),
        Command::Discover(a) => extcmd::discover(a),
        Command::Federation(c) => extcmd::federation(c),
        Command::Get(a) => extcmd::get(a),
    }
}
