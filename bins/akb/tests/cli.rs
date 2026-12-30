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
    assert_eq!(code, 2, "existing dir: {v}");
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
