// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Stable rule IDs (`okf/<family>/<check>`) with per-spec-version severities.
//!
//! Rule IDs are a public contract: CI and agents suppress or promote findings
//! by ID, and SARIF consumers key on them. IDs inherited from the okfcli
//! reference keep their names. Severities follow the spec generation the
//! bundle targets: under v0.2 the reference severities apply; under v0.3 only
//! conformance failures (§11.1) are errors, and departures from guidance are
//! warnings (§11.2: "the bundle stays conformant").

use serde::Serialize;

use crate::bundle::SpecVersion;

/// Finding severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Severity {
    /// Spec violation.
    #[serde(rename = "ERROR")]
    Error,
    /// Recommended field missing, guidance not followed, style.
    #[serde(rename = "WARN")]
    Warning,
    /// Informational.
    #[serde(rename = "INFO")]
    Info,
}

impl Severity {
    /// Wire name (`ERROR`, `WARN`, `INFO`).
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "ERROR",
            Severity::Warning => "WARN",
            Severity::Info => "INFO",
        }
    }
    /// SARIF level.
    pub fn sarif_level(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "note",
        }
    }
}

/// Metadata for one rule.
#[derive(Debug, Clone, Copy)]
pub struct RuleDef {
    /// Stable ID.
    pub id: &'static str,
    /// Severity under v0.1/v0.2.
    pub v02: Severity,
    /// Severity under v0.3.
    pub v03: Severity,
    /// One-line description.
    pub description: &'static str,
    /// How to fix it.
    pub suggestion: Option<&'static str>,
}

use Severity::{Error as E, Info as I, Warning as W};

macro_rules! rules {
    ($( $konst:ident = $id:literal, $v02:ident, $v03:ident, $desc:literal $(, $sugg:literal)? ;)*) => {
        $( #[doc = $desc] pub const $konst: &str = $id; )*
        /// Every rule, sorted by ID.
        pub static RULES: &[RuleDef] = &[
            $( RuleDef { id: $id, v02: $v02, v03: $v03, description: $desc, suggestion: rules!(@s $($sugg)?) }, )*
        ];
    };
    (@s) => { None };
    (@s $s:literal) => { Some($s) };
}

rules! {
    BODY_EMPTY = "okf/body/empty", W, W, "body is empty, structural markdown is recommended (OKF §4.2)", "Add headings such as # Schema or # Examples.";

    BUNDLE_EMPTY = "okf/bundle/empty", W, W, "the directory holds no concepts and no root index.md, so it is probably not the bundle root (OKF §3)", "Check the path, or create a bundle with akb init.";
    BUNDLE_NOT_A_CONCEPT = "okf/bundle/not-a-concept", E, W, ".md file has no frontmatter, so it is not a concept and consumers skip it (OKF §3.2)", "Add a frontmatter block with a type, or move the file out of the bundle if it is a README.";
    BUNDLE_NOT_UTF8 = "okf/bundle/not-utf8", E, E, "concept documents must be UTF-8 (OKF §4)";
    BUNDLE_SYMLINK_OUTSIDE = "okf/bundle/symlink-outside", W, W, "symbolic link leaves the bundle root and is not followed (OKF §3.2)";

    COMPUTATION_ATTESTER_MISSING = "okf/computation/attester-missing", I, W, "Attested Computation has no attester, so no value can be shown as attested (OKF §10.2)", "Add attester.resource pointing at deterministic check code.";
    COMPUTATION_DUPLICATE = "okf/computation/duplicate", W, W, "computation is provided both inline and via the 'computation' path; the path wins (OKF §10.3)";
    COMPUTATION_MISSING = "okf/computation/missing", W, W, "no computation found: provide a fenced block under a Computation heading or a 'computation' path (OKF §10.3)";
    COMPUTATION_MULTIPLE_FENCES = "okf/computation/multiple-fences", I, W, "the Computation section should hold exactly one fenced code block (OKF §10.3)";
    COMPUTATION_PARAMETER_INCOMPLETE = "okf/computation/parameter-incomplete", W, W, "parameters require 'name' and 'type' (OKF §10.2)";
    COMPUTATION_PARAMETER_REQUIRED_TYPE = "okf/computation/parameter-required-not-boolean", W, W, "parameters[].required must be a boolean (OKF §10.2)";
    COMPUTATION_PATH_MISSING = "okf/computation/path-missing", W, W, "path-valued contract field points at a file that does not exist in the bundle (OKF §6.2)";
    COMPUTATION_RUNTIME_REQUIRED = "okf/computation/runtime-required", E, W, "'runtime' is required for type Attested Computation (OKF §10.2)", "Name the runtime, for example bigquery, postgres, dbt or python.";

    FM_CUSTOM_TAG = "okf/frontmatter/custom-tag", W, W, "frontmatter uses a custom YAML tag (OKF §4: SHOULD NOT)";
    FM_DESCRIPTION_RECOMMENDED = "okf/frontmatter/description-recommended", W, W, "frontmatter 'description' is recommended (OKF §4.1)";
    FM_DUPLICATE_KEY = "okf/frontmatter/duplicate-key", E, E, "frontmatter repeats a key (OKF §4: producers MUST NOT write duplicate keys)", "Remove the repeated key; only one value can be meant.";
    FM_INVALID = "okf/frontmatter/invalid-yaml", E, E, "frontmatter is not a parseable YAML 1.2 mapping (OKF §4, §11.1)";
    FM_SHAPE = "okf/frontmatter/unexpected-shape", W, W, "a key defined by OKF has a value of an unexpected shape and is ignored (OKF §11.2)";
    FM_TAGS_COMMA = "okf/frontmatter/tags-comma-scalar", W, W, "scalar 'tags' value contains commas; it is one tag, never split (OKF §11.2)", "Write tags as a YAML list: tags: [a, b].";
    FM_TAGS_RECOMMENDED = "okf/frontmatter/tags-recommended", W, W, "frontmatter 'tags' is recommended (OKF §4.1)";
    FM_TIMESTAMP_FUTURE = "okf/frontmatter/timestamp-future", W, W, "frontmatter 'timestamp' is more than a year in the future";
    FM_TITLE_RECOMMENDED = "okf/frontmatter/title-recommended", W, W, "frontmatter 'title' is recommended (OKF §4.1)";
    FM_TYPE_REQUIRED = "okf/frontmatter/type-required", E, W, "frontmatter 'type' is required; without it the file is not a concept (OKF §3.2, §4.1)", "Reuse a local concept type from akb describe.";
    FM_UNCLOSED = "okf/frontmatter/unclosed", E, E, "frontmatter block is not closed by a --- line (OKF §4)";

    LEGACY_CITATIONS = "okf/legacy/citations", W, W, "legacy '# Citations' list is superseded by the 'sources' frontmatter family (OKF Appendix B)", "Move citations into sources[] and cite claims with [^id] footnotes.";
    LEGACY_TIMESTAMP = "okf/legacy/timestamp", W, W, "legacy 'timestamp' is superseded by 'generated.at' (OKF Appendix B)", "Replace timestamp with generated: { by, at }.";

    LIFECYCLE_STALE = "okf/lifecycle/stale", W, W, "concept is at or past its stale_after instant (OKF §5.5)", "Review the content before extending its freshness deadline.";
    LIFECYCLE_STALE_AFTER_INVALID = "okf/lifecycle/stale-after-invalid", E, W, "'stale_after' must be an RFC 3339 date-time with an offset or a YYYY-MM-DD date; a malformed value is never fresh (OKF §5, §5.5)", "Use an RFC 3339 instant with a time zone, such as 2027-03-04T17:30:00Z.";
    LIFECYCLE_STATUS_INVALID = "okf/lifecycle/status-invalid", E, W, "'status' should be draft, stable, or deprecated; other values are not current (OKF §5.4)", "Choose draft, stable or deprecated.";
    LIFECYCLE_SUPERSEDED_BROKEN = "okf/lifecycle/superseded-by-broken", W, W, "'superseded_by' does not resolve to a concept in the bundle (OKF §5.4)";
    LIFECYCLE_SUPERSEDED_NOT_DEPRECATED = "okf/lifecycle/superseded-by-not-deprecated", W, W, "'superseded_by' has a meaning only with status: deprecated (OKF §5.4)", "Set status: deprecated or remove superseded_by.";

    LINKS_BROKEN = "okf/links/broken", W, W, "cross-link does not resolve to anything in the bundle; consumers must tolerate this (OKF §6.1, §11)", "Check the target relative to this concept or use a bundle-root path beginning with /.";
    LINKS_CASE = "okf/links/case-mismatch", W, W, "link target differs from an existing path only by case; paths are case-sensitive (OKF §6)";
    LINKS_OUTSIDE = "okf/links/outside-bundle", W, W, "link or path resolves outside the bundle root and is treated as external (OKF §6)";
    LINKS_WIKILINK = "okf/links/wikilink", W, W, "[[wikilinks]] are not links in OKF (OKF §6.1)", "Write a Markdown link: [text](path.md).";

    RESERVED_INDEX_FRONTMATTER = "okf/reserved/index-frontmatter", E, E, "index.md below the bundle root must not contain frontmatter (OKF §8)";
    RESERVED_INDEX_FRONTMATTER_KEY = "okf/reserved/index-frontmatter-key", W, W, "root index.md frontmatter key is not bundle metadata (OKF §8.1, §12)";
    RESERVED_INVALID = "okf/reserved/invalid-frontmatter", E, E, "reserved file has frontmatter that does not parse as a YAML mapping (OKF §8, §11.1)";
    RESERVED_LICENSE_MISSING = "okf/reserved/license-path-missing", W, W, "bundle 'license' looks like a path but the file does not exist (OKF §8.1)";
    RESERVED_LOG_DATE_HEADING = "okf/reserved/log-date-heading", E, E, "log.md date headings must use ISO 8601 YYYY-MM-DD form (OKF §9)";
    RESERVED_LOG_FRONTMATTER = "okf/reserved/log-frontmatter", W, E, "log.md has no frontmatter (OKF v0.3 §9)";
    RESERVED_LOG_ORDER = "okf/reserved/log-order", W, W, "log.md date groups should be newest first (OKF §9)";
    RESERVED_OKF_VERSION_MISSING = "okf/reserved/okf-version-missing", I, I, "bundle does not declare okf_version in a root index.md (OKF §8.1: SHOULD)", "Add a root index.md with okf_version: \"0.3\".";
    RESERVED_OKF_VERSION_UNKNOWN = "okf/reserved/okf-version-unknown", W, W, "declared okf_version is not recognized by this tool; consumption is best-effort (OKF §12)";
    RESERVED_OKF_VERSION_UNQUOTED = "okf/reserved/okf-version-unquoted", W, W, "okf_version should be a quoted string (OKF §4, §8.1)", "Write okf_version: \"0.3\".";

    SOURCES_FOOTNOTE_DUPLICATE = "okf/sources/footnote-duplicate", W, W, "body footnote is defined more than once (OKF §5.1)";
    SOURCES_FOOTNOTE_UNDEFINED = "okf/sources/footnote-undefined", W, W, "body footnote is referenced but never defined (OKF §5.1)", "Add a matching footnote definition or remove the dangling reference.";
    SOURCES_FOOTNOTE_UNMATCHED = "okf/sources/footnote-unmatched", W, W, "body footnote label has no matching 'sources[].id' (OKF §5.1)", "Match the footnote label to a stable sources[].id and use the same label in its definition.";
    SOURCES_FOOTNOTE_UNREFERENCED = "okf/sources/footnote-unreferenced", W, W, "body footnote is defined but never referenced (OKF §5.1)";
    SOURCES_ID_DUPLICATE = "okf/sources/id-duplicate", W, W, "'sources[].id' is declared more than once (OKF §5.1)";
    SOURCES_LAST_MODIFIED_INVALID = "okf/sources/last-modified-invalid", W, W, "'sources[].last_modified' is not an OKF timestamp (OKF §5)";
    SOURCES_MALFORMED = "okf/sources/entry-malformed", W, W, "a sources entry is not a mapping and is ignored (OKF §11.2)";
    SOURCES_RESOURCE_REQUIRED = "okf/sources/resource-required", E, W, "source entries require 'resource'; entries without it are ignored (OKF §5.1, §11.2)", "Name the cited resource with a URL, path or scope descriptor.";
    SOURCES_USAGE_WINDOW_INVALID = "okf/sources/usage-window-invalid", W, W, "'usage_window.from'/'to' is not an OKF timestamp (OKF §5)";
    SOURCES_USAGE_WINDOW_MISSING = "okf/sources/usage-window-missing", W, W, "'usage_count' has no framing 'usage_window' (OKF §5.1)";

    TRUST_ACTOR_CONVENTION = "okf/trust/actor-convention", W, W, "identity does not follow the actor convention: <producer>/<version> or <scheme>:<id> (OKF §7)";
    TRUST_GENERATED_AT_INVALID = "okf/trust/generated-at-invalid", W, W, "'generated.at' is not an OKF timestamp (OKF §5.2)";
    TRUST_GENERATED_AT_MISSING = "okf/trust/generated-at-missing", I, W, "'generated' has no 'at', so no verification can be shown to be current (OKF §5.3, AI-XF §7.1)";
    TRUST_GENERATED_BY_REQUIRED = "okf/trust/generated-by-required", E, W, "'generated' requires 'by' (OKF §5.2)";
    TRUST_VERIFIED_AT_INVALID = "okf/trust/verified-at-invalid", W, W, "'verified[].at' is not an OKF timestamp; the event is ignored (OKF §5.2)";
    TRUST_VERIFIED_BEFORE_CHANGE = "okf/trust/verified-before-change", I, I, "a verification predates generated.at and does not count toward the trust tier (OKF §5.3)";
    TRUST_VERIFIED_INCOMPLETE = "okf/trust/verified-incomplete", W, W, "verified events require both 'by' and 'at'; incomplete events are ignored (OKF §5.2)", "Record a confirmed reviewer and timestamp only when there is evidence of review.";
}

/// Look up a rule.
pub fn rule(id: &str) -> Option<&'static RuleDef> {
    RULES.iter().find(|r| r.id == id)
}

/// `true` when this binary knows the rule (or a registered extension prefix rule).
pub fn known(id: &str) -> bool {
    rule(id).is_some() || extension_rule(id).is_some()
}

/// Severity of a rule under a spec generation.
pub fn severity(id: &str, v: SpecVersion) -> Severity {
    match rule(id).or_else(|| extension_rule(id)) {
        Some(r) => match v {
            SpecVersion::V02 => r.v02,
            SpecVersion::V03 => r.v03,
        },
        None => Severity::Warning,
    }
}

/// Every rule ID, sorted.
pub fn ids() -> Vec<&'static str> {
    let mut v: Vec<_> = RULES
        .iter()
        .map(|r| r.id)
        .chain(
            EXTENSION_RULES
                .lock()
                .map(|g| g.iter().map(|r| r.id).collect::<Vec<_>>())
                .unwrap_or_default(),
        )
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Machine-readable rule description.
#[derive(Debug, Clone, Serialize)]
pub struct RuleInfo {
    /// ID.
    pub id: &'static str,
    /// Severity under the requested spec version.
    pub severity: &'static str,
    /// Severity under v0.2.
    pub severity_v02: &'static str,
    /// Severity under v0.3.
    pub severity_v03: &'static str,
    /// Description.
    pub description: &'static str,
    /// Fix hint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<&'static str>,
}

/// Catalog of rules for `akb schema rules`.
pub fn catalog(v: SpecVersion) -> Vec<RuleInfo> {
    ids()
        .into_iter()
        .filter_map(|id| rule(id).or_else(|| extension_rule(id)))
        .map(|r| RuleInfo {
            id: r.id,
            severity: match v {
                SpecVersion::V02 => r.v02.as_str(),
                SpecVersion::V03 => r.v03.as_str(),
            },
            severity_v02: r.v02.as_str(),
            severity_v03: r.v03.as_str(),
            description: r.description,
            suggestion: r.suggestion,
        })
        .collect()
}

static EXTENSION_RULES: std::sync::Mutex<Vec<&'static RuleDef>> = std::sync::Mutex::new(Vec::new());

/// Register rules defined by an extension crate (e.g. AI-XF `aixf/...` rules), so they
/// appear in the catalog and can be promoted. Idempotent per ID.
pub fn register_extension_rules(defs: &'static [RuleDef]) {
    if let Ok(mut g) = EXTENSION_RULES.lock() {
        for d in defs {
            if rule(d.id).is_none() && !g.iter().any(|r| r.id == d.id) {
                g.push(d);
            }
        }
    }
}

fn extension_rule(id: &str) -> Option<&'static RuleDef> {
    EXTENSION_RULES
        .lock()
        .ok()
        .and_then(|g| g.iter().copied().find(|r| r.id == id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_well_formed_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for r in RULES {
            assert!(
                r.id.starts_with("okf/") && r.id.matches('/').count() == 2,
                "{}",
                r.id
            );
            assert!(seen.insert(r.id), "duplicate {}", r.id);
        }
        // Reference rule IDs from okfcli must keep existing.
        for id in [
            "okf/frontmatter/type-required",
            "okf/frontmatter/title-recommended",
            "okf/frontmatter/description-recommended",
            "okf/frontmatter/tags-recommended",
            "okf/frontmatter/timestamp-future",
            "okf/body/empty",
            "okf/links/broken",
            "okf/lifecycle/status-invalid",
            "okf/lifecycle/stale-after-invalid",
            "okf/lifecycle/stale",
            "okf/trust/generated-by-required",
            "okf/trust/generated-at-invalid",
            "okf/trust/verified-incomplete",
            "okf/trust/verified-at-invalid",
            "okf/trust/actor-convention",
            "okf/legacy/timestamp",
            "okf/legacy/citations",
            "okf/sources/resource-required",
            "okf/sources/usage-window-missing",
            "okf/sources/footnote-unmatched",
            "okf/sources/footnote-undefined",
            "okf/sources/footnote-unreferenced",
            "okf/sources/footnote-duplicate",
            "okf/sources/id-duplicate",
            "okf/computation/runtime-required",
            "okf/computation/duplicate",
            "okf/computation/missing",
            "okf/computation/parameter-incomplete",
            "okf/computation/path-missing",
            "okf/reserved/index-frontmatter",
            "okf/reserved/index-frontmatter-key",
            "okf/reserved/okf-version-unknown",
            "okf/reserved/log-date-heading",
        ] {
            assert!(rule(id).is_some(), "missing reference rule {id}");
        }
    }
}
