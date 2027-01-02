// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
use akb_memory::{LinkSpec, MemoryStore, Remember, Update};
use akb_okf::{Instant, TrustTier, validate};

fn t(s: &str) -> Instant {
    Instant::parse_okf(s).unwrap().0
}

#[test]
fn full_lifecycle_keeps_bundle_valid() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("mem");
    let now = t("2026-07-01T10:00:00Z");
    let store = MemoryStore::open_or_init(&root, "test-agent/1.0", Some("team-mem"), now).unwrap();
    assert_eq!(store.namespace(), "team-mem");

    let (a, similar) = store
        .remember(
            &Remember {
                title: "Deploys on Fridays fail more often".into(),
                content: "Observed in Q2 incident review.".into(),
                tags: vec!["ops".into()],
                sources: vec!["https://wiki.example/q2-review".into()],
                confidence: Some("medium".into()),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    assert!(similar.is_empty());
    assert_eq!(a.id, "deploys-on-fridays-fail-more-often");
    assert_eq!(a.reference, "team-mem/deploys-on-fridays-fail-more-often");
    assert_eq!(a.trust_tier, TrustTier::Unverified);

    let (b, similar) = store
        .remember(
            &Remember {
                title: "Friday deploys are as safe as any other day".into(),
                content: "After canary rollout, failure rates equalised.".into(),
                links: vec![LinkSpec {
                    rel: "relates-to".into(),
                    to: a.id.clone(),
                    note: None,
                }],
                ..Default::default()
            },
            now,
        )
        .unwrap();
    assert!(
        similar.iter().any(|h| h.id == a.id),
        "recall-before-write surfaces the related memory"
    );
    assert!(b.body.contains("## Related\n\n- relates-to: [Deploys on Fridays fail more often](deploys-on-fridays-fail-more-often.md)"));

    // Contradiction stays open until resolved; both memories stay intact.
    store
        .contradict(&b.id, &a.id, Some("canary data disagrees"), now)
        .unwrap();
    let ctx = store.context(None, 4000, now).unwrap();
    assert!(ctx.contains("## Open contradictions"), "{ctx}");

    // Verification: human review gives human-reviewed; a later edit resets it.
    let later = t("2026-07-02T09:00:00Z");
    assert_eq!(
        store.verify(&a.id, "human:jane", later).unwrap().trust_tier,
        TrustTier::HumanReviewed
    );
    let edited = store
        .update(
            &a.id,
            &Update {
                append: Some("Also seen in Q3.".into()),
                ..Default::default()
            },
            t("2026-07-03T00:00:00Z"),
        )
        .unwrap();
    assert_eq!(edited.trust_tier, TrustTier::Unverified);
    assert!(edited.body.contains("Also seen in Q3."));

    store
        .resolve(&b.id, &a.id, "superseded", "human:jane", later)
        .unwrap();
    let gone = store
        .forget(
            &a.id,
            Some("superseded by canary data"),
            Some(&b.id),
            false,
            later,
        )
        .unwrap();
    assert_eq!(gone.status, "deprecated");
    assert_eq!(
        gone.frontmatter["superseded_by"],
        "friday-deploys-are-as-safe-as-any-other-day.md"
    );

    // Recall hides tombstones unless asked, and points to the successor.
    let hits = store
        .recall("friday deploys", 10, None, false, later)
        .unwrap();
    assert_eq!(
        hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
        vec![b.id.as_str()]
    );
    let all = store
        .recall("friday deploys", 10, None, true, later)
        .unwrap();
    assert_eq!(
        all.iter()
            .find(|h| h.id == a.id)
            .unwrap()
            .successor
            .as_deref(),
        Some(b.id.as_str())
    );

    // The memory bundle is a valid OKF v0.3 bundle with no warnings beyond recommendations.
    let bundle = store.bundle().unwrap();
    let rep = validate::validate(&bundle, validate::Options::at(later));
    assert!(rep.is_valid(), "{:#?}", rep.findings);
    let unexpected: Vec<_> = rep
        .findings
        .iter()
        .filter(|f| {
            !f.rule.ends_with("-recommended") && f.rule != "okf/trust/verified-before-change"
        })
        .collect();
    assert!(unexpected.is_empty(), "{unexpected:#?}");

    let log = std::fs::read_to_string(root.join("log.md")).unwrap();
    for w in [
        "Initialization",
        "Creation",
        "Update",
        "Contradiction",
        "Resolution",
        "Deprecation",
    ] {
        assert!(log.contains(&format!("**{w}**")), "log missing {w}:\n{log}");
    }
    let stats = store.stats(later).unwrap();
    assert_eq!(stats["memories"], 2);
    assert_eq!(stats["open_contradictions"], 0);
}

#[test]
fn same_second_edit_resets_trust_and_keeps_mirrors() {
    let dir = tempfile::tempdir().unwrap();
    let now = t("2026-07-01T10:00:00Z");
    let store = MemoryStore::open_or_init(dir.path().join("m"), "a/1", None, now).unwrap();
    let (x, _) = store
        .remember(
            &Remember {
                title: "X holds".into(),
                content: "x".into(),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    let (y, _) = store
        .remember(
            &Remember {
                title: "Y holds".into(),
                content: "".into(),
                links: vec![LinkSpec {
                    rel: "supports".into(),
                    to: x.id.clone(),
                    note: None,
                }],
                ..Default::default()
            },
            now,
        )
        .unwrap();
    assert!(y.body.starts_with("## Related"));
    assert_eq!(
        store.verify(&y.id, "human:j", now).unwrap().trust_tier,
        TrustTier::HumanReviewed
    );
    // Same second as the verification: the edit must still reset trust.
    let e = store
        .update(
            &y.id,
            &Update {
                content: Some("new text".into()),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    assert_eq!(e.trust_tier, TrustTier::Unverified);
    assert!(e.body.starts_with("new text\n\n## Related"), "{}", e.body);
    let e = store
        .update(
            &y.id,
            &Update {
                append: Some("more".into()),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    assert!(
        e.body.starts_with("new text\n\nmore\n\n## Related"),
        "{}",
        e.body
    );
    let e = store.link(&y.id, "references", &x.id, None, now).unwrap();
    assert_eq!(e.body.matches("## Related").count(), 1, "{}", e.body);
}

fn store_with(titles: &[&str]) -> (tempfile::TempDir, MemoryStore) {
    let dir = tempfile::tempdir().unwrap();
    let now = t("2026-07-01T10:00:00Z");
    let store = MemoryStore::open_or_init(dir.path().join("m"), "a/1", Some("m"), now).unwrap();
    for title in titles {
        store
            .remember(
                &Remember {
                    title: title.to_string(),
                    content: "x".into(),
                    ..Default::default()
                },
                now,
            )
            .unwrap();
    }
    (dir, store)
}

#[test]
fn resolve_closes_contradictions_declared_by_both_sides() {
    let now = t("2026-07-01T10:00:00Z");
    let (_d, store) = store_with(&["A", "B"]);
    store.contradict("a", "b", None, now).unwrap();
    store.contradict("b", "a", None, now).unwrap();
    store
        .resolve("a", "b", "both-stand", "process:review", now)
        .unwrap();
    let b = store.bundle().unwrap();
    assert!(store.open_contradictions(&b).is_empty());
    let log = std::fs::read_to_string(store.root().join("log.md")).unwrap();
    assert_eq!(log.matches("**Resolution**").count(), 1, "{log}");
}

#[test]
fn reserved_names_are_never_memory_ids() {
    let now = t("2026-07-01T10:00:00Z");
    let (_d, store) = store_with(&[]);
    for title in ["index", "Log", "INDEX"] {
        let (r, _) = store
            .remember(
                &Remember {
                    title: title.into(),
                    content: "c".into(),
                    ..Default::default()
                },
                now,
            )
            .unwrap();
        assert!(r.id.ends_with("-2") || r.id.ends_with("-3"), "{}", r.id);
    }
    let index = std::fs::read_to_string(store.root().join("index.md")).unwrap();
    assert!(index.starts_with("---\nokf_version"), "{index}");
    assert!(!store.root().join("memories/index.md").exists());
    assert!(!store.root().join("memories/log.md").exists());
    let e = store
        .remember(
            &Remember {
                title: "x".into(),
                content: "c".into(),
                id: Some("log".into()),
                ..Default::default()
            },
            now,
        )
        .unwrap_err();
    assert_eq!(e.kind, akb_okf::envelope::Kind::Usage);
}

#[test]
fn context_recent_activity_shows_the_latest_entries() {
    let now = t("2026-07-01T10:00:00Z");
    let titles: Vec<String> = (0..14).map(|i| format!("Claim {i}")).collect();
    let refs: Vec<&str> = titles.iter().map(String::as_str).collect();
    let (_d, store) = store_with(&refs);
    store
        .forget("claim-13", Some("wrong"), None, false, now)
        .unwrap();
    let ctx = store.context(None, 20000, now).unwrap();
    let recent = &ctx[ctx.find("## Recent activity").unwrap()..];
    let first = recent.lines().nth(3).unwrap();
    assert!(first.contains("**Deprecation**"), "{recent}");
    assert!(!recent.contains("Initialization"), "{recent}");
}

fn log_words(store: &MemoryStore, word: &str) -> usize {
    std::fs::read_to_string(store.root().join("log.md"))
        .unwrap()
        .matches(&format!("**{word}**"))
        .count()
}

#[test]
fn repeated_or_empty_writes_are_no_ops_or_refused() {
    use akb_okf::envelope::Kind;
    let now = t("2026-07-01T10:00:00Z");
    let (_d, store) = store_with(&["A", "B"]);
    // An update with nothing to change is refused, and logs nothing.
    let e = store.update("a", &Update::default(), now).unwrap_err();
    assert_eq!(e.kind, Kind::Usage);
    assert_eq!(log_words(&store, "Update"), 0);
    // The same link twice adds one edge, one mirror line and one log entry.
    store.link("a", "supports", "b", None, now).unwrap();
    let r = store.link("a", "supports", "b", None, now).unwrap();
    assert_eq!(r.frontmatter["links"].as_array().unwrap().len(), 1);
    assert_eq!(r.body.matches("- supports:").count(), 1, "{}", r.body);
    assert_eq!(log_words(&store, "Update"), 1);
    // A self-link is refused.
    let e = store.link("a", "supports", "a", None, now).unwrap_err();
    assert_eq!(e.kind, Kind::Usage);
    // A contradicts link logs a Contradiction, like memory_contradict.
    store.link("b", "contradicts", "a", None, now).unwrap();
    assert_eq!(log_words(&store, "Contradiction"), 1);
    // Forgetting a retired memory again is a no-op.
    store.forget("b", Some("wrong"), None, false, now).unwrap();
    let again = store.forget("b", Some("wrong"), None, false, now).unwrap();
    assert_eq!(
        again.body.matches("**Retired**").count(),
        1,
        "{}",
        again.body
    );
    assert_eq!(log_words(&store, "Deprecation"), 1);
    // ...but naming a new successor for it is refused.
    let e = store.forget("b", None, Some("a"), false, now).unwrap_err();
    assert_eq!(e.kind, Kind::Usage);
}
