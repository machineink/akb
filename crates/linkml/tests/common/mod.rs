// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Shared helpers for the integration tests.
#![allow(dead_code)]

use std::path::PathBuf;

use serde_json::{Map, Value};

/// The revenue computation frontmatter of OKF v0.3 §10.2.
pub const REVENUE_FRONTMATTER: &str = r#"type: Attested Computation
title: Revenue for fiscal year
description: Recognized revenue for a fiscal year, per Finance's definition.
tags: [finance, revenue]
status: stable
runtime: bigquery
parameters:
  - { name: year, type: integer, required: true }
executor:
  resource: /references/skills/run-on-bq.md
  receipt: [job_id, executed_sql, result]
attester:
  resource: /references/attesters/sql-equality.py
generated: { by: reference_agent/gemini-2.5-pro, at: "2026-06-20T14:00:00Z" }
verified: { by: "human:ahormati", at: "2026-06-25T09:00:00Z" }
stale_after: "2026-12-31T00:00:00Z"
sources:
  - id: rev-policy
    resource: https://wiki.acme/finance/revenue-recognition
    title: Revenue recognition policy
    author: "team:finance-fpa"
    last_modified: "2026-04-02T00:00:00Z"
  - id: exec-rev-dash
    resource: https://bi.acme.example/dashboards/exec-revenue
    title: Executive revenue dashboard
    author: "team:finance-fpa"
    usage_count: 5000
    last_modified: "2026-06-18T00:00:00Z"
usage_window: { from: "2026-06-01T00:00:00Z", to: "2026-06-30T00:00:00Z" }
"#;

/// Parse YAML text into a mapping.
pub fn yaml_map(src: &str) -> Map<String, Value> {
    match akb_okf::yaml::parse_value(src).expect("valid YAML") {
        Value::Object(m) => m,
        other => panic!("expected a mapping, got {other}"),
    }
}

/// The frontmatter text of a Markdown document: the lines after the opening
/// `---` line up to the closing `---` line, including the final line break.
pub fn frontmatter_text(doc: &str) -> String {
    let mut lines = doc.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    assert_eq!(
        first.trim_end_matches(['\r', '\n']),
        "---",
        "document must start with ---"
    );
    let mut out = String::new();
    for line in lines {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return out;
        }
        out.push_str(line);
    }
    panic!("unterminated frontmatter");
}

/// Path to a file under the workspace `testdata/` directory.
pub fn testdata(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join(rel)
}

/// Remove `"…"` string literals (with escapes) from Turtle text.
pub fn strip_turtle_strings(ttl: &str) -> String {
    let mut out = String::new();
    let mut in_str = false;
    let mut escaped = false;
    for c in ttl.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
                out.push('"');
            }
        } else {
            if c == '"' {
                in_str = true;
            }
            out.push(c);
        }
    }
    assert!(!in_str, "unterminated string literal");
    out
}

/// Assert that Turtle text is plausible: balanced brackets and parentheses
/// outside strings and IRIs, and every top-level statement ends with `.`.
pub fn assert_plausible_turtle(ttl: &str) {
    let stripped = strip_turtle_strings(ttl);
    let mut depth_sq = 0i64;
    let mut depth_par = 0i64;
    let mut in_iri = false;
    for c in stripped.chars() {
        match c {
            '<' if !in_iri => in_iri = true,
            '>' if in_iri => in_iri = false,
            '[' if !in_iri => depth_sq += 1,
            ']' if !in_iri => depth_sq -= 1,
            '(' if !in_iri => depth_par += 1,
            ')' if !in_iri => depth_par -= 1,
            _ => {}
        }
        assert!(depth_sq >= 0 && depth_par >= 0, "unbalanced brackets");
    }
    assert_eq!(depth_sq, 0, "unbalanced []");
    assert_eq!(depth_par, 0, "unbalanced ()");
    for statement in stripped
        .split("\n\n")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        for line in statement.lines().filter(|l| l.starts_with("@prefix")) {
            assert!(
                line.trim_end().ends_with('.'),
                "prefix line must end with '.': {line}"
            );
        }
        if !statement.starts_with("@prefix") {
            assert!(
                statement.ends_with('.'),
                "statement must end with '.':\n{statement}"
            );
        }
    }
}
