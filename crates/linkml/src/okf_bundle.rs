// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Validating whole OKF bundles against a LinkML schema.

use akb_okf::bundle::{Bundle, SpecVersion};
use akb_okf::rules::{self, RuleDef, Severity as Sev};
use akb_okf::validate::Report;

use crate::validate::{Severity, validate_instance, validate_okf_frontmatter};
use crate::{
    DefaultImportResolver, LinkmlError, SchemaDefinition, SchemaView, aixf_view, okf_view,
};

/// LinkML error finding.
pub const RULE_ERROR: &str = "okf/linkml/error";
/// LinkML warning finding.
pub const RULE_WARNING: &str = "okf/linkml/warning";
/// LinkML info finding.
pub const RULE_INFO: &str = "okf/linkml/info";

static RULES: &[RuleDef] = &[
    RuleDef {
        id: RULE_ERROR,
        v02: Sev::Error,
        v03: Sev::Error,
        description: "frontmatter violates the LinkML schema (required slot, range, enum, pattern)",
        suggestion: Some("See akb linkml schema --format markdown for the slot definitions."),
    },
    RuleDef {
        id: RULE_WARNING,
        v02: Sev::Warning,
        v03: Sev::Warning,
        description: "frontmatter departs from LinkML schema guidance (recommended slot, open vocabulary, deprecated slot)",
        suggestion: None,
    },
    RuleDef {
        id: RULE_INFO,
        v02: Sev::Info,
        v03: Sev::Info,
        description: "informational LinkML finding",
        suggestion: None,
    },
];

/// Register the `okf/linkml/*` rules with the OKF rule catalog.
pub fn register_rules() {
    rules::register_extension_rules(RULES);
}

/// Load a schema view from `okf`, `aixf`, or LinkML YAML text.
pub fn view_for(name_or_yaml: &str) -> Result<SchemaView, LinkmlError> {
    match name_or_yaml.trim() {
        "okf" => okf_view(),
        "aixf" | "ai-xf" => aixf_view(),
        text => SchemaView::new(
            SchemaDefinition::from_yaml_str(text)?,
            &DefaultImportResolver,
        ),
    }
}

/// Validate every concept's frontmatter, and the root index.md metadata (class `BundleMetadata`
/// when the schema defines it). Returns findings in an OKF [`Report`].
pub fn validate_bundle(view: &SchemaView, b: &Bundle, v: SpecVersion) -> Report {
    register_rules();
    let mut r = Report {
        spec_version: Some(v),
        ..Default::default()
    };
    let mut add = |id: &str, path: &str, issue: &crate::Issue| {
        let rule = match issue.severity {
            Severity::Error => RULE_ERROR,
            Severity::Warning => RULE_WARNING,
            Severity::Info => RULE_INFO,
        };
        let at = if issue.path.is_empty() {
            String::new()
        } else {
            format!(" at {}", issue.path)
        };
        r.add(
            v,
            id,
            path,
            rule,
            format!("{} ({}{at})", issue.message, issue.class),
            None,
        );
    };
    for c in &b.concepts {
        let (_class, issues) = validate_okf_frontmatter(view, &c.frontmatter.raw);
        for i in &issues {
            add(&c.id, &c.path, i);
        }
    }
    if view.class("BundleMetadata").is_some()
        && let Some(fm) = b
            .reserved_file("index.md")
            .and_then(|r| r.frontmatter.as_ref())
    {
        for i in validate_instance(
            view,
            "BundleMetadata",
            &serde_json::Value::Object(fm.raw.clone()),
        ) {
            add("index", "index.md", &i);
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use akb_okf::bundle::InputFile;

    #[test]
    fn bundle_validation() {
        let b = Bundle::from_files(
            "m",
            [
                InputFile::text("index.md", "---\nokf_version: \"0.3\"\n---\n"),
                InputFile::text(
                    "c.md",
                    "---\ntype: Attested Computation\nstatus: active\n---\n",
                ),
            ],
        );
        let r = validate_bundle(&okf_view().unwrap(), &b, SpecVersion::V03);
        assert!(
            r.findings
                .iter()
                .any(|f| f.rule == RULE_ERROR && f.message.contains("runtime")),
            "{:#?}",
            r.findings
        );
        assert!(r.findings.iter().any(|f| f.rule == RULE_WARNING));
        assert!(rules::known(RULE_ERROR));
    }
}
