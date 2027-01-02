// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Concurrent writers (ADR 0001 §6): no lost log entries, no duplicate ids, no lost updates.
//! Each thread opens its own store, so each takes the bundle lock through its own file handle,
//! exactly as separate processes do.

use std::collections::HashSet;
use std::sync::{Arc, Barrier};

use akb_memory::{MemoryStore, PROTOCOL, Remember, Update};
use akb_okf::Instant;
use akb_okf::envelope::Kind;

fn t() -> Instant {
    Instant::parse_okf("2026-07-01T10:00:00Z").unwrap().0
}

fn log_entries(root: &std::path::Path, word: &str) -> usize {
    std::fs::read_to_string(root.join("log.md"))
        .unwrap()
        .lines()
        .filter(|l| l.starts_with(&format!("* **{word}**")))
        .count()
}

#[test]
fn concurrent_init_converges() {
    let dir = tempfile::tempdir().unwrap();
    let root = Arc::new(dir.path().join("mem"));
    let gate = Arc::new(Barrier::new(8));
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let (root, gate) = (root.clone(), gate.clone());
            std::thread::spawn(move || {
                gate.wait();
                MemoryStore::open_or_init(root.as_path(), "a/1", Some("ns"), t()).unwrap();
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(log_entries(&root, "Initialization"), 1);
    let s = MemoryStore::open(root.as_path(), "a/1").unwrap();
    assert_eq!(s.namespace(), "ns");
    assert_eq!(s.protocol(), Some(PROTOCOL));
}

#[test]
fn concurrent_writers_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("mem");
    MemoryStore::open_or_init(&root, "seed/1", Some("ns"), t()).unwrap();
    let (threads, per) = (8, 12);
    let gate = Arc::new(Barrier::new(threads));
    let hs: Vec<_> = (0..threads)
        .map(|i| {
            let (root, gate) = (root.clone(), gate.clone());
            std::thread::spawn(move || {
                // A generous lock wait: this test checks that nothing is lost, not latency, and a
                // slow CI runner can take more than the default 5 s to drain 96 queued writes.
                let s = MemoryStore::open(&root, format!("writer-{i}/1"))
                    .unwrap()
                    .with_lock_timeout(std::time::Duration::from_secs(120));
                gate.wait();
                let mut ids = vec![];
                for _ in 0..per {
                    // Same title everywhere: every writer races for the same id.
                    let (rec, _) = s
                        .remember(
                            &Remember {
                                title: "Shared claim".into(),
                                content: format!("from writer {i}"),
                                ..Default::default()
                            },
                            t(),
                        )
                        .unwrap();
                    ids.push(rec.id);
                }
                ids
            })
        })
        .collect();
    let ids: Vec<String> = hs.into_iter().flat_map(|h| h.join().unwrap()).collect();
    let unique: HashSet<&String> = ids.iter().collect();
    assert_eq!(ids.len(), threads * per);
    assert_eq!(unique.len(), ids.len(), "duplicate ids allocated");
    assert_eq!(
        log_entries(&root, "Creation"),
        threads * per,
        "lost log entries"
    );
    let files = std::fs::read_dir(root.join("memories")).unwrap().count();
    assert_eq!(files, threads * per);
    assert_eq!(akb_okf::fs::generation(&root), (threads * per) as u64);

    // Appends to one memory from every thread: none is lost.
    let target = ids[0].clone();
    let gate = Arc::new(Barrier::new(threads));
    let hs: Vec<_> = (0..threads)
        .map(|i| {
            let (root, gate, target) = (root.clone(), gate.clone(), target.clone());
            std::thread::spawn(move || {
                let s = MemoryStore::open(&root, format!("writer-{i}/1"))
                    .unwrap()
                    .with_lock_timeout(std::time::Duration::from_secs(120));
                gate.wait();
                for j in 0..5 {
                    let u = Update {
                        append: Some(format!("note {i}-{j}")),
                        ..Default::default()
                    };
                    s.update(&target, &u, t()).unwrap();
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    let body = MemoryStore::open(&root, "r/1")
        .unwrap()
        .get(&target)
        .unwrap()
        .body;
    for i in 0..threads {
        for j in 0..5 {
            assert!(
                body.contains(&format!("note {i}-{j}")),
                "lost update {i}-{j}"
            );
        }
    }
    assert_eq!(log_entries(&root, "Update"), threads * 5);
}

#[test]
fn if_match_detects_concurrent_edit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("mem");
    let s = MemoryStore::open_or_init(&root, "a/1", Some("ns"), t()).unwrap();
    let (rec, _) = s
        .remember(
            &Remember {
                title: "Claim".into(),
                content: "v1".into(),
                ..Default::default()
            },
            t(),
        )
        .unwrap();
    let seen = rec.etag.clone();
    // Another writer edits in between.
    s.update(
        &rec.id,
        &Update {
            content: Some("v2".into()),
            ..Default::default()
        },
        t(),
    )
    .unwrap();
    let stale = s.clone().with_if_match(Some(seen.clone()));
    let e = stale
        .update(
            &rec.id,
            &Update {
                content: Some("v3".into()),
                ..Default::default()
            },
            t(),
        )
        .unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    assert_eq!(e.exit_code(), 5);
    for e in [
        stale.verify(&rec.id, "process:x", t()).unwrap_err(),
        stale.forget(&rec.id, None, None, false, t()).unwrap_err(),
    ] {
        assert_eq!(e.kind, Kind::Conflict);
    }
    let cur = s.get(&rec.id).unwrap();
    assert!(cur.body.contains("v2"));
    let fresh = s.clone().with_if_match(Some(cur.etag));
    let after = fresh
        .update(
            &rec.id,
            &Update {
                content: Some("v3".into()),
                ..Default::default()
            },
            t(),
        )
        .unwrap();
    assert!(after.body.contains("v3"));
    assert_ne!(after.etag, seen);
}

#[test]
fn held_lock_reports_busy_and_newer_protocol_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("mem");
    let s = MemoryStore::open_or_init(&root, "a/1", Some("ns"), t()).unwrap();
    let held =
        akb_okf::fs::BundleLock::acquire(&root, "test", std::time::Duration::from_secs(1)).unwrap();
    let e = s
        .clone()
        .with_lock_timeout(std::time::Duration::from_millis(50))
        .remember(
            &Remember {
                title: "x".into(),
                content: "y".into(),
                ..Default::default()
            },
            t(),
        )
        .unwrap_err();
    assert_eq!(e.kind, Kind::Busy);
    drop(held);

    let m = root.join("manifest.ai-xf.yaml");
    let text = std::fs::read_to_string(&m)
        .unwrap()
        .replace("protocol: 1", "protocol: 99");
    std::fs::write(&m, text).unwrap();
    let e = s
        .remember(
            &Remember {
                title: "x".into(),
                content: "y".into(),
                ..Default::default()
            },
            t(),
        )
        .unwrap_err();
    assert_eq!(e.kind, Kind::Usage);
    assert!(e.message.contains("protocol 99"), "{}", e.message);
}

#[test]
fn legacy_bundle_is_upgraded_on_first_write() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("mem");
    MemoryStore::init(&root, Some("ns"), t()).unwrap();
    let m = root.join("manifest.ai-xf.yaml");
    let legacy: String = std::fs::read_to_string(&m)
        .unwrap()
        .lines()
        .filter(|l| !l.contains("x-akb-memory") && !l.contains("protocol"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&m, legacy).unwrap();
    std::fs::write(root.join(".gitignore"), "*.md.tmp\n").unwrap();
    let s = MemoryStore::open(&root, "a/1").unwrap();
    assert_eq!(s.protocol(), None);
    s.remember(
        &Remember {
            title: "x".into(),
            content: "y".into(),
            ..Default::default()
        },
        t(),
    )
    .unwrap();
    assert_eq!(s.protocol(), Some(PROTOCOL));
    let gi = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(gi.contains("*.md.tmp") && gi.contains(".akb/") && gi.contains("*.okf-tmp"));
}

#[test]
fn writers_racing_session_end_get_busy_not_io_errors() {
    use akb_memory::federation::{LayerConfig, MemoryConfig, MemoryFederation, Scope};
    for round in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let cfg = MemoryConfig {
            agent: Some("pi".into()),
            session: Some("s1".into()),
            layers: vec![LayerConfig {
                scope: Scope::Session,
                path: dir.path().join("sessions/{session}").display().to_string(),
                namespace: None,
                writable: None,
            }],
            ..Default::default()
        };
        let f = MemoryFederation::open(cfg, "pi/agent", dir.path()).unwrap();
        f.remember(
            &Remember {
                title: "Seed".into(),
                content: "x".into(),
                ..Default::default()
            },
            None,
            t(),
        )
        .unwrap();
        let gate = Arc::new(Barrier::new(13));
        let mut hs: Vec<_> = (0..12)
            .map(|i| {
                let (f, gate) = (f.clone(), gate.clone());
                std::thread::spawn(move || {
                    gate.wait();
                    f.remember(
                        &Remember {
                            title: format!("Note {round} {i}"),
                            content: "x".into(),
                            ..Default::default()
                        },
                        None,
                        t(),
                    )
                    .map(|_| ())
                })
            })
            .collect();
        let (f2, g2) = (f.clone(), gate.clone());
        hs.push(std::thread::spawn(move || {
            g2.wait();
            f2.end_session(t()).map(|_| ())
        }));
        for h in hs {
            if let Err(e) = h.join().unwrap() {
                assert_eq!(e.kind, Kind::Busy, "round {round}: {e:?}");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn a_writer_waiting_on_an_archived_layer_gets_busy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("s1");
    let s = MemoryStore::open_or_init(&root, "a/1", Some("session-s1"), t()).unwrap();
    let lock =
        akb_okf::fs::BundleLock::acquire(&root, "session end", std::time::Duration::from_secs(5))
            .unwrap();
    let w = std::thread::spawn(move || {
        s.remember(
            &Remember {
                title: "Late".into(),
                content: "x".into(),
                ..Default::default()
            },
            t(),
        )
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    std::fs::rename(&root, dir.path().join("archived")).unwrap();
    drop(lock);
    let e = w.join().unwrap().unwrap_err();
    assert_eq!(e.kind, Kind::Busy, "{e:?}");
    assert!(!root.exists());
    assert!(!dir.path().join("archived/memories/late.md").exists());
}
