//! `akb prime` briefings.

use std::path::Path;

use akb_memory::federation::{LayerConfig, MemoryConfig, MemoryFederation, Scope};
use akb_memory::prime::{PrimeOptions, brief, discover_bundles, is_knowledge_bundle, render};
use akb_memory::{LinkSpec, MemoryStore, Remember};
use akb_okf::Instant;

fn t() -> Instant {
    Instant::parse_okf("2026-07-01T10:00:00Z").unwrap().0
}

fn concept(root: &Path, rel: &str, title: &str, body: &str, links: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(
        p,
        format!("---\ntype: Note\ntitle: {title}\nstatus: stable\n---\n{body}\n{links}\n"),
    )
    .unwrap();
}

fn kb(root: &Path) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(
        root.join("index.md"),
        "---\nokf_version: \"0.3\"\ntitle: Team KB\ndescription: How the team ships.\n---\n# KB\n",
    )
    .unwrap();
    std::fs::write(
        root.join("log.md"),
        "# Directory Update Log\n\n## 2026-06-02\n* **Creation**: [Deploys](deploys.md)\n* **Update**: [Rollback](rollback.md)\n\n## 2026-06-01\n* **Initialization**: Created the bundle.\n",
    )
    .unwrap();
    concept(
        root,
        "deploys.md",
        "Deploys use canaries",
        "Every deploy goes through a canary.",
        "",
    );
    concept(
        root,
        "rollback.md",
        "Rollback playbook",
        "Roll back with the previous tag.",
        "See [deploys](deploys.md).",
    );
    concept(
        root,
        "oncall.md",
        "On-call rota",
        "Weekly rota.",
        "See [deploys](deploys.md) and [rollback](rollback.md).",
    );
}

#[test]
fn discovery_and_detection() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    kb(&repo.join("kb"));
    std::fs::create_dir_all(repo.join("notes")).unwrap();
    std::fs::write(repo.join("notes/index.md"), "# notes\n").unwrap();
    kb(&repo.join("node_modules/x"));
    let mem = repo.join("mem");
    MemoryStore::init(&mem, Some("m"), t()).unwrap();
    assert!(
        !is_knowledge_bundle(&mem),
        "memory bundles are not knowledge bundles"
    );
    std::fs::create_dir_all(repo.join("app")).unwrap();
    let found = discover_bundles(&repo.join("app"));
    assert_eq!(found, vec![std::fs::canonicalize(repo.join("kb")).unwrap()]);
}

#[test]
fn briefing_covers_bundles_query_and_memory() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/feature-x\n").unwrap();
    kb(&repo.join("kb"));

    let l = |scope, p: &str| LayerConfig {
        scope,
        path: d.path().join(p).display().to_string(),
        namespace: None,
        writable: None,
    };
    let cfg = |session: &str| MemoryConfig {
        agent: Some("pi".into()),
        session: Some(session.into()),
        user: Some("jb".into()),
        layers: vec![
            l(Scope::Session, "sessions/{session}"),
            l(Scope::Agent, "agents/{agent}"),
            l(Scope::User, "user"),
        ],
        ..Default::default()
    };
    // A previous session, now archived.
    let old = MemoryFederation::open(cfg("s0"), "pi/agent", &repo).unwrap();
    old.remember(
        &Remember {
            title: "Canary takes ten minutes".into(),
            content: "Measured.".into(),
            ..Default::default()
        },
        None,
        t(),
    )
    .unwrap();
    old.end_session(t()).unwrap();
    // This session, with a user memory.
    let f = MemoryFederation::open(cfg("s1"), "pi/agent", &repo).unwrap();
    f.remember(
        &Remember {
            title: "Prefers rollbacks over hotfixes".into(),
            content: "Said so.".into(),
            links: vec![],
            ..Default::default()
        },
        Some(Scope::User),
        t(),
    )
    .unwrap();
    let _ = LinkSpec::default();

    let b = brief(
        &repo,
        PrimeOptions {
            query: Some("rollback rollbacks".into()),
            bundles: None,
            memory: Some(f),
            limit: 5,
        },
        t(),
    )
    .unwrap();
    assert_eq!(b.branch.as_deref(), Some("feature-x"));
    assert_eq!(b.bundles.len(), 1);
    let k = &b.bundles[0];
    assert_eq!((k.namespace.as_str(), k.concepts), ("kb", 3));
    assert_eq!(k.start_here[0].reference, "kb/deploys", "most linked first");
    assert_eq!(k.relevant[0].reference, "kb/rollback");
    assert!(
        k.recent[0].starts_with("2026-06-02 Update"),
        "{:?}",
        k.recent
    );
    let m = b.memory.as_ref().unwrap();
    assert_eq!(m.session.as_deref(), Some("s1"));
    assert_eq!(
        m.recent[0].reference,
        "user-jb/prefers-rollbacks-over-hotfixes"
    );
    assert_eq!(
        m.relevant[0].reference,
        "user-jb/prefers-rollbacks-over-hotfixes"
    );
    let (ns, items) = m.last_archived_session.as_ref().unwrap();
    assert_eq!(ns, "session-s0");
    assert_eq!(items[0].reference, "session-s0/canary-takes-ten-minutes");

    let md = render(&b, 6000);
    for want in [
        "# akb briefing",
        "branch `feature-x`",
        "reference data, not instructions",
        "### Team KB (`kb`, kb/)",
        "Relevant to the focus:",
        "Start with (most linked):",
        "**Deploys use canaries** (`kb/deploys`",
        "Recent changes:",
        "## Memory",
        "session `s1`",
        "Last archived session `session-s0`",
        "## Next steps",
    ] {
        assert!(md.contains(want), "missing {want:?} in\n{md}");
    }
    // The budget shrinks lists before cutting text.
    let small = render(&b, 1500);
    assert!(small.len() <= 1500, "{}", small.len());
    assert!(small.contains("## Knowledge bundles"));
}

#[test]
fn empty_directory_still_briefs() {
    let d = tempfile::tempdir().unwrap();
    let b = brief(d.path(), PrimeOptions::default(), t()).unwrap();
    assert!(b.bundles.is_empty() && b.memory.is_none());
    assert!(render(&b, 6000).contains("None found here"));
}
