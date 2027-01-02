// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! SARIF 2.1.0 output for CI code scanning.

use serde_json::{Value, json};

use crate::rules;
use crate::validate::Finding;

/// SARIF schema URI.
pub const SCHEMA_URI: &str = "https://json.schemastore.org/sarif-2.1.0.json";

/// Render findings as a SARIF 2.1.0 log. Rules appear once, in order of first use.
pub fn to_sarif(
    findings: &[Finding],
    tool_name: &str,
    tool_version: &str,
    information_uri: &str,
) -> Value {
    let mut seen = std::collections::HashSet::new();
    let mut rule_defs = vec![];
    let mut results = vec![];
    for f in findings {
        if seen.insert(f.rule.clone()) {
            let desc = rules::rule(&f.rule).map_or(f.rule.as_str(), |r| r.description);
            let mut r = json!({"id": f.rule, "shortDescription": {"text": desc}});
            if let Some(s) = rules::rule(&f.rule).and_then(|r| r.suggestion) {
                r["help"] = json!({"text": s});
            }
            rule_defs.push(r);
        }
        let mut phys = json!({"artifactLocation": {"uri": f.path}});
        if let Some(l) = f.line {
            phys["region"] = json!({"startLine": l});
        }
        results.push(json!({
            "ruleId": f.rule,
            "level": f.severity.sarif_level(),
            "message": {"text": f.message},
            "locations": [{"physicalLocation": phys}]
        }));
    }
    json!({
        "$schema": SCHEMA_URI,
        "version": "2.1.0",
        "runs": [{
            "tool": {"driver": {"name": tool_name, "version": tool_version, "informationUri": information_uri, "rules": rule_defs}},
            "results": results
        }]
    })
}
