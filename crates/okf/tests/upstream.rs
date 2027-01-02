// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The four upstream reference bundles and the okfcli testdata load and validate with zero errors.

use std::path::PathBuf;

use akb_okf::{Instant, fs, validate};

fn testdata(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join(p)
}

fn now() -> Instant {
    Instant::parse_okf("2026-07-01T00:00:00Z").unwrap().0
}

#[test]
fn upstream_bundles_have_no_errors() {
    for name in ["acme_retail", "crypto_bitcoin", "ga4", "stackoverflow"] {
        let b = fs::load(testdata(&format!("upstream/{name}"))).unwrap();
        assert!(!b.concepts.is_empty(), "{name}");
        let rep = validate::validate(&b, validate::Options::at(now()));
        let errors: Vec<_> = rep
            .findings
            .iter()
            .filter(|f| f.severity == akb_okf::rules::Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{name}: {errors:#?}");
        eprintln!(
            "{name}: {} concepts, {} warnings, {} infos",
            b.concepts.len(),
            rep.warnings,
            rep.infos
        );
        for f in rep.findings.iter().take(12) {
            eprintln!("  {} {} {}", f.severity.as_str(), f.rule, f.message);
        }
    }
}

#[test]
fn okfcli_testdata_is_valid() {
    let b = fs::load(testdata("okfcli-valid")).unwrap();
    assert_eq!(b.concepts.len(), 3);
    let rep = validate::validate(&b, validate::Options::at(now()));
    assert!(rep.is_valid(), "{:#?}", rep.findings);
}
