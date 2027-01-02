// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `Toolbox::resources` and `Toolbox::read_resource`: the `akb-memory://<namespace>` resources that
//! change notifications name can be listed and read.

use std::path::Path;

use akb_mcp::tools::{Config, Toolbox};
use akb_memory::federation::{LayerConfig, MemoryConfig, Scope};
use serde_json::json;

fn scoped(root: &Path) -> Toolbox {
    let layer = |scope, p: &str| LayerConfig {
        scope,
        path: root.join(p).display().to_string(),
        namespace: None,
        writable: None,
    };
    Toolbox::new(Config {
        actor: "pi/agent".into(),
        scopes: Some(MemoryConfig {
            agent: Some("nt".into()),
            session: Some("s1".into()),
            user: Some("jb".into()),
            layers: vec![
                layer(Scope::Session, "sessions/{session}"),
                layer(Scope::Agent, "agents/{agent}"),
                layer(Scope::User, "user"),
            ],
            ..Default::default()
        }),
        cwd: Some(root.to_path_buf()),
        ..Config::default()
    })
}

#[test]
fn memory_layers_are_listed_and_readable() {
    let d = tempfile::tempdir().unwrap();
    let tb = scoped(d.path());
    assert!(tb.resources().is_empty(), "no layer exists yet");
    tb.call(
        "memory_remember",
        json!({"title": "Agents read the digest", "content": "x", "scope": "agent"})
            .as_object()
            .unwrap(),
    )
    .unwrap();
    let r = tb.resources();
    assert_eq!(r.len(), 1, "{r:?}");
    assert_eq!(r[0]["uri"], "akb-memory://agent-nt");
    assert_eq!(r[0]["mimeType"], "text/markdown");
    let md = tb.read_resource("akb-memory://agent-nt").unwrap();
    assert!(md.contains("Agents read the digest"), "{md}");
    let all = tb.read_resource("akb-memory://").unwrap();
    assert!(all.contains("## agent (`agent-nt`)"), "{all}");
    assert!(
        tb.read_resource("akb-memory://user-jb").is_err(),
        "not created"
    );
    assert!(tb.read_resource("file:///etc/passwd").is_err());

    let mut hidden = scoped(d.path());
    hidden.config.deny_tools = vec!["memory_*".into()];
    assert!(hidden.resources().is_empty());
    assert!(hidden.read_resource("akb-memory://agent-nt").is_err());
}
