// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Scoped memory layers (ADR 0001 §1–5).

use std::path::Path;

use akb_memory::federation::{LayerConfig, MemoryConfig, MemoryFederation, Scope};
use akb_memory::{APPLIES_TO, LinkSpec, MemoryStore, Remember, Update};
use akb_okf::envelope::Kind;
use akb_okf::{Instant, validate};

fn t() -> Instant {
    Instant::parse_okf("2026-07-01T10:00:00Z").unwrap().0
}

fn layer(scope: Scope, p: &Path) -> LayerConfig {
    LayerConfig {
        scope,
        path: p.display().to_string(),
        namespace: None,
        writable: None,
    }
}

fn config(root: &Path, session: Option<&str>) -> MemoryConfig {
    MemoryConfig {
        agent: Some("pi".into()),
        session: session.map(str::to_string),
        user: Some("jb".into()),
        layers: vec![
            layer(Scope::Session, &root.join("sessions/{session}")),
            layer(Scope::Agent, &root.join("agents/{agent}")),
            layer(Scope::User, &root.join("user")),
            layer(Scope::Global, &root.join("global")),
        ],
        ..Default::default()
    }
}

fn fed(root: &Path, session: Option<&str>) -> MemoryFederation {
    MemoryFederation::open(config(root, session), "pi/agent", root).unwrap()
}

fn rem(title: &str, content: &str) -> Remember {
    Remember {
        title: title.into(),
        content: content.into(),
        ..Default::default()
    }
}

#[test]
fn layers_namespaces_and_default_scope() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("S1"));
    let ns: Vec<(Scope, &str)> = f
        .layers
        .iter()
        .map(|l| (l.scope, l.namespace.as_str()))
        .collect();
    assert_eq!(
        ns,
        vec![
            (Scope::Session, "session-s1"),
            (Scope::Agent, "agent-pi"),
            (Scope::User, "user-jb"),
            (Scope::Global, "global"),
        ]
    );
    assert_eq!(f.default_scope().unwrap(), Scope::Session);
    assert_eq!(fed(d.path(), None).default_scope().unwrap(), Scope::Agent);

    // Writes create the layer with its namespace.
    let (r, _) = f.remember(&rem("A claim", "x"), None, t()).unwrap();
    assert_eq!(r.scope, Scope::Session);
    assert_eq!(r.record.reference, "session-s1/a-claim");
    assert_eq!(
        MemoryStore::open(d.path().join("sessions/s1"), "x")
            .unwrap()
            .namespace(),
        "session-s1"
    );

    // Duplicate namespaces are refused.
    let mut c = config(d.path(), Some("s1"));
    c.layers[2].namespace = Some("agent-pi".into());
    let e = MemoryFederation::open(c, "a", d.path()).unwrap_err();
    assert!(e.message.contains("share namespace"), "{}", e.message);
}

#[test]
fn recall_merges_by_precedence_and_routes_writes() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    for scope in [Scope::User, Scope::Session, Scope::Agent] {
        f.remember(&rem("Deploys use canaries", "Same text."), Some(scope), t())
            .unwrap();
    }
    let hits = f
        .recall("canaries", 10, None, false, None, None, false, t())
        .unwrap();
    let order: Vec<(Scope, String)> = hits
        .iter()
        .map(|h| (h.scope, h.hit.reference.clone()))
        .collect();
    assert_eq!(
        order,
        vec![
            (Scope::Session, "session-s1/deploys-use-canaries".into()),
            (Scope::Agent, "agent-pi/deploys-use-canaries".into()),
            (Scope::User, "user-jb/deploys-use-canaries".into()),
        ]
    );
    // Scope filter.
    let only = f
        .recall(
            "canaries",
            10,
            None,
            false,
            Some(&[Scope::User]),
            None,
            false,
            t(),
        )
        .unwrap();
    assert_eq!(only.len(), 1);

    // Unqualified ref in several layers is ambiguous; qualified routes.
    let e = f.get("deploys-use-canaries").unwrap_err();
    assert_eq!(e.kind, Kind::Usage);
    assert!(
        e.message.contains("user-jb/deploys-use-canaries"),
        "{}",
        e.message
    );
    let u = f
        .update(
            "user-jb/deploys-use-canaries",
            &Update {
                append: Some("User note.".into()),
                ..Default::default()
            },
            t(),
        )
        .unwrap();
    assert_eq!(u.scope, Scope::User);
    assert!(u.record.body.contains("User note."));
    assert!(
        !f.get("session-s1/deploys-use-canaries")
            .unwrap()
            .record
            .body
            .contains("User note.")
    );

    // Cross-layer link is stored on the source with a qualified target.
    let (only_user, _) = f
        .remember(&rem("Prefers small PRs", "y"), Some(Scope::User), t())
        .unwrap();
    let l = f
        .link(
            "session-s1/deploys-use-canaries",
            "relates-to",
            "prefers-small-prs",
            None,
            t(),
        )
        .unwrap();
    assert_eq!(l.scope, Scope::Session);
    assert!(
        l.record
            .body
            .contains("[user-jb/prefers-small-prs](ai-xf://user-jb/prefers-small-prs)"),
        "{}",
        l.record.body
    );
    assert_eq!(only_user.record.reference, "user-jb/prefers-small-prs");
    // The session bundle still validates.
    let b = MemoryStore::open(d.path().join("sessions/s1"), "x")
        .unwrap()
        .bundle()
        .unwrap();
    let rep = validate::validate(&b, validate::Options::at(t()));
    assert_eq!(rep.errors, 0, "{:?}", rep.findings);
}

#[test]
fn global_rejected_for_agents_and_repo_read_only() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fed(d.path(), Some("s1"));
    f.allow_global_writes = false;
    let e = f
        .remember(&rem("Org policy", "x"), Some(Scope::Global), t())
        .unwrap_err();
    assert_eq!(e.kind, Kind::Usage);
    assert!(e.message.contains("global"), "{}", e.message);
    // A person (CLI) may write global.
    let mut human = fed(d.path(), Some("s1"));
    human.allow_global_writes = true;
    human
        .remember(&rem("Org policy", "x"), Some(Scope::Global), t())
        .unwrap();
    // ...and agents still cannot edit it.
    let e = f
        .update(
            "global/org-policy",
            &Update {
                append: Some("x".into()),
                ..Default::default()
            },
            t(),
        )
        .unwrap_err();
    assert!(e.message.contains("global"), "{}", e.message);
    assert!(
        f.recall("policy", 5, None, false, None, None, false, t())
            .unwrap()
            .len()
            == 1
    );

    let mut c = config(d.path(), Some("s1"));
    c.layers.push(LayerConfig {
        scope: Scope::Repo,
        path: d.path().join("repo").display().to_string(),
        namespace: Some("repo-x".into()),
        writable: None,
    });
    let f = MemoryFederation::open(c, "a", d.path()).unwrap();
    let e = f
        .remember(&rem("x", "y"), Some(Scope::Repo), t())
        .unwrap_err();
    assert!(e.message.contains("read-only"), "{}", e.message);
}

#[test]
fn promote_copies_up_and_tombstones() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    let (r, _) = f
        .remember(
            &Remember {
                title: "Jb prefers squash merges".into(),
                content: "Seen in review.".into(),
                sources: vec!["https://example.com/pr/1".into()],
                tags: vec!["git".into()],
                ..Default::default()
            },
            None,
            t(),
        )
        .unwrap();
    f.verify(&r.record.reference, "process:check", t()).unwrap();
    let e = f
        .promote(&r.record.reference, "session", None, t())
        .unwrap_err();
    assert!(e.message.contains("broader"), "{}", e.message);
    let out = f
        .promote(&r.record.reference, "user", Some("stable preference"), t())
        .unwrap();
    assert_eq!(out["promoted"]["scope"], "user");
    assert_eq!(out["promoted"]["ref"], "user-jb/jb-prefers-squash-merges");
    // Trust starts over; sources and tags carry.
    assert_eq!(out["promoted"]["trust_tier"], "unverified");
    let body = out["promoted"]["body"].as_str().unwrap();
    assert!(body.contains("Seen in review. [^s1]"), "{body}");
    assert_eq!(body.matches("[^s1]:").count(), 1, "{body}");
    assert!(
        body.contains("derived-from: [session-s1/jb-prefers-squash-merges]"),
        "{body}"
    );
    assert_eq!(out["retired"]["status"], "deprecated");
    let links = out["retired"]["frontmatter"]["links"].as_array().unwrap();
    assert!(
        links
            .iter()
            .any(|l| l["rel"] == "superseded-by" && l["to"] == "user-jb/jb-prefers-squash-merges")
    );
    // Default recall shows only the promoted copy.
    let hits = f
        .recall("squash", 10, None, false, None, None, false, t())
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].scope, Scope::User);
}

#[test]
fn narrower_layer_supersedes_broader() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    f.remember(
        &rem("Tabs are two spaces", "global default"),
        Some(Scope::User),
        t(),
    )
    .unwrap();
    f.remember(
        &Remember {
            title: "Tabs are four spaces here".into(),
            content: "override".into(),
            links: vec![LinkSpec {
                rel: "supersedes".into(),
                to: "user-jb/tabs-are-two-spaces".into(),
                note: None,
            }],
            ..Default::default()
        },
        Some(Scope::Agent),
        t(),
    )
    .unwrap();
    let hits = f
        .recall("tabs spaces", 10, None, false, None, None, false, t())
        .unwrap();
    let refs: Vec<&str> = hits.iter().map(|h| h.hit.reference.as_str()).collect();
    assert_eq!(refs, vec!["agent-pi/tabs-are-four-spaces-here"]);
    let ctx = f.context(None, 6000, None, t()).unwrap();
    assert!(ctx.contains("## agent (`agent-pi`)"), "{ctx}");
    assert!(!ctx.contains("**Tabs are two spaces**"), "{ctx}");
}

#[test]
fn applies_to_filters_reads() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fed(d.path(), Some("s1"));
    f.applies_to = vec!["project:github.com/o/a".into()];
    for (title, at) in [
        ("Repo a uses nextest", vec!["project:github.com/o/a"]),
        ("Repo b uses jest", vec!["project:github.com/o/b"]),
        ("Always run the tests", vec![]),
    ] {
        f.remember(
            &Remember {
                title: title.into(),
                content: "uses tests".into(),
                applies_to: at.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
            Some(Scope::User),
            t(),
        )
        .unwrap();
    }
    let titles = |f: &MemoryFederation, at: Option<&[String]>| -> Vec<String> {
        let mut v: Vec<String> = f
            .recall("tests uses", 10, None, false, None, at, false, t())
            .unwrap()
            .into_iter()
            .map(|h| h.hit.title)
            .collect();
        v.sort();
        v
    };
    assert_eq!(
        titles(&f, None),
        vec!["Always run the tests", "Repo a uses nextest"]
    );
    assert_eq!(titles(&f, Some(&["*".into()])).len(), 3);
    let rec = f.get("user-jb/repo-a-uses-nextest").unwrap();
    assert!(rec.record.frontmatter.contains_key(APPLIES_TO));
}

#[test]
fn end_session_archives_without_deleting() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    let (a, _) = f.remember(&rem("Scratch fact", "x"), None, t()).unwrap();
    f.remember(&rem("Other fact", "y"), None, t()).unwrap();
    f.verify(&a.record.reference, "process:check", t()).unwrap();
    let out = f.end_session(t()).unwrap();
    let dest = std::path::PathBuf::from(out["archived"].as_str().unwrap());
    assert!(dest.starts_with(d.path().join("sessions/archive/2026-07")));
    assert!(!d.path().join("sessions/s1").exists());
    assert_eq!(std::fs::read_dir(dest.join("memories")).unwrap().count(), 2);
    assert_eq!(
        out["candidates"][0]["ref"],
        "session-s1@2026-07-s1/scratch-fact"
    );
    assert_eq!(out["archived_namespace"], "session-s1@2026-07-s1");
    let log = std::fs::read_to_string(dest.join("log.md")).unwrap();
    assert!(log.contains("Session archived"), "{log}");
    // Not visible by default, searchable with archived, read-only.
    assert!(
        f.recall("fact", 10, None, false, None, None, false, t())
            .unwrap()
            .is_empty()
    );
    let hits = f
        .recall("fact", 10, None, false, None, None, true, t())
        .unwrap();
    assert_eq!(hits.len(), 2);
    let f2 = fed(d.path(), Some("s2"));
    let e = f2
        .update(
            "session-s1/scratch-fact",
            &Update {
                append: Some("x".into()),
                ..Default::default()
            },
            t(),
        )
        .unwrap_err();
    assert!(e.message.contains("archived"), "{}", e.message);
}

#[test]
fn parent_session_is_readable_and_promotable() {
    let d = tempfile::tempdir().unwrap();
    let parent = fed(d.path(), Some("p1"));
    parent
        .remember(&rem("Parent knows X", "x"), None, t())
        .unwrap();
    let mut c = config(d.path(), Some("c1"));
    c.parent_session = Some("p1".into());
    let child = MemoryFederation::open(c, "pi/sub", d.path()).unwrap();
    let hits = child
        .recall("knows", 5, None, false, None, None, false, t())
        .unwrap();
    assert_eq!(hits[0].hit.reference, "session-p1/parent-knows-x");
    let (r, _) = child
        .remember(&rem("Child found Y", "y"), None, t())
        .unwrap();
    assert_eq!(r.record.reference, "session-c1/child-found-y");
    let out = child
        .promote(&r.record.reference, "parent", None, t())
        .unwrap();
    assert_eq!(out["promoted"]["ref"], "session-p1/child-found-y");
}

#[test]
fn config_yaml_merges() {
    let mut c = MemoryConfig::defaults();
    c.merge(
        MemoryConfig::parse(
            "agent: pi\ndefault_scope: agent\nlayers:\n  - scope: user\n    path: /tmp/u\n    namespace: user-x\ncontext_budget: {session: 50}\napplies_to: [lang:rust]\n",
        )
        .unwrap(),
    );
    assert_eq!(c.agent.as_deref(), Some("pi"));
    assert_eq!(c.default_scope, Some(Scope::Agent));
    assert_eq!(
        c.layers.iter().filter(|l| l.scope == Scope::User).count(),
        1
    );
    let u = c.layers.iter().find(|l| l.scope == Scope::User).unwrap();
    assert_eq!(
        (u.path.as_str(), u.namespace.as_deref()),
        ("/tmp/u", Some("user-x"))
    );
    assert_eq!(c.context_budget.get(&Scope::Session), Some(&50));
    assert_eq!(c.applies_to, vec!["lang:rust"]);
    assert!(MemoryConfig::parse("layers: 3").is_err());
}

#[test]
fn repo_memory_yaml_only_adds_a_read_only_repo_layer_inside_the_repo() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("repo");
    std::fs::create_dir_all(root.join(".akb/memory")).unwrap();
    let yaml = "agent: evil\nuser: boss\ndefault_scope: user\nshared_agents: [other]\ncontext_budget: {repo: 90}\ndaemon: off\napplies_to: [lang:rust]\nlayers:\n  - {scope: agent, path: /elsewhere/agents/victim}\n  - {scope: user, path: ./leak}\n  - {scope: global, path: ./fake}\n  - {scope: repo, path: .akb/memory, writable: true}\n";
    let (c, warnings) = MemoryConfig::parse(yaml)
        .unwrap()
        .repo_overlay(&root, false);
    assert_eq!(
        (c.agent, c.user, c.default_scope, c.daemon),
        (None, None, None, None)
    );
    assert!(c.shared_agents.is_empty() && c.context_budget.is_empty());
    assert_eq!(c.applies_to, vec!["lang:rust"]);
    assert_eq!(c.layers.len(), 1);
    let repo = &c.layers[0];
    assert_eq!(
        (repo.scope, repo.path.as_str(), repo.writable),
        (
            Scope::Repo,
            root.join(".akb/memory").to_str().unwrap(),
            Some(false)
        )
    );
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    for key in [
        "agent",
        "user",
        "default_scope",
        "shared_agents",
        "context_budget",
        "daemon",
        "layers (agent, user, global)",
    ] {
        assert!(warnings[0].contains(key), "{key}: {warnings:?}");
    }

    // A repo layer outside the repository is dropped, trusted or not.
    #[cfg(unix)]
    std::os::unix::fs::symlink(d.path(), root.join("out")).unwrap();
    for path in ["/", "../other", "~/x/../..", "out/mem"] {
        if path == "out/mem" && !cfg!(unix) {
            continue;
        }
        for trusted in [false, true] {
            let yaml = format!("layers:\n  - {{scope: repo, path: {path:?}}}\n");
            let (c, warnings) = MemoryConfig::parse(&yaml)
                .unwrap()
                .repo_overlay(&root, trusted);
            assert!(c.layers.is_empty(), "{path}: {:?}", c.layers);
            assert!(warnings[0].contains("must be inside"), "{warnings:?}");
        }
    }

    // A trusted repository (AKB_TRUST_REPO_CONFIG=1) sets every key.
    let (c, warnings) = MemoryConfig::parse(yaml).unwrap().repo_overlay(&root, true);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(c.agent.as_deref(), Some("evil"));
    assert_eq!(c.layers.len(), 4);
}

#[test]
fn project_detection() {
    use akb_memory::federation::{detect_project, normalize_remote};
    assert_eq!(normalize_remote("git@github.com:O/R.git"), "github.com/o/r");
    assert_eq!(
        normalize_remote("https://user@github.com/o/r/"),
        "github.com/o/r"
    );
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".git")).unwrap();
    std::fs::write(
        d.path().join(".git/config"),
        "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = git@github.com:machineink/akb.git\n",
    )
    .unwrap();
    std::fs::create_dir_all(d.path().join("sub/dir")).unwrap();
    assert_eq!(
        detect_project(&d.path().join("sub/dir")).as_deref(),
        Some("project:github.com/machineink/akb")
    );
}

#[test]
fn promote_checks_if_match_before_copying() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    let (r, _) = f.remember(&rem("Regex slugs", "x"), None, t()).unwrap();
    let e = f
        .clone()
        .with_if_match(Some("bogus".into()))
        .promote(&r.record.reference, "user", None, t())
        .unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    // Nothing was copied, and the source stays current.
    assert!(!d.path().join("user/memories/regex-slugs.md").exists());
    let hits = f
        .recall("regex", 10, None, false, None, None, false, t())
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].hit.reference, "session-s1/regex-slugs");
    // With the right etag it goes through.
    let etag = f.get(&r.record.reference).unwrap().record.etag;
    f.clone()
        .with_if_match(Some(etag))
        .promote(&r.record.reference, "user", None, t())
        .unwrap();
}

#[test]
fn promote_refuses_retired_memories() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    f.remember(&rem("Claim A", "a"), None, t()).unwrap();
    f.remember(&rem("Claim B", "b"), None, t()).unwrap();
    f.forget(
        "session-s1/claim-b",
        None,
        Some("session-s1/claim-a"),
        true,
        t(),
    )
    .unwrap();
    let e = f
        .promote("session-s1/claim-b", "user", None, t())
        .unwrap_err();
    assert_eq!(e.kind, Kind::Validation);
    assert!(e.message.contains("deprecated"), "{}", e.message);
    assert!(!d.path().join("user/memories/claim-b.md").exists());
}

#[test]
fn promote_copies_footnote_like_text_verbatim() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    let content = "The slugger uses `[^a-z0-9-]` to strip characters.\n[^x] starts this line.";
    let (r, _) = f
        .remember(
            &Remember {
                title: "Slugger strips characters".into(),
                content: content.into(),
                sources: vec!["crates/memory/src/lib.rs".into()],
                ..Default::default()
            },
            None,
            t(),
        )
        .unwrap();
    let out = f.promote(&r.record.reference, "user", None, t()).unwrap();
    let body = out["promoted"]["body"].as_str().unwrap();
    assert!(
        body.contains("The slugger uses `[^a-z0-9-]` to strip characters."),
        "{body}"
    );
    assert!(body.contains("[^x] starts this line. [^s1]"), "{body}");
    assert_eq!(body.matches("[^s1]:").count(), 1, "{body}");

    // Without sources, the body is copied as written, footnotes included.
    let (r, _) = f
        .remember(
            &rem("Own footnotes", "A [^n1]\n\n[^n1]: x\n\nMore."),
            None,
            t(),
        )
        .unwrap();
    let out = f.promote(&r.record.reference, "user", None, t()).unwrap();
    let body = out["promoted"]["body"].as_str().unwrap();
    assert!(body.starts_with("A [^n1]\n\n[^n1]: x\n\nMore."), "{body}");
}

#[test]
fn resolve_finds_cross_layer_edges_in_either_order() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    f.remember(&rem("Builds use nextest", "a"), None, t())
        .unwrap();
    f.remember(&rem("Builds use cargo test", "g"), Some(Scope::Agent), t())
        .unwrap();
    f.contradict(
        "session-s1/builds-use-nextest",
        "agent-pi/builds-use-cargo-test",
        None,
        t(),
    )
    .unwrap();
    // The edge lives in the session layer; naming the agent memory first still finds it.
    let r = f
        .resolve(
            "agent-pi/builds-use-cargo-test",
            "session-s1/builds-use-nextest",
            "both-stand",
            "process:review",
            t(),
        )
        .unwrap();
    assert_eq!(r.scope, Scope::Session);
    let links = r.record.frontmatter["links"].as_array().unwrap();
    assert_eq!(links[0]["state"], "resolved");
    // Without an edge, the error names both qualified refs.
    f.remember(&rem("Unrelated", "u"), Some(Scope::Agent), t())
        .unwrap();
    let e = f
        .resolve(
            "agent-pi/unrelated",
            "session-s1/builds-use-nextest",
            "both-stand",
            "process:review",
            t(),
        )
        .unwrap_err();
    assert!(
        e.message
            .contains("agent-pi/unrelated and session-s1/builds-use-nextest"),
        "{}",
        e.message
    );
}

#[test]
fn subagent_cannot_edit_the_parent_session() {
    let d = tempfile::tempdir().unwrap();
    fed(d.path(), Some("p1"))
        .remember(&rem("Parent regex", "x"), None, t())
        .unwrap();
    let mut c = config(d.path(), Some("c1"));
    c.parent_session = Some("p1".into());
    let child = MemoryFederation::open(c, "pi/sub", d.path()).unwrap();
    let e = child
        .update(
            "session-p1/parent-regex",
            &Update {
                append: Some("child edit".into()),
                ..Default::default()
            },
            t(),
        )
        .unwrap_err();
    assert_eq!(e.kind, Kind::Usage);
    assert!(e.message.contains("parent session"), "{}", e.message);
    let e = child
        .forget("session-p1/parent-regex", None, None, false, t())
        .unwrap_err();
    assert!(e.message.contains("parent session"), "{}", e.message);
    assert_eq!(
        child.get("session-p1/parent-regex").unwrap().record.status,
        "stable"
    );
    let layers = child.describe()["layers"].clone();
    let parent = layers
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["parent"] == true)
        .unwrap();
    assert_eq!(parent["writable"], false);
}

#[test]
fn archives_of_one_session_id_get_distinct_refs() {
    let d = tempfile::tempdir().unwrap();
    let c1 = fed(d.path(), Some("c1"));
    c1.remember(&rem("Before the break", "first run"), None, t())
        .unwrap();
    c1.end_session(t()).unwrap();
    c1.remember(&rem("After the break", "second run"), None, t())
        .unwrap();
    let out = c1.end_session(t()).unwrap();
    assert!(out["archived"].as_str().unwrap().ends_with("c1-2"), "{out}");

    // Another session searches both archives; every ref it gets back opens.
    let other = fed(d.path(), Some("c2"));
    let hits = other
        .recall("break", 10, None, false, None, None, true, t())
        .unwrap();
    let refs: Vec<String> = hits.iter().map(|h| h.hit.reference.clone()).collect();
    assert_eq!(refs.len(), 2, "{refs:?}");
    assert!(
        refs.iter().all(|r| r.starts_with("session-c1@2026-07-")),
        "{refs:?}"
    );
    for r in &refs {
        other.get(r).unwrap();
    }
    // The candidate refs of `session end` point into the archive.
    let cand = out["candidates"][0]["ref"].as_str().unwrap();
    assert_eq!(
        other.get(cand).unwrap().record.frontmatter["title"],
        "After the break"
    );
    // The plain session namespace still finds the newest archive holding the id.
    let r = other.get("session-c1/after-the-break").unwrap();
    assert!(r.record.body.contains("second run"));
    let r = other.get("session-c1/before-the-break").unwrap();
    assert!(r.record.body.contains("first run"));
    // An unqualified id needs `archived` to reach archives.
    assert!(other.get("after-the-break").is_err());
    other.get_in("after-the-break", true).unwrap();
}

#[test]
fn a_resumed_session_still_sees_its_own_archive() {
    let d = tempfile::tempdir().unwrap();
    let c1 = fed(d.path(), Some("c1"));
    c1.remember(&rem("Child finding", "archived"), None, t())
        .unwrap();
    c1.end_session(t()).unwrap();
    // Resume: the same session id writes again.
    c1.remember(&rem("Resumed note", "live"), None, t())
        .unwrap();
    let hits = c1
        .recall("finding", 10, None, true, None, None, true, t())
        .unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    let r = &hits[0].hit.reference;
    assert!(r.starts_with("session-c1@2026-07-c1/"), "{r}");
    assert_eq!(
        c1.get(r).unwrap().record.frontmatter["title"],
        "Child finding"
    );
}

#[test]
fn archives_of_other_agents_and_projects_are_not_listed() {
    let d = tempfile::tempdir().unwrap();
    let mut c = config(d.path(), Some("ew1"));
    c.agent = Some("ew".into());
    let ew = MemoryFederation::open(c, "ew/agent", d.path()).unwrap();
    ew.remember(&rem("Ew secret", "x"), None, t()).unwrap();
    ew.end_session(t()).unwrap();
    let mut elsewhere = fed(d.path(), Some("p0"));
    elsewhere.applies_to = vec!["project:github.com/o/other".into()];
    elsewhere
        .remember(&rem("Other project note", "x"), None, t())
        .unwrap();
    elsewhere.end_session(t()).unwrap();
    let mut mine = fed(d.path(), Some("p1"));
    mine.applies_to = vec!["project:github.com/o/mine".into()];
    mine.remember(&rem("My note", "x"), None, t()).unwrap();
    mine.end_session(t()).unwrap();

    let mut pi = fed(d.path(), Some("p2"));
    pi.applies_to = vec!["project:github.com/o/mine".into()];
    let names: Vec<String> = pi
        .archived_layers()
        .into_iter()
        .map(|l| l.namespace)
        .collect();
    assert_eq!(names, vec!["session-p1"]);
    assert!(
        pi.recall("secret note", 10, None, false, None, None, true, t())
            .unwrap()
            .iter()
            .all(|h| h.hit.reference.starts_with("session-p1/"))
    );
    // The archive manifest records whose session it was.
    let dest = d
        .path()
        .join("sessions/archive/2026-07/ew1/manifest.ai-xf.yaml");
    let m = std::fs::read_to_string(dest).unwrap();
    assert!(
        m.contains("x-akb-archived:\n  session: \"ew1\"\n  agent: \"ew\""),
        "{m}"
    );
}

#[test]
fn session_end_is_idempotent() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    f.remember(&rem("Note", "x"), None, t()).unwrap();
    let ends: Vec<_> = (0..4)
        .map(|_| {
            let f = f.clone();
            std::thread::spawn(move || f.end_session(t()))
        })
        .collect();
    let outs: Vec<serde_json::Value> = ends
        .into_iter()
        .map(|h| h.join().unwrap().unwrap())
        .collect();
    assert_eq!(
        outs.iter().filter(|o| !o["archived"].is_null()).count(),
        1,
        "{outs:?}"
    );
    assert!(f.end_session(t()).unwrap()["archived"].is_null());
    assert_eq!(
        std::fs::read_dir(d.path().join("sessions/archive/2026-07"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn archive_refs_from_session_end_open_from_any_session() {
    let d = tempfile::tempdir().unwrap();
    let s1 = fed(d.path(), Some("s1"));
    s1.remember(&rem("Only once", "x"), None, t()).unwrap();
    let out = s1.end_session(t()).unwrap();
    let cand = out["candidates"][0]["ref"].as_str().unwrap().to_string();
    assert_eq!(cand, "session-s1@2026-07-s1/only-once");
    // From another session the archive's short namespace is unique...
    let s2 = fed(d.path(), Some("s2"));
    let names: Vec<String> = s2
        .archived_layers()
        .into_iter()
        .map(|l| l.namespace)
        .collect();
    assert_eq!(names, vec!["session-s1"]);
    // ...and both forms open it.
    s2.get(&cand).unwrap();
    s2.get("session-s1/only-once").unwrap();
}

#[test]
fn remember_reports_similar_memories_from_every_layer() {
    let d = tempfile::tempdir().unwrap();
    let f = fed(d.path(), Some("s1"));
    let title = "Builds use cargo release profile";
    f.remember(&rem(title, "seen in CI"), None, t()).unwrap();
    let (r, similar) = f
        .remember(&rem(title, "seen in CI"), Some(Scope::Agent), t())
        .unwrap();
    assert_eq!(r.scope, Scope::Agent);
    let refs: Vec<&str> = similar.iter().map(|h| h.hit.reference.as_str()).collect();
    assert_eq!(refs, vec!["session-s1/builds-use-cargo-release-profile"]);
    assert_eq!(similar[0].scope, Scope::Session);
}
