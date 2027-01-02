// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! AI-XF findings as a [`akb_okf::validate::Report`], with stable rule IDs
//! `aixf/<family>/<check>`.
//!
//! The report carries AI-XF findings only; callers merge it with the OKF report
//! ([`Report::extend`]). Severities follow the normative keyword: a MUST violation is an
//! error, a SHOULD or a Level requirement that the spec does not make mandatory is a warning,
//! and observations are information. The conformance level is reported separately by
//! [`crate::conformance`].

use akb_okf::rules::{RuleDef, Severity, register_extension_rules};
use akb_okf::validate::{Options, Report};

use crate::conformance::{Scope, analyse, level_of};
use crate::federation::Federation;
use crate::identity::AixfBundle;

use Severity::{Error as E, Info as I, Warning as W};

macro_rules! rules {
    ($( $konst:ident = $id:literal, $sev:ident, $desc:literal $(, $sugg:literal)? ;)*) => {
        $( #[doc = $desc] pub const $konst: &str = $id; )*
        /// Every AI-XF rule.
        pub static RULES: &[RuleDef] = &[
            $( RuleDef { id: $id, v02: $sev, v03: $sev, description: $desc, suggestion: rules!(@s $($sugg)?) }, )*
        ];
    };
    (@s) => { None };
    (@s $s:literal) => { Some($s) };
}

rules! {
    ALIASES_COLLISION = "aixf/aliases/collision", W, "an alias is claimed by several concepts or equals another concept's id; the id, then the first concept, wins (§6.6)";

    CONTRADICTION_NO_STATE = "aixf/contradiction/no-state", I, "a contradicts edge has no state and is read as open (§6.5)", "Write state: open explicitly, or resolve it.";
    CONTRADICTION_OUTCOME_INVALID = "aixf/contradiction/outcome-invalid", W, "resolved.outcome is not superseded, reconciled or both-stand (§6.5)";
    CONTRADICTION_RESOLVED_BY_MACHINE = "aixf/contradiction/resolved-by-machine", I, "a contradiction was resolved only by non-human actors; consumers may read it as open (§6.5)";
    CONTRADICTION_RESOLVED_WITHOUT_BY = "aixf/contradiction/resolved-without-by", E, "a resolved map must be a mapping carrying by (§6.5, §11 Level 2)";
    CONTRADICTION_RESOLVED_WITHOUT_MAP = "aixf/contradiction/resolved-without-map", W, "state: resolved with no resolved map: who ruled, and when? (§6.5)";
    CONTRADICTION_STATE_DISAGREEMENT = "aixf/contradiction/state-disagreement", W, "both sides declare the contradiction with different states, so it is open (§6.5)";
    CONTRADICTION_STATE_IGNORED = "aixf/contradiction/state-ignored", I, "state is meaningful on contradicts only and is ignored on this rel (§6.1, §11.1)";
    CONTRADICTION_STATE_INVALID = "aixf/contradiction/state-invalid", E, "a link state must be open or resolved (§6.1, §11 Level 2)";

    ID_CONTAINS_SLASH = "aixf/id/contains-slash", E, "id values must not contain '/', which is reserved for qualified references (§5.2)";
    ID_DUPLICATE = "aixf/id/duplicate", E, "id values must be unique within a bundle (§5.2)";
    ID_MISSING = "aixf/id/missing", W, "concept has no id; its identity falls back to its path, which breaks on rename (§5.2, §11 Level 1)", "Add a stable lowercase kebab-case id.";
    ID_PATTERN = "aixf/id/pattern", I, "id is not lowercase with words separated by '-' (§5.2)";

    LEGACY_ACTOR_PREFIX = "aixf/legacy/actor-prefix", W, "agent:/pipeline: actors are AI-XF v0.2 spellings; use `<producer>/<version>` or `process:<id>` (§7.3)";
    LEGACY_SOURCE_URI = "aixf/legacy/source-uri", W, "sources[].uri is an AI-XF v0.2 spelling; OKF consumers ignore an entry without resource (§7.3)", "Rename uri to resource.";
    LEGACY_STATUS_ACTIVE = "aixf/legacy/status-active", W, "status: active is an AI-XF v0.2 spelling; OKF consumers read it as not current (§7.3)", "Write status: stable.";

    LIFECYCLE_REPLACED_NOT_DEPRECATED = "aixf/lifecycle/replaced-not-deprecated", I, "another concept replaces this one (or it names a successor) but it is not status: deprecated (§6.6)";
    LIFECYCLE_RETIRED_NOT_LOGGED = "aixf/lifecycle/retired-not-logged", I, "a tombstone has no Deprecation or Merge entry in log.md (§6.6)";
    LIFECYCLE_SUCCESSOR_AMBIGUOUS = "aixf/lifecycle/successor-ambiguous", W, "successor edges name different concepts and there is no superseded_by (§6.6)";
    LIFECYCLE_SUCCESSOR_CYCLE = "aixf/lifecycle/successor-cycle", W, "the successor chain loops (§6.6)";
    LIFECYCLE_SUCCESSOR_DISAGREEMENT = "aixf/lifecycle/successor-disagreement", W, "superseded_by and the superseded-by/merged-into edge name different concepts; superseded_by wins (§6.6)";
    LIFECYCLE_SUCCESSOR_FIELD_MISSING = "aixf/lifecycle/successor-field-missing", W, "deprecated with a successor edge but no superseded_by; OKF-only consumers cannot find the replacement (§6.6)", "Add superseded_by with the successor's path.";

    LINKS_ALIAS_TARGET = "aixf/links/alias-target", W, "a link resolves only through an alias; link to the id (§6.6, §9.2)";
    LINKS_CROSS_BUNDLE_UNQUALIFIED = "aixf/links/cross-bundle-unqualified", W, "an unqualified reference resolves in another bundle; qualify it (§9.2, §11 Level 3)";
    LINKS_ENTRY_INVALID = "aixf/links/entry-invalid", E, "a links entry must be a mapping with rel and to (§6.1, §11 Level 2)";
    LINKS_IMPORTED_NOT_QUALIFIED = "aixf/links/imported-not-qualified", W, "an imported edge names a concept in another bundle and should be a qualified reference (§9.6)";
    LINKS_LEGACY_SCHEME = "aixf/links/legacy-scheme", W, "ai-x:// and aix:// are earlier spellings of ai-xf:// (§13)";
    LINKS_NOT_A_LIST = "aixf/links/not-a-list", W, "links should be a list; a single mapping is read as a list of one (OKF §11.2)";
    LINKS_NOT_MIRRORED = "aixf/links/not-mirrored", W, "a same-bundle typed link has no body markdown link to the same target (§6.4 MUST; §11 Level 2)", "Add a markdown link to the target in the body.";
    LINKS_QUALIFIED_MALFORMED = "aixf/links/qualified-malformed", W, "a to value contains '/' but is neither a path nor a well-formed namespace/id (§9.2, §11 Level 3)";
    LINKS_SELF_QUALIFIED = "aixf/links/self-qualified", E, "a reference qualified with the bundle's own namespace; producers must not qualify same-bundle references (§9.2, §11 Level 2)";
    LINKS_TIMESTAMP_DATE_ONLY = "aixf/links/timestamp-date-only", W, "links[].at and links[].verified[].at must be date-times, because consumers compare them (§5.6)";
    LINKS_TIMESTAMP_INVALID = "aixf/links/timestamp-invalid", W, "a link timestamp is not an RFC 3339 date-time with an offset or a date (§5.6)";
    LINKS_UNKNOWN_REL = "aixf/links/unknown-rel", I, "a rel outside the core and registered vocabulary is read as relates-to (§6.2)";
    LINKS_UNRESOLVED = "aixf/links/unresolved", W, "a link's to does not resolve; tolerated as a broken link (§11.1)";
    LINKS_VERIFIED_BEFORE_CHANGE = "aixf/links/verified-before-change", I, "an edge verification predates the edge's at and does not count toward its tier (§6.1)";
    LINKS_VERIFIED_INCOMPLETE = "aixf/links/verified-incomplete", W, "edge verification events need by and at; incomplete events are ignored (§6.1)";
    LINKS_WITHHELD_INVALID = "aixf/links/withheld-invalid", E, "a withheld marker must be the sole key with a positive integer count (§6.1)";

    MANIFEST_CONFORMANCE_OVERCLAIMED = "aixf/manifest/conformance-overclaimed", W, "the manifest claims a conformance level the bundle does not reach (§10.3, §11)";
    MANIFEST_DIGEST = "aixf/manifest/digest-present", E, "a bundle's own manifest must not carry its digest (§9.5)";
    MANIFEST_DUPLICATE_KEY = "aixf/manifest/duplicate-key", W, "the manifest writes a key more than once";
    MANIFEST_INVALID = "aixf/manifest/invalid", E, "manifest.ai-xf.yaml does not parse as a YAML mapping (§10.3)";
    MANIFEST_LEGACY_SPELLING = "aixf/manifest/legacy-spelling", W, "manifest.ai-x.yaml, manifest.aix.yaml and the ai-x/aix keys are earlier spellings (§13)";
    MANIFEST_MISSING = "aixf/manifest/missing", W, "no manifest.ai-xf.yaml at the bundle root (§10.3, §11 Level 1)";
    MANIFEST_NAME_MISSING = "aixf/manifest/name-missing", W, "the manifest does not declare name (§10.3, §11 Level 1)";
    MANIFEST_NAMESPACE_INVALID = "aixf/manifest/namespace-invalid", E, "a namespace must be lowercase kebab-case (§9.1)";
    MANIFEST_NAMESPACE_MISSING = "aixf/manifest/namespace-missing", I, "the manifest declares no namespace; required to federate (§9.1, §11 Level 3)";
    MANIFEST_VERSION_MISSING = "aixf/manifest/version-missing", W, "the manifest does not declare ai-xf (§10.3, §11 Level 1)";
    MANIFEST_VOCABULARIES_MISSING = "aixf/manifest/vocabularies-missing", I, "no vocabularies with types and rels in the manifest or federation (§9.3, §11 Level 3)";

    MEDIA_HASH_INVALID = "aixf/media/hash-invalid", W, "media[].hash is not `<algo>:<hex>` (§8)";
    MEDIA_HASH_MISSING = "aixf/media/hash-missing", W, "media entry has no hash, so asset identity degrades to its URI (§8)";
    MEDIA_NOT_A_LIST = "aixf/media/not-a-list", W, "media should be a list; a single mapping is read as a list of one (OKF §11.2)";
    MEDIA_URI_MISSING = "aixf/media/uri-missing", E, "a media entry must be a mapping with a uri (§8, §11 Level 2)";

    PROVENANCE_CONFIDENCE_INVALID = "aixf/provenance/confidence-invalid", W, "provenance.confidence is not high, medium or low (§7.2)";
    PROVENANCE_DEPRECATED_KEY = "aixf/provenance/deprecated-key", W, "provenance.verified, .freshness and .reviewed are v0.1 keys; use the OKF fields (§7.3)";
    PROVENANCE_NOT_A_MAP = "aixf/provenance/not-a-map", W, "provenance should be a mapping (§7.2)";
    PROVENANCE_SOURCE_INVALID = "aixf/provenance/source-invalid", W, "provenance.source is not primary, secondary, synthesis or external (§7.2)";

    SOURCES_WITHHELD_INVALID = "aixf/sources/withheld-invalid", E, "a withheld sources marker must be the sole key with a positive integer count (§7.5)";

    TRUST_SIGNALS_MISSING = "aixf/trust/signals-missing", W, "concept carries no trust signal: no provenance map and no OKF trust field (§11 Level 2)", "Add generated, verified, sources, status, stale_after or a provenance map.";
}

/// Register the AI-XF rules with the OKF rule catalog (idempotent).
pub fn register_rules() {
    register_extension_rules(RULES);
}

fn to_report(b: &AixfBundle, scope: Scope<'_>, okf_opts: Options) -> Report {
    register_rules();
    let v = okf_opts
        .spec_version
        .unwrap_or_else(|| b.okf.spec_version());
    let analysis = analyse(b, scope);
    let mut report = Report {
        spec_version: Some(v),
        ..Default::default()
    };
    for f in &analysis.findings {
        report.add(v, &f.id, &f.path, f.rule, f.message.clone(), f.line);
    }
    if let Some(claimed) = b.manifest.as_ref().and_then(|m| m.conformance) {
        let reached = level_of(&analysis.unmet);
        if reached.is_none_or(|l| claimed > l) {
            let got = reached.map_or("none".to_string(), |l| l.to_string());
            report.add(
                v,
                "manifest",
                crate::MANIFEST_FILE,
                MANIFEST_CONFORMANCE_OVERCLAIMED,
                format!("manifest claims conformance {claimed} but the bundle reaches level {got}"),
                None,
            );
        }
    }
    report.sort();
    report
}

/// Validate one bundle on its own. Qualified references to other namespaces are tolerated.
pub fn validate(b: &AixfBundle, okf_opts: Options) -> Report {
    to_report(b, Scope::Single, okf_opts)
}

/// Validate the bundle held under `namespace` in a federation: references resolve in the
/// §9.2 order across held bundles. `None` when the namespace is not held.
pub fn validate_federated(fed: &Federation, namespace: &str, okf_opts: Options) -> Option<Report> {
    let b = fed.bundle(namespace)?;
    Some(to_report(b, Scope::Federated(fed), okf_opts))
}

/// Severity of an AI-XF rule (identical under every OKF spec generation).
pub fn severity(rule: &str) -> Option<Severity> {
    RULES.iter().find(|r| r.id == rule).map(|r| r.v03)
}

#[cfg(test)]
mod tests {
    use super::*;
    use akb_okf::bundle::SpecVersion;

    #[test]
    fn rule_ids_are_well_formed() {
        let mut seen = std::collections::HashSet::new();
        for r in RULES {
            assert!(
                r.id.starts_with("aixf/") && r.id.matches('/').count() == 2,
                "{}",
                r.id
            );
            assert!(seen.insert(r.id), "duplicate {}", r.id);
        }
        register_rules();
        assert!(akb_okf::rules::known(ID_DUPLICATE));
        assert_eq!(
            akb_okf::rules::severity(ID_DUPLICATE, SpecVersion::V03),
            Severity::Error
        );
    }
}
