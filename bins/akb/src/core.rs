// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Core OKF commands (parity with the okfcli reference, extended for OKF v0.3).

use std::collections::HashSet;

use akb_okf::envelope::{OkfError, exit};
use akb_okf::{
    Bundle, Instant, SpecVersion, TrustTier, authoring, graph, index, rules, sarif, search,
    validate,
};
use serde_json::{Map, Value, json};

use crate::cli::{CheckArgs, GraphFormat, ReportFormat, ShowFormat, SpecArg};
use crate::out::{self, CmdResult};

/// Load a bundle, mapping failures to I/O errors (exit 2).
pub fn load(path: &str) -> Result<Bundle, OkfError> {
    akb_okf::fs::load(path).map_err(|e| OkfError::io(format!("load bundle {path}: {e}")))
}

pub fn spec(v: Option<SpecArg>) -> Option<SpecVersion> {
    v.map(|s| match s {
        SpecArg::V02 => SpecVersion::V02,
        SpecArg::V03 => SpecVersion::V03,
    })
}

pub fn describe(bundle: &str) -> CmdResult {
    let b = load(bundle)?;
    let d = authoring::describe(&b);
    let mut v = serde_json::to_value(&d).map_err(|e| OkfError::internal(e.to_string()))?;
    v["command"] = json!("describe");
    v["bundle"] = json!(b.root);
    out::json(&v)
}

pub fn template(type_name: &str) -> CmdResult {
    let md = authoring::template(type_name).map_err(|_| {
        OkfError::usage(
            "usage: akb template [--type <name>] (type must be a non-empty single line)",
        )
    })?;
    out::json(&json!({"command": "template", "type": type_name.trim(), "markdown": md}))
}

#[allow(clippy::too_many_arguments)]
pub fn init(
    bundle: &str,
    title: Option<String>,
    description: Option<String>,
    license: Option<String>,
    dirs: Vec<String>,
    log: bool,
    aixf: Option<String>,
    bundle_version: Option<String>,
    now: Instant,
) -> CmdResult {
    let opts = akb_okf::fs::InitOptions {
        title: title.clone(),
        description: description.clone(),
        license,
        subdirs: if dirs.is_empty() { None } else { Some(dirs) },
        log_date: log.then(|| now.to_date_string()),
    };
    let mut rep = akb_okf::fs::init_bundle(bundle, &opts).map_err(|e| {
        let msg = format!("create bundle {bundle}: {e}");
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            OkfError::validation(msg)
                .with_hint("init creates a new directory; pick a path that does not exist")
        } else {
            OkfError::io(msg)
        }
    })?;
    if let Some(ns) = aixf {
        let manifest = akb_aixf_manifest(&ns, title.as_deref(), description.as_deref(), now);
        akb_okf::fs::write_file(bundle, "manifest.ai-xf.yaml", &manifest)
            .map_err(|e| OkfError::io(format!("write manifest: {e}")))?;
        rep.files.push("manifest.ai-xf.yaml".into());
    }
    if let Some(v) = &bundle_version {
        set_bundle_version(bundle, v)?;
    }
    out::json(
        &json!({"command": "init", "bundle": bundle, "created": rep.created, "files": rep.files, "index": "index.md", "gitignore": ".gitignore", "okf_version": akb_okf::bundle::LATEST_VERSION}),
    )
}

/// Extension key for the bundle's own release version (OKF §4.1, §8.1: bundle-level extension key).
pub const BUNDLE_VERSION_KEY: &str = "x-akb-version";

/// Record the bundle release version in the root index.md (and the AI-XF manifest when present),
/// with minimal-diff edits.
pub fn set_bundle_version(bundle: &str, version: &str) -> Result<(), OkfError> {
    let v = version.trim();
    let semver_like = v.split('.').count() == 3
        && v.split(['.', '-', '+'])
            .take(3)
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    if !semver_like {
        return Err(OkfError::usage(format!(
            "--bundle-version {v:?}: expected MAJOR.MINOR.PATCH"
        )));
    }
    let io = |e: std::io::Error| OkfError::io(e.to_string());
    let index = akb_okf::fs::read_file(bundle, "index.md").map_err(io)?;
    let doc = akb_okf::edit::set_key(&index, BUNDLE_VERSION_KEY, &json!(v))
        .map_err(|e| OkfError::validation(e.to_string()))?;
    akb_okf::fs::write_file(bundle, "index.md", &doc).map_err(io)?;
    if let Ok(m) = akb_okf::fs::read_file(bundle, "manifest.ai-xf.yaml") {
        let m = akb_okf::edit::set_in_front(&m, BUNDLE_VERSION_KEY, &json!(v))
            .map_err(|e| OkfError::validation(e.to_string()))?;
        akb_okf::fs::write_file(bundle, "manifest.ai-xf.yaml", &m).map_err(io)?;
    }
    Ok(())
}

/// Minimal AI-XF manifest text (AI-XF §10.3).
pub fn akb_aixf_manifest(
    ns: &str,
    title: Option<&str>,
    description: Option<&str>,
    now: Instant,
) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_default();
    let mut m = format!(
        "ai-xf: \"0.6\"\nname: {}\nnamespace: {}\n",
        q(title.unwrap_or(ns)),
        q(ns)
    );
    if let Some(d) = description {
        m.push_str(&format!("description: {}\n", q(d)));
    }
    m.push_str(&format!(
        "producer: akb/{}\ngenerated: \"{}\"\nconformance: 1\n",
        env!("CARGO_PKG_VERSION"),
        now.to_rfc3339()
    ));
    m
}

/// Validate promotion IDs (exit 4 on unknown).
pub fn check_promote(ids: &[String], cmd: &str) -> Result<HashSet<String>, OkfError> {
    let mut set = HashSet::new();
    for id in ids {
        if !rules::known(id) {
            return Err(OkfError::usage(format!(
                "unknown rule ID {id:?} for --promote (see akb schema {cmd})"
            )));
        }
        set.insert(id.clone());
    }
    Ok(set)
}

/// Run OKF (+ optional AI-XF/LinkML/SHACL) checks and build the report.
pub fn run_checks(b: &Bundle, c: &CheckArgs, now: Instant) -> Result<validate::Report, OkfError> {
    let opts = validate::Options {
        now,
        strict_citations: c.strict_citations,
        spec_version: spec(c.okf_version),
    };
    let mut report = validate::validate(b, opts);
    crate::extcmd::extra_checks(b, c, opts, &mut report)?;
    report.sort();
    Ok(report)
}

pub fn check(c: &CheckArgs, strict: bool, exit_zero: bool, now: Instant) -> CmdResult {
    let cmd = if strict { "validate" } else { "lint" };
    crate::extcmd::register_extension_rules();
    let promoted = check_promote(&c.promote, cmd)?;
    let b = load(&c.bundle)?;
    let r = run_checks(&b, c, now)?;
    report_out(cmd, &b.root, r, strict, exit_zero, &promoted, c.format)
}

/// Shared tail of validate/lint/aixf validate.
pub fn report_out(
    cmd: &str,
    root: &str,
    r: validate::Report,
    strict: bool,
    exit_zero: bool,
    promoted: &HashSet<String>,
    format: ReportFormat,
) -> CmdResult {
    let mut failed = strict && !r.is_valid();
    let kept: Vec<_> = r
        .findings
        .iter()
        .filter(|f| strict || f.severity != rules::Severity::Error)
        .cloned()
        .collect();
    if kept
        .iter()
        .any(|f| f.severity != rules::Severity::Error && promoted.contains(&f.rule))
    {
        failed = true;
    }
    match format {
        ReportFormat::Sarif => {
            out::json(&sarif::to_sarif(
                &kept,
                "akb",
                env!("CARGO_PKG_VERSION"),
                "https://github.com/machineink/akb",
            ))?;
        }
        ReportFormat::Json => {
            out::json(&json!({
                "command": cmd,
                "bundle": root,
                "spec_version": r.spec_version,
                "findings": kept,
                "errors": r.errors,
                "warnings": r.warnings,
                "infos": r.infos,
                "valid": r.is_valid(),
            }))?;
        }
    }
    Ok(if failed && !exit_zero {
        exit::VALIDATION
    } else {
        exit::OK
    })
}

pub fn index_cmd(bundle: &str, dry_run: bool) -> CmdResult {
    let b = load(bundle)?;
    let plan = index::plan(&b);
    if dry_run {
        return out::json(
            &json!({"command": "index", "bundle": b.root, "dry_run": true, "indexes": plan, "count": plan.len()}),
        );
    }
    let mut written = vec![];
    for w in &plan {
        if w.action == index::Action::Unchanged {
            continue;
        }
        let p = akb_okf::fs::write_file(&b.root, &w.path, &w.contents)
            .map_err(|e| OkfError::io(format!("write {}: {e}", w.path)))?;
        written.push(p.display().to_string());
    }
    out::json(
        &json!({"command": "index", "bundle": b.root, "indexes_written": written, "unchanged": plan.iter().filter(|w| w.action == index::Action::Unchanged).map(|w| &w.path).collect::<Vec<_>>(), "count": written.len()}),
    )
}

pub fn list(bundle: &str, now: Instant) -> CmdResult {
    let b = load(bundle)?;
    let concepts: Vec<Value> = b
        .concepts
        .iter()
        .map(|c| {
            let fm = &c.frontmatter;
            json!({
                "id": c.id,
                "type": c.type_name(),
                "title": fm.title().unwrap_or_default(),
                "status": fm.effective_status(),
                "trust_tier": fm.trust_tier(),
                "stale": fm.is_stale(now),
            })
        })
        .collect();
    out::json(
        &json!({"command": "list", "bundle": b.root, "concepts": concepts, "count": concepts.len(), "non_concepts": b.non_concepts.iter().map(|n| &n.path).collect::<Vec<_>>()}),
    )
}

/// Full JSON view of one concept.
pub fn concept_json(b: &Bundle, c: &akb_okf::Concept, now: Instant) -> Value {
    let fm = &c.frontmatter;
    let mut o = Map::new();
    o.insert("id".into(), json!(c.id));
    o.insert(
        "path".into(),
        json!(c.abs_path.clone().unwrap_or_else(|| c.path.clone())),
    );
    o.insert("type".into(), json!(c.type_name()));
    o.insert("title".into(), json!(fm.title().unwrap_or_default()));
    o.insert(
        "description".into(),
        json!(fm.description().unwrap_or_default()),
    );
    o.insert("resource".into(), json!(fm.resource().unwrap_or_default()));
    o.insert("tags".into(), json!(fm.tags()));
    o.insert("status".into(), json!(fm.effective_status()));
    o.insert("current".into(), json!(fm.is_current()));
    let trust = fm.trust();
    o.insert("trust_tier".into(), json!(trust.tier));
    o.insert("trust".into(), json!(trust));
    o.insert("stale".into(), json!(fm.is_stale(now)));
    o.insert("freshness".into(), json!(fm.freshness(now)));
    if let Some(g) = fm.generated() {
        o.insert("generated".into(), json!(g));
    }
    let v = fm.verified();
    if !v.is_empty() {
        o.insert("verified".into(), json!(v));
    }
    if let Some(s) = fm.stale_after() {
        o.insert("stale_after".into(), json!(s));
    }
    if let Some(s) = fm.superseded_by() {
        o.insert("superseded_by".into(), json!(s));
        o.insert(
            "successor_chain".into(),
            json!(graph::successor_chain(b, &c.id)),
        );
    }
    let s = fm.sources();
    if !s.is_empty() {
        o.insert("sources".into(), json!(s));
    }
    if let Some(w) = fm.usage_window() {
        o.insert("usage_window".into(), json!(w));
    }
    if let Some(r) = fm.runtime() {
        o.insert("runtime".into(), json!(r));
    }
    let p = fm.parameters();
    if !p.is_empty() {
        o.insert("parameters".into(), json!(p));
    }
    if let Some(x) = fm.computation() {
        o.insert("computation".into(), json!(x));
    }
    if let Some(x) = fm.executor() {
        o.insert("executor".into(), json!(x));
    }
    if let Some(x) = fm.attester() {
        o.insert("attester".into(), json!(x));
    }
    if fm.is_attested_computation() {
        let att = b.attestability(c);
        o.insert("attestable".into(), json!(att.attestable));
        o.insert("attestability".into(), json!(att));
        let a = akb_okf::markdown::analyse(&c.body);
        if let Some(code) = akb_okf::markdown::computation_section(&a)
            .and_then(|s| s.computation(b.legacy_fallbacks()).cloned())
        {
            o.insert("inline_computation".into(), json!(code));
        }
    }
    o.insert("frontmatter".into(), Value::Object(fm.raw.clone()));
    o.insert("body".into(), json!(c.body));
    Value::Object(o)
}

pub fn show(bundle: &str, id: &str, format: ShowFormat, now: Instant) -> CmdResult {
    let b = load(bundle)?;
    let cid = crate::extcmd::concept_id(&b, id)?;
    let c = b
        .get(&cid)
        .ok_or_else(|| crate::extcmd::concept_not_found(id))?;
    match format {
        ShowFormat::Json => out::json(
            &json!({"command": "show", "bundle": b.root, "concept": concept_json(&b, c, now)}),
        ),
        ShowFormat::Jsonld => out::json(&crate::extcmd::concept_jsonld(&b, c, now)?),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn search_cmd(
    bundle: &str,
    f: search::Filters,
    query: Option<String>,
    limit: usize,
    now: Instant,
) -> CmdResult {
    let b = load(bundle)?;
    if let Some(q) = query {
        let hits = search::rank(&b, &q, &f, now, limit);
        let results: Vec<Value> = hits
            .iter()
            .filter_map(|h| b.get(&h.id).map(|c| json!({"id": c.id, "type": c.type_name(), "title": c.frontmatter.title().unwrap_or_default(), "score": h.score, "trust_tier": c.frontmatter.trust_tier(), "status": c.frontmatter.effective_status()})))
            .collect();
        return out::json(
            &json!({"command": "search", "bundle": b.root, "query": q, "filters": f, "results": results, "count": results.len()}),
        );
    }
    let results: Vec<Value> = search::search(&b, &f, now).iter().map(|c| json!({"id": c.id, "type": c.type_name(), "title": c.frontmatter.title().unwrap_or_default()})).collect();
    out::json(
        &json!({"command": "search", "bundle": b.root, "filters": f, "results": results, "count": results.len()}),
    )
}

pub fn parse_trust(s: Option<String>) -> Option<TrustTier> {
    s.as_deref().and_then(TrustTier::parse)
}

pub fn backlinks(bundle: &str, id: &str) -> CmdResult {
    let b = load(bundle)?;
    let cid = crate::extcmd::concept_id(&b, id)?;
    let links = graph::backlinks(&b, &cid).unwrap_or_default();
    out::json(
        &json!({"command": "backlinks", "bundle": b.root, "concept_id": cid, "backlinks": links, "count": links.len()}),
    )
}

pub fn graph_cmd(bundle: &str, format: GraphFormat, typed: bool) -> CmdResult {
    let b = load(bundle)?;
    let g = graph::build(&b);
    let typed_edges = if typed {
        crate::extcmd::typed_edges(&b)?
    } else {
        vec![]
    };
    match format {
        GraphFormat::Json => {
            let s = g.stats();
            let mut v = json!({
                "command": "graph",
                "bundle": b.root,
                "nodes": g.nodes,
                "edges": g.edges,
                "node_count": s.node_count,
                "edge_count": s.edge_count,
                "isolated": s.isolated,
                "max_backlinks": s.max_backlinks,
                "density_pct": s.density_pct,
            });
            if typed {
                v["typed_edges"] = json!(typed_edges);
            }
            out::json(&v)
        }
        GraphFormat::Dot => {
            let mut s = String::from(
                "digraph okf {\n  rankdir=LR;\n  node [shape=box, fontname=\"Helvetica\"];\n",
            );
            for n in &g.nodes {
                s.push_str(&format!(
                    "  {} [label={}];\n",
                    q(&n.id),
                    q(&format!("{}\n({})", n.id, n.type_name))
                ));
            }
            for e in &g.edges {
                let kinds: Vec<String> = e
                    .kinds
                    .iter()
                    .map(|k| {
                        serde_json::to_value(k)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_string))
                            .unwrap_or_default()
                    })
                    .collect();
                s.push_str(&format!(
                    "  {} -> {} [label={}];\n",
                    q(&e.from),
                    q(&e.to),
                    q(&kinds.join(","))
                ));
            }
            for e in &typed_edges {
                if let (Some(f), Some(t), Some(r)) =
                    (e["from"].as_str(), e["to"].as_str(), e["rel"].as_str())
                {
                    s.push_str(&format!(
                        "  {} -> {} [label={}, style=dashed];\n",
                        q(f),
                        q(t),
                        q(r)
                    ));
                }
            }
            s.push_str("}\n");
            out::text(&s)
        }
        GraphFormat::Mermaid => {
            let id = |s: &str| format!("n{:x}", fxhash(s));
            let mut s = String::from("flowchart LR\n");
            for n in &g.nodes {
                s.push_str(&format!(
                    "  {}[\"{}\"]\n",
                    id(&n.id),
                    n.id.replace('"', "'")
                ));
            }
            for e in &g.edges {
                s.push_str(&format!("  {} --> {}\n", id(&e.from), id(&e.to)));
            }
            for e in &typed_edges {
                if let (Some(f), Some(t), Some(r)) =
                    (e["from"].as_str(), e["to"].as_str(), e["rel"].as_str())
                {
                    s.push_str(&format!("  {} -. {} .-> {}\n", id(f), r, id(t)));
                }
            }
            out::text(&s)
        }
    }
}

fn q(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

fn fxhash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}
