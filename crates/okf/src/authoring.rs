// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Authoring helpers: concept templates, the authoring schema, and bundle descriptions.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value, json};

use crate::bundle::Bundle;
use crate::model::{STATUSES, TYPE_ATTESTED_COMPUTATION};

/// Error from [`template`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("type name must be a non-empty single line")]
pub struct TemplateError;

/// A draft Markdown concept for `type_name` with placeholders to replace with verified facts.
/// Special layouts for `Table`, `Playbook`, `Meeting Note`, `Metric` and `Attested Computation`.
pub fn template(type_name: &str) -> Result<String, TemplateError> {
    let t = type_name.trim();
    if t.is_empty() || t.contains(['\r', '\n']) {
        return Err(TemplateError);
    }
    let mut extra = String::new();
    let body = match t {
        "Table" => {
            "# Schema\n\n| Column | Type | Description |\n|---|---|---|\n| example | STRING | Replace me |\n\n# Examples"
        }
        "Playbook" => {
            "# Trigger\n\nDescribe the trigger.\n\n# Steps\n\n1. Replace with the first step."
        }
        "Meeting Note" => "# Context\n\n# Decisions\n\n# Next steps",
        "Metric" => "# Definition\n\nDefine the metric and link the computation that produces it.",
        TYPE_ATTESTED_COMPUTATION => {
            extra.push_str("runtime: REPLACE_WITH_APPROVED_RUNTIME\nparameters: []\nattester:\n  resource: /references/attesters/REPLACE_ME\n");
            "# Computation\n\n```\nInsert the approved computation here before use.\n```"
        }
        _ => "# Context\n\nDescribe the concept.\n\n# Details",
    };
    let q = serde_json::to_string(t).map_err(|_| TemplateError)?;
    Ok(format!(
        "---\ntype: {q}\ntitle: Replace with a title\ndescription: Summarize in one sentence.\ntags: [topic]\nstatus: draft\n{extra}---\n\n{body}\n"
    ))
}

/// Field conventions for authoring OKF v0.3 concepts (`akb schema concept`).
pub fn concept_schema() -> Value {
    let event = json!({"by": "actor: <producer>/<version>, human:<id>, team:<id>, process:<id>", "at": "RFC 3339 date-time with an offset, e.g. 2026-06-25T09:00:00Z"});
    json!({
        "okf_version": crate::bundle::LATEST_VERSION,
        "spec": "https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md",
        "required": ["type"],
        "recommended": ["title", "description", "resource", "tags"],
        "reserved_files": ["index.md", "log.md"],
        "concept_rule": "A non-reserved .md file is a concept only when its frontmatter has a non-empty type (§3.2).",
        "extensions": "Keep unknown keys when editing. Name your own keys x-<producer>-<name>.",
        "timestamps": {"forms": ["date-time with offset (2026-06-30T14:00:00Z)", "date only (2026-06-30, start of day UTC)"], "invalid": "a date-time without an offset"},
        "fields": {
            "type": {"type": "string", "description": "Nonempty, open vocabulary. Reuse types from akb describe."},
            "title": "string",
            "description": "one sentence",
            "tags": "list of strings; a scalar is one tag and is never split at commas",
            "resource": "canonical URI for a concrete asset; omit for abstract ideas",
            "status": {"enum": STATUSES, "default": "stable", "note": "other values are kept but are not current"},
            "superseded_by": "path to the replacing concept; only with status: deprecated",
            "stale_after": {"format": "OKF timestamp", "example": "2027-03-04T17:30:00Z", "note": "omit when no review date is known; malformed values are never fresh"},
            "sources": {"type": "array", "required": ["resource"], "optional": ["id", "title", "author", "usage_count", "last_modified", "usage_window"]},
            "usage_window": {"from": "OKF timestamp", "to": "OKF timestamp"},
            "generated": {"fields": event, "required": ["by"], "note": "generated.at is the last meaningful change; trivial edits do not move it"},
            "verified": {"event": event, "shape": "one event or a list", "guidance": "Record only confirmed reviews. Only events at or after generated.at count; a human: verifier establishes human-reviewed trust."}
        },
        "attested_computation": {
            "type": TYPE_ATTESTED_COMPUTATION,
            "required": ["runtime"],
            "optional": ["parameters", "computation", "executor", "attester"],
            "parameters": {"required": ["name", "type"], "optional": {"required": "boolean, default false"}, "common_types": ["string", "integer", "number", "boolean", "date", "timestamp"]},
            "computation_locator": "the computation path if set, else the first fenced code block under a Computation heading",
            "guidance": "Supply only declared parameter values. Never author or edit the computation."
        },
        "links": "Use [title](path.md) relative to the current file, or /path.md from the bundle root. [[wikilinks]] are not links.",
        "bundle_metadata": {"file": "index.md (bundle root)", "keys": ["okf_version", "title", "description", "license"]},
        "citation": {
            "join": "Match each claim footnote label to sources[].id",
            "example": "---\ntype: Reference\nsources: [{id: policy, resource: https://example.org/policy}]\n---\nClaim.[^policy]\n\n[^policy]: Policy",
            "check": "akb validate <bundle> --strict-citations"
        }
    })
}

/// Counts by type, tag, status and trust tier (`akb describe`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct Description {
    /// Number of concepts.
    pub concepts: usize,
    /// Concepts per type.
    pub types: BTreeMap<String, usize>,
    /// Concepts per tag.
    pub tags: BTreeMap<String, usize>,
    /// Concepts per effective status.
    pub status: BTreeMap<String, usize>,
    /// Concepts per trust tier.
    pub trust: BTreeMap<String, usize>,
    /// Non-concept markdown files.
    pub non_concepts: usize,
    /// Assets.
    pub assets: usize,
    /// Declared okf_version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub okf_version: Option<String>,
    /// Bundle title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Bundle description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Describe a bundle.
pub fn describe(b: &Bundle) -> Description {
    let mut d = Description {
        concepts: b.concepts.len(),
        non_concepts: b.non_concepts.len(),
        assets: b.assets.len(),
        okf_version: b.metadata.okf_version.clone(),
        title: b.metadata.title.clone(),
        description: b.metadata.description.clone(),
        ..Default::default()
    };
    for c in &b.concepts {
        let fm = &c.frontmatter;
        *d.types.entry(c.type_name()).or_default() += 1;
        *d.status.entry(fm.effective_status()).or_default() += 1;
        *d.trust
            .entry(fm.trust_tier().as_str().to_string())
            .or_default() += 1;
        let mut tags = fm.tags();
        tags.sort();
        tags.dedup();
        for t in tags {
            *d.tags.entry(t).or_default() += 1;
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_parse_as_concepts() {
        for t in [
            "Reference",
            "Table",
            "Playbook",
            "Meeting Note",
            "Metric",
            "Attested Computation",
            "Odd \"quoted\" type",
        ] {
            let md = template(t).unwrap();
            let c = crate::bundle::parse_concept("x.md", &md).unwrap();
            assert_eq!(c.type_name(), t);
        }
        assert!(template("a\nb").is_err());
        assert!(template(" ").is_err());
    }
}
