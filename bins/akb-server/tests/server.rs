//! akb-server end to end: OCI push/pull of AI-XF bundles with the akb-oci client, the
//! federation API (§9.5 manifest, §9.2 resolution, §9.7 search, §9.8 concepts), push policy,
//! auth, referrers, chunked uploads and tag pagination, on in-memory and filesystem storage.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use akb_aixf::conformance::conformance_level;
use akb_aixf::federation::Federation;
use akb_aixf::identity::AixfBundle;
use akb_aixf::manifest::FederationManifest;
use akb_oci::bundle::{PullOptions, PushOptions, pull_bundle, pull_to_cache, push_bundle};
use akb_oci::client::{ClientOptions, Credentials, RegistryClient};
use akb_oci::digest::Digest;
use akb_oci::reference::Reference;
use akb_oci::types::{Descriptor, EMPTY_JSON, ImageManifest, MEDIA_TYPE_IMAGE_MANIFEST};
use akb_oci::{OciError, pack_bundle};
use akb_okf::Instant;
use akb_okf::validate::{self, Options};
use akb_server::{Config, RunningServer};
use bytes::Bytes;
use clap::Parser;
use serde_json::{Value, json};

fn workspace(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
}

/// The three bundles of the AI-XF test data: `(directory, namespace)`.
fn bundles() -> Vec<(PathBuf, &'static str)> {
    vec![
        (workspace("testdata/aixf-examples"), "example-payments"),
        (workspace("testdata/aixf-federation/data-eng"), "data-eng"),
        (workspace("testdata/aixf-federation/household"), "household"),
    ]
}

async fn start(args: &[&str]) -> RunningServer {
    let mut argv = vec!["akb-server", "--listen", "127.0.0.1:0"];
    argv.extend(args);
    let s = akb_server::spawn(Config::parse_from(argv)).await.unwrap();
    for _ in 0..100 {
        if s.state.ready.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    s
}

fn reference(s: &RunningServer, repo_tag: &str) -> Reference {
    Reference::parse(&format!("{}/{repo_tag}", s.registry())).unwrap()
}

fn push_opts() -> PushOptions {
    PushOptions::default()
}

async fn push(
    s: &RunningServer,
    dir: &Path,
    repo_tag: &str,
) -> Result<akb_oci::PushResult, OciError> {
    push_bundle(dir, &reference(s, repo_tag), &push_opts()).await
}

/// Level and every OKF + AI-XF finding, at a fixed instant.
fn assessment(dir: &Path) -> Value {
    let b = AixfBundle::load(dir).unwrap();
    let (now, _) = Instant::parse_okf("2026-12-30T00:00:00Z").unwrap();
    let opts = Options::at(now);
    let mut r = validate::validate(&b.okf, opts);
    r.extend(akb_aixf::validate::validate(&b, opts));
    r.sort();
    json!({"namespace": b.namespace, "level": conformance_level(&b), "findings": r.findings, "concepts": b.okf.concepts.len()})
}

async fn get_json(url: &str) -> (u16, Value) {
    let r = reqwest::Client::new()
        .get(url)
        .header("accept", "application/json")
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    (status, r.json().await.unwrap_or(Value::Null))
}

async fn round_trip(s: &RunningServer) {
    for (dir, ns) in bundles() {
        let pushed = push(s, &dir, &format!("kb/{ns}:v1")).await.unwrap();
        let packed = pack_bundle(&dir).unwrap();
        assert_eq!(pushed.layer_digest, packed.layer_digest);
        // Re-pushing identical content is a no-op with the same manifest digest.
        let again = push(s, &dir, &format!("kb/{ns}:v1")).await.unwrap();
        assert_eq!(again.manifest_digest, pushed.manifest_digest);
        assert!(!again.layer_uploaded);

        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join(ns);
        let pulled = pull_bundle(
            &reference(s, &format!("kb/{ns}:v1")),
            &dest,
            &PullOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(pulled.manifest_digest, pushed.manifest_digest);
        assert_eq!(pulled.layer_digest, pushed.layer_digest);
        assert_eq!(
            pack_bundle(&dest).unwrap().layer_digest,
            pushed.layer_digest
        );
        assert_eq!(assessment(&dest), assessment(&dir), "{ns}");
        // By digest too, and a wrong digest is refused.
        let by_digest = reference(s, &format!("kb/{ns}@{}", pushed.manifest_digest));
        let dest2 = out.path().join("by-digest");
        pull_bundle(&by_digest, &dest2, &PullOptions::default())
            .await
            .unwrap();
        let wrong = reference(s, &format!("kb/{ns}@{}", Digest::sha256(b"nope")));
        assert!(
            pull_bundle(&wrong, out.path().join("w"), &PullOptions::default())
                .await
                .is_err()
        );
        // A non-empty destination is refused unless forced.
        assert!(matches!(
            pull_bundle(&by_digest, &dest2, &PullOptions::default()).await,
            Err(OciError::Refused(_))
        ));
        let forced = PullOptions {
            force: true,
            ..Default::default()
        };
        pull_bundle(&by_digest, &dest2, &forced).await.unwrap();
    }
    let (status, v) = get_json(&format!("{}/akb/v1/bundles", s.url())).await;
    assert_eq!(status, 200);
    let nss: Vec<&str> = v["bundles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["namespace"].as_str().unwrap())
        .collect();
    assert_eq!(nss, vec!["data-eng", "example-payments", "household"]);
    assert_eq!(v["bundles"][0]["level"], 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn push_pull_round_trip_in_memory() {
    let s = start(&["--memory"]).await;
    round_trip(&s).await;
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn push_pull_round_trip_on_disk_and_restart() {
    let t = tempfile::tempdir().unwrap();
    let storage = t.path().join("store");
    let storage = storage.to_str().unwrap();
    let s = start(&["--storage", storage]).await;
    round_trip(&s).await;
    let before = get_json(&format!("{}/akb/v1/federation", s.url())).await.1;
    s.shutdown().await.unwrap();
    // A restart reloads the held bundles from storage.
    let s = start(&["--storage", storage]).await;
    let (status, _) = get_json(&format!("{}/readyz", s.url())).await;
    assert_eq!(status, 200);
    let after = get_json(&format!("{}/akb/v1/federation", s.url())).await.1;
    assert_eq!(before["bundles"].as_array().unwrap().len(), 3);
    let digests = |v: &Value| -> Vec<Value> {
        v["bundles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["digest"].clone())
            .collect()
    };
    assert_eq!(digests(&before), digests(&after));
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn federation_manifest_pulls_and_resolves_like_the_server() {
    let s = start(&["--memory", "--precedence", "household,nope"]).await;
    for (dir, ns) in bundles() {
        push(&s, &dir, &format!("kb/{ns}:2026-12")).await.unwrap();
    }
    // YAML by default.
    let resp = reqwest::get(format!("{}/akb/v1/federation", s.url()))
        .await
        .unwrap();
    assert!(
        resp.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("application/yaml")
    );
    let yaml = resp.text().await.unwrap();
    let m = FederationManifest::parse(&yaml).unwrap();
    assert!(m.issues.is_empty(), "{:?}\n{yaml}", m.issues);
    assert_eq!(m.precedence, vec!["household"]);
    assert_eq!(m.bundles.len(), 3);
    for e in &m.bundles {
        assert_eq!(e.source, akb_aixf::manifest::BundleSource::Oci);
        assert_eq!(
            e.ref_.as_deref().unwrap(),
            format!("{}/kb/{}:2026-12", s.registry(), e.namespace)
        );
    }
    // A consumer saves it, pulls every entry into the cache next to it, and holds them all.
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("federation.ai-xf.yaml");
    std::fs::write(&path, &yaml).unwrap();
    for e in &m.bundles {
        let r = Reference::parse(e.ref_.as_deref().unwrap()).unwrap();
        let d = Digest::parse(e.digest.as_deref().unwrap()).unwrap();
        let c = pull_to_cache(&r, &d, t.path(), &PullOptions::default())
            .await
            .unwrap();
        assert!(!c.cached);
        let again = pull_to_cache(&r, &d, t.path(), &PullOptions::default())
            .await
            .unwrap();
        assert!(again.cached);
    }
    let local = Federation::load(&path).unwrap();
    assert!(local.not_held.is_empty(), "{:?}", local.not_held);
    assert_eq!(local.namespaces().len(), 3);
    // Resolution over the server equals resolution over the pulled copy.
    let cases = [
        ("data-eng", "customers"),
        ("data-eng", "household/customers"),
        ("example-payments", "orders-events"),
        ("example-payments", "customers"),
        ("household", "data-eng/orders-table"),
        ("household", "household/customers"),
        ("data-eng", "ai-xf://example-payments/PaymentSvc"),
        ("data-eng", "nowhere"),
    ];
    for (from, to) in cases {
        let url = format!(
            "{}/akb/v1/resolve?from={from}&ref={}",
            s.url(),
            percent_encode(to)
        );
        let (status, v) = get_json(&url).await;
        assert_eq!(status, 200);
        let want = local.resolve(from, "", to);
        assert_eq!(v["interface"], want.interface_json(), "{from} -> {to}");
        assert_eq!(v["order"], json!(local.federation_order(Some(from))));
        assert_eq!(v["resolution"]["step"], json!(want.step));
        if let Some((ns, _)) = &want.target {
            assert_eq!(v["concept"]["namespace"], json!(ns));
            assert!(
                v["concept"]["provenance"]["digest"]
                    .as_str()
                    .unwrap()
                    .starts_with("sha256:")
            );
        }
    }
    // §9.2 step 3: an id in two other bundles warns, in federation order (household first).
    let (_, v) = get_json(&format!(
        "{}/akb/v1/resolve?from=example-payments&ref=customers",
        s.url()
    ))
    .await;
    assert_eq!(v["resolution"]["target"], json!(["household", "customers"]));
    assert_eq!(
        v["resolution"]["candidates"],
        json!(["household", "data-eng"])
    );
    s.shutdown().await.unwrap();
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn e15_vectors_resolve_over_the_server_as_locally() {
    let e15 = workspace("crates/aixf/tests/fixtures/e15");
    let mut by_fed: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for file in ["cases.json", "cases-followup.json"] {
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(e15.join(file)).unwrap()).unwrap();
        for c in v["cases"].as_array().unwrap() {
            by_fed
                .entry(
                    c["federation"]
                        .as_str()
                        .unwrap()
                        .trim_start_matches("fixtures/")
                        .to_string(),
                )
                .or_default()
                .push(c.clone());
        }
    }
    let mut checked = 0;
    for (fed_rel, cases) in by_fed {
        let fed_path = e15.join(&fed_rel);
        let manifest =
            FederationManifest::parse(&std::fs::read_to_string(&fed_path).unwrap()).unwrap();
        let precedence = manifest.precedence.join(",");
        let mut args = vec!["--memory"];
        if !precedence.is_empty() {
            args.extend(["--precedence", precedence.as_str()]);
        }
        let s = start(&args).await;
        for e in &manifest.bundles {
            let dir = fed_path.parent().unwrap().join(e.path.as_deref().unwrap());
            push(&s, &dir, &format!("kb/{}:e15", e.namespace))
                .await
                .unwrap();
        }
        let local = Federation::load(&fed_path).unwrap();
        for c in cases {
            let (from, path, to) = (
                c["from_namespace"].as_str().unwrap(),
                c["from_concept"].as_str().unwrap(),
                c["to"].as_str().unwrap(),
            );
            let url = format!(
                "{}/akb/v1/resolve?from={from}&path={}&ref={}",
                s.url(),
                percent_encode(path),
                percent_encode(to)
            );
            let (status, v) = get_json(&url).await;
            assert_eq!(status, 200);
            assert_eq!(
                v["interface"], c["expected"],
                "{} ({})",
                c["case"], c["why"]
            );
            assert_eq!(
                v["interface"],
                local.resolve(from, path, to).interface_json(),
                "{}",
                c["case"]
            );
            assert_eq!(
                v["explain"],
                json!(local.explain(from, path, to)),
                "{}",
                c["case"]
            );
            checked += 1;
        }
        s.shutdown().await.unwrap();
    }
    assert_eq!(checked, 29);
}

#[tokio::test(flavor = "multi_thread")]
async fn concepts_and_search_carry_identity_and_provenance() {
    let s = start(&["--memory"]).await;
    let mut digests = BTreeMap::new();
    for (dir, ns) in bundles() {
        let p = push(&s, &dir, &format!("kb/{ns}:v1")).await.unwrap();
        digests.insert(ns, p.manifest_digest.to_string());
    }
    let (status, v) = get_json(&format!(
        "{}/akb/v1/concepts/data-eng/orders-table",
        s.url()
    ))
    .await;
    assert_eq!(status, 200);
    assert_eq!(v["ref"], "data-eng/orders-table");
    assert_eq!(v["namespace"], "data-eng");
    assert_eq!(v["frontmatter"]["id"], "orders-table");
    assert_eq!(v["provenance"]["digest"], json!(digests["data-eng"]));
    assert_eq!(v["provenance"]["repository"], "kb/data-eng");
    assert_eq!(v["provenance"]["tag"], "v1");
    assert!(v["warnings"].as_array().unwrap().is_empty());
    // An alias returns the concept with a warning.
    let (status, v) = get_json(&format!(
        "{}/akb/v1/concepts/example-payments/PaymentSvc",
        s.url()
    ))
    .await;
    assert_eq!(status, 200);
    assert_eq!(v["id"], "payment-service");
    assert_eq!(v["warnings"].as_array().unwrap().len(), 1);
    // Unknown concept or namespace: 404 envelope.
    for path in ["data-eng/nope", "nope/orders-table"] {
        let (status, v) = get_json(&format!("{}/akb/v1/concepts/{path}", s.url())).await;
        assert_eq!(status, 404, "{path}");
        assert_eq!(v["error"]["kind"], "validation");
        assert_eq!(v["error"]["code"], 404);
    }
    // BM25 across bundles; every hit carries namespace, id and ref (§9.7).
    let (status, v) = get_json(&format!("{}/akb/v1/search?q=customers", s.url())).await;
    assert_eq!(status, 200);
    let hits = v["results"].as_array().unwrap();
    assert!(hits.len() >= 2);
    for h in hits {
        assert_eq!(
            h["ref"],
            json!(format!(
                "{}/{}",
                h["namespace"].as_str().unwrap(),
                h["id"].as_str().unwrap()
            ))
        );
    }
    let refs: Vec<&str> = hits.iter().map(|h| h["ref"].as_str().unwrap()).collect();
    assert!(refs.contains(&"data-eng/customers") && refs.contains(&"household/customers"));
    let (_, v) = get_json(&format!(
        "{}/akb/v1/search?q=customers&namespace=household",
        s.url()
    ))
    .await;
    assert!(
        v["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["namespace"] == "household")
    );
    let (status, _) = get_json(&format!("{}/akb/v1/search", s.url())).await;
    assert_eq!(status, 400);
    // Bundle detail and metrics.
    let (status, v) = get_json(&format!("{}/akb/v1/bundles/household", s.url())).await;
    assert_eq!(status, 200);
    assert_eq!(v["digest"], json!(digests["household"]));
    assert!(
        v["concepts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["ref"] == "household/customers")
    );
    let metrics = reqwest::get(format!("{}/metrics", s.url()))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(metrics.contains("akb_http_requests_total"), "{metrics}");
    assert!(
        metrics.contains("akb_federation_resolutions_total")
            || metrics.contains("akb_manifest_pushes_total")
    );
    s.shutdown().await.unwrap();
}

/// A bundle copy with its manifest rewritten by `edit`.
fn bundle_copy(src: &Path, edit: impl Fn(&str) -> String) -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    copy_dir(src, t.path());
    let m = t.path().join("manifest.ai-xf.yaml");
    let text = std::fs::read_to_string(&m).unwrap();
    std::fs::write(&m, edit(&text)).unwrap();
    t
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

fn manifest_invalid(e: &OciError) -> &Value {
    match e {
        OciError::Registry {
            status: 400,
            errors,
            ..
        } => {
            assert_eq!(errors[0].code, "MANIFEST_INVALID", "{e}");
            &errors[0].detail
        }
        other => panic!("expected 400 MANIFEST_INVALID, got {other}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn push_policy_rejects_namespace_mismatch_and_low_levels() {
    let s = start(&["--memory", "--require-level", "3"]).await;
    let data_eng = workspace("testdata/aixf-federation/data-eng");
    // namespace policy `match`: data-eng cannot be pushed as household.
    let err = push(&s, &data_eng, "kb/household:v1").await.unwrap_err();
    let detail = manifest_invalid(&err);
    assert!(
        detail["reasons"][0]
            .as_str()
            .unwrap()
            .contains("kb/data-eng"),
        "{detail}"
    );
    // No manifest or tag was stored (the uploaded blobs stay, as with any failed push).
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    let tags = client
        .list_tags(&reference(&s, "kb/household:v1"))
        .await
        .unwrap_or_default();
    assert!(tags.is_empty(), "{tags:?}");
    // Level 2 bundles are refused under --require-level 3.
    let alpha = workspace("crates/aixf/tests/fixtures/e15/f1/alpha");
    let level = conformance_level(&AixfBundle::load(&alpha).unwrap()).level;
    assert!(level < Some(3), "{level:?}");
    let err = push(&s, &alpha, "kb/alpha:v1").await.unwrap_err();
    let detail = manifest_invalid(&err);
    assert_eq!(detail["level"], json!(level));
    assert!(
        detail["reasons"][0]
            .as_str()
            .unwrap()
            .contains("requires 3")
    );
    push(&s, &data_eng, "kb/data-eng:v1").await.unwrap();
    // A bundle without a namespace: refused under `match` …
    let anon = bundle_copy(&data_eng, |t| {
        t.lines()
            .filter(|l| !l.starts_with("namespace:"))
            .collect::<Vec<_>>()
            .join("\n")
    });
    let err = push(&s, anon.path(), "kb/anon:v1").await.unwrap_err();
    assert!(
        manifest_invalid(&err)["reasons"][0]
            .as_str()
            .unwrap()
            .contains("no namespace")
    );
    s.shutdown().await.unwrap();
    // … stored but not federated under `any`.
    let s = start(&["--memory", "--namespace-policy", "any"]).await;
    push(&s, anon.path(), "elsewhere/anon:v1").await.unwrap();
    push(&s, &data_eng, "teams/data:v1").await.unwrap();
    let (_, v) = get_json(&format!("{}/akb/v1/bundles", s.url())).await;
    assert_eq!(v["count"], 1);
    assert_eq!(v["bundles"][0]["repository"], "teams/data");
    s.shutdown().await.unwrap();
    // --reject-invalid refuses bundles with validation errors.
    let s = start(&["--memory", "--reject-invalid"]).await;
    let broken = bundle_copy(&data_eng, |t| t.to_string());
    std::fs::write(
        broken.path().join("concepts/dup.md"),
        "---\ntype: Table\nid: customers\n---\nDuplicate id.\n",
    )
    .unwrap();
    let err = push(&s, broken.path(), "kb/data-eng:v2").await.unwrap_err();
    let detail = manifest_invalid(&err);
    assert!(!detail["errors"].as_array().unwrap().is_empty(), "{detail}");
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn pushes_need_a_token_when_configured() {
    let s = start(&["--memory", "--token", "s3cret,other"]).await;
    let dir = workspace("testdata/aixf-federation/household");
    let http = reqwest::Client::new();
    let r = http
        .post(format!("{}/v2/kb/household/blobs/uploads/", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let challenge = r.headers()["www-authenticate"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(challenge.starts_with("Bearer realm=\""), "{challenge}");
    assert!(challenge.contains("/akb/v1/token"));
    assert!(challenge.contains("scope=\"repository:kb/household:pull,push\""));
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["errors"][0]["code"], "UNAUTHORIZED");
    assert!(matches!(
        push(&s, &dir, "kb/household:v1").await,
        Err(OciError::Unauthorized { .. })
    ));
    // Pulls stay anonymous.
    assert_eq!(
        http.get(format!("{}/v2/", s.url()))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    // A bearer token works directly …
    let with_token = PushOptions {
        client: ClientOptions {
            credentials: Credentials::Token("s3cret".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    push_bundle(&dir, &reference(&s, "kb/household:v1"), &with_token)
        .await
        .unwrap();
    // … and Basic credentials are exchanged at the token endpoint (Docker/oras flow).
    let with_basic = PushOptions {
        client: ClientOptions {
            credentials: Credentials::Basic {
                username: "ci".into(),
                password: "other".into(),
            },
            ..Default::default()
        },
        ..Default::default()
    };
    push_bundle(&dir, &reference(&s, "kb/household:v2"), &with_basic)
        .await
        .unwrap();
    let wrong = PushOptions {
        client: ClientOptions {
            credentials: Credentials::Token("nope".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(
        push_bundle(&dir, &reference(&s, "kb/household:v3"), &wrong)
            .await
            .is_err()
    );
    s.shutdown().await.unwrap();
    // --private: pulls and the federation API need the token too.
    let s = start(&["--memory", "--token", "s3cret", "--private"]).await;
    assert_eq!(
        http.get(format!("{}/v2/", s.url()))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        http.get(format!("{}/akb/v1/federation", s.url()))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        http.get(format!("{}/v2/", s.url()))
            .bearer_auth("s3cret")
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    s.shutdown().await.unwrap();
    // --read-only refuses writes.
    let s = start(&["--memory", "--read-only"]).await;
    let r = http
        .post(format!("{}/v2/kb/household/blobs/uploads/", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 405);
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn referrers_index_subjects() {
    let s = start(&["--memory"]).await;
    let dir = workspace("testdata/aixf-federation/data-eng");
    let pushed = push(&s, &dir, "kb/data-eng:v1").await.unwrap();
    let r = reference(&s, "kb/data-eng:v1");
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    // A signature-like artifact referring to the bundle.
    let sig = Bytes::from_static(b"signature");
    let sig_d = Digest::sha256(&sig);
    client
        .push_blob(&r, &sig_d, sig.clone(), None)
        .await
        .unwrap();
    client
        .push_blob(
            &r,
            &Digest::sha256(EMPTY_JSON),
            Bytes::from_static(EMPTY_JSON),
            None,
        )
        .await
        .unwrap();
    let subject_desc = Descriptor::new(
        MEDIA_TYPE_IMAGE_MANIFEST,
        pushed.manifest_digest.clone(),
        client
            .pull_manifest(&r, &pushed.manifest_digest.to_string())
            .await
            .unwrap()
            .bytes
            .len() as u64,
    );
    let m = ImageManifest {
        schema_version: 2,
        media_type: Some(MEDIA_TYPE_IMAGE_MANIFEST.into()),
        artifact_type: Some("application/vnd.example.signature".into()),
        config: Descriptor::empty(),
        layers: vec![Descriptor::new(
            "application/octet-stream",
            sig_d,
            sig.len() as u64,
        )],
        subject: Some(subject_desc),
        annotations: Some(BTreeMap::from([("k".to_string(), "v".to_string())])),
    };
    let bytes = serde_json::to_vec(&m).unwrap();
    let md = Digest::sha256(&bytes);
    let resp = reqwest::Client::new()
        .put(format!("{}/v2/kb/data-eng/manifests/{md}", s.url()))
        .header("content-type", MEDIA_TYPE_IMAGE_MANIFEST)
        .body(bytes)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    assert_eq!(
        resp.headers()["oci-subject"],
        pushed.manifest_digest.to_string().as_str()
    );
    let ix = client
        .referrers(&r, &pushed.manifest_digest, None)
        .await
        .unwrap();
    assert_eq!(ix.manifests.len(), 1);
    assert_eq!(ix.manifests[0].digest, md);
    assert_eq!(
        ix.manifests[0].artifact_type.as_deref(),
        Some("application/vnd.example.signature")
    );
    assert_eq!(ix.manifests[0].annotation("k"), Some("v"));
    let filtered = reqwest::get(format!(
        "{}/v2/kb/data-eng/referrers/{}?artifactType=application/vnd.other",
        s.url(),
        pushed.manifest_digest
    ))
    .await
    .unwrap();
    assert_eq!(filtered.headers()["oci-filters-applied"], "artifactType");
    let v: Value = filtered.json().await.unwrap();
    assert_eq!(v["manifests"], json!([]));
    // Deleting the referrer removes it from the index; the bundle stays held.
    client.delete_manifest(&r, &md.to_string()).await.unwrap();
    assert!(
        client
            .referrers(&r, &pushed.manifest_digest, None)
            .await
            .unwrap()
            .manifests
            .is_empty()
    );
    let (_, v) = get_json(&format!("{}/akb/v1/bundles", s.url())).await;
    assert_eq!(v["count"], 1);
    // Deleting the bundle manifest drops the namespace from the federation.
    client
        .delete_manifest(&r, &pushed.manifest_digest.to_string())
        .await
        .unwrap();
    let (_, v) = get_json(&format!("{}/akb/v1/bundles", s.url())).await;
    assert_eq!(v["count"], 0);
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn chunked_uploads_enforce_order_and_large_blobs_use_patch() {
    let s = start(&["--memory"]).await;
    let http = reqwest::Client::new();
    let base = s.url();
    let r = http
        .post(format!("{base}/v2/kb/chunks/blobs/uploads/"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 202);
    let loc = r.headers()["location"].to_str().unwrap().to_string();
    assert_eq!(r.headers()["range"], "0-0");
    let data: Vec<u8> = (0..30u8).collect();
    let patch = |range: &str, body: &[u8]| {
        http.patch(format!("{base}{loc}"))
            .header("content-type", "application/octet-stream")
            .header("content-range", range)
            .body(body.to_vec())
            .send()
    };
    let r = patch("0-9", &data[0..10]).await.unwrap();
    assert_eq!(r.status(), 202);
    assert_eq!(r.headers()["range"], "0-9");
    // Out of order: 416, and the session is unchanged.
    let r = patch("20-29", &data[20..30]).await.unwrap();
    assert_eq!(r.status(), 416);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["errors"][0]["code"], "BLOB_UPLOAD_INVALID");
    let r = http.get(format!("{base}{loc}")).send().await.unwrap();
    assert_eq!(r.status(), 204);
    assert_eq!(r.headers()["range"], "0-9");
    let r = patch("10-29", &data[10..30]).await.unwrap();
    assert_eq!(r.status(), 202);
    let d = Digest::sha256(&data);
    // A wrong digest is refused.
    let r = http
        .put(format!("{base}{loc}?digest={}", Digest::sha256(b"x")))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    assert_eq!(
        r.json::<Value>().await.unwrap()["errors"][0]["code"],
        "DIGEST_INVALID"
    );
    // The client's chunked path: a small chunk size forces PATCH uploads.
    let client = RegistryClient::new(ClientOptions {
        chunk_size: 7,
        ..Default::default()
    })
    .unwrap();
    let rr = reference(&s, "kb/chunks:x");
    assert!(
        client
            .push_blob(&rr, &d, Bytes::from(data.clone()), None)
            .await
            .unwrap()
    );
    assert_eq!(
        client.pull_blob(&rr, &d, Some(30)).await.unwrap().as_ref(),
        data.as_slice()
    );
    // Cross-repository mount.
    let other = reference(&s, "kb/other:x");
    assert!(
        !client
            .push_blob(&other, &d, Bytes::from(data.clone()), Some("kb/chunks"))
            .await
            .unwrap()
    );
    assert_eq!(client.blob_exists(&other, &d).await.unwrap(), Some(30));
    // Range requests.
    let r = http
        .get(format!("{base}/v2/kb/chunks/blobs/{d}"))
        .header("range", "bytes=5-9")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()["content-range"], "bytes 5-9/30");
    assert_eq!(r.bytes().await.unwrap().as_ref(), &data[5..10]);
    // --max-blob-size.
    let small = start(&["--memory", "--max-blob-size", "8"]).await;
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    let err = client
        .push_blob(&reference(&small, "kb/big:x"), &d, Bytes::from(data), None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, OciError::Registry { status: 413, .. }),
        "{err}"
    );
    small.shutdown().await.unwrap();
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_and_catalog_paginate() {
    let s = start(&["--memory"]).await;
    let dir = workspace("testdata/aixf-federation/household");
    for t in ["v1", "v2", "v3", "v4", "v5"] {
        push(&s, &dir, &format!("kb/household:{t}")).await.unwrap();
    }
    let http = reqwest::Client::new();
    let r = http
        .get(format!("{}/v2/kb/household/tags/list?n=2", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        r.headers()["link"],
        "</v2/kb/household/tags/list?n=2&last=v2>; rel=\"next\""
    );
    let v: Value = r.json().await.unwrap();
    assert_eq!(v, json!({"name": "kb/household", "tags": ["v1", "v2"]}));
    let v: Value = http
        .get(format!("{}/v2/kb/household/tags/list?n=2&last=v4", s.url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["tags"], json!(["v5"]));
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    assert_eq!(
        client
            .list_tags(&reference(&s, "kb/household:v1"))
            .await
            .unwrap(),
        vec!["v1", "v2", "v3", "v4", "v5"]
    );
    let r = http
        .get(format!("{}/v2/kb/nothing/tags/list", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    let v: Value = http
        .get(format!("{}/v2/_catalog", s.url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["repositories"], json!(["kb/household"]));
    // The held version is the newest push; deleting its tag keeps the content by digest.
    let (_, v) = get_json(&format!("{}/akb/v1/bundles/household", s.url())).await;
    assert_eq!(v["tag"], "v5");
    assert_eq!(v["tags"], json!(["v1", "v2", "v3", "v4", "v5"]));
    client
        .delete_manifest(&reference(&s, "kb/household:v5"), "v5")
        .await
        .unwrap();
    let (_, v) = get_json(&format!("{}/akb/v1/bundles/household", s.url())).await;
    assert_eq!(v["tag"], "v4");
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn health_endpoints_and_unknown_routes() {
    let s = start(&["--memory"]).await;
    let http = reqwest::Client::new();
    let r = http
        .get(format!("{}/healthz", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers().contains_key("x-request-id"));
    assert_eq!(
        http.get(format!("{}/readyz", s.url()))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    let r = http.get(format!("{}/v2/", s.url())).send().await.unwrap();
    assert_eq!(
        r.headers()["docker-distribution-api-version"],
        "registry/2.0"
    );
    let r = http
        .get(format!("{}/v2/kb/x/manifests/nope", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    assert_eq!(
        r.json::<Value>().await.unwrap()["errors"][0]["code"],
        "MANIFEST_UNKNOWN"
    );
    let r = http
        .get(format!("{}/v2/BAD/manifests/x", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    assert_eq!(
        r.json::<Value>().await.unwrap()["errors"][0]["code"],
        "NAME_INVALID"
    );
    s.shutdown().await.unwrap();
}
