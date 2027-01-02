// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Typed graph with inverse edges (§6.3, §6.4), contradictions (§6.5), lifecycle (§6.6) and
//! curation stats on `testdata/aixf-examples`.
#![cfg(feature = "fs")]

use std::path::PathBuf;

use akb_aixf::AixfBundle;
use akb_aixf::contradictions::{ContradictionOptions, StateReason, contradictions};
use akb_aixf::lifecycle::{TombstoneKind, successor_chain, tombstones};
use akb_aixf::links::{EdgeEnd, EdgeOrigin, LinkState, Rel, typed_graph};
use akb_aixf::stats::stats;
use akb_okf::Instant;
use akb_okf::TrustTier;

fn examples() -> AixfBundle {
    AixfBundle::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/aixf-examples"))
        .unwrap()
}

fn local(id: &str) -> EdgeEnd {
    EdgeEnd::Local { id: id.into() }
}

#[test]
fn inverse_and_body_edges() {
    let g = typed_graph(&examples());
    let has = |from: &str, to: &EdgeEnd, rel: Rel, origin: EdgeOrigin| {
        g.edges
            .iter()
            .any(|e| e.from == from && &e.to == to && e.rel == rel && e.origin == origin)
    };
    assert!(has(
        "payment-service-v2",
        &local("payment-service"),
        Rel::Supersedes,
        EdgeOrigin::Declared
    ));
    assert!(has(
        "payment-service",
        &local("payment-service-v2"),
        Rel::SupersededBy,
        EdgeOrigin::Inverse
    ));
    // payment-service declares authored-by jane-doe, and jane-doe declares author-of payment-service.
    assert!(has(
        "jane-doe",
        &local("payment-service"),
        Rel::AuthorOf,
        EdgeOrigin::Inverse
    ));
    assert!(has(
        "payment-service",
        &local("jane-doe"),
        Rel::AuthoredBy,
        EdgeOrigin::Inverse
    ));
    assert!(has(
        "orders-table",
        &local("payment-service"),
        Rel::DependedOnBy,
        EdgeOrigin::Inverse
    ));
    assert!(has(
        "sync-capture-limits-throughput",
        &local("orders-db-is-not-the-bottleneck"),
        Rel::Contradicts,
        EdgeOrigin::Inverse
    ));
    assert!(has(
        "payment-service-v2",
        &EdgeEnd::Remote {
            namespace: "data-eng".into(),
            id: "orders-events".into()
        },
        Rel::DependsOn,
        EdgeOrigin::Declared
    ));
    // A body link without a typed link is an untyped relates-to edge.
    assert!(has(
        "payment-service",
        &local("sync-capture-limits-throughput"),
        Rel::RelatesTo,
        EdgeOrigin::BodyLink
    ));
    // A body link that mirrors a typed link adds nothing.
    assert!(!has(
        "payment-service",
        &local("orders-table"),
        Rel::RelatesTo,
        EdgeOrigin::BodyLink
    ));
    let backlinks: Vec<_> = g
        .incoming("payment-service-v2")
        .filter(|e| e.origin == EdgeOrigin::Declared)
        .map(|e| e.from.as_str())
        .collect();
    assert_eq!(
        backlinks,
        vec![
            "sync-capture-limits-throughput",
            "payment-service",
            "jane-doe"
        ]
    );
    let tier = g
        .edges
        .iter()
        .find(|e| e.rel == Rel::MergedInto)
        .and_then(|e| e.tier);
    assert_eq!(tier, Some(TrustTier::Unverified));
}

#[test]
fn contradiction_is_open() {
    let ks = contradictions(&examples(), ContradictionOptions::default());
    assert_eq!(ks.len(), 1);
    let k = &ks[0];
    assert_eq!(
        (k.a.as_str(), &k.b, k.state, k.reason),
        (
            "orders-db-is-not-the-bottleneck",
            &local("sync-capture-limits-throughput"),
            LinkState::Open,
            StateReason::Declared
        )
    );
    assert_eq!(k.declarations[0].link.by.as_deref(), Some("curator/1.0"));
}

#[test]
fn tombstones_redirect() {
    let b = examples();
    let chain = successor_chain(&b, "payments-api");
    assert_eq!(
        chain.ids,
        vec!["payments-api", "payment-service", "payment-service-v2"]
    );
    assert!(!chain.cycle);
    let t: Vec<_> = tombstones(&b)
        .into_iter()
        .map(|t| (t.id, t.kind, t.logged))
        .collect();
    assert_eq!(
        t,
        vec![
            (
                "payment-service".to_string(),
                TombstoneKind::Superseded,
                true
            ),
            ("payments-api".to_string(), TombstoneKind::Merged, true)
        ]
    );
    let hit = b.concept_by_ref("Payments API").unwrap();
    assert!(hit.alias_hit);
    assert_eq!(hit.concept.path, "concepts/payment-service.md");
}

/// `python3 tools/ai-xf-validate.py testdata/aixf-examples --stats --today 2026-12-05 --json`.
#[test]
fn stats_match_the_reference() {
    let s = serde_json::to_value(stats(
        &examples(),
        Instant::parse_okf("2026-12-05").unwrap().0,
    ))
    .unwrap();
    let want = serde_json::json!({
        "as_of": "2026-12-05",
        "concepts": 7,
        "status": {"draft": 2, "stable": 3, "deprecated": 2},
        "trust_tiers": {"unverified": 2, "human-reviewed": 5},
        "staleness": {"past_stale_after": 1, "no_stale_after": 2, "malformed_stale_after": 0},
        "contradictions": {"open": 1, "resolved": 0, "resolved_machine_only": 0},
        "edges": {"supports": 1, "supersedes": 1, "superseded-by": 1, "merged-into": 1},
        "deprecated_without_successor": [],
        "per_claim_citation": {"concepts_with_sources": 4, "citing_per_claim": 3, "footnotes_matching_no_source": 0},
        "confidence": {"high": 3, "medium": 1},
        "freshness": {"unindexed": [], "edges_into_retired": 0, "edges_into_redirects": 3, "superseded_not_deprecated": [], "sources_changed_since_verified": [], "changed_since_verified": []},
        "withheld_sources": 0,
        "withheld_links": 0,
        "verified_edges": 0,
        "log": {"entries": {"Initialization": 1, "Creation": 4, "Update": 4, "Merge": 1, "Contradiction": 1, "Gap": 1}, "update_to_creation": 1.0},
        "flags": []
    });
    for (k, v) in want.as_object().unwrap() {
        assert_eq!(&s[k], v, "{k}");
    }
    assert_eq!(
        s["ids"],
        serde_json::json!({"declared": 7, "missing": 0, "duplicates": 0, "aliases": 2})
    );
    assert_eq!(s["confidence_lopsided"], false);
}
