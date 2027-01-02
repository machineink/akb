// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Federation resolution (§9.2): the E15 vectors (`tests/fixtures/e15`, copied from
//! `experiments/e15-precedence` with `cases.json` and `cases-followup.json`) and the
//! `testdata/aixf-federation` fixture.
#![cfg(feature = "fs")]

use std::path::PathBuf;

use akb_aixf::conformance::conformance_level_federated;
use akb_aixf::federation::{Federation, ResolutionStep};
use akb_aixf::manifest::BundleSource;
use akb_aixf::validate::{self, validate_federated};
use akb_okf::Instant;
use akb_okf::validate::Options;
use serde_json::Value;

fn fixtures(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(p)
}

fn workspace(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(p)
}

#[test]
fn e15_cases_resolve_as_expected() {
    let mut checked = 0;
    for file in ["cases.json", "cases-followup.json"] {
        let cases: Value =
            serde_json::from_str(&std::fs::read_to_string(fixtures("e15").join(file)).unwrap())
                .unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let fed = Federation::load(
                fixtures("e15").join(
                    case["federation"]
                        .as_str()
                        .unwrap()
                        .trim_start_matches("fixtures/"),
                ),
            )
            .unwrap();
            assert!(fed.not_held.is_empty(), "{:?}", fed.not_held);
            let got = fed
                .resolve(
                    case["from_namespace"].as_str().unwrap(),
                    case["from_concept"].as_str().unwrap(),
                    case["to"].as_str().unwrap(),
                )
                .interface_json();
            assert_eq!(
                got,
                case["expected"],
                "{} ({}): {}",
                case["case"],
                case["why"],
                fed.explain(
                    case["from_namespace"].as_str().unwrap(),
                    case["from_concept"].as_str().unwrap(),
                    case["to"].as_str().unwrap()
                )
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 29);
}

#[test]
fn federation_order_uses_precedence_then_bytes() {
    let f2 = Federation::load(fixtures("e15/f2/federation.ai-xf.yaml")).unwrap();
    assert_eq!(f2.federation_order(Some("alpha")), vec!["gamma", "beta"]);
    assert_eq!(f2.federation_order(Some("gamma")), vec!["beta", "alpha"]);
    let f3 = Federation::load(fixtures("e15/f3/federation.ai-xf.yaml")).unwrap();
    assert_eq!(f3.federation_order(Some("zed")), vec!["team-b", "teama"]);
}

#[test]
fn explain_traces_every_step() {
    let f1 = Federation::load(fixtures("e15/f1/federation.ai-xf.yaml")).unwrap();
    let t = f1.explain("alpha", "concepts/glossary.md", "nickname");
    for want in [
        "step 1:",
        "step 2:",
        "step 3:",
        "step 4: found by alias in [beta, gamma]; chose beta",
        "result: beta/beta-thing",
        "warning:",
    ] {
        assert!(t.contains(want), "missing {want:?} in\n{t}");
    }
    let r = f1.resolve("alpha", "concepts/glossary.md", "nickname");
    assert_eq!(
        (r.step, r.step.number()),
        (ResolutionStep::OtherAlias, Some(4))
    );
    assert!(r.warnings[0].contains("[beta, gamma]"));
}

#[test]
fn aixf_federation_fixture() {
    let fed =
        Federation::load(workspace("testdata/aixf-federation/federation.ai-xf.yaml")).unwrap();
    assert_eq!(fed.namespaces(), vec!["data-eng", "household"]);
    assert_eq!(fed.not_held.len(), 1);
    assert_eq!(
        (fed.not_held[0].namespace.as_str(), &fed.not_held[0].source),
        ("example-payments", &BundleSource::Git)
    );
    assert!(fed.issues.is_empty(), "{:?}", fed.issues);
    assert!(fed.vocabularies().is_some_and(|v| v.is_complete()));

    // A qualified reference into a bundle that is not held is tolerated with a warning.
    let r = fed.resolve(
        "data-eng",
        "concepts/orders-events.md",
        "example-payments/payment-service-v2",
    );
    assert_eq!(
        (r.step, r.target.clone()),
        (ResolutionStep::QualifiedUnheld, None)
    );
    // Own bundle first, silently, even though household also defines `customers`.
    let r = fed.resolve("data-eng", "concepts/retention-policy.md", "customers");
    assert_eq!(
        (r.step, r.target_ref().as_deref(), r.warnings.len()),
        (ResolutionStep::OwnId, Some("data-eng/customers"), 0)
    );
    // Never silent across a bundle boundary.
    let r = fed.resolve("household", "concepts/customers.md", "orders-events");
    assert_eq!(
        (r.step, r.target_ref().as_deref()),
        (ResolutionStep::OtherId, Some("data-eng/orders-events"))
    );
    assert_eq!(r.candidates, vec!["data-eng"]);
    assert!(!r.warnings.is_empty());
    let r = fed.resolve("household", "concepts/customers.md", "data-eng/customers");
    assert_eq!(
        (r.step, r.target_ref().as_deref()),
        (ResolutionStep::Qualified, Some("data-eng/customers"))
    );

    // As the reference with --federation: the two references into example-payments warn.
    let rep = validate_federated(&fed, "data-eng", Options::at(Instant::from_secs(0))).unwrap();
    let unresolved: Vec<&str> = rep
        .findings
        .iter()
        .filter(|f| f.rule == validate::LINKS_UNRESOLVED)
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(
        unresolved,
        vec!["concepts/orders-events.md", "concepts/orders-table.md"]
    );
    assert_eq!(rep.errors, 0);
    assert_eq!(
        conformance_level_federated(&fed, "data-eng").unwrap().level,
        Some(3)
    );
}

#[test]
fn discovery_scans_for_manifests() {
    let fed = Federation::discover(workspace("testdata/aixf-federation")).unwrap();
    assert_eq!(fed.namespaces(), vec!["data-eng", "household"]);
    let nested = Federation::discover(fixtures("e15/f4")).unwrap();
    assert_eq!(nested.namespaces(), vec!["outer", "team"]);
    let r = nested.resolve("outer", "concepts/glossary.md", "runbook");
    assert_eq!(r.target_ref().as_deref(), Some("team/runbook"));
}

#[test]
fn unqualified_cross_bundle_reference_fails_level_3() {
    use akb_aixf::AixfBundle;
    use akb_okf::bundle::InputFile;
    let m = |ns: &str| {
        format!(
            "ai-xf: \"0.6\"\nname: {ns}\nnamespace: {ns}\nvocabularies: {{ types: t, rels: r }}\n"
        )
    };
    let a = AixfBundle::from_files(
        "a",
        [
            InputFile::text("manifest.ai-xf.yaml", m("a")),
            InputFile::text(
                "x.md",
                "---\ntype: Note\nid: x\nstatus: stable\nlinks:\n  - rel: depends-on\n    to: y\n---\nSee y.\n",
            ),
        ],
    );
    let b = AixfBundle::from_files(
        "b",
        [
            InputFile::text("manifest.ai-xf.yaml", m("b")),
            InputFile::text("y.md", "---\ntype: Note\nid: y\nstatus: stable\n---\ny\n"),
        ],
    );
    let fed = Federation::new(vec![a, b], vec![]);
    let lr = conformance_level_federated(&fed, "a").unwrap();
    assert_eq!(lr.level, Some(2), "{:#?}", lr.unmet);
    let rep = validate_federated(&fed, "a", Options::at(Instant::from_secs(0))).unwrap();
    assert!(
        rep.findings
            .iter()
            .any(|f| f.rule == validate::LINKS_CROSS_BUNDLE_UNQUALIFIED)
    );
    // On its own, the same reference is a broken link that must be mirrored.
    assert_eq!(
        akb_aixf::conformance::conformance_level(fed.bundle("a").unwrap()).level,
        Some(1)
    );
}
