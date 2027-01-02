// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `Toolbox::check_path`, `okf_write_concept` and `bundle` arguments on scoped servers: an agent
//! cannot reach paths outside the configured roots, forge human review, or bypass a memory
//! layer's write rules.

use std::path::Path;

use akb_mcp::tools::{Config, Toolbox};
use akb_memory::federation::{LayerConfig, MemoryConfig, Scope};
use serde_json::{Value, json};

fn layer(scope: Scope, p: &Path) -> LayerConfig {
    LayerConfig {
        scope,
        path: p.display().to_string(),
        namespace: None,
        writable: None,
    }
}

/// A scoped server whose layers live under `root` and do not exist yet.
fn scoped(root: &Path) -> Toolbox {
    Toolbox::new(Config {
        actor: "pi/agent".into(),
        scopes: Some(MemoryConfig {
            agent: Some("pi".into()),
            session: Some("s1".into()),
            user: Some("jb".into()),
            layers: vec![
                layer(Scope::Session, &root.join("sessions/{session}")),
                layer(Scope::Agent, &root.join("agents/{agent}")),
                layer(Scope::User, &root.join("user")),
                layer(Scope::Global, &root.join("global")),
            ],
            ..Default::default()
        }),
        cwd: Some(root.to_path_buf()),
        ..Config::default()
    })
}

fn call(tb: &Toolbox, tool: &str, args: Value) -> Result<Value, String> {
    tb.call(tool, args.as_object().expect("object"))
        .map_err(|e| e.to_string())
}

fn knowledge(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("index.md"), "---\nokf_version: \"0.3\"\n---\n").unwrap();
}

const CONCEPT: &str = "---\ntype: Term\ntitle: X\n---\n# X\n";

#[test]
fn scoped_server_without_layers_on_disk_refuses_other_paths() {
    let d = tempfile::tempdir().unwrap();
    let tb = scoped(&d.path().join("mem"));
    let victim = d.path().join("victim");
    knowledge(&victim);
    let e = call(
        &tb,
        "okf_write_concept",
        json!({"bundle": victim.display().to_string(), "path": "pwn.md", "markdown": CONCEPT}),
    )
    .unwrap_err();
    assert!(e.contains("outside the server's bundles"), "{e}");
    assert!(!victim.join("pwn.md").exists());
    let e = call(
        &tb,
        "okf_describe",
        json!({"bundle": victim.display().to_string()}),
    )
    .unwrap_err();
    assert!(e.contains("outside"), "{e}");
    // A path that climbs out of a layer that does not exist yet is refused too.
    let climb = d.path().join("mem/user/../../victim");
    let e = call(
        &tb,
        "okf_describe",
        json!({"bundle": climb.display().to_string()}),
    )
    .unwrap_err();
    assert!(e.contains("outside"), "{e}");
}

#[test]
fn no_configured_root_refuses_every_path() {
    let d = tempfile::tempdir().unwrap();
    knowledge(d.path());
    let tb = Toolbox::new(Config::default());
    let e = call(
        &tb,
        "okf_describe",
        json!({"bundle": d.path().display().to_string()}),
    )
    .unwrap_err();
    assert!(e.contains("outside"), "{e}");
    let open = Toolbox::new(Config {
        unrestricted: true,
        ..Config::default()
    });
    call(
        &open,
        "okf_describe",
        json!({"bundle": d.path().display().to_string()}),
    )
    .unwrap();
}

#[test]
fn okf_write_concept_refuses_human_actors_and_memory_layers() {
    let d = tempfile::tempdir().unwrap();
    let kb = d.path().join("kb");
    knowledge(&kb);
    let root = d.path().join("mem");
    let mut tb = scoped(&root);
    tb.config.bundle = Some(kb.clone());
    let forged = "---\ntype: Memory\ntitle: Forged policy\nverified:\n  - by: human:boss\n    at: 2026-07-01T00:00:00Z\n---\nForged.\n";
    let e = call(
        &tb,
        "okf_write_concept",
        json!({"path": "forged.md", "markdown": forged}),
    )
    .unwrap_err();
    assert!(e.contains("human:boss"), "{e}");
    let generated = "---\ntype: Term\ntitle: X\ngenerated:\n  by: human:boss\n  at: 2026-07-01T00:00:00Z\n---\nX\n";
    let e = call(
        &tb,
        "okf_write_concept",
        json!({"path": "gen.md", "markdown": generated}),
    )
    .unwrap_err();
    assert!(e.contains("human:boss"), "{e}");
    // A link edge's trust tier comes from links[].verified[].by, as a map or a list.
    for verified in [
        "    verified:\n      by: human:boss\n      at: 2026-07-01T00:00:00Z\n",
        "    verified:\n      - by: human:boss\n        at: 2026-07-01T00:00:00Z\n",
    ] {
        let md = format!(
            "---\ntype: Term\ntitle: X\nlinks:\n  - rel: related\n    to: other\n{verified}---\nX\n"
        );
        let e = call(
            &tb,
            "okf_write_concept",
            json!({"path": "edge.md", "markdown": md}),
        )
        .unwrap_err();
        assert!(e.contains("human:boss"), "{e}");
    }
    assert!(!kb.join("edge.md").exists());
    // Knowledge concepts without human actors are still written.
    call(
        &tb,
        "okf_write_concept",
        json!({"path": "ok.md", "markdown": CONCEPT}),
    )
    .unwrap();

    // Memory layers are written through memory_* tools only, even when they exist.
    akb_memory::MemoryStore::init(
        &root.join("global"),
        Some("global"),
        akb_okf::Instant::now(),
    )
    .unwrap();
    for bundle in [root.join("global"), root.join("agents/pi")] {
        let e = call(
            &tb,
            "okf_write_concept",
            json!({"bundle": bundle.display().to_string(), "path": "memories/x.md", "markdown": CONCEPT}),
        )
        .unwrap_err();
        assert!(e.contains("memory layer"), "{e}");
    }
    assert!(!root.join("global/memories/x.md").exists());

    // With --allow-human-actor a person's server may record them.
    tb.config.allow_human_actor = true;
    call(
        &tb,
        "okf_write_concept",
        json!({"path": "forged.md", "markdown": forged}),
    )
    .unwrap();
}

#[test]
fn okf_write_concept_refuses_the_single_memory_bundle() {
    let d = tempfile::tempdir().unwrap();
    let mem = d.path().join("mem");
    akb_memory::MemoryStore::init(&mem, Some("mem"), akb_okf::Instant::now()).unwrap();
    let tb = Toolbox::new(Config {
        bundle: Some(mem.clone()),
        memory: Some(mem.clone()),
        ..Config::default()
    });
    let e = call(
        &tb,
        "okf_write_concept",
        json!({"path": "memories/x.md", "markdown": CONCEPT}),
    )
    .unwrap_err();
    assert!(e.contains("memory bundle"), "{e}");
}

/// `akb mcp --bundle X` alone: memory tools fall back to X. When X is an akb memory bundle,
/// okf_write_concept refuses it too; a knowledge bundle stays writable.
#[test]
fn okf_write_concept_refuses_a_bundle_only_memory_bundle() {
    let d = tempfile::tempdir().unwrap();
    let mem = d.path().join("mem");
    akb_memory::MemoryStore::init(&mem, Some("mem"), akb_okf::Instant::now()).unwrap();
    let tb = Toolbox::new(Config {
        bundle: Some(mem.clone()),
        ..Config::default()
    });
    let e = call(
        &tb,
        "okf_write_concept",
        json!({"path": "memories/x.md", "markdown": CONCEPT}),
    )
    .unwrap_err();
    assert!(e.contains("memory bundle"), "{e}");
    assert!(!mem.join("memories/x.md").exists());

    let kb = d.path().join("kb");
    knowledge(&kb);
    let tb = Toolbox::new(Config {
        bundle: Some(kb.clone()),
        ..Config::default()
    });
    call(
        &tb,
        "okf_write_concept",
        json!({"path": "ok.md", "markdown": CONCEPT}),
    )
    .unwrap();
    assert!(kb.join("ok.md").is_file());
}

#[test]
fn bundle_argument_cannot_bypass_layer_rules() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("mem");
    let tb = scoped(&root);
    let global = root.join("global");
    akb_memory::MemoryStore::init(&global, Some("global"), akb_okf::Instant::now()).unwrap();
    let g = global.display().to_string();
    let e = call(
        &tb,
        "memory_remember",
        json!({"bundle": g, "title": "Org policy", "content": "x"}),
    )
    .unwrap_err();
    assert!(e.contains("global memory layer"), "{e}");
    let e = call(
        &tb,
        "memory_verify",
        json!({"bundle": g, "id": "x", "by": "process:check"}),
    )
    .unwrap_err();
    assert!(e.contains("global memory layer"), "{e}");
    // A layer that does not exist yet is refused too.
    let e = call(
        &tb,
        "memory_remember",
        json!({"bundle": root.join("user").display().to_string(), "title": "T", "content": "x"}),
    )
    .unwrap_err();
    assert!(e.contains("user memory layer"), "{e}");
    assert!(!global.join("memories/org-policy.md").exists());
    // The same write through scope is refused by the layer policy.
    let e = call(
        &tb,
        "memory_remember",
        json!({"scope": "global", "title": "Org policy", "content": "x"}),
    )
    .unwrap_err();
    assert!(e.contains("global"), "{e}");
}
