// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `Toolbox::call` checks arguments against each tool's input schema: unknown names, wrong types,
//! missing required arguments and blank `if_match` are usage errors, never silently ignored.

use akb_mcp::tools::{Config, Toolbox};
use akb_okf::envelope::Kind;
use serde_json::{Value, json};

fn toolbox(d: &tempfile::TempDir) -> Toolbox {
    Toolbox::new(Config {
        memory: Some(d.path().join("m")),
        actor: "pi/agent".into(),
        ..Config::default()
    })
}

fn usage(tb: &Toolbox, tool: &str, args: Value) -> String {
    let e = tb.call(tool, args.as_object().unwrap()).unwrap_err();
    assert_eq!(e.kind, Kind::Usage, "{e}");
    e.message
}

#[test]
fn unknown_and_mistyped_arguments_are_refused() {
    let d = tempfile::tempdir().unwrap();
    let tb = toolbox(&d);
    tb.call(
        "memory_remember",
        json!({"title": "A claim", "content": "x"})
            .as_object()
            .unwrap(),
    )
    .unwrap();
    let e = usage(&tb, "memory_recall", json!({"query": "x", "bogus": 1}));
    assert!(e.contains("unknown argument \"bogus\""), "{e}");
    assert!(e.contains("query"), "lists the known arguments: {e}");
    let e = usage(&tb, "memory_recall", json!({"query": "x", "limit": "ten"}));
    assert!(
        e.contains("\"limit\" must be an integer, got a string"),
        "{e}"
    );
    let e = usage(&tb, "memory_recall", json!({"query": 5}));
    assert!(
        e.contains("\"query\" must be a string, got an integer"),
        "{e}"
    );
    let e = usage(&tb, "memory_recall", json!({"query": "x", "limit": 0}));
    assert!(e.contains("at least 1"), "{e}");
    let e = usage(
        &tb,
        "memory_remember",
        json!({"title": "T", "content": "c", "scop": "agent"}),
    );
    assert!(e.contains("unknown argument \"scop\""), "{e}");
    let e = usage(
        &tb,
        "memory_remember",
        json!({"title": "T", "content": "c", "confidence": "certain"}),
    );
    assert!(e.contains("must be one of"), "{e}");
    let e = usage(
        &tb,
        "memory_remember",
        json!({"title": "T", "content": "c", "links": [{"rel": "supports"}]}),
    );
    assert!(e.contains("\"links[0].to\" is required"), "{e}");
    let e = usage(&tb, "memory_get", json!({}));
    assert!(e.contains("\"id\" is required"), "{e}");
    let e = usage(&tb, "memory_scopes", json!({"x": 1}));
    assert!(e.contains("expected no arguments"), "{e}");
    // `null` is an absent optional argument.
    let r = tb
        .call(
            "memory_recall",
            json!({"query": "claim", "limit": null})
                .as_object()
                .unwrap(),
        )
        .unwrap();
    assert_eq!(r["count"], 1);
}

#[test]
fn blank_if_match_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let tb = toolbox(&d);
    tb.call(
        "memory_remember",
        json!({"title": "A claim", "content": "x"})
            .as_object()
            .unwrap(),
    )
    .unwrap();
    for blank in ["", "  "] {
        let e = usage(
            &tb,
            "memory_update",
            json!({"id": "a-claim", "append": "y", "if_match": blank}),
        );
        assert!(e.contains("if_match is empty"), "{e}");
    }
}
