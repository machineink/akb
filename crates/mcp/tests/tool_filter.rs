// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `Config::tools` and `Config::deny_tools`.

use akb_mcp::tools::{Config, Toolbox};
use serde_json::Map;

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn toolbox(tools: Option<&[&str]>, deny: &[&str], read_only: bool) -> Toolbox {
    Toolbox::new(Config {
        tools: tools.map(strings),
        deny_tools: strings(deny),
        read_only,
        ..Config::default()
    })
}

fn names(tb: &Toolbox) -> Vec<&str> {
    tb.list().iter().map(|t| t.name).collect()
}

fn refused(tb: &Toolbox, tool: &str) -> bool {
    let e = tb.call(tool, &Map::new()).unwrap_err().to_string();
    e.contains("not enabled on this server")
}

#[test]
fn everything_is_offered_by_default() {
    let tb = toolbox(None, &[], false);
    assert!(names(&tb).contains(&"sparql_query"));
    assert!(names(&tb).contains(&"memory_remember"));
    assert!(!refused(&tb, "sparql_query"));
}

#[test]
fn allow_list_hides_and_refuses_the_rest() {
    let tb = toolbox(Some(&["okf_get", "memory_*"]), &[], false);
    let n = names(&tb);
    assert!(n.contains(&"okf_get") && n.contains(&"memory_recall"));
    assert!(
        n.iter()
            .all(|t| *t == "okf_get" || t.starts_with("memory_"))
    );
    assert!(refused(&tb, "sparql_query"));
    assert!(!refused(&tb, "okf_get"));
    // An empty list offers nothing.
    assert!(names(&toolbox(Some(&[]), &[], false)).is_empty());
}

#[test]
fn deny_wins_and_read_only_still_applies() {
    let tb = toolbox(Some(&["memory_*"]), &["memory_forget"], false);
    assert!(!names(&tb).contains(&"memory_forget"));
    assert!(refused(&tb, "memory_forget"));

    let tb = toolbox(Some(&["memory_*"]), &[], true);
    assert!(tb.list().iter().all(|t| t.read_only));
    let e = tb.call("memory_remember", &Map::new()).unwrap_err();
    assert!(e.to_string().contains("read-only"), "{e}");
}

#[test]
fn entries_that_match_nothing_are_reported() {
    let tb = toolbox(Some(&["okf_get", "nope_*"]), &["sparql_qurey", ""], false);
    assert_eq!(tb.unknown_tools(), ["nope_*", "sparql_qurey", ""]);
    assert!(
        toolbox(Some(&["okf_*"]), &["*"], false)
            .unknown_tools()
            .is_empty()
    );
}

#[test]
fn the_memory_daemon_is_needed_only_with_memory_tools() {
    assert!(toolbox(None, &[], false).uses_memory_daemon());
    assert!(
        toolbox(None, &[], true).uses_memory_daemon(),
        "read-only recall still uses it"
    );
    assert!(!toolbox(None, &["memory_*"], true).uses_memory_daemon());
    assert!(!toolbox(Some(&["okf_*"]), &[], false).uses_memory_daemon());
}
