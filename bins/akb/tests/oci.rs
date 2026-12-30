//! `akb push`, `akb pull`, `akb federation pull`, `akb get` and `akb aixf resolve <server>`
//! against an akb-server started in-process.

use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Parser;
use serde_json::{Value, json};

const NOW: &str = "2026-12-30T00:00:00Z";

fn akb_env(args: &[&str], env: &[(&str, &str)]) -> (i32, Value) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_akb"));
    cmd.args(args)
        .env("AKB_NOW", NOW)
        .env_remove("AKB_REGISTRY")
        .env_remove("AKB_REGISTRY_TOKEN")
        .env_remove("AKB_REGISTRY_USERNAME")
        .env_remove("AKB_REGISTRY_PASSWORD");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run akb");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let v = serde_json::from_str(&stdout).unwrap_or_else(|_| {
        panic!(
            "akb {args:?}: not JSON:\n{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().unwrap_or(-1), v)
}

fn akb(args: &[&str]) -> (i32, Value) {
    akb_env(args, &[])
}

fn testdata(p: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join(p)
        .display()
        .to_string()
}

/// An akb-server on a background runtime; stops when dropped.
struct Server {
    registry: String,
    url: String,
    running: Option<akb_server::RunningServer>,
    rt: Option<tokio::runtime::Runtime>,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let (Some(rt), Some(s)) = (self.rt.take(), self.running.take()) {
            let _ = rt.block_on(s.shutdown());
            rt.shutdown_background();
        }
    }
}

fn server(args: &[&str]) -> Server {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut argv = vec!["akb-server", "--memory", "--listen", "127.0.0.1:0"];
    argv.extend(args);
    let s = rt
        .block_on(akb_server::spawn(akb_server::Config::parse_from(argv)))
        .unwrap();
    Server {
        registry: s.registry(),
        url: s.url(),
        running: Some(s),
        rt: Some(rt),
    }
}

fn findings(dir: &str) -> Value {
    let (_, v) = akb(&["validate", dir, "--aixf", "--exit-zero"]);
    json!({"errors": v["errors"], "warnings": v["warnings"], "findings": v["findings"]})
}

#[test]
fn push_then_pull_round_trips_a_bundle() {
    let s = server(&[]);
    let src = testdata("aixf-federation/data-eng");
    let reference = format!("{}/kb/data-eng:v1", s.registry);
    let (code, pushed) = akb(&[
        "push",
        &src,
        &reference,
        "--revision",
        "0123abc",
        "--annotation",
        "org.example.team=data",
    ]);
    assert_eq!(code, 0, "{pushed}");
    assert_eq!(pushed["command"], "push");
    let digest = pushed["digest"].as_str().unwrap().to_string();
    // sha512 by default (layer and manifest).
    assert!(digest.starts_with("sha512:"), "{pushed}");
    assert!(
        pushed["layer_digest"]
            .as_str()
            .unwrap()
            .starts_with("sha512:")
    );
    assert_eq!(
        pushed["annotations"]["org.opencontainers.image.created"],
        "2026-09-26T09:00:00Z"
    );
    assert_eq!(
        pushed["annotations"]["org.opencontainers.image.revision"],
        "0123abc"
    );
    assert_eq!(pushed["annotations"]["org.example.team"], "data");
    // Pushing again gives the same manifest digest.
    let (_, again) = akb(&[
        "push",
        &src,
        &reference,
        "--revision",
        "0123abc",
        "--annotation",
        "org.example.team=data",
    ]);
    assert_eq!(again["digest"], pushed["digest"]);
    assert_eq!(again["layer_uploaded"], false);

    let t = tempfile::tempdir().unwrap();
    let dest = t.path().join("pulled");
    let dest_s = dest.to_str().unwrap();
    let (code, pulled) = akb(&["pull", &reference, dest_s]);
    assert_eq!(code, 0, "{pulled}");
    assert_eq!(pulled["digest"], pushed["digest"]);
    assert_eq!(pulled["layer_digest"], pushed["layer_digest"]);
    assert_eq!(pulled["files"], pushed["files"]);
    assert_eq!(findings(dest_s), findings(&src));
    // A non-empty destination is refused unless --force.
    let (code, v) = akb(&["pull", &reference, dest_s]);
    assert_eq!(code, 4, "{v}");
    let (code, _) = akb(&[
        "pull",
        &format!("{}/kb/data-eng@{digest}", s.registry),
        dest_s,
        "--force",
    ]);
    assert_eq!(code, 0);

    // ai-xf://<namespace>[:tag] with AKB_REGISTRY.
    let env = [("AKB_REGISTRY", s.registry.as_str())];
    let hh = testdata("aixf-federation/household");
    let (code, v) = akb_env(&["push", &hh, "ai-xf://household:2026-12"], &env);
    assert_eq!(code, 0, "{v}");
    assert!(
        v["reference"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{}/kb/household:2026-12@sha512:", s.registry))
    );
    let dest2 = t.path().join("hh");
    let (code, v2) = akb_env(
        &["pull", "ai-xf://household:2026-12", dest2.to_str().unwrap()],
        &env,
    );
    assert_eq!(code, 0, "{v2}");
    assert_eq!(v2["digest"], v["digest"]);
    // Policy rejection (namespace mismatch) is a validation error.
    let (code, v) = akb_env(&["push", &hh, "ai-xf://data-eng:x"], &env);
    assert_eq!(code, 1, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("MANIFEST_INVALID")
    );
}

#[test]
fn pull_force_mirrors_the_artifact() {
    let s = server(&[]);
    let src = testdata("aixf-federation/household");
    let reference = format!("{}/kb/household:v1", s.registry);
    let (code, pushed) = akb(&["push", &src, &reference]);
    assert_eq!(code, 0, "{pushed}");
    let t = tempfile::tempdir().unwrap();
    let dest = t.path().join("copy");
    let dest_s = dest.to_str().unwrap();
    let (code, v) = akb(&["pull", &reference, dest_s]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["removed"], json!([]));
    // Local drift: a stray file, a stray directory, an edited file, a symlink to a directory
    // outside, and a .git directory.
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("precious.md"), "keep me\n").unwrap();
    std::fs::write(dest.join("stray.md"), "stray\n").unwrap();
    std::fs::create_dir_all(dest.join("old/deeper")).unwrap();
    std::fs::write(dest.join("old/deeper/x.md"), "x\n").unwrap();
    std::fs::write(dest.join("index.md"), "edited\n").unwrap();
    std::fs::create_dir_all(dest.join(".git")).unwrap();
    std::fs::write(dest.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), dest.join("escape")).unwrap();
    // Without --force a non-empty destination is refused.
    let (code, _) = akb(&["pull", &reference, dest_s]);
    assert_eq!(code, 4);
    let (code, v) = akb(&["pull", &reference, dest_s, "--force"]);
    assert_eq!(code, 0, "{v}");
    let mut want = vec!["old/", "stray.md"];
    if cfg!(unix) {
        want.insert(0, "escape");
    }
    assert_eq!(v["removed"], json!(want));
    // The destination packs to the pushed layer: it mirrors the artifact exactly.
    assert_eq!(
        akb_oci::pack_bundle_with(&dest, akb_oci::Algorithm::Sha512)
            .unwrap()
            .layer_digest
            .to_string(),
        pushed["layer_digest"].as_str().unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(dest.join("index.md")).unwrap(),
        std::fs::read_to_string(Path::new(&src).join("index.md")).unwrap()
    );
    assert!(dest.join(".git/HEAD").is_file());
    assert_eq!(
        std::fs::read_to_string(outside.path().join("precious.md")).unwrap(),
        "keep me\n"
    );
    // --force refuses a destination that is a file or a symlink.
    let file = t.path().join("file");
    std::fs::write(&file, "x").unwrap();
    let (code, v) = akb(&["pull", &reference, file.to_str().unwrap(), "--force"]);
    assert_eq!(code, 4, "{v}");
    #[cfg(unix)]
    {
        let link = t.path().join("link");
        std::os::unix::fs::symlink(outside.path(), &link).unwrap();
        let (code, v) = akb(&["pull", &reference, link.to_str().unwrap(), "--force"]);
        assert_eq!(code, 4, "{v}");
        assert!(!outside.path().join("index.md").exists());
    }
}

#[test]
fn push_digest_algorithm_opt_out() {
    let src = testdata("aixf-federation/data-eng");
    // The default server policy wants sha512 bundles: a sha256 push is a policy rejection.
    let strict = server(&[]);
    let (code, v) = akb(&[
        "push",
        &src,
        &format!("{}/kb/data-eng:v1", strict.registry),
        "--digest-algorithm",
        "sha256",
    ]);
    assert_eq!(code, 1, "{v}");
    assert!(
        v["error"]["message"].as_str().unwrap().contains("sha512"),
        "{v}"
    );
    // A registry that accepts any digest gets a sha256 artifact, pulled back by tag.
    let any = server(&["--bundle-digest", "any"]);
    let reference = format!("{}/kb/data-eng:v1", any.registry);
    let (code, v) = akb(&["push", &src, &reference, "--digest-algorithm", "sha256"]);
    assert_eq!(code, 0, "{v}");
    assert!(v["digest"].as_str().unwrap().starts_with("sha256:"), "{v}");
    let t = tempfile::tempdir().unwrap();
    let (code, pulled) = akb(&["pull", &reference, t.path().join("p").to_str().unwrap()]);
    assert_eq!(code, 0, "{pulled}");
    assert_eq!(pulled["digest"], v["digest"]);
    let (code, v) = akb(&["push", &src, &reference, "--digest-algorithm", "md5"]);
    assert_eq!(code, 4, "{v}");
}

#[test]
fn reference_errors_are_usage_errors() {
    let src = testdata("aixf-federation/data-eng");
    let (code, v) = akb(&["push", &src, "kb/data-eng:v1"]);
    assert_eq!(code, 4, "{v}");
    assert_eq!(v["error"]["kind"], "usage");
    let (code, v) = akb(&["pull", "localhost:5000/BAD:x", "/tmp/x"]);
    assert_eq!(code, 4, "{v}");
    let (code, v) = akb(&["get", "ai-xf://data-eng/orders-table"]);
    assert_eq!(code, 4, "{v}");
    let (code, v) = akb(&[
        "push",
        &src,
        "localhost:5000/kb/x:v1",
        "--annotation",
        "novalue",
    ]);
    assert_eq!(code, 4, "{v}");
}

#[test]
fn federation_pull_then_resolve_offline() {
    let s = server(&["--precedence", "household"]);
    for (dir, ns) in [
        ("aixf-examples", "example-payments"),
        ("aixf-federation/data-eng", "data-eng"),
        ("aixf-federation/household", "household"),
    ] {
        let (code, v) = akb(&[
            "push",
            &testdata(dir),
            &format!("{}/kb/{ns}:v1", s.registry),
        ]);
        assert_eq!(code, 0, "{v}");
    }
    // Online: resolution and concepts from the server.
    let (code, online) = akb(&[
        "aixf",
        "resolve",
        &s.url,
        "--from",
        "example-payments",
        "customers",
    ]);
    assert_eq!(code, 0, "{online}");
    assert_eq!(
        online["resolution"]["target"],
        json!(["household", "customers"])
    );
    assert_eq!(
        online["resolution"]["candidates"],
        json!(["household", "data-eng"])
    );
    let (code, got) = akb(&["get", "ai-xf://data-eng/orders-table", "--registry", &s.url]);
    assert_eq!(code, 0, "{got}");
    assert_eq!(got["concept"]["ref"], "data-eng/orders-table");
    assert_eq!(got["concept"]["provenance"]["repository"], "kb/data-eng");
    let (code, missing) = akb(&["get", "ai-xf://data-eng/nope", "--registry", &s.registry]);
    assert_eq!(code, 1, "{missing}");

    let t = tempfile::tempdir().unwrap();
    let cache = t.path().to_str().unwrap();
    let url = format!("{}/akb/v1/federation", s.url);
    let (code, v) = akb(&["federation", "pull", &url, "--cache", cache]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(
        (v["pulled"].as_u64(), v["failed"].as_u64()),
        (Some(3), Some(0))
    );
    let manifest = v["manifest"].as_str().unwrap().to_string();
    assert_eq!(Path::new(&manifest), t.path().join("federation.ai-xf.yaml"));
    // Pins are sha512 manifest digests, cached under .akb/oci/sha512/<hex>.
    for b in v["bundles"].as_array().unwrap() {
        let d = b["digest"].as_str().unwrap();
        assert!(d.starts_with("sha512:"), "{b}");
        assert!(
            t.path()
                .join(".akb/oci/sha512")
                .join(&d["sha512:".len()..])
                .join("manifest.json")
                .is_file(),
            "{b}"
        );
    }
    // A second pull finds verified cache entries.
    let (code, v) = akb(&["federation", "pull", &manifest]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["cached"], 3);

    // Offline: the server is gone, the cache holds every bundle.
    drop(s);
    let (code, fed) = akb(&["aixf", "federation", &manifest]);
    assert_eq!(code, 0, "{fed}");
    assert_eq!(
        fed["order"],
        json!(["household", "data-eng", "example-payments"])
    );
    let (code, offline) = akb(&[
        "aixf",
        "resolve",
        &manifest,
        "--from",
        "example-payments",
        "customers",
    ]);
    assert_eq!(code, 0, "{offline}");
    assert_eq!(offline["resolution"], online["resolution"]);
    assert_eq!(offline["order"], online["order"]);
    assert_eq!(offline["explain"], online["explain"]);

    // A tampered cache entry is no longer held.
    let entry = Path::new(v["bundles"][0]["bundle_dir"].as_str().unwrap())
        .parent()
        .unwrap()
        .to_path_buf();
    std::fs::write(entry.join("manifest.json"), b"{}").unwrap();
    let (_, v) = akb(&[
        "aixf",
        "resolve",
        &manifest,
        "--from",
        "example-payments",
        "customers",
    ]);
    assert_eq!(v["order"].as_array().unwrap().len(), 1, "{v}");
}

#[test]
fn federation_pull_reports_unreachable_entries() {
    let t = tempfile::tempdir().unwrap();
    let m = t.path().join("federation.ai-xf.yaml");
    std::fs::write(
        &m,
        "ai-xf: \"0.6\"\nfederation: t\nbundles:\n  - namespace: gone\n    source: oci\n    ref: \"127.0.0.1:9/kb/gone:v1\"\n    digest: \"sha256:9308e291b9057189c894f1d36d7f93424f08364c556603854c3cdb5b673976df\"\n  - namespace: nodigest\n    source: oci\n    ref: \"127.0.0.1:9/kb/nodigest:v1\"\n  - namespace: local\n    source: path\n    path: ./local\n",
    )
    .unwrap();
    let (code, v) = akb(&["federation", "pull", m.to_str().unwrap()]);
    assert_eq!(code, 2, "{v}");
    assert_eq!(
        (v["failed"].as_u64(), v["skipped"].as_u64()),
        (Some(2), Some(1))
    );
    assert!(
        v["bundles"][1]["error"]
            .as_str()
            .unwrap()
            .contains("digest")
    );
}

#[test]
fn schema_lists_oci_commands_and_their_file_effects() {
    let (_, v) = akb(&["schema", "pull"]);
    assert_eq!(v["side_effects"]["writes_files"], true);
    let (_, v) = akb(&["schema", "federation pull"]);
    assert_eq!(v["side_effects"]["writes_files"], true);
    let (_, v) = akb(&["schema", "push"]);
    assert!(v["side_effects"].is_null());
    let flags: Vec<&str> = v["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    for f in [
        "annotation",
        "revision",
        "registry",
        "repo-prefix",
        "insecure",
    ] {
        assert!(flags.contains(&f), "{f}: {flags:?}");
    }
    let (_, v) = akb(&["schema", "get"]);
    assert_eq!(v["name"], "get");
}
