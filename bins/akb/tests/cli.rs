// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! End-to-end tests of the `akb` binary: JSON envelopes, exit codes and the
//! okfcli command surface (ported from okfcli `cmd/okf/main_test.go`), plus
//! the extension commands.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const NOW: &str = "2026-07-01T00:00:00Z";

fn akb(args: &[&str]) -> (i32, Value, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args(args)
        .env("AKB_NOW", NOW)
        .env("AKB_DAEMON", "off")
        .env_remove("PI_SESSION_ID")
        .output()
        .expect("run akb");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let json = serde_json::from_str(&stdout).unwrap_or(Value::Null);
    (out.status.code().unwrap_or(-1), json, stdout)
}

fn testdata(p: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join(p)
        .display()
        .to_string()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

fn temp_copy(name: &str) -> (tempfile::TempDir, String) {
    let d = tempfile::tempdir().unwrap();
    let dst = d.path().join("b");
    copy_dir(Path::new(&testdata(name)), &dst);
    (d, dst.display().to_string())
}

#[test]
fn usage_errors_are_envelopes_with_exit_4() {
    for args in [
        vec!["bogus"],
        vec!["validate"],
        vec!["index", "./x", "--check"],
        vec!["show", "--nope", "x", "y"],
        vec!["validate", "x", "--format", "xml"],
    ] {
        let (code, v, _) = akb(&args);
        assert_eq!(code, 4, "{args:?}");
        assert_eq!(v["error"]["kind"], "usage", "{args:?}");
        assert_eq!(v["error"]["code"], 400);
        assert_eq!(v["error"]["reason"], "usageError");
    }
}

#[test]
fn missing_bundle_is_io_exit_2() {
    let (code, v, _) = akb(&["validate", "/definitely/not/here"]);
    assert_eq!(code, 2);
    assert_eq!(v["error"]["kind"], "io");
}

#[test]
fn unknown_promote_rule_is_usage_even_with_exit_zero() {
    let (code, v, _) = akb(&[
        "validate",
        &testdata("okfcli-valid"),
        "--promote",
        "okf/nope/x",
        "--exit-zero",
    ]);
    assert_eq!(code, 4);
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("okf/nope/x")
    );
}

#[test]
fn validate_reference_bundles() {
    for b in [
        "upstream/acme_retail",
        "upstream/crypto_bitcoin",
        "upstream/ga4",
        "upstream/stackoverflow",
        "okfcli-valid",
    ] {
        let (code, v, _) = akb(&["validate", &testdata(b)]);
        assert_eq!(code, 0, "{b}: {v}");
        assert_eq!(v["valid"], true);
        assert_eq!(v["errors"], 0);
        assert_eq!(v["command"], "validate");
    }
}

#[test]
fn promotion_changes_exit_code_only() {
    let b = testdata("upstream/acme_retail");
    let (code, v, _) = akb(&[
        "validate",
        &b,
        "--promote",
        "okf/sources/footnote-unreferenced",
    ]);
    assert_eq!(code, 1);
    assert_eq!(v["valid"], true, "report is unchanged");
    let (code, _, _) = akb(&[
        "validate",
        &b,
        "--promote",
        "okf/sources/footnote-unreferenced",
        "--exit-zero",
    ]);
    assert_eq!(code, 0);
    let (code, _, _) = akb(&["lint", &b, "--promote", "okf/sources/footnote-unreferenced"]);
    assert_eq!(code, 1);
}

#[test]
fn non_concept_markdown_is_a_finding_not_a_load_failure() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("index.md"), "# Demo\n").unwrap();
    std::fs::write(d.path().join("README.md"), "# Demo project\n").unwrap();
    let p = d.path().display().to_string();
    let (code, v, _) = akb(&["validate", &p]);
    assert_eq!(code, 0, "OKF v0.3 §3.2: skipped, not rejected");
    assert!(
        v["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["rule"] == "okf/bundle/not-a-concept" && f["path"] == "README.md")
    );
    // Under v0.2 severities (okfcli behaviour) it fails.
    let (code, _, _) = akb(&["validate", &p, "--okf-version", "0.2"]);
    assert_eq!(code, 1);
}

#[test]
fn sarif_output() {
    let (code, v, _) = akb(&[
        "validate",
        &testdata("upstream/stackoverflow"),
        "--format",
        "sarif",
        "--exit-zero",
    ]);
    assert_eq!(code, 0);
    assert_eq!(v["version"], "2.1.0");
    let results = v["runs"][0]["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert!(results[0]["locations"][0]["physicalLocation"]["region"]["startLine"].is_number());
}

#[test]
fn inspection_commands() {
    let b = testdata("upstream/acme_retail");
    let (_, v, _) = akb(&["list", &b]);
    assert_eq!(v["count"], 9);
    let (_, v, _) = akb(&["show", &b, "computations/revenue-ytd"]);
    assert_eq!(v["concept"]["trust_tier"], "human-reviewed");
    assert_eq!(v["concept"]["attestable"], true);
    assert_eq!(v["concept"]["frontmatter"]["runtime"], "bigquery");
    let (code, v, _) = akb(&["show", &b, "nope"]);
    assert_eq!(code, 1);
    assert_eq!(v["error"]["kind"], "validation");
    let (_, v, _) = akb(&["search", &b, "--type", "metric"]);
    assert!(v["count"].as_u64().unwrap() >= 2);
    let (_, v, _) = akb(&["search", &b, "-q", "gross margin", "--limit", "2"]);
    assert_eq!(v["results"].as_array().unwrap().len(), 2);
    let (_, v, _) = akb(&["backlinks", &b, "metrics/revenue"]);
    assert!(v["count"].as_u64().unwrap() >= 1);
    let (_, v, _) = akb(&["graph", &b]);
    assert!(v["edge_count"].as_u64().unwrap() > 0);
    let (_, v, _) = akb(&["describe", &b]);
    assert_eq!(v["okf_version"], "0.3");
}

#[test]
fn init_template_and_index() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("kb").display().to_string();
    let (code, v, _) = akb(&["init", &p, "--title", "KB", "--log", "--aixf", "kb"]);
    assert_eq!(code, 0, "{v}");
    let (code, v, _) = akb(&["init", &p]);
    assert_eq!(
        (code, v["error"]["kind"].as_str()),
        (1, Some("validation")),
        "existing dir: {v}"
    );
    let (_, v, _) = akb(&["template", "--type", "Table"]);
    let md = v["markdown"].as_str().unwrap();
    std::fs::write(d.path().join("kb/tables/orders.md"), md).unwrap();
    let (_, v, _) = akb(&["index", &p, "--dry-run"]);
    assert!(
        v["indexes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["path"] == "tables/index.md" && i["action"] == "create")
    );
    let (code, _, _) = akb(&["index", &p]);
    assert_eq!(code, 0);
    let root = std::fs::read_to_string(d.path().join("kb/index.md")).unwrap();
    assert!(
        root.starts_with("---\nokf_version: \"0.3\"\ntitle: \"KB\"\n---\n"),
        "{root}"
    );
    let (code, v, _) = akb(&["validate", &p, "--aixf"]);
    assert_eq!(code, 0, "{v}");
}

#[test]
fn schema_is_complete() {
    let (_, v, _) = akb(&["schema"]);
    let names: Vec<&str> = v["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    for want in [
        "schema",
        "describe",
        "template",
        "init",
        "validate",
        "lint",
        "index",
        "list",
        "show",
        "search",
        "backlinks",
        "graph",
        "version",
        "aixf",
        "linkml",
        "rdf",
        "sparql",
        "shacl",
        "ontology",
        "memory",
        "mcp",
    ] {
        assert!(names.contains(&want), "missing {want}");
    }
    let (_, v, _) = akb(&["schema", "validate"]);
    let promote = v["flags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "promote")
        .unwrap();
    assert_eq!(promote["repeatable"], true);
    assert!(
        promote["values"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x == "okf/links/broken")
    );
    let (_, v, _) = akb(&["schema", "index"]);
    assert_eq!(v["side_effects"]["unless"], "--dry-run");
    let (_, v, _) = akb(&["schema", "rules"]);
    assert!(
        v["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "aixf/links/not-mirrored")
    );
    let (_, v, _) = akb(&["schema", "concept"]);
    assert_eq!(v["okf_version"], "0.3");
}

#[test]
fn extensions_aixf_linkml() {
    let (_, v, _) = akb(&["aixf", "level", &testdata("aixf-examples")]);
    assert_eq!(v["report"]["level"], 3);
    let (code, v, _) = akb(&["linkml", "validate", &testdata("aixf-examples")]);
    assert_eq!((code, v["schema"].as_str()), (0, Some("aixf")));
    let (_, _, text) = akb(&["linkml", "schema", "okf", "--format", "shacl"]);
    assert!(text.contains("sh:NodeShape"));
    let (_, v, _) = akb(&[
        "aixf",
        "resolve",
        &testdata("aixf-federation/federation.ai-xf.yaml"),
        "--from",
        "household",
        "customers",
    ]);
    assert_eq!(v["resolution"]["step"], "own-id");
}

#[test]
fn extensions_rdf_sparql_shacl_ontology() {
    let (_tmp, b) = temp_copy("upstream/acme_retail");
    let q = "SELECT ?t WHERE { ?c a okf:AttestedComputation ; dcterms:title ?t } ORDER BY ?t";
    let (_, ox, _) = akb(&["sparql", &b, q]);
    let (_, gr, _) = akb(&["sparql", &b, q, "--engine", "grafeo"]);
    assert_eq!(ox["results"]["bindings"].as_array().unwrap().len(), 2);
    assert_eq!(ox["results"], gr["results"]);
    let (code, v, _) = akb(&["shacl", &b]);
    assert_eq!((code, &v["report"]["conforms"]), (0, &Value::Bool(true)));
    let (_, _, ttl) = akb(&["rdf", "export", &b]);
    assert!(ttl.contains("okf:Bundle"));
    let (code, _, _) = akb(&["ontology", "import", &b, "dcat"]);
    assert_eq!(code, 0);
    let (code, _, _) = akb(&["ontology", "map", &b, "BigQuery Table", "dcat:Dataset"]);
    assert_eq!(code, 0);
    let (code, v, _) = akb(&["ontology", "map", &b, "Metric", "dcat:NoSuchClass"]);
    assert_ne!(code, 0, "{v}");
    let (_, v, _) = akb(&["sparql", &b, "SELECT ?c WHERE { ?c a dcat:Dataset }"]);
    assert_eq!(v["results"]["bindings"].as_array().unwrap().len(), 1);
    let (_, v, _) = akb(&["ontology", "check", &b]);
    assert!(v["coverage"]["coverage_pct"].as_f64().unwrap() > 0.0);
}

#[test]
fn ontology_builtins_lists_each_and_import_works_for_each() {
    let (code, v, _) = akb(&["ontology", "builtins"]);
    assert_eq!(code, 0);
    assert_eq!(v["command"], "ontology builtins");
    let builtins = v["builtins"].as_array().unwrap();
    assert_eq!(v["count"].as_u64(), Some(builtins.len() as u64));
    // The gzip-compressed built-ins are listed and imported like the others.
    for name in ["d3fend", "swo"] {
        assert!(builtins.iter().any(|b| b["name"] == name), "{name}");
    }
    let d = tempfile::tempdir().unwrap();
    let b = d.path().join("b").display().to_string();
    assert_eq!(akb(&["init", &b]).0, 0);
    for builtin in builtins {
        let name = builtin["name"].as_str().unwrap();
        // Curated and vendored built-ins report their file's SPDX licence; generated ones none.
        let generated = builtin["origin"] == "generated";
        assert_eq!(builtin["license"].is_string(), !generated, "{builtin}");
        assert!(builtin["source"].is_string(), "{builtin}");
        let (code, v, out) = akb(&["ontology", "import", &b, name]);
        assert_eq!(code, 0, "{name}: {out}");
        assert_eq!(v["ontology"]["prefix"], name);
        assert_eq!(v["ontology"]["iri"], builtin["namespace"], "{name}");
        assert!(
            v["ontology"]["classes"].as_u64().unwrap() >= 2,
            "{name}: {out}"
        );
    }
    let (_, v, _) = akb(&["ontology", "list", &b]);
    assert_eq!(v["ontologies"].as_array().unwrap().len(), builtins.len());
    // The help and the error of an unknown source name every built-in.
    let out = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args(["ontology", "import", "--help"])
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let (code, v, _) = akb(&["ontology", "import", &b, "no-such-ontology"]);
    assert_ne!(code, 0);
    let message = v["error"]["message"].as_str().unwrap();
    for builtin in builtins {
        let name = builtin["name"].as_str().unwrap();
        assert!(help.contains(name), "help lacks {name}: {help}");
        assert!(message.contains(name), "error lacks {name}: {message}");
    }
}

/// A bundle with one concept that uses `testdata/linkml/service.linkml.yaml`.
fn service_bundle(dir: &Path, frontmatter: &str) -> String {
    std::fs::create_dir_all(dir.join("services")).unwrap();
    std::fs::write(dir.join("index.md"), "---\nokf_version: \"0.3\"\n---\n").unwrap();
    std::fs::write(
        dir.join("services/checkout.md"),
        format!("---\ntype: Service\ntitle: Checkout\n{frontmatter}---\n\nText.\n"),
    )
    .unwrap();
    dir.display().to_string()
}

#[test]
fn custom_schema_projects_and_validates() {
    let d = tempfile::tempdir().unwrap();
    let schema = testdata("linkml/service.linkml.yaml");
    let good = service_bundle(&d.path().join("good"), "tier: gold\nreplicas: 3\n");
    let bad = service_bundle(&d.path().join("bad"), "tier: bronze\n");

    let (_, _, ttl) = akb(&["rdf", "export", &good, "--linkml", &schema]);
    assert!(ttl.contains("svc:tier \"gold\""), "{ttl}");
    let (_, _, ttl) = akb(&["rdf", "export", &good]);
    assert!(ttl.contains("okfx:tier \"gold\""), "{ttl}");

    let q = "SELECT ?s WHERE { ?s svc:tier \"gold\" }";
    let (code, v, _) = akb(&["sparql", &good, q, "--linkml", &schema]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["results"]["bindings"].as_array().unwrap().len(), 1);

    let shacl = |b: &str| akb(&["shacl", b, "--linkml", &schema]).1["report"]["violations"].clone();
    assert_eq!((shacl(&good), shacl(&bad)), (0.into(), 1.into()));

    // Generated shapes, given back as a file, accept the same data.
    let shapes = d.path().join("service.shacl.ttl");
    let (_, _, ttl) = akb(&["linkml", "schema", &schema, "--format", "shacl"]);
    std::fs::write(&shapes, ttl).unwrap();
    let shapes = shapes.display().to_string();
    for s in [None, Some(shapes.as_str())] {
        let mut args = vec!["validate", &good, "--linkml", &schema, "--shacl"];
        args.extend(s);
        let (code, v, _) = akb(&args);
        assert_eq!((code, &v["errors"]), (0, &0.into()), "{v}");
        args[1] = &bad;
        let (code, v, _) = akb(&args);
        assert_eq!(code, 1, "{v}");
    }
}

#[test]
fn rels_declared_by_the_bundle_are_not_reported() {
    let d = tempfile::tempdir().unwrap();
    let write = |p: &str, text: &str| {
        let p = d.path().join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "manifest.ai-xf.yaml",
        "ai-xf: \"0.6\"\nname: shop\nnamespace: shop\nvocabularies:\n  rels: vocab/rels.json\n",
    );
    write(
        "vocab/rels.json",
        r#"{"values": [{"name": "runs-as", "inverse": "runs"}]}"#,
    );
    write("index.md", "---\nokf_version: \"0.3\"\n---\n");
    write(
        "account.md",
        "---\ntype: Account\nid: account\ntitle: Account\nlinks:\n  - {rel: runs, to: checkout}\n---\n\nText.\n",
    );
    write(
        "checkout.md",
        "---\ntype: Service\nid: checkout\ntitle: Checkout\nlinks:\n  - {rel: runs-as, to: account}\n  - {rel: guarded-by, to: account}\n---\n\nText.\n",
    );
    let bundle = d.path().display().to_string();
    let (_, v, _) = akb(&["validate", &bundle, "--aixf", "--linkml", "aixf", "--shacl"]);
    let about_rels: Vec<&Value> = v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| {
            let m = f["message"].as_str().unwrap();
            m.contains("non-core rel") || m.contains("RelationshipType") || m.contains("#rel")
        })
        .collect();
    // One finding each from AI-XF, LinkML and SHACL, all about the undeclared rel.
    let mut rules: Vec<&str> = about_rels
        .iter()
        .map(|f| f["rule"].as_str().unwrap())
        .collect();
    rules.sort_unstable();
    assert_eq!(
        rules,
        [
            "aixf/links/unknown-rel",
            "okf/linkml/warning",
            "okf/shacl/warning"
        ],
        "{about_rels:#?}"
    );
    assert!(about_rels.iter().all(|f| f["concept_id"] == "checkout"));
}

#[test]
fn memory_commands() {
    let d = tempfile::tempdir().unwrap();
    let m = d.path().join("mem").display().to_string();
    let (code, _, _) = akb(&["memory", "init", &m, "--namespace", "t"]);
    assert_eq!(code, 0);
    let (code, v, _) = akb(&[
        "memory",
        "remember",
        &m,
        "--title",
        "Canary deploys reduce incidents",
        "--content",
        "Seen in Q2.",
        "--source",
        "https://wiki/q2",
    ]);
    assert_eq!(code, 0, "{v}");
    let id = v["memory"]["id"].as_str().unwrap().to_string();
    let (_, v, _) = akb(&["memory", "recall", &m, "canary"]);
    assert_eq!(v["results"][0]["id"], id.as_str());
    let (_, v, _) = akb(&["memory", "verify", &m, &id, "--by", "human:jane"]);
    assert_eq!(v["memory"]["trust_tier"], "human-reviewed");
    let (code, v, _) = akb(&["memory", "verify", &m, &id, "--by", "Jane Doe"]);
    assert_eq!((code, v["error"]["kind"].as_str()), (4, Some("usage")));
    let (_, _, md) = akb(&["memory", "context", &m, "--raw"]);
    assert!(md.contains("Canary deploys reduce incidents"));
    let (_, v, _) = akb(&["memory", "install", &m, "--harness", "codex"]);
    assert!(
        v["files"][0]["append"]
            .as_str()
            .unwrap()
            .contains("mcp_servers.akb-memory")
    );
    let (code, v, _) = akb(&["validate", &m, "--aixf"]);
    assert_eq!(code, 0, "{v}");
}

#[test]
fn mcp_stdio_roundtrip() {
    use std::io::{BufRead, BufReader, Write};
    let mut child = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args([
            "mcp",
            "--bundle",
            &testdata("upstream/acme_retail"),
            "--read-only",
        ])
        .env("AKB_DAEMON", "off")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut call = |msg: Value| -> Value {
        if msg.get("id").is_none() {
            writeln!(stdin, "{msg}").unwrap();
            return Value::Null;
        }
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
    };
    let init = call(
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "akb");
    call(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let tools = call(serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"okf_search") && names.contains(&"sparql_query"));
    assert!(
        !names.contains(&"memory_remember"),
        "read-only hides writers"
    );
    let r = call(
        serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "okf_get", "arguments": {"id": "computations/revenue-ytd"}}}),
    );
    assert_eq!(
        r["result"]["structuredContent"]["ref"],
        "acme_retail/computations/revenue-ytd"
    );
    let r = call(
        serde_json::json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "sparql_query", "arguments": {"query": "ASK { ?c a okf:AttestedComputation }"}}}),
    );
    assert_eq!(r["result"]["structuredContent"]["boolean"], true);
    drop(call);
    drop(stdin);
    let _ = child.wait();
}

#[test]
fn mcp_tool_lists() {
    let (code, v, _) = akb(&[
        "mcp",
        "--tools",
        "okf_get,memory_*",
        "--deny-tools",
        "memory_forget",
        "--list-tools",
    ]);
    assert_eq!(code, 0, "{v}");
    let names: Vec<&str> = v["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"okf_get") && names.contains(&"memory_recall"));
    assert!(!names.contains(&"memory_forget") && !names.contains(&"sparql_query"));

    // A misspelt --tools name stops the server instead of hiding the tool; an unknown
    // --deny-tools name (perhaps a newer akb's tool) is only a warning.
    let (code, _, _) = akb(&["mcp", "--tools", "sparql_qurey"]);
    assert_eq!(code, 4);
    let (code, _, _) = akb(&["mcp", "--deny-tools", "sparql_qurey", "--list-tools"]);
    assert_eq!(code, 0);
}

#[test]
fn mcp_security_guards() {
    use std::io::{BufRead, BufReader, Write};
    let d = tempfile::tempdir().unwrap();
    let mem = d.path().join("mem");
    let mem_s = mem.display().to_string();
    akb(&["memory", "init", &mem_s]);
    akb(&[
        "memory",
        "remember",
        &mem_s,
        "--title",
        "A claim",
        "--content",
        "x",
    ]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args(["mcp", "--memory", &mem_s])
        .env("AKB_DAEMON", "off")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let init = serde_json::json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    writeln!(stdin, "{init}").unwrap();
    let _ = lines.next();
    writeln!(
        stdin,
        "{}",
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .unwrap();
    let mut id = 0;
    let mut call = |name: &str, args: Value| -> Value {
        id += 1;
        let msg = serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap()["result"].clone()
    };
    // An agent cannot verify as a human.
    let r = call(
        "memory_verify",
        serde_json::json!({"id": "a-claim", "by": "human:mallory"}),
    );
    assert_eq!(r["isError"], true, "{r}");
    // Nor write outside the configured roots.
    let outside = d.path().join("elsewhere").display().to_string();
    let r = call(
        "memory_remember",
        serde_json::json!({"bundle": outside, "title": "t", "content": "c"}),
    );
    assert_eq!(r["isError"], true, "{r}");
    assert!(!d.path().join("elsewhere").exists());
    // Machine verification is fine.
    let r = call(
        "memory_verify",
        serde_json::json!({"id": "a-claim", "by": "process:checker"}),
    );
    assert_eq!(
        r["structuredContent"]["trust_tier"], "machine-confirmed",
        "{r}"
    );
    drop(call);
    drop(stdin);
    let _ = child.wait();
}

#[test]
fn new_vocab_version_and_level_claim() {
    let d = tempfile::tempdir().unwrap();
    let k = d.path().join("k").display().to_string();
    let (code, _, _) = akb(&[
        "init",
        &k,
        "--aixf",
        "k",
        "--log",
        "--bundle-version",
        "0.1.0",
    ]);
    assert_eq!(code, 0);
    assert!(
        std::fs::read_to_string(d.path().join("k/index.md"))
            .unwrap()
            .contains("x-akb-version: \"0.1.0\"")
    );
    let (code, v, _) = akb(&["init", &format!("{k}2"), "--bundle-version", "one"]);
    assert_eq!((code, v["error"]["kind"].as_str()), (4, Some("usage")));
    let (code, v, _) = akb(&[
        "new",
        &k,
        "specs/a.md",
        "--type",
        "Specification",
        "--title",
        "A",
        "--description",
        "d",
        "--tag",
        "x",
        "--body",
        "Spec A.",
    ]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["id"], "a");
    assert_eq!(v["findings"].as_array().unwrap().len(), 0, "{v}");
    let (code, v, _) = akb(&[
        "new",
        &k,
        "specs/b.md",
        "--type",
        "Specification",
        "--title",
        "B",
        "--description",
        "d",
        "--tag",
        "x",
        "--link",
        "references:a",
        "--set",
        "x-k-owner=team:docs",
        "--body",
        "Spec B.",
    ]);
    assert_eq!(code, 0, "{v}");
    let b = std::fs::read_to_string(d.path().join("k/specs/b.md")).unwrap();
    assert!(
        b.contains("- references: [A](a.md)") && b.contains("x-k-owner: team:docs"),
        "{b}"
    );
    assert!(
        std::fs::read_to_string(d.path().join("k/log.md"))
            .unwrap()
            .contains("**Creation**: [B](specs/b.md)")
    );
    let (code, _, _) = akb(&["new", &k, "specs/a.md", "--type", "Specification"]);
    assert_eq!(code, 1, "refuses to overwrite");
    let (code, _, _) = akb(&[
        "new",
        &k,
        "specs/c.md",
        "--type",
        "Specification",
        "--link",
        "references:nope",
    ]);
    assert_eq!(code, 1, "link target must exist");
    let (code, _, _) = akb(&["new", &k, "../escape.md", "--type", "X"]);
    assert_eq!(code, 4);
    let (code, _, _) = akb(&["aixf", "vocab", &k, "--write"]);
    assert_eq!(code, 0);
    let (_, v, _) = akb(&["aixf", "level", &k, "--write-manifest"]);
    assert_eq!(v["report"]["level"], 3, "{v}");
    assert!(
        std::fs::read_to_string(d.path().join("k/manifest.ai-xf.yaml"))
            .unwrap()
            .contains("conformance: 3")
    );
}

#[test]
fn knowledge_bundle_is_valid_level_3_with_full_ontology() {
    let k = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../knowledge")
        .display()
        .to_string();
    let (code, v, _) = akb(&["validate", &k, "--aixf", "--linkml", "aixf", "--shacl"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(
        (v["errors"].as_u64(), v["warnings"].as_u64()),
        (Some(0), Some(0)),
        "{v}"
    );
    let (_, v, _) = akb(&["aixf", "level", &k]);
    assert_eq!(v["report"]["level"], 3);
    let (_, v, _) = akb(&["ontology", "check", &k]);
    assert_eq!(v["coverage"]["coverage_pct"], 100.0);
    let (_, v, _) = akb(&["show", &k, "computations/concepts-by-type"]);
    assert_eq!(v["concept"]["attestable"], true);
}

#[test]
fn jsonld_show_rdf_export_and_linkml_context() {
    let k = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../knowledge")
        .display()
        .to_string();
    // `show` defaults to the JSON view.
    let (code, v, _) = akb(&["show", &k, "components/akb-rdf"]);
    assert_eq!((code, &v["command"]), (0, &Value::from("show")), "{v}");
    assert_eq!(v["concept"]["id"], "components/akb-rdf");

    // `show --format jsonld`: the concept node with the ontology-mapped class
    // (knowledge/ maps Software Component to schema:SoftwareSourceCode).
    let (code, v, _) = akb(&["show", &k, "components/akb-rdf", "--format", "jsonld"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["@context"]["@vocab"], "https://w3id.org/okf/ext#");
    assert_eq!(v["@context"]["bundle"], "urn:okf:akb/");
    assert_eq!(v["@id"], "bundle:components/akb-rdf");
    let types: Vec<&str> = v["@type"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    assert!(types.contains(&"okf:Concept"), "{types:?}");
    assert!(
        types.contains(&"https://schema.org/SoftwareSourceCode"),
        "{types:?}"
    );
    assert_eq!(v["title"], "akb-rdf");
    assert_eq!(v["okf:conceptId"], "components/akb-rdf");

    // Unknown concept: validation envelope, exit 1.
    let (code, v, _) = akb(&["show", &k, "nope", "--format", "jsonld"]);
    assert_eq!((code, &v["error"]["kind"]), (1, &Value::from("validation")));

    // `rdf export --format jsonld`: the whole projection, ontology types included.
    let (code, v, _) = akb(&["rdf", "export", &k, "--format", "jsonld"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["@context"]["schema"], "https://schema.org/");
    let graph = v["@graph"].as_array().unwrap();
    let node = graph
        .iter()
        .find(|n| n["@id"] == "bundle:components/akb-rdf")
        .expect("concept node");
    assert!(
        node["@type"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "schema:SoftwareSourceCode"),
        "{node}"
    );
    assert!(graph.iter().any(|n| n["@type"] == "okf:Bundle"));

    // `linkml schema --format jsonld-context`.
    let (code, v, _) = akb(&["linkml", "schema", "okf", "--format", "jsonld-context"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["@context"]["okf"], "https://w3id.org/okf/ns#");
    assert_eq!(v["@context"]["Concept"]["@id"], "okf:Concept");
    let (code, v, _) = akb(&["linkml", "schema", "aixf", "--format", "jsonld-context"]);
    assert_eq!(code, 0, "{v}");
    assert!(v["@context"].as_object().unwrap().contains_key("aixf"));

    // `akb schema` names the formats.
    let (_, v, _) = akb(&["schema", "show"]);
    assert_eq!(v["stdout"], "json|jsonld");
    let (_, v, _) = akb(&["schema", "rdf export"]);
    assert_eq!(v["stdout"], "turtle|ntriples|jsonld");
}

#[test]
fn memory_concurrent_processes_and_if_match() {
    let d = tempfile::tempdir().unwrap();
    let m = d.path().join("mem").display().to_string();
    let (code, _, _) = akb(&["memory", "init", &m, "--namespace", "t"]);
    assert_eq!(code, 0);
    // Separate processes race for the same id and the same log.
    let procs: Vec<_> = (0..8)
        .map(|i| {
            Command::new(env!("CARGO_BIN_EXE_akb"))
                .args([
                    "memory",
                    "remember",
                    &m,
                    "--title",
                    "Same claim",
                    "--content",
                    &format!("from process {i}"),
                ])
                .env("AKB_NOW", NOW)
                .env("AKB_LOCK_TIMEOUT_MS", "60000")
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let mut ids = std::collections::HashSet::new();
    for p in procs {
        let out = p.wait_with_output().unwrap();
        assert!(out.status.success());
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        ids.insert(v["memory"]["id"].as_str().unwrap().to_string());
    }
    assert_eq!(ids.len(), 8, "duplicate ids: {ids:?}");
    let log = std::fs::read_to_string(Path::new(&m).join("log.md")).unwrap();
    assert_eq!(log.matches("* **Creation**").count(), 8);

    let (_, v, _) = akb(&["memory", "get", &m, "same-claim"]);
    let etag = v["memory"]["etag"].as_str().unwrap().to_string();
    let (code, _, _) = akb(&["memory", "update", &m, "same-claim", "--append", "x"]);
    assert_eq!(code, 0);
    let (code, v, _) = akb(&[
        "memory",
        "update",
        &m,
        "same-claim",
        "--append",
        "y",
        "--if-match",
        &etag,
    ]);
    assert_eq!((code, v["error"]["kind"].as_str()), (5, Some("conflict")));
}

/// A memory.yaml whose layers live under `root`, and an environment isolated from the user's.
fn scoped_env(root: &Path) -> (String, Vec<(&'static str, String)>) {
    let cfg = root.join("memory.yaml");
    let p = |s: &str| root.join(s).display().to_string();
    std::fs::write(
        &cfg,
        format!(
            "user: jb\nlayers:\n  - {{scope: session, path: '{}'}}\n  - {{scope: agent, path: '{}'}}\n  - {{scope: user, path: '{}'}}\n  - {{scope: global, path: '{}'}}\n",
            p("sessions/{session}"),
            p("agents/{agent}"),
            p("user"),
            p("global")
        ),
    )
    .unwrap();
    let env = vec![
        ("XDG_CONFIG_HOME", p("xdg-config")),
        ("XDG_DATA_HOME", p("xdg-data")),
        ("XDG_STATE_HOME", p("xdg-state")),
        ("AKB_MEMORY_CONFIG", cfg.display().to_string()),
        ("AKB_AGENT", "pi".into()),
        ("AKB_SESSION", "s1".into()),
    ];
    (cfg.display().to_string(), env)
}

fn akb_env(args: &[&str], env: &[(&str, String)]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args(args)
        .env("AKB_NOW", NOW)
        .env_remove("PI_SESSION_ID")
        .envs(env.iter().map(|(k, v)| (k, v.as_str())))
        .current_dir(env[0].1.rsplit_once('/').map(|x| x.0).unwrap_or("."))
        .output()
        .expect("run akb");
    (
        out.status.code().unwrap_or(-1),
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
    )
}

#[test]
fn memory_scoped_cli() {
    let d = tempfile::tempdir().unwrap();
    let (_, env) = scoped_env(d.path());
    let (code, v) = akb_env(&["memory", "layers"], &env);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["default_scope"], "session");
    assert_eq!(v["layers"][0]["namespace"], "session-s1");
    let rem = |b: &str, title: &str| {
        akb_env(
            &[
                "memory",
                "remember",
                b,
                "--title",
                title,
                "--content",
                "Uses canaries.",
            ],
            &env,
        )
    };
    let (code, v) = rem("@", "Deploys use canaries");
    assert_eq!(
        (code, v["memory"]["scope"].as_str()),
        (0, Some("session")),
        "{v}"
    );
    let (_, v) = rem("@user", "Deploys use canaries");
    assert_eq!(v["memory"]["ref"], "user-jb/deploys-use-canaries");
    // People may write global through the CLI.
    let (code, v) = rem("@global", "Org deploys need approval");
    assert_eq!(
        (code, v["memory"]["scope"].as_str()),
        (0, Some("global")),
        "{v}"
    );
    let (_, v) = akb_env(&["memory", "recall", "@", "canaries"], &env);
    assert_eq!(
        v["results"][0]["ref"], "session-s1/deploys-use-canaries",
        "{v}"
    );
    assert_eq!(v["results"][1]["ref"], "user-jb/deploys-use-canaries");
    // Ambiguous unqualified ref is a usage error.
    let (code, _) = akb_env(&["memory", "get", "@", "deploys-use-canaries"], &env);
    assert_eq!(code, 4);
    let (code, v) = akb_env(
        &[
            "memory",
            "promote",
            "@",
            "session-s1/deploys-use-canaries",
            "--to",
            "agent",
        ],
        &env,
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["promoted"]["ref"], "agent-pi/deploys-use-canaries");
    let (code, v) = akb_env(&["memory", "session", "end"], &env);
    assert_eq!(code, 0, "{v}");
    assert!(v["archived"].as_str().unwrap().contains("archive"));
    // Single-path mode is unchanged.
    let (code, v) = akb_env(
        &[
            "memory",
            "recall",
            &d.path().join("user").display().to_string(),
            "canaries",
        ],
        &env,
    );
    assert_eq!(
        (code, v["results"][0]["ref"].as_str()),
        (0, Some("user-jb/deploys-use-canaries"))
    );
}

#[test]
fn mcp_scoped_layers() {
    use std::io::{BufRead, BufReader, Write};
    let d = tempfile::tempdir().unwrap();
    let (_, env) = scoped_env(d.path());
    let mut child = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args(["mcp", "--scoped", "--actor", "pi/agent"])
        .env("AKB_DAEMON", "off")
        .envs(env.iter().map(|(k, v)| (k, v.as_str())))
        .current_dir(d.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let init = serde_json::json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    writeln!(stdin, "{init}").unwrap();
    let _ = lines.next();
    writeln!(
        stdin,
        "{}",
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .unwrap();
    let mut id = 0;
    let mut call = |name: &str, args: Value| -> Value {
        id += 1;
        let msg = serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap()["result"].clone()
    };
    let r = call("memory_scopes", serde_json::json!({}));
    assert_eq!(r["structuredContent"]["default_scope"], "session", "{r}");
    // Agents cannot write global.
    let r = call(
        "memory_remember",
        serde_json::json!({"title": "Org rule", "content": "x", "scope": "global"}),
    );
    assert_eq!(r["isError"], true, "{r}");
    assert!(!d.path().join("global").exists());
    let r = call(
        "memory_remember",
        serde_json::json!({"title": "Jb likes small PRs", "content": "x"}),
    );
    assert_eq!(r["structuredContent"]["memory"]["scope"], "session", "{r}");
    let etag = r["structuredContent"]["memory"]["etag"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call(
        "memory_update",
        serde_json::json!({"id": "session-s1/jb-likes-small-prs", "append": "y", "if_match": "stale"}),
    );
    assert_eq!(r["isError"], true, "{r}");
    let r = call(
        "memory_update",
        serde_json::json!({"id": "session-s1/jb-likes-small-prs", "append": "y", "if_match": etag}),
    );
    assert_eq!(r["structuredContent"]["scope"], "session", "{r}");
    let r = call(
        "memory_promote",
        serde_json::json!({"id": "jb-likes-small-prs", "to": "global"}),
    );
    assert_eq!(r["isError"], true, "{r}");
    let r = call(
        "memory_promote",
        serde_json::json!({"id": "jb-likes-small-prs", "to": "user"}),
    );
    assert_eq!(
        r["structuredContent"]["promoted"]["ref"], "user-jb/jb-likes-small-prs",
        "{r}"
    );
    let r = call("memory_recall", serde_json::json!({"query": "small PRs"}));
    assert_eq!(r["structuredContent"]["count"], 1, "{r}");
    assert_eq!(r["structuredContent"]["results"][0]["scope"], "user");
    let r = call("memory_context", serde_json::json!({}));
    assert!(
        r["structuredContent"]["markdown"]
            .as_str()
            .unwrap()
            .contains("## user (`user-jb`)"),
        "{r}"
    );
    drop(call);
    drop(stdin);
    let _ = child.wait();
}

#[test]
fn memory_doctor_hooks_and_native_session_ids() {
    let d = tempfile::tempdir().unwrap();
    let (_, mut env) = scoped_env(d.path());
    // The harness's own session variable, named by AKB_SESSION_ENV.
    env.retain(|(k, _)| *k != "AKB_SESSION");
    env.push(("AKB_SESSION_ENV", "MY_HARNESS_SESSION".into()));
    env.push(("MY_HARNESS_SESSION", "native-42".into()));
    let (_, v) = akb_env(&["memory", "layers"], &env);
    assert_eq!(v["session"], "native-42", "{v}");
    assert_eq!(v["layers"][0]["namespace"], "session-native-42");

    // Doctor on fresh layers: ok, with the session and daemon reported.
    let (code, v) = akb_env(&["memory", "doctor"], &env);
    assert_eq!(code, 0, "{v}");
    let names: Vec<&str> = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"session") && names.contains(&"daemon"),
        "{names:?}"
    );
    // A layer from a newer protocol is an error (exit 1).
    akb_env(
        &[
            "memory",
            "remember",
            "@user",
            "--title",
            "X",
            "--content",
            "y",
        ],
        &env,
    );
    let m = d.path().join("user/manifest.ai-xf.yaml");
    let t = std::fs::read_to_string(&m)
        .unwrap()
        .replace("protocol: 1", "protocol: 7");
    std::fs::write(&m, t).unwrap();
    std::fs::write(d.path().join("user/memories/.x.md.1.2.okf-tmp"), "").unwrap();
    let (code, v) = akb_env(&["memory", "doctor", "@"], &env);
    assert_eq!(code, 1, "{v}");
    let bad: Vec<&Value> = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["status"] != "ok")
        .collect();
    assert!(
        bad.iter()
            .any(|c| c["message"].as_str().unwrap().contains("protocol 7")),
        "{bad:?}"
    );
    assert!(
        bad.iter()
            .any(|c| c["message"].as_str().unwrap().contains("okf-tmp")),
        "{bad:?}"
    );

    // Hook payloads on stdin set the session (Claude Code SessionStart/SessionEnd).
    let run = |args: &[&str], stdin: &str| -> Value {
        use std::io::Write;
        let mut c = Command::new(env!("CARGO_BIN_EXE_akb"))
            .args(args)
            .env("AKB_NOW", NOW)
            .env_remove("PI_SESSION_ID")
            .envs(env.iter().map(|(k, v)| (k, v.as_str())))
            .env_remove("AKB_SESSION_ENV")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        serde_json::from_slice(&c.wait_with_output().unwrap().stdout).unwrap_or(Value::Null)
    };
    let hook = format!(
        "{{\"session_id\": \"hook-7\", \"cwd\": \"{}\"}}",
        d.path().display()
    );
    let v = run(&["memory", "layers", "--hook-stdin"], &hook);
    assert_eq!(v["session"], "hook-7", "{v}");
    run(
        &[
            "memory",
            "remember",
            "@",
            "--title",
            "Hook note",
            "--content",
            "z",
            "--hook-stdin",
        ],
        &hook,
    );
    assert!(
        d.path()
            .join("sessions/hook-7/memories/hook-note.md")
            .exists()
    );
    let v = run(&["memory", "session", "end", "--hook-stdin"], &hook);
    assert!(v["archived"].as_str().unwrap().contains("archive"), "{v}");
    // A malformed hook payload is reported, not ignored.
    let v = run(&["memory", "session", "end", "--hook-stdin"], "{not json");
    assert_eq!(v["error"]["kind"], "usage", "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--hook-stdin"),
        "{v}"
    );

    // Install snippets for the scoped layers.
    let (_, v) = akb_env(
        &["memory", "install", "@", "--harness", "claude-code"],
        &env,
    );
    assert_eq!(v["scoped"], true);
    assert!(
        v["session_end_command"]
            .as_str()
            .unwrap()
            .contains("session end")
    );
}

#[test]
fn mcp_call_and_print_config() {
    let d = tempfile::tempdir().unwrap();
    let m = d.path().join("m").display().to_string();
    let (code, v, _) = akb(&[
        "mcp",
        "--memory",
        &m,
        "--call",
        "memory_remember",
        "--args",
        r#"{"title": "Via call", "content": "x"}"#,
    ]);
    assert_eq!(
        (code, v["memory"]["ref"].as_str()),
        (0, Some("m/via-call")),
        "{v}"
    );
    let (code, v, _) = akb(&[
        "mcp",
        "--memory",
        &m,
        "--call",
        "memory_get",
        "--args",
        r#"{"id": "nope"}"#,
    ]);
    assert_eq!((code, v["error"]["kind"].as_str()), (1, Some("validation")));
    let (code, _, _) = akb(&[
        "mcp",
        "--memory",
        &m,
        "--call",
        "memory_get",
        "--args",
        "[1]",
    ]);
    assert_eq!(code, 4);
    let (code, v, _) = akb(&["mcp", "--memory", &m, "--print-config"]);
    assert_eq!(code, 0);
    assert_eq!(v["memory"], m.as_str());
}

#[test]
fn prime_briefs_the_working_directory() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_akb"))
            .args(args)
            .current_dir(&repo)
            .env("AKB_NOW", NOW)
            .env("AKB_DAEMON", "off")
            .env_remove("PI_SESSION_ID")
            .env_remove("AKB_SESSION")
            .output()
            .unwrap()
    };
    let out = run(&["prime", "--no-memory", "-q", "tombstone never deleted"]);
    assert!(out.status.success());
    let md = String::from_utf8_lossy(&out.stdout);
    assert!(md.starts_with("# akb briefing"), "{md}");
    assert!(md.contains("(`akb`, knowledge/)"), "{md}");
    assert!(md.contains("akb/memory-never-deletes"), "{md}");
    let out = run(&["prime", "--no-memory", "--json", "--budget", "800"]);
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["bundles"][0]["namespace"], "akb");
    let out = run(&["prime", "--no-memory", "--budget", "800"]);
    assert!(out.stdout.len() <= 800, "{}", out.stdout.len());
}

#[test]
fn mcp_uses_the_pinned_clock() {
    let d = tempfile::tempdir().unwrap();
    let m = d.path().join("m").display().to_string();
    let call = |now: &str, tool: &str, args: &str| {
        akb(&[
            "--now", now, "mcp", "--memory", &m, "--call", tool, "--args", args,
        ])
    };
    let (code, v, _) = call(
        "2030-05-05T00:00:00Z",
        "memory_remember",
        r#"{"title": "Pinned clock", "content": "x", "stale_after": "2028-01-01"}"#,
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(
        v["memory"]["frontmatter"]["generated"]["at"],
        "2030-05-05T00:00:00Z"
    );
    let stale = |now: &str| {
        let (_, v, _) = call(now, "memory_recall", r#"{"query": "pinned clock"}"#);
        v["results"][0]["stale"].clone()
    };
    assert_eq!(stale("2029-01-01T00:00:00Z"), true);
    assert_eq!(stale("2027-01-01T00:00:00Z"), false);
}

#[test]
fn memory_refuses_a_blank_if_match() {
    let d = tempfile::tempdir().unwrap();
    let m = d.path().join("m").display().to_string();
    akb(&["memory", "init", &m]);
    akb(&[
        "memory",
        "remember",
        &m,
        "--title",
        "A claim",
        "--content",
        "x",
    ]);
    for blank in ["", " "] {
        let (code, v, _) = akb(&[
            "memory",
            "update",
            &m,
            "a-claim",
            "--append",
            "y",
            "--if-match",
            blank,
        ]);
        assert_eq!(
            (code, v["error"]["kind"].as_str()),
            (4, Some("usage")),
            "{v}"
        );
    }
}

#[test]
fn prime_knowledge_flags_and_unreadable_bundles() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_akb"))
            .args(args)
            .current_dir(&repo)
            .env("AKB_NOW", NOW)
            .env("AKB_DAEMON", "off")
            .env_remove("PI_SESSION_ID")
            .env_remove("AKB_SESSION")
            .output()
            .unwrap()
    };
    let md = |o: &std::process::Output| String::from_utf8_lossy(&o.stdout).to_string();
    // --no-knowledge: no discovery and no knowledge section (pi-ext F3).
    let out = run(&["prime", "--no-memory", "--no-knowledge"]);
    assert!(out.status.success());
    assert!(!md(&out).contains("## Knowledge bundles"), "{}", md(&out));
    assert!(!md(&out).contains("akb knowledge base"), "{}", md(&out));
    let out = run(&["prime", "--no-knowledge", "--bundle", "knowledge"]);
    assert_eq!(
        out.status.code(),
        Some(4),
        "--no-knowledge conflicts with --bundle"
    );
    // --exclude leaves a discovered bundle out.
    let out = run(&["prime", "--no-memory", "--exclude", "knowledge"]);
    assert!(out.status.success());
    assert!(
        md(&out).contains("## Knowledge bundles (0)"),
        "{}",
        md(&out)
    );
    // An unreadable bundle is a warning while another loads; exit 2 when none does (cli F15).
    let out = run(&[
        "prime",
        "--no-memory",
        "--bundle",
        "knowledge",
        "--bundle",
        "/nonexistent/kb",
    ]);
    assert!(out.status.success());
    assert!(
        md(&out).contains("Could not read /nonexistent/kb"),
        "{}",
        md(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("warning: could not read bundle /nonexistent/kb")
    );
    let out = run(&["prime", "--no-memory", "--bundle", "/nonexistent/kb"]);
    assert_eq!(out.status.code(), Some(2));
    // No header without items at any budget (cli F1).
    for budget in (600..2600).step_by(100) {
        let out = run(&["prime", "--no-memory", "--budget", &budget.to_string()]);
        let s = md(&out);
        assert!(
            !s.contains(":\n\n"),
            "a header without items at {budget}:\n{s}"
        );
    }
}

#[test]
fn mcp_without_memory_tools_never_needs_the_daemon() {
    use std::io::{BufRead, BufReader, Write};
    let d = tempfile::tempdir().unwrap();
    // A daemon directory that cannot exist: starting a daemon would fail, and `required` would
    // make that fatal.
    let blocker = d.path().join("file");
    std::fs::write(&blocker, "").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args([
            "mcp",
            "--bundle",
            &testdata("upstream/acme_retail"),
            "--read-only",
            "--deny-tools",
            "memory_*",
        ])
        .env("AKB_DAEMON", "required")
        .env("AKB_DAEMON_DIR", blocker.join("daemon"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let init = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    writeln!(stdin, "{init}").unwrap();
    stdin.flush().unwrap();
    let line = lines.next().unwrap().unwrap();
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["result"]["serverInfo"]["name"], "akb", "{line}");
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

#[test]
fn mcp_stdio_resources_and_protocol_errors() {
    use std::io::{BufRead, BufReader, Write};
    let d = tempfile::tempdir().unwrap();
    let m = d.path().join("m").display().to_string();
    akb(&["memory", "init", &m, "--namespace", "team"]);
    akb(&[
        "memory",
        "remember",
        &m,
        "--title",
        "Resources are readable",
        "--content",
        "x",
    ]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args(["mcp", "--memory", &m])
        .env("AKB_DAEMON", "off")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut send = |line: String| -> Value {
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
        serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
    };
    let init = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    let v = send(init.to_string());
    assert_eq!(
        v["result"]["capabilities"]["resources"]["subscribe"], true,
        "{v}"
    );
    writeln!(
        stdin,
        "{}",
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .unwrap();
    let mut send = |line: String| -> Value {
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
        serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
    };
    // F28: malformed JSON gets a parse error with a null id.
    let v = send("{not json".into());
    assert_eq!(v["error"]["code"], -32700, "{v}");
    assert!(v["id"].is_null());
    // F14: resources/list and resources/read.
    let v = send(
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "resources/list"}).to_string(),
    );
    assert_eq!(
        v["result"]["resources"][0]["uri"], "akb-memory://team",
        "{v}"
    );
    let v = send(
        serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": {"uri": "akb-memory://team"}})
            .to_string(),
    );
    let text = v["result"]["contents"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(text.contains("Resources are readable"), "{v}");
    let v = send(
        serde_json::json!({"jsonrpc": "2.0", "id": 4, "method": "resources/read", "params": {"uri": "akb-memory://nope"}})
            .to_string(),
    );
    assert!(v["error"]["code"].is_i64(), "{v}");
    // F28: prompts/list answers, and an unknown tool is invalid params.
    let v =
        send(serde_json::json!({"jsonrpc": "2.0", "id": 5, "method": "prompts/list"}).to_string());
    assert_eq!(v["result"]["prompts"], serde_json::json!([]), "{v}");
    let v = send(
        serde_json::json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "no_such_tool", "arguments": {}}})
            .to_string(),
    );
    assert_eq!(v["error"]["code"], -32602, "{v}");
    drop(send);
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

#[test]
fn a_closed_stdout_pipe_is_not_a_panic() {
    // `akb schema | head` (pi-ext F23, cli F18).
    let mut child = Command::new(env!("CARGO_BIN_EXE_akb"))
        .arg("schema")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("panicked"), "{err}");
    assert_eq!(out.status.code(), Some(0), "{err}");
}
