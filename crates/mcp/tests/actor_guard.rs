// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `Toolbox::check_actor`: `human:` actors are refused, and the refusal names the CLI command a
//! person runs for that tool.

use akb_mcp::tools::{Config, Toolbox};
use serde_json::{Value, json};

fn refusal(tb: &Toolbox, tool: &str, args: Value) -> String {
    tb.call(tool, args.as_object().unwrap())
        .unwrap_err()
        .to_string()
}

#[test]
fn refusals_name_the_command_for_the_tool() {
    let d = tempfile::tempdir().unwrap();
    let tb = Toolbox::new(Config {
        memory: Some(d.path().join("m")),
        actor: "pi/agent".into(),
        ..Config::default()
    });
    let e = refusal(
        &tb,
        "memory_resolve",
        json!({"a": "x", "b": "y", "outcome": "both-stand", "by": "human:jb"}),
    );
    assert!(
        e.contains("akb memory resolve <bundle> x y --outcome both-stand --by human:jb"),
        "{e}"
    );
    assert!(!e.contains("memory verify"), "{e}");
    let e = refusal(&tb, "memory_verify", json!({"id": "x", "by": "human:jb"}));
    assert!(
        e.contains("akb memory verify <bundle> x --by human:jb"),
        "{e}"
    );
    let e = refusal(
        &tb,
        "memory_remember",
        json!({"title": "t", "content": "c", "actor": "human:jb"}),
    );
    assert!(e.contains("--actor human:jb"), "{e}");
    assert!(!e.contains("memory verify"), "{e}");
}
