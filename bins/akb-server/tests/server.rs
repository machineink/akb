// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! akb-server end to end: OCI push/pull of AI-XF bundles with the akb-oci client, the
//! federation API (§9.5 manifest, §9.2 resolution, §9.7 search, §9.8 concepts), push policy,
//! auth (scoped tokens and the token flow), referrers (`attach`/`discover` with the referrers
//! API and the referrers tag schema, `--attach-reports`), forwarded headers, the metrics token,
//! chunked uploads, upload expiry, garbage collection, manifest content negotiation, tag
//! pagination, JSON-LD concepts and bundles, and the schema routes, on in-memory, filesystem and
//! S3 storage (the S3 variants run when `AKB_TEST_S3_ENDPOINT` is set, e.g. by
//! `eval "$(scripts/s3-emulator.sh start)"`, and are skipped otherwise).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use akb_aixf::conformance::conformance_level;
use akb_aixf::federation::Federation;
use akb_aixf::identity::AixfBundle;
use akb_aixf::manifest::FederationManifest;
use akb_oci::bundle::{PullOptions, PushOptions, pull_bundle, pull_to_cache, push_bundle};
use akb_oci::client::{ClientOptions, Credentials, RegistryClient};
use akb_oci::digest::Algorithm;
use akb_oci::digest::Digest;
use akb_oci::reference::Reference;
use akb_oci::referrers::{ArtifactFile, AttachRequest, ReferrersSource, referrers_tag};
use akb_oci::report::{ReportTool, build_report, fetch_validation_report};
use akb_oci::types::{
    ARTIFACT_TYPE_VALIDATION_REPORT, Descriptor, EMPTY_JSON, ImageIndex, ImageManifest,
    MEDIA_TYPE_IMAGE_INDEX, MEDIA_TYPE_IMAGE_MANIFEST, annotations,
};
use akb_oci::{OciError, pack_bundle_with};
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

/// `--storage s3://<bucket>/<fresh prefix>` and the emulator flags, or `None` (the test is
/// skipped) when `AKB_TEST_S3_ENDPOINT` is not set.
async fn s3_storage(name: &str) -> Option<Vec<String>> {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let Some(endpoint) = env("AKB_TEST_S3_ENDPOINT") else {
        eprintln!("skipping {name} on S3: AKB_TEST_S3_ENDPOINT is not set");
        return None;
    };
    let endpoint = endpoint.trim_end_matches('/').to_string();
    let bucket = env("AKB_TEST_S3_BUCKET").unwrap_or_else(|| "akb-test".into());
    // Emulators accept an unsigned bucket creation; real buckets already exist.
    let _ = reqwest::Client::new()
        .put(format!("{endpoint}/{bucket}"))
        .send()
        .await;
    let mut args = vec![
        "--storage".to_string(),
        format!("s3://{bucket}/t-{}/{name}", uuid::Uuid::new_v4().simple()),
        "--s3-endpoint".into(),
        endpoint.clone(),
        "--s3-access-key-id".into(),
        env("AKB_SERVER_S3_ACCESS_KEY_ID").unwrap_or_else(|| "test".into()),
        "--s3-secret-access-key".into(),
        env("AKB_SERVER_S3_SECRET_ACCESS_KEY").unwrap_or_else(|| "test".into()),
    ];
    if endpoint.starts_with("http://") {
        args.push("--s3-allow-http".into());
    }
    Some(args)
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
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
        // Bundles are sha512 artifacts by default: layer and manifest.
        let packed = pack_bundle_with(&dir, Algorithm::Sha512).unwrap();
        assert_eq!(pushed.layer_digest, packed.layer_digest);
        assert_eq!(pushed.manifest_digest.algorithm(), Algorithm::Sha512);
        assert!(
            pushed
                .reference
                .ends_with(&format!(":v1@{}", pushed.manifest_digest))
        );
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
            pack_bundle_with(&dest, Algorithm::Sha512)
                .unwrap()
                .layer_digest,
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
async fn push_pull_round_trip_on_s3_and_restart() {
    let Some(storage) = s3_storage("round-trip").await else {
        return;
    };
    let s = start(&strs(&storage)).await;
    round_trip(&s).await;
    let before = get_json(&format!("{}/akb/v1/federation", s.url())).await.1;
    s.shutdown().await.unwrap();
    // A restart (a fresh process would do the same) reloads the held bundles from the bucket.
    let s = start(&strs(&storage)).await;
    let after = get_json(&format!("{}/akb/v1/federation", s.url())).await.1;
    let pinned = |v: &Value| -> Vec<(Value, Value)> {
        v["bundles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| (b["namespace"].clone(), b["digest"].clone()))
            .collect()
    };
    assert_eq!(pinned(&before).len(), 3);
    assert_eq!(pinned(&before), pinned(&after));
    // Chunked uploads that span several multipart parts.
    let big: Vec<u8> = (0..(11u32 << 20)).map(|i| (i % 251) as u8).collect();
    let d = Digest::sha256(&big);
    let client = RegistryClient::new(ClientOptions {
        chunk_size: 3 << 20,
        ..Default::default()
    })
    .unwrap();
    let r = reference(&s, "kb/big:x");
    assert!(
        client
            .push_blob(&r, &d, Bytes::from(big.clone()), None)
            .await
            .unwrap()
    );
    assert_eq!(
        client
            .pull_blob(&r, &d, Some(big.len() as u64))
            .await
            .unwrap(),
        big
    );
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn federation_manifest_pulls_and_resolves_like_the_server() {
    federation_round_trip(&["--memory"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn federation_manifest_pulls_and_resolves_like_the_server_on_s3() {
    let Some(storage) = s3_storage("federation").await else {
        return;
    };
    federation_round_trip(&strs(&storage)).await;
}

async fn federation_round_trip(storage: &[&str]) {
    let mut args = storage.to_vec();
    args.extend(["--precedence", "household,nope"]);
    let s = start(&args).await;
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
        // Federation pins are sha512 manifest digests, cached under .akb/oci/sha512/<hex>.
        let d = Digest::parse(e.digest.as_deref().unwrap()).unwrap();
        assert_eq!(d.algorithm(), Algorithm::Sha512);
        let c = pull_to_cache(&r, &d, t.path(), &PullOptions::default())
            .await
            .unwrap();
        assert!(!c.cached);
        assert_eq!(
            Path::new(&c.entry),
            t.path().join(".akb/oci/sha512").join(d.hex())
        );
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
                    .starts_with("sha512:")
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

/// `GET <url>` with this `Accept` (none when empty): status, `Content-Type`, JSON body.
async fn get_accept(url: &str, accept: &str) -> (u16, String, Value) {
    let mut req = reqwest::Client::new().get(url);
    if !accept.is_empty() {
        req = req.header("accept", accept);
    }
    let r = req.send().await.unwrap();
    let status = r.status().as_u16();
    let content_type = r.headers()["content-type"].to_str().unwrap().to_string();
    (status, content_type, r.json().await.unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread")]
async fn concepts_and_bundles_negotiate_jsonld() {
    let s = start(&["--memory"]).await;
    // knowledge/ carries its ontology registry (.okf/), which maps Software Component to
    // schema:SoftwareSourceCode.
    push(&s, &workspace("knowledge"), "kb/akb:v1")
        .await
        .unwrap();
    let concept = format!("{}/akb/v1/concepts/akb/akb-rdf", s.url());
    let (status, content_type, v) = get_accept(&concept, "application/ld+json").await;
    assert_eq!(
        (status, content_type.as_str()),
        (200, "application/ld+json")
    );
    assert_eq!(v["@context"]["@vocab"], "https://w3id.org/okf/ext#");
    assert_eq!(v["@context"]["bundle"], "urn:okf:akb/");
    assert_eq!(v["@id"], "bundle:components/akb-rdf");
    let types = v["@type"].as_array().unwrap();
    assert!(types.iter().any(|t| t == "okf:Concept"), "{types:?}");
    assert!(
        types
            .iter()
            .any(|t| t == "https://schema.org/SoftwareSourceCode"),
        "{types:?}"
    );
    assert_eq!(v["title"], "akb-rdf");
    assert_eq!(v["okf:conceptId"], "components/akb-rdf");
    // JSON-LD preferred over JSON by q, or listed first at equal q.
    for accept in [
        "application/json;q=0.5, application/ld+json",
        "application/ld+json, application/json",
    ] {
        let (_, content_type, v) = get_accept(&concept, accept).await;
        assert_eq!(content_type, "application/ld+json", "{accept}");
        assert!(v["@context"].is_object(), "{accept}");
    }
    // Otherwise the plain JSON view, unchanged.
    for accept in [
        "",
        "*/*",
        "application/json",
        "application/json, application/ld+json;q=0.9",
        "application/ld+json;q=0",
    ] {
        let (status, content_type, v) = get_accept(&concept, accept).await;
        assert_eq!(status, 200, "{accept}");
        assert!(content_type.starts_with("application/json"), "{accept}");
        assert_eq!(v["ref"], "akb/akb-rdf", "{accept}");
        assert!(v.get("@context").is_none(), "{accept}");
    }
    // Unknown concepts and namespaces stay JSON error envelopes.
    for path in ["akb/nope", "nope/akb-rdf"] {
        let (status, content_type, v) = get_accept(
            &format!("{}/akb/v1/concepts/{path}", s.url()),
            "application/ld+json",
        )
        .await;
        assert_eq!(status, 404, "{path}");
        assert!(content_type.starts_with("application/json"), "{path}");
        assert_eq!(v["error"]["kind"], "validation");
    }
    // The bundle node: okf:Bundle with an embedded summary of every concept.
    let bundle = format!("{}/akb/v1/bundles/akb", s.url());
    let (status, content_type, v) = get_accept(&bundle, "application/ld+json").await;
    assert_eq!(
        (status, content_type.as_str()),
        (200, "application/ld+json")
    );
    assert!(v["@context"].is_object());
    assert_eq!(v["@id"], "urn:okf:akb/");
    assert_eq!(v["@type"], "okf:Bundle");
    let concepts = v["okf:hasConcept"].as_array().unwrap();
    let local = AixfBundle::load(workspace("knowledge")).unwrap();
    assert_eq!(concepts.len(), local.okf.concepts.len());
    assert!(
        concepts
            .iter()
            .any(|c| c["@id"] == "bundle:components/akb-rdf")
    );
    let (_, content_type, v) = get_accept(&bundle, "application/json").await;
    assert!(content_type.starts_with("application/json"));
    assert_eq!(v["namespace"], "akb");
    s.shutdown().await.unwrap();
}

/// Bundle routes for the viewer: 404 envelopes for a namespace that is not held.
const BUNDLE_VIEWS: [&str; 4] = ["graph", "ontology", "versions", "reports/sha256:00"];

#[tokio::test(flavor = "multi_thread")]
async fn bundle_graph_ontology_and_describe_serve_knowledge() {
    let s = start(&["--memory"]).await;
    push(&s, &workspace("knowledge"), "kb/akb:v1")
        .await
        .unwrap();
    let local = AixfBundle::load(workspace("knowledge")).unwrap();
    let base = format!("{}/akb/v1/bundles", s.url());

    // The typed link graph: one node per concept, the edges of akb_aixf::links::typed_graph.
    let (status, v) = get_json(&format!("{base}/akb/graph")).await;
    assert_eq!(status, 200);
    assert_eq!(v["namespace"], "akb");
    let nodes = v["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), local.okf.concepts.len());
    let rdf = nodes.iter().find(|n| n["id"] == "akb-rdf").unwrap();
    assert_eq!(
        rdf,
        &json!({"id": "akb-rdf", "ref": "akb/akb-rdf", "type": "Software Component",
                "title": "akb-rdf", "status": "stable", "trust_tier": "unverified"})
    );
    let edges = v["edges"].as_array().unwrap();
    assert_eq!(
        edges.len(),
        akb_aixf::links::typed_graph(&local).edges.len()
    );
    for e in edges {
        let origin = e["origin"].as_str().unwrap();
        assert!(["declared", "inverse", "body"].contains(&origin), "{e}");
        assert!(e["from"].is_string() && e["rel"].is_string(), "{e}");
        assert!(e["to"]["id"].is_string(), "{e}");
        if origin != "body" {
            assert!(e["tier"].is_string(), "{e}");
        }
    }
    assert!(edges.iter().any(|e| e["from"] == "akb-rdf"
        && e["to"] == json!({"id": "akb-okf"})
        && e["rel"] == "depends-on"
        && e["origin"] == "declared"));
    assert!(edges.iter().any(|e| e["from"] == "akb-okf"
        && e["to"] == json!({"id": "akb-rdf"})
        && e["rel"] == "depended-on-by"
        && e["origin"] == "inverse"));

    // The ontology view of .okf/ontology.yaml.
    let (status, v) = get_json(&format!("{base}/akb/ontology")).await;
    assert_eq!(status, 200);
    assert_eq!(v["namespace"], "akb");
    let schema = v["ontologies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["prefix"] == "schema")
        .unwrap();
    assert_eq!(schema["iri"], "https://schema.org/");
    assert!(schema["classes"].as_u64().unwrap() > 0, "{schema}");
    let components = local
        .okf
        .concepts
        .iter()
        .filter(|c| c.type_name() == "Software Component")
        .count();
    assert!(
        v["mappings"].as_array().unwrap().contains(&json!({
            "type": "Software Component",
            "class": "https://schema.org/SoftwareSourceCode",
            "curie": "schema:SoftwareSourceCode",
            "label": "SoftwareSourceCode",
            "concepts": components,
        })),
        "{}",
        v["mappings"]
    );
    assert_eq!(v["coverage"]["coverage_pct"], 100.0);
    assert_eq!(v["coverage"]["unmapped_count"], 0);
    assert!(v["coverage"]["types"].is_array() && v["coverage"]["overrides"].is_array());
    // OWL: schema:Thing > schema:CreativeWork > schema:SoftwareSourceCode.
    let child = |n: &Value, curie: &str| {
        n["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["curie"] == curie)
            .cloned()
            .unwrap_or_else(|| panic!("no {curie} under {n}"))
    };
    let owl = json!({"children": v["trees"]["owl"]});
    let thing = child(&owl, "schema:Thing");
    assert_eq!(thing["iri"], "https://schema.org/Thing");
    let code = child(
        &child(&thing, "schema:CreativeWork"),
        "schema:SoftwareSourceCode",
    );
    assert_eq!(code["label"], "SoftwareSourceCode");
    // SKOS: the bundle's own taxonomy file, its scheme with the types as top concepts.
    let skos = json!({"children": v["trees"]["skos"]});
    let scheme = child(&skos, "urn:okf:akb/scheme");
    assert_eq!(scheme["label"], "akb knowledge base");
    assert_eq!(
        child(&scheme, "urn:okf:akb/type/Application")["label"],
        "Application"
    );

    // describe counts on the bundle detail.
    let (_, v) = get_json(&format!("{base}/akb")).await;
    let d = akb_okf::authoring::describe(&local.okf);
    assert_eq!(v["describe"]["by_type"], json!(d.types));
    assert_eq!(v["describe"]["by_tag"], json!(d.tags));
    assert_eq!(
        v["describe"]["by_status"],
        json!({"stable": local.okf.concepts.len()})
    );
    assert_eq!(v["describe"]["by_trust"], json!(d.trust));

    // Namespaces that are not held: 404 envelopes.
    for view in BUNDLE_VIEWS {
        let (status, v) = get_json(&format!("{base}/nope/{view}")).await;
        assert_eq!(status, 404, "{view}");
        assert_eq!(v["error"]["kind"], "validation", "{view}");
        assert_eq!(v["error"]["code"], 404, "{view}");
    }
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn bundle_versions_and_reports_list_every_tag() {
    let s = start(&["--memory", "--attach-reports"]).await;
    let older = bundle_copy(&workspace("knowledge"), |t| {
        t.replace(
            "generated: \"2026-12-30T00:00:00Z\"",
            "generated: \"2026-12-01T00:00:00Z\"",
        )
    });
    let v0 = push(&s, older.path(), "kb/akb:v0").await.unwrap();
    let v1 = push(&s, &workspace("knowledge"), "kb/akb:v1")
        .await
        .unwrap();
    assert_ne!(v0.manifest_digest, v1.manifest_digest);
    // A tag of a manifest that is not a bundle (a signature) is left out.
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    let sig = client
        .attach(&reference(&s, "kb/akb:v1"), &signature_request(b"sig"))
        .await
        .unwrap()
        .descriptor;
    let http = reqwest::Client::new();
    let sig_bytes = http
        .get(format!("{}/v2/kb/akb/manifests/{}", s.url(), sig.digest))
        .header("accept", MEDIA_TYPE_IMAGE_MANIFEST)
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let put = http
        .put(format!("{}/v2/kb/akb/manifests/signed", s.url()))
        .header("content-type", MEDIA_TYPE_IMAGE_MANIFEST)
        .body(sig_bytes)
        .send()
        .await
        .unwrap();
    assert_eq!(put.status(), 201);

    let base = format!("{}/akb/v1/bundles/akb", s.url());
    let (status, v) = get_json(&format!("{base}/versions")).await;
    assert_eq!(status, 200);
    assert_eq!(v["namespace"], "akb");
    assert_eq!(v["repository"], "kb/akb");
    let versions = v["versions"].as_array().unwrap();
    let tags: Vec<&str> = versions
        .iter()
        .map(|x| x["tag"].as_str().unwrap())
        .collect();
    assert_eq!(tags, ["v1", "v0"], "newest created first: {v}");
    let (held, old) = (&versions[0], &versions[1]);
    assert_eq!(held["digest"], json!(v1.manifest_digest));
    assert_eq!(held["held"], true);
    assert_eq!(held["level"], 3);
    assert_eq!(held["created"], "2026-12-30T00:00:00Z");
    assert!(held["pushed_at"].is_string(), "{held}");
    assert_eq!(held["report"]["errors"], 0);
    assert_eq!(held["report"]["aixf_level"], "3");
    assert_eq!(old["digest"], json!(v0.manifest_digest));
    assert_eq!(old["held"], false);
    assert!(old["pushed_at"].is_null(), "{old}");
    assert_eq!(old["level"], 3, "from the report: {old}");
    assert_eq!(old["created"], "2026-12-01T00:00:00Z");

    // The stored report of either version, as its referrer holds it.
    for (x, digest) in [(held, &v1.manifest_digest), (old, &v0.manifest_digest)] {
        let r = reqwest::get(format!("{base}/reports/{digest}"))
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["content-type"], ARTIFACT_TYPE_VALIDATION_REPORT);
        let report: Value = r.json().await.unwrap();
        assert_eq!(report["bundle"]["digest"], json!(digest));
        assert_eq!(report["bundle"]["namespace"], "akb");
        assert_eq!(report["tool"]["name"], "akb-server");
        assert_eq!(report["aixf_level"], x["level"]);
    }
    // Not a digest: 400; not a bundle manifest of the namespace: 404.
    let (status, v) = get_json(&format!("{base}/reports/nope")).await;
    assert_eq!((status, &v["error"]["kind"]), (400, &json!("usage")));
    for digest in [Digest::sha256(b"nope"), sig.digest.clone()] {
        let (status, v) = get_json(&format!("{base}/reports/{digest}")).await;
        assert_eq!(status, 404, "{digest}");
        assert_eq!(v["error"]["kind"], "validation");
    }
    s.shutdown().await.unwrap();

    // Without reports: no summary, no level for versions that are not held, 404 for the report.
    let s = start(&["--memory"]).await;
    let v0 = push(&s, older.path(), "kb/akb:v0").await.unwrap();
    push(&s, &workspace("knowledge"), "kb/akb:v1")
        .await
        .unwrap();
    let base = format!("{}/akb/v1/bundles/akb", s.url());
    let (_, v) = get_json(&format!("{base}/versions")).await;
    assert_eq!(v["versions"][0]["level"], 3);
    assert!(v["versions"][0]["report"].is_null(), "{v}");
    assert!(v["versions"][1]["level"].is_null(), "{v}");
    let (status, v) = get_json(&format!("{base}/reports/{}", v0.manifest_digest)).await;
    assert_eq!(status, 404);
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("has no validation report"),
        "{v}"
    );
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn concepts_carry_backlinks_and_successor_chains() {
    let s = start(&["--memory"]).await;
    for (dir, ns) in bundles() {
        push(&s, &dir, &format!("kb/{ns}:v1")).await.unwrap();
    }
    let url = |r: &str| format!("{}/akb/v1/concepts/{r}", s.url());
    // payments-api is merged into payment-service, itself superseded by payment-service-v2.
    let (_, v) = get_json(&url("example-payments/payments-api")).await;
    assert_eq!(
        v["successors"],
        json!([
            "example-payments/payment-service",
            "example-payments/payment-service-v2"
        ])
    );
    let (_, v) = get_json(&url("example-payments/payment-service-v2")).await;
    assert_eq!(v["successors"], json!([]));
    let backlinks = v["backlinks"].as_array().unwrap();
    // Across bundles: data-eng's qualified link.
    assert!(
        backlinks.contains(
            &json!({"from": "orders-events", "ref": "data-eng/orders-events",
                                   "rel": "depended-on-by", "title": "Orders Event Stream"})
        ),
        "{backlinks:?}"
    );
    // In the bundle: the superseded_by field and the superseded-by edge.
    let (_, v) = get_json(&url("example-payments/payment-service")).await;
    let rels: Vec<(&str, &str)> = v["backlinks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| (b["ref"].as_str().unwrap(), b["rel"].as_str().unwrap()))
        .collect();
    assert!(
        rels.contains(&("example-payments/payments-api", "merged-into"))
            && rels.contains(&("example-payments/payments-api", "superseded-by")),
        "{rels:?}"
    );
    assert!(rels.windows(2).all(|w| w[0] < w[1]), "sorted: {rels:?}");
    assert!(
        !rels
            .iter()
            .any(|(r, _)| *r == "example-payments/payment-service")
    );
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn bundle_views_need_a_token_when_private() {
    let s = start(&["--memory", "--token", "s3cret", "--private"]).await;
    let pushed = push_bundle(
        &workspace("knowledge"),
        &reference(&s, "kb/akb:v1"),
        &token_opts("s3cret"),
    )
    .await
    .unwrap();
    let http = reqwest::Client::new();
    let mut paths: Vec<String> = BUNDLE_VIEWS
        .iter()
        .map(|v| format!("/akb/v1/bundles/akb/{v}"))
        .collect();
    paths.push(format!(
        "/akb/v1/bundles/akb/reports/{}",
        pushed.manifest_digest
    ));
    paths.push("/akb/v1/bundles/akb".into());
    paths.push("/akb/v1/concepts/akb/akb-rdf".into());
    for p in &paths {
        let r = http.get(format!("{}{p}", s.url())).send().await.unwrap();
        assert_eq!(r.status(), 401, "{p}");
        assert!(www_authenticate(&r).contains("pull"), "{p}");
        let r = http
            .get(format!("{}{p}", s.url()))
            .bearer_auth("wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 401, "{p}");
    }
    for view in ["graph", "ontology", "versions"] {
        let r = http
            .get(format!("{}/akb/v1/bundles/akb/{view}", s.url()))
            .bearer_auth("s3cret")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "{view}");
    }
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn schemas_serve_linkml_and_generated_artifacts() {
    let s = start(&["--memory"]).await;
    let http = reqwest::Client::new();
    let get = |file: &str| {
        let req = http.get(format!("{}/akb/v1/schemas/{file}", s.url()));
        async move {
            let r = req.send().await.unwrap();
            let status = r.status().as_u16();
            let content_type = r.headers()["content-type"].to_str().unwrap().to_string();
            (status, content_type, r.text().await.unwrap())
        }
    };
    for (name, source) in [
        ("okf", akb_linkml::okf_schema_source()),
        ("aixf", akb_linkml::aixf_schema_source()),
    ] {
        let view = akb_linkml::view_for(name).unwrap();
        let (status, content_type, body) = get(name).await;
        assert_eq!(status, 200, "{name}");
        assert!(
            content_type.starts_with("application/yaml"),
            "{content_type}"
        );
        assert_eq!(body, source);
        let (status, content_type, body) = get(&format!("{name}.jsonld")).await;
        assert_eq!(
            (status, content_type.as_str()),
            (200, "application/ld+json")
        );
        let v: Value = serde_json::from_str(&body).unwrap();
        assert!(v["@context"].is_object());
        assert_eq!(v, akb_linkml::to_jsonld_context(&view));
        let (status, content_type, body) = get(&format!("{name}.json")).await;
        assert_eq!(
            (status, content_type.as_str()),
            (200, "application/schema+json")
        );
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v, akb_linkml::to_json_schema(&view, None));
        let (status, content_type, body) = get(&format!("{name}.shacl.ttl")).await;
        assert_eq!(status, 200);
        assert!(content_type.starts_with("text/turtle"), "{content_type}");
        assert_eq!(body, akb_linkml::to_shacl_turtle(&view));
        assert!(body.contains("sh:NodeShape"));
    }
    for file in ["nope", "nope.jsonld", "okf.xml", "okf.shacl", "aixf.ttl"] {
        let (status, content_type, body) = get(file).await;
        assert_eq!(status, 404, "{file}");
        assert!(content_type.starts_with("application/json"), "{file}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (v["error"]["kind"].as_str(), v["error"]["code"].as_u64()),
            (Some("validation"), Some(404))
        );
    }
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
    // I8: an unknown endpoint is not a NAME_UNKNOWN repository.
    let r = http
        .get(format!("{}/v2/kb/x/nonsense", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["errors"][0]["code"], "UNSUPPORTED", "{v}");
    assert!(
        v["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("no such endpoint")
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

/// `POST` + monolithic `PUT` of a blob over plain HTTP; returns its digest.
async fn upload_blob(s: &RunningServer, repo: &str, data: &[u8], auth: Option<&str>) -> Digest {
    let http = reqwest::Client::new();
    let with = |r: reqwest::RequestBuilder| match auth {
        Some(t) => r.bearer_auth(t),
        None => r,
    };
    let r = with(http.post(format!("{}/v2/{repo}/blobs/uploads/", s.url())))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 202, "{:?}", r.text().await);
    let loc = r.headers()["location"].to_str().unwrap().to_string();
    let d = Digest::sha256(data);
    let r = with(http.put(format!("{}{loc}?digest={d}", s.url())))
        .body(data.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
    d
}

async fn blob_status(s: &RunningServer, repo: &str, d: &Digest) -> u16 {
    reqwest::Client::new()
        .head(format!("{}/v2/{repo}/blobs/{d}", s.url()))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

async fn garbage_collection_keeps_referenced_blobs(storage: &[&str]) {
    let s = start(storage).await;
    let dir = workspace("testdata/aixf-federation/household");
    let pushed = push(&s, &dir, "kb/household:v1").await.unwrap();
    let orphan = upload_blob(&s, "kb/household", b"never referenced", None).await;
    // Within the grace period the orphan stays.
    let r = akb_server::collect_garbage(&s.state, std::time::Duration::from_secs(3600), false)
        .await
        .unwrap();
    assert_eq!(r.blobs_deleted, 0, "{r:?}");
    let r = akb_server::collect_garbage(&s.state, std::time::Duration::ZERO, true)
        .await
        .unwrap();
    assert!(r.dry_run);
    assert_eq!(r.deleted, vec![orphan.to_string()]);
    assert_eq!(blob_status(&s, "kb/household", &orphan).await, 200);
    let r = akb_server::collect_garbage(&s.state, std::time::Duration::ZERO, false)
        .await
        .unwrap();
    assert_eq!(r.deleted, vec![orphan.to_string()]);
    assert_eq!(r.bytes_freed, 16);
    assert_eq!(r.links_removed, 1);
    assert_eq!(blob_status(&s, "kb/household", &orphan).await, 404);
    // The bundle is intact.
    let out = tempfile::tempdir().unwrap();
    let pulled = pull_bundle(
        &reference(&s, "kb/household:v1"),
        out.path().join("b"),
        &PullOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(pulled.layer_digest, pushed.layer_digest);
    // Deleting the manifest frees the layer and the manifest on the next run.
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    client
        .delete_manifest(
            &reference(&s, "kb/household:v1"),
            &pushed.manifest_digest.to_string(),
        )
        .await
        .unwrap();
    let r = akb_server::collect_garbage(&s.state, std::time::Duration::ZERO, false)
        .await
        .unwrap();
    assert!(
        r.deleted.contains(&pushed.layer_digest.to_string()),
        "{r:?}"
    );
    assert!(
        r.deleted.contains(&pushed.manifest_digest.to_string()),
        "{r:?}"
    );
    assert_eq!(
        blob_status(&s, "kb/household", &pushed.layer_digest).await,
        404
    );
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn garbage_collection_in_memory() {
    garbage_collection_keeps_referenced_blobs(&["--memory"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn garbage_collection_on_s3() {
    let Some(storage) = s3_storage("gc").await else {
        return;
    };
    garbage_collection_keeps_referenced_blobs(&strs(&storage)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn gc_subcommand_and_periodic_gc() {
    let t = tempfile::tempdir().unwrap();
    let storage = t.path().join("store");
    let storage = storage.to_str().unwrap();
    let s = start(&["--storage", storage]).await;
    let dir = workspace("testdata/aixf-federation/data-eng");
    push(&s, &dir, "kb/data-eng:v1").await.unwrap();
    let orphan = upload_blob(&s, "kb/data-eng", b"orphan", None).await;
    s.shutdown().await.unwrap();
    let gc = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_akb-server"))
            .arg("gc")
            .args(args)
            .env_remove("AKB_SERVER_STORAGE")
            .env_remove("AKB_SERVER_MEMORY")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let v = gc(&["--storage", storage, "--dry-run", "--grace", "0s"]);
    assert_eq!(v["dry_run"], true);
    assert_eq!(v["blobs_deleted"], 1);
    assert_eq!(v["deleted"], json!([orphan.to_string()]));
    let v = gc(&["--storage", storage]);
    assert_eq!(v["blobs_deleted"], 0, "default grace is 1h: {v}");
    assert_eq!(v["grace_seconds"], 3600);
    let v = gc(&["--storage", storage, "--grace", "0s"]);
    assert_eq!(v["blobs_deleted"], 1);
    assert_eq!(v["bytes_freed"], 6);
    assert_eq!(v["blobs_scanned"], 4);
    assert_eq!(v["blobs_kept"], 3);
    // The bundle survives, and a restart still holds it.
    let s = start(&["--storage", storage]).await;
    let (_, v) = get_json(&format!("{}/akb/v1/bundles", s.url())).await;
    assert_eq!(v["count"], 1);
    s.shutdown().await.unwrap();

    // --gc-interval collects in the background.
    let s = start(&["--memory", "--gc-interval", "200ms", "--gc-grace", "0s"]).await;
    let orphan = upload_blob(&s, "kb/x", b"short-lived", None).await;
    let mut gone = false;
    for _ in 0..50 {
        if blob_status(&s, "kb/x", &orphan).await == 404 {
            gone = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(gone, "periodic GC did not collect the orphan blob");
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_sessions_expire() {
    let s = start(&["--memory", "--upload-ttl", "1s"]).await;
    let http = reqwest::Client::new();
    let base = s.url();
    let post = || async {
        let r = http
            .post(format!("{base}/v2/kb/ttl/blobs/uploads/"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 202);
        r.headers()["location"].to_str().unwrap().to_string()
    };
    let active = post().await;
    let idle = post().await;
    // Activity keeps a session alive past the TTL.
    for i in 0..4u8 {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let r = http
            .patch(format!("{base}{active}"))
            .header("content-type", "application/octet-stream")
            .body(vec![i])
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 202);
    }
    let r = http.get(format!("{base}{idle}")).send().await.unwrap();
    assert_eq!(r.status(), 404);
    assert_eq!(
        r.json::<Value>().await.unwrap()["errors"][0]["code"],
        "BLOB_UPLOAD_UNKNOWN"
    );
    let r = http.get(format!("{base}{active}")).send().await.unwrap();
    assert_eq!(r.status(), 204);
    assert_eq!(r.headers()["range"], "0-3");
    // The reaper deletes abandoned sessions without any request touching them.
    let sessions = s.state.storage.upload_sessions().await.unwrap();
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    tokio::time::sleep(std::time::Duration::from_millis(1800)).await;
    assert!(s.state.storage.upload_sessions().await.unwrap().is_empty());
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn manifests_honour_accept() {
    let s = start(&["--memory"]).await;
    let dir = workspace("testdata/aixf-federation/household");
    let pushed = push(&s, &dir, "kb/household:v1").await.unwrap();
    let http = reqwest::Client::new();
    let url = format!("{}/v2/kb/household/manifests/v1", s.url());
    let get = |accept: Vec<&'static str>, head: bool| {
        let mut r = if head {
            http.head(&url)
        } else {
            http.get(&url)
        };
        for a in accept {
            r = r.header("accept", a);
        }
        r.send()
    };
    let r = get(vec![], false).await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], MEDIA_TYPE_IMAGE_MANIFEST);
    assert!(pushed.manifest_digest.matches(&r.bytes().await.unwrap()));
    for ok in [
        vec!["*/*"],
        vec!["application/*"],
        vec![MEDIA_TYPE_IMAGE_MANIFEST],
        vec![
            "application/vnd.oci.image.index.v1+json",
            MEDIA_TYPE_IMAGE_MANIFEST,
        ],
        vec![
            "application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json;q=0.5",
        ],
    ] {
        let r = get(ok.clone(), false).await.unwrap();
        assert_eq!(r.status(), 200, "{ok:?}");
        assert_eq!(get(ok.clone(), true).await.unwrap().status(), 200, "{ok:?}");
    }
    for refused in [
        vec!["application/vnd.oci.image.index.v1+json"],
        vec!["application/vnd.docker.distribution.manifest.v2+json"],
        vec!["application/vnd.oci.image.manifest.v1+json;q=0"],
        vec!["text/*"],
    ] {
        let r = get(refused.clone(), false).await.unwrap();
        assert_eq!(r.status(), 404, "{refused:?}");
        let v: Value = r.json().await.unwrap();
        assert_eq!(v["errors"][0]["code"], "MANIFEST_UNKNOWN");
        assert_eq!(
            v["errors"][0]["detail"]["mediaType"],
            MEDIA_TYPE_IMAGE_MANIFEST
        );
        assert_eq!(get(refused, true).await.unwrap().status(), 404);
    }
    s.shutdown().await.unwrap();
}

fn www_authenticate(r: &reqwest::Response) -> String {
    r.headers()["www-authenticate"]
        .to_str()
        .unwrap()
        .to_string()
}

fn basic_opts(user: &str, pass: &str) -> PushOptions {
    PushOptions {
        client: ClientOptions {
            credentials: Credentials::Basic {
                username: user.into(),
                password: pass.into(),
            },
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_are_scoped_per_repository() {
    let t = tempfile::tempdir().unwrap();
    let tokens = t.path().join("tokens.yaml");
    std::fs::write(
        &tokens,
        "- token: reader\n  name: reader\n  pull: [\"kb/household\"]\n",
    )
    .unwrap();
    let s = start(&[
        "--memory",
        "--namespace-policy",
        "any",
        "--token",
        "admin,ci:s3cret:push:kb/*",
        "--tokens-file",
        tokens.to_str().unwrap(),
    ])
    .await;
    let http = reqwest::Client::new();
    let base = s.url();
    let hh = workspace("testdata/aixf-federation/household");
    // A configured secret inside its scope works directly …
    upload_blob(&s, "kb/household", b"ci blob", Some("s3cret")).await;
    // … and outside it is refused with 403 insufficient_scope.
    let r = http
        .post(format!("{base}/v2/other/x/blobs/uploads/"))
        .bearer_auth("s3cret")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let c = www_authenticate(&r);
    assert!(c.contains("error=\"insufficient_scope\""), "{c}");
    assert!(c.contains("scope=\"repository:other/x:pull,push\""), "{c}");
    assert_eq!(
        r.json::<Value>().await.unwrap()["errors"][0]["code"],
        "DENIED"
    );
    // A pull-only token cannot push.
    let r = http
        .post(format!("{base}/v2/kb/household/blobs/uploads/"))
        .bearer_auth("reader")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    // The token endpoint grants the intersection of requested and allowed scopes.
    let r = http
        .get(format!(
            "{base}/akb/v1/token?service=akb-server&scope=repository:kb/household:pull,push&scope=repository:other/x:pull,push"
        ))
        .basic_auth("ci", Some("s3cret"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(
        v["access"],
        json!([{"type": "repository", "name": "kb/household", "actions": ["pull", "push"]}])
    );
    assert_eq!(v["expires_in"], 3600);
    let issued = v["token"].as_str().unwrap().to_string();
    assert_ne!(issued, "s3cret");
    upload_blob(&s, "kb/household", b"issued", Some(&issued)).await;
    // Outside the issued scope: 401 with insufficient_scope, so clients exchange again.
    let r = http
        .post(format!("{base}/v2/kb/other/blobs/uploads/"))
        .bearer_auth(&issued)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let c = www_authenticate(&r);
    assert!(c.contains("error=\"insufficient_scope\""), "{c}");
    assert!(c.contains("scope=\"repository:kb/other:pull,push\""), "{c}");
    // Bad credentials get no token.
    let r = http
        .get(format!("{base}/akb/v1/token?scope=repository:kb/a:push"))
        .basic_auth("ci", Some("wrong"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    // A tampered issued token is unknown.
    let r = http
        .post(format!("{base}/v2/kb/household/blobs/uploads/"))
        .bearer_auth(format!("{issued}x"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert!(!www_authenticate(&r).contains("insufficient_scope"));

    // The Docker/oras flow end to end with the akb client: Basic → token exchange per scope.
    push_bundle(
        &hh,
        &reference(&s, "kb/household:v1"),
        &basic_opts("ci", "s3cret"),
    )
    .await
    .unwrap();
    let err = push_bundle(
        &hh,
        &reference(&s, "teams/household:v1"),
        &basic_opts("ci", "s3cret"),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, OciError::Unauthorized { .. }), "{err}");
    // The full-access secret pushes anywhere.
    push_bundle(
        &hh,
        &reference(&s, "teams/household:v1"),
        &basic_opts("x", "admin"),
    )
    .await
    .unwrap();
    s.shutdown().await.unwrap();

    // --private: reads need pull access, the catalog is filtered, the federation API needs
    // pull access to every held bundle's repository.
    let s = start(&[
        "--memory",
        "--private",
        "--token",
        "admin,reader:r:pull:kb/household",
    ])
    .await;
    let base = s.url();
    let de = workspace("testdata/aixf-federation/data-eng");
    let admin = PushOptions {
        client: ClientOptions {
            credentials: Credentials::Token("admin".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    push_bundle(&hh, &reference(&s, "kb/household:v1"), &admin)
        .await
        .unwrap();
    push_bundle(&de, &reference(&s, "kb/data-eng:v1"), &admin)
        .await
        .unwrap();
    let get = |path: &str, token: Option<&str>| {
        let mut r = http.get(format!("{base}{path}"));
        if let Some(t) = token {
            r = r.bearer_auth(t);
        }
        r.send()
    };
    assert_eq!(
        get("/v2/kb/household/tags/list", None)
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        get("/v2/kb/household/tags/list", Some("r"))
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        get("/v2/kb/data-eng/tags/list", Some("r"))
            .await
            .unwrap()
            .status(),
        403
    );
    let v: Value = get("/v2/_catalog", Some("r"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["repositories"], json!(["kb/household"]));
    let v: Value = get("/v2/_catalog", Some("admin"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["repositories"], json!(["kb/data-eng", "kb/household"]));
    let r = get("/akb/v1/bundles", Some("r")).await.unwrap();
    assert_eq!(r.status(), 403);
    assert_eq!(
        get("/akb/v1/bundles", Some("admin"))
            .await
            .unwrap()
            .status(),
        200
    );
    let r = get("/akb/v1/bundles", None).await.unwrap();
    assert_eq!(r.status(), 401);
    let c = www_authenticate(&r);
    assert!(
        c.contains("scope=\"repository:kb/data-eng:pull repository:kb/household:pull\""),
        "{c}"
    );
    // Pulls with Basic credentials go through the token flow.
    let out = tempfile::tempdir().unwrap();
    let reader = PullOptions {
        client: basic_opts("reader", "r").client,
        ..Default::default()
    };
    pull_bundle(
        &reference(&s, "kb/household:v1"),
        out.path().join("hh"),
        &reader,
    )
    .await
    .unwrap();
    assert!(
        pull_bundle(
            &reference(&s, "kb/data-eng:v1"),
            out.path().join("de"),
            &reader
        )
        .await
        .is_err()
    );
    s.shutdown().await.unwrap();
}

/// The binary reads its configuration from `AKB_SERVER_*`: an inline scoped token list
/// (`AKB_SERVER_TOKENS_JSON`), `AKB_SERVER_UPLOAD_TTL` and `AKB_SERVER_GC_INTERVAL`; token
/// values never reach the logs.
#[tokio::test(flavor = "multi_thread")]
async fn binary_reads_tokens_json_and_intervals_from_the_environment() {
    use std::io::{BufRead, BufReader};
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_akb-server"))
        .args(["--listen", "127.0.0.1:0"])
        .env("AKB_SERVER_MEMORY", "true")
        .env_remove("AKB_SERVER_STORAGE")
        .env_remove("AKB_SERVER_TOKENS")
        .env(
            "AKB_SERVER_TOKENS_JSON",
            r#"[{"token": "inline-s3cret", "name": "deploy", "push": ["kb/*"]}]"#,
        )
        .env("AKB_SERVER_UPLOAD_TTL", "1s")
        .env("AKB_SERVER_GC_INTERVAL", "1h")
        .env("RUST_LOG", "debug")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        let mut all = String::new();
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(i) = line.find("addr=") {
                let addr: String = line[i + 5..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ':')
                    .collect();
                let _ = tx.send(addr);
            }
            all.push_str(&line);
            all.push('\n');
        }
        all
    });
    let addr = rx
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("akb-server did not log its address");
    let base = format!("http://{addr}");
    let http = reqwest::Client::new();
    let post = |repo: &str, token: &str| {
        http.post(format!("{base}/v2/{repo}/blobs/uploads/"))
            .bearer_auth(token)
            .send()
    };
    let r = post("kb/env", "inline-s3cret").await.unwrap();
    assert_eq!(r.status(), 202);
    let loc = r.headers()["location"].to_str().unwrap().to_string();
    assert_eq!(
        post("other/env", "inline-s3cret").await.unwrap().status(),
        403
    );
    assert_eq!(post("kb/env", "wrong").await.unwrap().status(), 401);
    // AKB_SERVER_UPLOAD_TTL=1s: the idle session expires.
    tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
    let r = http.get(format!("{base}{loc}")).send().await.unwrap();
    assert_eq!(r.status(), 404);
    let _ = child.kill();
    let _ = child.wait();
    let logs = reader.join().unwrap();
    assert!(!logs.contains("inline-s3cret"), "a token value was logged");
}

#[tokio::test(flavor = "multi_thread")]
async fn bundle_digest_policy_requires_sha512_for_aixf_bundles() {
    let s = start(&["--memory"]).await;
    let dir = workspace("testdata/aixf-federation/household");
    let http = reqwest::Client::new();
    // sha256 bundles are refused by default …
    let sha256 = PushOptions {
        digest_algorithm: Algorithm::Sha256,
        ..Default::default()
    };
    let err = push_bundle(&dir, &reference(&s, "kb/household:old"), &sha256)
        .await
        .unwrap_err();
    let detail = manifest_invalid(&err);
    assert_eq!(detail["policy"], "bundle-digest sha512", "{detail}");
    assert!(
        detail["layer_digest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    // I8: the refused push leaves no repository behind.
    let (_, catalog) = get_json(&format!("{}/v2/_catalog", s.url())).await;
    assert_eq!(catalog["repositories"], json!([]), "{catalog}");
    // … sha512 ones are held, pinned by their sha512 digest.
    let pushed = push(&s, &dir, "kb/household:v1").await.unwrap();
    let (_, v) = get_json(&format!("{}/akb/v1/bundles/household", s.url())).await;
    assert_eq!(v["digest"], json!(pushed.manifest_digest.to_string()));
    // A push of the same manifest by tag (as `oras copy` does) is addressed with sha512.
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    let r = reference(&s, "kb/household:v1");
    let m = client.pull_manifest(&r, "v1").await.unwrap();
    assert_eq!(m.digest, pushed.manifest_digest);
    let resp = http
        .put(format!("{}/v2/kb/household/manifests/copy", s.url()))
        .header("content-type", MEDIA_TYPE_IMAGE_MANIFEST)
        .body(m.bytes.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    assert_eq!(
        resp.headers()["docker-content-digest"],
        pushed.manifest_digest.to_string().as_str()
    );
    assert_eq!(
        client.pull_manifest(&r, "copy").await.unwrap().digest,
        pushed.manifest_digest
    );
    // Other artifacts are not affected: a sha256 image manifest by tag.
    let blob = upload_blob(&s, "kb/household", b"plain layer", None).await;
    let plain = ImageManifest {
        schema_version: 2,
        media_type: Some(MEDIA_TYPE_IMAGE_MANIFEST.into()),
        artifact_type: Some("application/vnd.example.thing".into()),
        config: Descriptor::empty(),
        layers: vec![Descriptor::new("application/octet-stream", blob, 11)],
        subject: None,
        annotations: None,
    };
    client
        .push_blob(
            &r,
            &Digest::sha256(EMPTY_JSON),
            Bytes::from_static(EMPTY_JSON),
            None,
        )
        .await
        .unwrap();
    let d = client
        .push_manifest(
            &r,
            "plain",
            MEDIA_TYPE_IMAGE_MANIFEST,
            Bytes::from(serde_json::to_vec(&plain).unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(d.algorithm(), Algorithm::Sha256);
    // Uploads honour `digest-algorithm` (end-4c).
    let r512 = http
        .post(format!(
            "{}/v2/kb/household/blobs/uploads/?digest-algorithm=sha512",
            s.url()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r512.status(), 202);
    let loc = r512.headers()["location"].to_str().unwrap().to_string();
    let d512 = Digest::of(Algorithm::Sha512, b"sha512 blob");
    let resp = http
        .put(format!("{}{loc}?digest={d512}", s.url()))
        .body(&b"sha512 blob"[..])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    let bad = http
        .post(format!(
            "{}/v2/kb/household/blobs/uploads/?digest-algorithm=md5",
            s.url()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);
    assert_eq!(
        bad.json::<Value>().await.unwrap()["errors"][0]["code"],
        "DIGEST_INVALID"
    );
    s.shutdown().await.unwrap();

    // --bundle-digest any accepts sha256 bundles and pins them by sha256.
    let s = start(&["--memory", "--bundle-digest", "any"]).await;
    let pushed = push_bundle(&dir, &reference(&s, "kb/household:old"), &sha256)
        .await
        .unwrap();
    assert_eq!(pushed.manifest_digest.algorithm(), Algorithm::Sha256);
    let (_, v) = get_json(&format!("{}/akb/v1/federation", s.url())).await;
    assert_eq!(
        v["bundles"][0]["digest"],
        json!(pushed.manifest_digest.to_string())
    );
    s.shutdown().await.unwrap();
}

const SIGNATURE_TYPE: &str = "application/vnd.example.signature";

fn signature_request(content: &'static [u8]) -> AttachRequest {
    AttachRequest {
        artifact_type: SIGNATURE_TYPE.into(),
        files: vec![ArtifactFile {
            name: "sig.txt".into(),
            media_type: "application/octet-stream".into(),
            bytes: Bytes::from_static(content),
        }],
        annotations: BTreeMap::from([("org.example.signer".to_string(), "ci".to_string())]),
    }
}

/// `attach` and `discover` of the akb-oci client, through the referrers API or (with
/// `--disable-referrers-api`) the referrers tag schema the client maintains.
async fn attach_and_discover(args: &[&str], api: bool) {
    let s = start(args).await;
    let dir = workspace("testdata/aixf-federation/data-eng");
    let pushed = push(&s, &dir, "kb/data-eng:v1").await.unwrap();
    let r = reference(&s, "kb/data-eng:v1");
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    // Nothing attached yet: an empty list either way.
    let d = client.discover(&r, None).await.unwrap();
    assert!(d.referrers.is_empty());
    assert_eq!(d.subject, pushed.manifest_digest);
    let want = if api {
        ReferrersSource::ReferrersApi
    } else {
        ReferrersSource::ReferrersTag
    };
    assert_eq!(d.source, want);

    let a = client
        .attach(&r, &signature_request(b"signature"))
        .await
        .unwrap();
    assert_eq!(a.source, want);
    assert_eq!(a.subject.digest, pushed.manifest_digest);
    // The referrer of a sha512 bundle is sha512 (manifest and layer).
    assert_eq!(a.descriptor.digest.algorithm(), Algorithm::Sha512);
    assert_eq!(a.descriptor.artifact_type.as_deref(), Some(SIGNATURE_TYPE));
    assert_eq!(a.descriptor.annotation("org.example.signer"), Some("ci"));
    let fetched = client
        .fetch_artifact(&r, &a.descriptor.digest)
        .await
        .unwrap();
    assert_eq!(fetched.layers[0].0.digest.algorithm(), Algorithm::Sha512);
    assert_eq!(fetched.layers[0].1.as_ref(), b"signature");
    assert_eq!(
        fetched.manifest.subject.as_ref().map(|s| &s.digest),
        Some(&pushed.manifest_digest)
    );

    let api_url = format!(
        "{}/v2/kb/data-eng/referrers/{}",
        s.url(),
        pushed.manifest_digest
    );
    let resp = reqwest::get(&api_url).await.unwrap();
    let tag = referrers_tag(&pushed.manifest_digest);
    if api {
        assert_eq!(resp.status(), 200);
        assert!(a.referrers_tag.is_none());
    } else {
        assert_eq!(resp.status(), 404);
        assert_eq!(a.referrers_tag.as_deref(), Some(tag.as_str()));
        // The tag holds an image index whose entry copies artifactType and annotations.
        let ix = client.pull_manifest(&r, &tag).await.unwrap();
        assert_eq!(ix.media_type, MEDIA_TYPE_IMAGE_INDEX);
        let ix: ImageIndex = serde_json::from_slice(&ix.bytes).unwrap();
        assert_eq!(ix.manifests, vec![a.descriptor.clone()]);
        assert!(client.list_tags(&r).await.unwrap().contains(&tag));
    }

    // A second artifact, a re-attach (no duplicate), and type filters.
    let b = client
        .attach(
            &r,
            &AttachRequest {
                artifact_type: "application/vnd.example.sbom".into(),
                files: vec![],
                annotations: BTreeMap::new(),
            },
        )
        .await
        .unwrap();
    let again = client
        .attach(&r, &signature_request(b"signature"))
        .await
        .unwrap();
    assert_eq!(again.descriptor, a.descriptor);
    let all = client.discover(&r, None).await.unwrap();
    let mut got: Vec<&Digest> = all.referrers.iter().map(|d| &d.digest).collect();
    got.sort();
    let mut want_digests = vec![&a.descriptor.digest, &b.descriptor.digest];
    want_digests.sort();
    assert_eq!(got, want_digests);
    let sigs = client.discover(&r, Some(SIGNATURE_TYPE)).await.unwrap();
    assert_eq!(sigs.referrers, vec![a.descriptor.clone()]);
    assert!(
        client
            .discover(&r, Some("application/vnd.other"))
            .await
            .unwrap()
            .referrers
            .is_empty()
    );
    // No files: the empty descriptor is the single layer.
    let sbom = client
        .fetch_artifact(&r, &b.descriptor.digest)
        .await
        .unwrap();
    assert_eq!(sbom.manifest.layers, vec![Descriptor::empty()]);

    // A sha256 subject gets sha256 referrers.
    let blob = Bytes::from_static(b"plain");
    let blob_d = Digest::sha256(&blob);
    let plain = reference(&s, "kb/plain:v1");
    client
        .push_blob(&plain, &blob_d, blob.clone(), None)
        .await
        .unwrap();
    client
        .push_blob(
            &plain,
            &Digest::sha256(EMPTY_JSON),
            Bytes::from_static(EMPTY_JSON),
            None,
        )
        .await
        .unwrap();
    let m = ImageManifest {
        schema_version: 2,
        media_type: Some(MEDIA_TYPE_IMAGE_MANIFEST.into()),
        artifact_type: Some("application/vnd.example.plain".into()),
        config: Descriptor::empty(),
        layers: vec![Descriptor::new("text/plain", blob_d, blob.len() as u64)],
        subject: None,
        annotations: None,
    };
    client
        .push_manifest(
            &plain,
            "v1",
            MEDIA_TYPE_IMAGE_MANIFEST,
            Bytes::from(serde_json::to_vec(&m).unwrap()),
        )
        .await
        .unwrap();
    let p = client
        .attach(&plain, &signature_request(b"plain signature"))
        .await
        .unwrap();
    assert_eq!(p.descriptor.digest.algorithm(), Algorithm::Sha256);
    assert_eq!(
        client.discover(&plain, None).await.unwrap().referrers,
        vec![p.descriptor]
    );
    // The bundle API lists the held bundle's referrers; no report without one.
    let (_, v) = get_json(&format!("{}/akb/v1/bundles/data-eng", s.url())).await;
    assert_eq!(v["referrers"].as_array().unwrap().len(), 2, "{v}");
    assert!(v["report"].is_null(), "{v}");
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn attach_and_discover_through_the_referrers_api() {
    attach_and_discover(&["--memory"], true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn attach_and_discover_fall_back_to_the_referrers_tag_schema() {
    attach_and_discover(&["--memory", "--disable-referrers-api"], false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn referrers_api_can_be_disabled_for_tests() {
    let s = start(&["--memory", "--disable-referrers-api"]).await;
    let pushed = push(
        &s,
        &workspace("testdata/aixf-federation/household"),
        "kb/household:v1",
    )
    .await
    .unwrap();
    let r = reference(&s, "kb/household:v1");
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    assert!(
        client
            .referrers_api(&r, &pushed.manifest_digest, None)
            .await
            .unwrap()
            .is_none()
    );
    // A manifest with a subject is stored, but the registry does not confirm the subject.
    let built = akb_oci::build_artifact(
        &client.resolve_subject(&r).await.unwrap(),
        &signature_request(b"sig"),
    )
    .unwrap();
    for (l, b) in &built.blobs {
        client
            .push_blob(&r, &l.digest, b.clone(), None)
            .await
            .unwrap();
    }
    client
        .push_blob(
            &r,
            &Digest::sha256(EMPTY_JSON),
            Bytes::from_static(EMPTY_JSON),
            None,
        )
        .await
        .unwrap();
    let confirmed = client
        .push_manifest_with_subject(&r, &built.digest, MEDIA_TYPE_IMAGE_MANIFEST, built.bytes)
        .await
        .unwrap();
    assert_eq!(confirmed, None);
    s.shutdown().await.unwrap();
}

/// `--attach-reports`: every pushed AI-XF bundle gets a report referrer produced by the server.
async fn server_attaches_reports(args: &[&str]) {
    let s = start(args).await;
    let dir = workspace("testdata/aixf-federation/household");
    let pushed = push(&s, &dir, "kb/household:v1").await.unwrap();
    let r = reference(&s, "kb/household:v1");
    let pinned = r.with_digest(pushed.manifest_digest.clone());
    let client = RegistryClient::new(ClientOptions::default()).unwrap();
    let found = client
        .discover(&r, Some(ARTIFACT_TYPE_VALIDATION_REPORT))
        .await
        .unwrap();
    assert_eq!(found.referrers.len(), 1, "{found:?}");
    let desc = &found.referrers[0];
    assert_eq!(
        desc.annotation(annotations::REPORT_PRODUCER),
        Some("akb-server")
    );
    assert_eq!(
        desc.annotation(annotations::CREATED),
        Some("2026-09-26T09:00:00Z")
    );
    let verdict = fetch_validation_report(&client, &pinned, desc)
        .await
        .unwrap();
    assert_eq!(verdict.bundle.digest, pushed.manifest_digest);
    assert_eq!(verdict.bundle.namespace.as_deref(), Some("household"));
    assert_eq!(verdict.tool.name, "akb-server");
    assert_eq!(verdict.aixf_level, Some(3));
    // The stored report is the one the library builds for this bundle (deterministic).
    let want = build_report(
        &dir,
        &pushed.manifest_digest,
        ReportTool {
            name: "akb-server".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        },
        Instant::now(),
    )
    .unwrap();
    let fetched = client.fetch_artifact(&r, &desc.digest).await.unwrap();
    assert_eq!(fetched.layers[0].1.as_ref(), want.to_bytes().as_slice());
    assert_eq!(fetched.digest.algorithm(), Algorithm::Sha512);
    // The bundle API lists the referrer and summarises the report.
    let (_, v) = get_json(&format!("{}/akb/v1/bundles/household", s.url())).await;
    assert_eq!(v["referrers"][0]["digest"], json!(desc.digest), "{v}");
    assert_eq!(
        v["referrers"][0]["artifactType"],
        ARTIFACT_TYPE_VALIDATION_REPORT
    );
    assert_eq!(v["report"]["producer"], "akb-server");
    assert_eq!(v["report"]["digest"], json!(desc.digest));
    assert_eq!(v["report"]["errors"], json!(want.summary.counts.errors));
    assert_eq!(v["report"]["aixf_level"], "3");
    assert!(v["validation"]["findings"].is_array(), "{v}");
    let (_, list) = get_json(&format!("{}/akb/v1/bundles", s.url())).await;
    assert_eq!(list["bundles"][0]["report"], v["report"]);
    // Pushing the same bundle again does not add a second report.
    push(&s, &dir, "kb/household:v2").await.unwrap();
    let again = client
        .discover(&r, Some(ARTIFACT_TYPE_VALIDATION_REPORT))
        .await
        .unwrap();
    assert_eq!(again.referrers.len(), 1);
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn attach_reports_stores_server_reports_as_referrers() {
    server_attaches_reports(&["--memory", "--attach-reports"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn attach_reports_without_the_referrers_api_use_the_tag_schema() {
    server_attaches_reports(&["--memory", "--attach-reports", "--disable-referrers-api"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn forwarded_headers_shape_realms_locations_and_refs() {
    let s = start(&["--memory", "--trust-forwarded-headers", "--token", "sekret"]).await;
    let http = reqwest::Client::new();
    let fwd = |r: reqwest::RequestBuilder| {
        r.header("x-forwarded-proto", "https")
            .header("x-forwarded-host", "kb.example.com")
    };
    let resp = fwd(http.post(format!("{}/v2/kb/x/blobs/uploads/", s.url())))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
    assert!(
        www_authenticate(&resp).contains(r#"realm="https://kb.example.com/akb/v1/token""#),
        "{}",
        www_authenticate(&resp)
    );
    let resp = fwd(http.post(format!("{}/v2/kb/x/blobs/uploads/", s.url())))
        .bearer_auth("sekret")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 202);
    let loc = resp.headers()["location"].to_str().unwrap();
    assert!(
        loc.starts_with("https://kb.example.com/v2/kb/x/blobs/uploads/"),
        "{loc}"
    );
    // Without forwarded headers: the Host header, still absolute.
    let resp = http
        .post(format!("{}/v2/kb/x/blobs/uploads/", s.url()))
        .bearer_auth("sekret")
        .send()
        .await
        .unwrap();
    let loc = resp.headers()["location"].to_str().unwrap();
    assert!(loc.starts_with(&format!("{}/v2/kb/x/", s.url())), "{loc}");
    // A forwarded host that is not a plain host falls back to Host.
    let resp = http
        .post(format!("{}/v2/kb/x/blobs/uploads/", s.url()))
        .header("x-forwarded-host", "evil.example/path")
        .send()
        .await
        .unwrap();
    assert!(
        www_authenticate(&resp).contains(&format!("realm=\"{}/akb/v1/token\"", s.url())),
        "{}",
        www_authenticate(&resp)
    );
    // A client push follows the absolute Locations; federation refs use the forwarded host.
    let opts = PushOptions {
        client: ClientOptions {
            credentials: Credentials::Token("sekret".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    push_bundle(
        &workspace("testdata/aixf-federation/data-eng"),
        &reference(&s, "kb/data-eng:v1"),
        &opts,
    )
    .await
    .unwrap();
    let v: Value = fwd(http.get(format!("{}/akb/v1/federation", s.url())))
        .header("accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        v["bundles"][0]["ref"], "kb.example.com/kb/data-eng:v1",
        "{v}"
    );
    s.shutdown().await.unwrap();

    // Without the flag the headers are ignored; --public-url wins over them.
    for (args, realm) in [
        (vec!["--memory", "--token", "sekret"], None),
        (
            vec![
                "--memory",
                "--token",
                "sekret",
                "--trust-forwarded-headers",
                "--public-url",
                "https://pub.example.com",
            ],
            Some("https://pub.example.com"),
        ),
    ] {
        let s = start(&args).await;
        let resp = fwd(http.post(format!("{}/v2/kb/x/blobs/uploads/", s.url())))
            .send()
            .await
            .unwrap();
        let realm = realm.map_or_else(|| s.url(), str::to_string);
        assert!(
            www_authenticate(&resp).contains(&format!("realm=\"{realm}/akb/v1/token\"")),
            "{}",
            www_authenticate(&resp)
        );
        let resp = fwd(http.post(format!("{}/v2/kb/x/blobs/uploads/", s.url())))
            .bearer_auth("sekret")
            .send()
            .await
            .unwrap();
        assert!(
            resp.headers()["location"]
                .to_str()
                .unwrap()
                .starts_with("/v2/kb/x/blobs/uploads/")
        );
        s.shutdown().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn metrics_token_guards_metrics() {
    let s = start(&["--memory", "--metrics-token", "m3tr1cs"]).await;
    let http = reqwest::Client::new();
    let url = format!("{}/metrics", s.url());
    let r = http.get(&url).send().await.unwrap();
    assert_eq!(r.status(), 401);
    assert!(www_authenticate(&r).starts_with("Bearer"));
    let r = http.get(&url).bearer_auth("wrong").send().await.unwrap();
    assert_eq!(r.status(), 401);
    let r = http
        .get(&url)
        .basic_auth("x", Some("m3tr1cs"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let r = http.get(&url).bearer_auth("m3tr1cs").send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(!r.text().await.unwrap().contains("m3tr1cs"));
    s.shutdown().await.unwrap();
    // Unset: open as before.
    let s = start(&["--memory"]).await;
    let r = http
        .get(format!("{}/metrics", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn host_headers_that_are_not_plain_hosts_are_ignored() {
    // F7: the Host header went unchecked into WWW-Authenticate and federation refs.
    let s = start(&["--memory", "--token", "sekret"]).await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{}/v2/t/a/blobs/uploads/", s.url()))
        .header("host", "a\",error=\"x")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
    let challenge = www_authenticate(&resp);
    assert!(
        challenge.starts_with(&format!("Bearer realm=\"{}/akb/v1/token\",", s.url())),
        "{challenge}"
    );
    assert!(!challenge.contains("error=\"x"), "{challenge}");
    // A plain Host is still used as is.
    let resp = http
        .post(format!("{}/v2/t/a/blobs/uploads/", s.url()))
        .header("host", "kb.example.com:5000")
        .send()
        .await
        .unwrap();
    assert!(www_authenticate(&resp).contains("realm=\"http://kb.example.com:5000/akb/v1/token\""));
    let opts = PushOptions {
        client: ClientOptions {
            credentials: Credentials::Token("sekret".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    push_bundle(
        &workspace("testdata/aixf-federation/data-eng"),
        &reference(&s, "kb/data-eng:v1"),
        &opts,
    )
    .await
    .unwrap();
    let v: Value = http
        .get(format!("{}/akb/v1/federation", s.url()))
        .header("host", "evil.example/x y")
        .header("accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        v["bundles"][0]["ref"],
        format!("{}/kb/data-eng:v1", s.registry()),
        "{v}"
    );
    s.shutdown().await.unwrap();
}

#[test]
fn public_urls_are_validated_at_startup() {
    // I6: `--public-url` must be an http(s) URL with a plain host.
    let parse = |u: &str| Config::try_parse_from(["akb-server", "--memory", "--public-url", u]);
    for good in [
        "https://kb.example.com",
        "http://127.0.0.1:5000/",
        "https://[::1]:8443/registry",
    ] {
        assert!(parse(good).is_ok(), "{good}");
    }
    for bad in [
        "ftp://x y/",
        "kb.example.com",
        "https://",
        "https://a\"b",
        "https://kb.example.com/a b",
        "https://kb.example.com/?q=1",
        "https://user@kb.example.com",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn federation_manifest_negotiates_with_q_values_and_varies_on_accept() {
    // F6: `application/json;q=0` got JSON, and the response did not say it varies by Accept.
    let s = start(&["--memory"]).await;
    let http = reqwest::Client::new();
    let url = format!("{}/akb/v1/federation", s.url());
    for (accept, want) in [
        ("application/json;q=0, application/yaml", "application/yaml"),
        ("application/yaml, application/json", "application/yaml"),
        ("application/json", "application/json"),
        ("*/*", "application/yaml"),
    ] {
        let r = http
            .get(&url)
            .header("accept", accept)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let ct = r.headers()["content-type"].to_str().unwrap().to_string();
        assert!(ct.starts_with(want), "{accept}: {ct}");
        let vary: Vec<String> = r
            .headers()
            .get_all("vary")
            .iter()
            .map(|v| v.to_str().unwrap().to_ascii_lowercase())
            .collect();
        assert!(
            vary.iter()
                .any(|v| v.split(',').any(|p| p.trim() == "accept")),
            "{accept}: {vary:?}"
        );
    }
    s.shutdown().await.unwrap();
}

/// A copy of data-eng whose manifest is `generated` at `when` (so its digest differs).
fn data_eng_generated(when: &str) -> tempfile::TempDir {
    let when = when.to_string();
    bundle_copy(&workspace("testdata/aixf-federation/data-eng"), move |t| {
        t.replace(
            "generated: 2026-09-26T09:00:00Z",
            &format!("generated: {when}"),
        )
    })
}

async fn held_bundle(s: &RunningServer, ns: &str) -> Value {
    let (_, v) = get_json(&format!("{}/akb/v1/bundles", s.url())).await;
    v["bundles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["namespace"] == ns)
        .cloned()
        .unwrap_or(Value::Null)
}

async fn delete_manifest(s: &RunningServer, repo: &str, digest: &Digest) -> u16 {
    reqwest::Client::new()
        .delete(format!("{}/v2/{repo}/manifests/{digest}", s.url()))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

fn token_opts(token: &str) -> PushOptions {
    PushOptions {
        client: ClientOptions {
            credentials: Credentials::Token(token.into()),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn namespaces_held_elsewhere_are_not_taken_over() {
    // F2: under --namespace-policy any, a pusher limited to team/* took over a namespace held
    // from kb/data-eng by pushing a bundle that declares it to team/evil.
    let s = start(&[
        "--memory",
        "--namespace-policy",
        "any",
        "--token",
        "admin,team:t3am:push:team/*",
    ])
    .await;
    let dir = workspace("testdata/aixf-federation/data-eng");
    let original = push_bundle(&dir, &reference(&s, "kb/data-eng:1"), &token_opts("admin"))
        .await
        .unwrap();
    let evil = data_eng_generated("2026-12-01T00:00:00Z");
    let err = push_bundle(
        evil.path(),
        &reference(&s, "team/evil:1"),
        &token_opts("t3am"),
    )
    .await
    .unwrap_err();
    let detail = manifest_invalid(&err);
    assert!(
        detail["reasons"][0]
            .as_str()
            .unwrap()
            .contains("is held from `kb/data-eng`"),
        "{detail}"
    );
    // The token flow (an issued token scoped to team/evil only) is refused the same way.
    let err = push_bundle(
        evil.path(),
        &reference(&s, "team/evil:1"),
        &basic_opts("team", "t3am"),
    )
    .await
    .unwrap_err();
    assert!(
        manifest_invalid(&err)["reasons"][0]
            .as_str()
            .unwrap()
            .contains("is held from")
    );
    let held = held_bundle(&s, "data-eng").await;
    assert_eq!(held["repository"], "kb/data-eng");
    assert_eq!(held["digest"], original.manifest_digest.to_string());
    // The team may still push bundles of namespaces nobody holds …
    let other = bundle_copy(&dir, |t| {
        t.replace("namespace: data-eng", "namespace: team-data")
    });
    push_bundle(
        other.path(),
        &reference(&s, "team/data:1"),
        &token_opts("t3am"),
    )
    .await
    .unwrap();
    assert_eq!(
        held_bundle(&s, "team-data").await["repository"],
        "team/data"
    );
    // … and a pusher with access to the holding repository may move the namespace (here
    // through the token flow, whose issued token only names team/evil).
    push_bundle(
        evil.path(),
        &reference(&s, "team/evil:1"),
        &basic_opts("x", "admin"),
    )
    .await
    .unwrap();
    assert_eq!(held_bundle(&s, "data-eng").await["repository"], "team/evil");
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_held_manifest_falls_back_to_a_remaining_tagged_bundle() {
    // F3: deleting the held manifest dropped the namespace although `1` was still tagged, and
    // a restart did not bring it back.
    let t = tempfile::tempdir().unwrap();
    let storage = t.path().join("store");
    let storage = storage.to_str().unwrap();
    let s = start(&["--storage", storage]).await;
    let beta1 = push(
        &s,
        &workspace("testdata/aixf-federation/data-eng"),
        "kb/data-eng:1",
    )
    .await
    .unwrap();
    let newer = data_eng_generated("2026-10-01T00:00:00Z");
    let beta2 = push(&s, newer.path(), "kb/data-eng:latest").await.unwrap();
    assert_eq!(
        held_bundle(&s, "data-eng").await["digest"],
        beta2.manifest_digest.to_string()
    );
    assert_eq!(
        delete_manifest(&s, "kb/data-eng", &beta2.manifest_digest).await,
        202
    );
    let held = held_bundle(&s, "data-eng").await;
    assert_eq!(held["digest"], beta1.manifest_digest.to_string(), "{held}");
    assert_eq!(held["tags"], json!(["1"]));
    assert_eq!(held["latest"], Value::Null);
    let (_, c) = get_json(&format!(
        "{}/akb/v1/concepts/data-eng/orders-table",
        s.url()
    ))
    .await;
    assert_eq!(c["provenance"]["digest"], beta1.manifest_digest.to_string());
    s.shutdown().await.unwrap();
    let s = start(&["--storage", storage]).await;
    assert_eq!(
        held_bundle(&s, "data-eng").await["digest"],
        beta1.manifest_digest.to_string()
    );
    // Without a tagged bundle left, the namespace is no longer held.
    assert_eq!(
        delete_manifest(&s, "kb/data-eng", &beta1.manifest_digest).await,
        202
    );
    assert_eq!(held_bundle(&s, "data-eng").await, Value::Null);
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn held_tags_list_every_tag_at_the_held_digest() {
    // F4: `tags` only kept tags of the previous push when the previous held digest matched.
    let s = start(&["--memory"]).await;
    let beta2_dir = data_eng_generated("2026-10-01T00:00:00Z");
    let beta2 = push(&s, beta2_dir.path(), "kb/data-eng:2").await.unwrap();
    push(
        &s,
        &workspace("testdata/aixf-federation/data-eng"),
        "kb/data-eng:1",
    )
    .await
    .unwrap();
    push(&s, beta2_dir.path(), "kb/data-eng:latest")
        .await
        .unwrap();
    let held = held_bundle(&s, "data-eng").await;
    assert_eq!(held["digest"], beta2.manifest_digest.to_string());
    assert_eq!(held["tags"], json!(["2", "latest"]), "{held}");
    assert_eq!(held["latest"], beta2.manifest_digest.to_string());
    s.shutdown().await.unwrap();
}

fn index_entries(storage: &Path) -> Vec<String> {
    let mut out = vec![];
    let root = storage.join("akb-index");
    for alg in std::fs::read_dir(&root).unwrap() {
        let alg = alg.unwrap();
        if !alg.file_type().unwrap().is_dir() {
            out.push(alg.file_name().to_string_lossy().to_string());
            continue;
        }
        for e in std::fs::read_dir(alg.path()).unwrap() {
            out.push(format!(
                "{}:{}",
                alg.file_name().to_string_lossy(),
                e.unwrap().file_name().to_string_lossy()
            ));
        }
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_pushes_and_deleted_bundles_leave_no_unpacked_directories() {
    // F5: refused pushes kept their unpacked layer under akb-index/, and GC never removed the
    // entries of deleted bundle manifests. I8: refused pushes left empty repositories.
    let t = tempfile::tempdir().unwrap();
    let storage = t.path().join("store");
    let s = start(&["--storage", storage.to_str().unwrap(), "--reject-invalid"]).await;
    let dir = workspace("testdata/aixf-federation/data-eng");
    let kept = push(&s, &dir, "kb/data-eng:1").await.unwrap();
    // Wrong repository, no namespace, invalid.
    push(&s, &dir, "kb/gamma:1").await.unwrap_err();
    let anon = bundle_copy(&dir, |t| {
        t.lines()
            .filter(|l| !l.starts_with("namespace:"))
            .collect::<Vec<_>>()
            .join("\n")
    });
    push(&s, anon.path(), "kb/anon:1").await.unwrap_err();
    let broken = data_eng_generated("2026-10-01T00:00:00Z");
    std::fs::write(
        broken.path().join("concepts/dup.md"),
        "---\ntype: Table\nid: customers\n---\nDuplicate id.\n",
    )
    .unwrap();
    push(&s, broken.path(), "kb/data-eng:2").await.unwrap_err();
    assert_eq!(
        index_entries(&storage),
        vec![kept.manifest_digest.to_string()]
    );
    let (_, catalog) = get_json(&format!("{}/v2/_catalog", s.url())).await;
    assert_eq!(catalog["repositories"], json!(["kb/data-eng"]), "{catalog}");
    // A deleted bundle's entry goes with the next collection after the grace period.
    let other = data_eng_generated("2026-11-01T00:00:00Z");
    let gone = push(&s, other.path(), "kb/data-eng:3").await.unwrap();
    assert_eq!(
        delete_manifest(&s, "kb/data-eng", &gone.manifest_digest).await,
        202
    );
    let r = akb_server::collect_garbage(&s.state, std::time::Duration::from_secs(3600), false)
        .await
        .unwrap();
    assert_eq!(r.index_entries_removed, 0);
    let r = akb_server::collect_garbage(&s.state, std::time::Duration::ZERO, false)
        .await
        .unwrap();
    assert_eq!(r.index_entries_removed, 1, "{r:?}");
    assert_eq!(
        index_entries(&storage),
        vec![kept.manifest_digest.to_string()]
    );
    // The held bundle still serves.
    assert_eq!(
        held_bundle(&s, "data-eng").await["digest"],
        kept.manifest_digest.to_string()
    );
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn bundle_layers_above_the_bundle_size_limit_are_refused() {
    // I1: bundle layers had no cap of their own below --max-blob-size.
    let s = start(&["--memory", "--max-bundle-size", "1000"]).await;
    let err = push(
        &s,
        &workspace("testdata/aixf-federation/data-eng"),
        "kb/data-eng:1",
    )
    .await
    .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("--max-bundle-size"), "{msg}");
    assert_eq!(held_bundle(&s, "data-eng").await, Value::Null);
    s.shutdown().await.unwrap();
    let s = start(&["--memory"]).await;
    push(
        &s,
        &workspace("testdata/aixf-federation/data-eng"),
        "kb/data-eng:1",
    )
    .await
    .unwrap();
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn gc_subcommand_refuses_memory_and_missing_directories_and_reaps_uploads() {
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_akb-server"))
            .arg("gc")
            .args(args)
            .env_remove("AKB_SERVER_STORAGE")
            .env_remove("AKB_SERVER_MEMORY")
            .env_remove("AKB_SERVER_UPLOAD_TTL")
            .output()
            .unwrap()
    };
    // D5: --memory always collected an empty store, and a typo created a directory.
    let out = run(&["--memory"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--memory"));
    let t = tempfile::tempdir().unwrap();
    let typo = t.path().join("typo");
    let out = run(&["--storage", typo.to_str().unwrap(), "--dry-run"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no such storage directory"));
    assert!(!typo.exists());
    // D3: the one-off gc deletes upload sessions idle for longer than --upload-ttl.
    let storage = t.path().join("store");
    let s = start(&["--storage", storage.to_str().unwrap()]).await;
    let r = reqwest::Client::new()
        .post(format!("{}/v2/kb/x/blobs/uploads/", s.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 202);
    s.shutdown().await.unwrap();
    let report = |out: std::process::Output| {
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let st = storage.to_str().unwrap();
    let v = report(run(&["--storage", st]));
    assert_eq!(v["uploads_deleted"], 0, "{v}");
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let v = report(run(&["--storage", st, "--upload-ttl", "1s", "--dry-run"]));
    assert_eq!(v["uploads_deleted"], 1, "{v}");
    let v = report(run(&["--storage", st, "--upload-ttl", "1s"]));
    assert_eq!(v["uploads_deleted"], 1, "{v}");
    assert!(
        std::fs::read_dir(storage.join("uploads"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn token_endpoint_takes_the_oauth2_form_post() {
    // I8: POST /akb/v1/token (the OAuth2 flow) answered 405.
    let s = start(&["--memory", "--token", "ci:s3cret:push:kb/*"]).await;
    let http = reqwest::Client::new();
    let url = format!("{}/akb/v1/token", s.url());
    let r = http
        .post(&url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body("grant_type=password&username=ci&password=s3cret&service=akb-server&client_id=test&scope=repository%3Akb%2Fa%3Apull%2Cpush+repository%3Aother%2Fx%3Apull%2Cpush")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["scope"], "repository:kb/a:pull,push", "{v}");
    let token = v["access_token"].as_str().unwrap().to_string();
    upload_blob(&s, "kb/a", b"oauth2", Some(&token)).await;
    // Wrong password: 401 with a challenge; refresh tokens are not issued.
    let r = http
        .post(&url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body("grant_type=password&username=ci&password=nope&scope=repository%3Akb%2Fa%3Apull")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert!(www_authenticate(&r).starts_with("Bearer realm="));
    let r = http
        .post(&url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body("grant_type=refresh_token&refresh_token=x")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    assert_eq!(
        r.json::<Value>().await.unwrap()["error"],
        "unsupported_grant_type"
    );
    // Without grant_type, the request's credentials count, as with GET.
    let r = http
        .post(&url)
        .basic_auth("ci", Some("s3cret"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("scope=repository%3Akb%2Fb%3Apull")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        r.json::<Value>().await.unwrap()["scope"],
        "repository:kb/b:pull"
    );
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn federation_api_requests_and_held_bundles_are_measured() {
    // I2: only /v2 requests were counted.
    let s = start(&["--memory"]).await;
    push(
        &s,
        &workspace("testdata/aixf-federation/data-eng"),
        "kb/data-eng:1",
    )
    .await
    .unwrap();
    let (status, _) = get_json(&format!("{}/akb/v1/bundles/data-eng", s.url())).await;
    assert_eq!(status, 200);
    let text = reqwest::get(format!("{}/metrics", s.url()))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let line = text
        .lines()
        .find(|l| {
            l.starts_with("akb_api_requests_total{")
                && l.contains("route=\"/akb/v1/bundles/{namespace}\"")
                && l.contains("status=\"200\"")
        })
        .unwrap_or_else(|| panic!("no akb_api_requests_total line:\n{text}"));
    assert!(line.contains("method=\"GET\""), "{line}");
    assert!(text.contains("akb_api_request_duration_seconds"), "{text}");
    assert!(
        text.lines().any(|l| l.starts_with("akb_bundles_held ")),
        "{text}"
    );
    s.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn search_limit_zero_returns_no_results() {
    // I3: `search?limit=0` returned one result.
    let s = start(&["--memory"]).await;
    push(
        &s,
        &workspace("testdata/aixf-federation/data-eng"),
        "kb/data-eng:1",
    )
    .await
    .unwrap();
    let (status, v) = get_json(&format!("{}/akb/v1/search?q=orders&limit=0", s.url())).await;
    assert_eq!(status, 200);
    assert_eq!(v["count"], 0, "{v}");
    let (_, v) = get_json(&format!("{}/akb/v1/search?q=orders&limit=1", s.url())).await;
    assert_eq!(v["count"], 1, "{v}");
    s.shutdown().await.unwrap();
}
