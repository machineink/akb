// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Conformance ladder (§11) and AI-XF findings, mirrored against `tools/ai-xf-validate.py`.
#![cfg(feature = "fs")]

use std::path::PathBuf;

use akb_aixf::AixfBundle;
use akb_aixf::conformance::conformance_level;
use akb_aixf::validate::{self, validate};
use akb_okf::Instant;
use akb_okf::bundle::InputFile;
use akb_okf::rules::Severity;
use akb_okf::validate::Options;

fn workspace(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(p)
}

fn opts() -> Options {
    Options::at(Instant::parse_okf("2026-12-05T00:00:00Z").unwrap().0)
}

/// `python3 tools/ai-xf-validate.py testdata/aixf-examples --level 3`: highest level 3, no findings.
#[test]
fn aixf_examples_reach_level_3_with_no_findings() {
    let b = AixfBundle::load(workspace("testdata/aixf-examples")).unwrap();
    let lr = conformance_level(&b);
    assert_eq!(lr.level, Some(3), "{:#?}", lr.unmet);
    assert!(lr.unmet.is_empty());
    let rep = validate(&b, opts());
    assert!(rep.findings.is_empty(), "{:#?}", rep.findings);
}

/// The reference reports Level 3 for each federation fixture bundle on its own.
#[test]
fn federation_fixture_bundles_reach_level_3() {
    for ns in ["data-eng", "household"] {
        let b = AixfBundle::load(workspace(&format!("testdata/aixf-federation/{ns}"))).unwrap();
        assert_eq!(b.namespace.as_deref(), Some(ns));
        assert_eq!(conformance_level(&b).level, Some(3), "{ns}");
        assert_eq!(validate(&b, opts()).errors, 0, "{ns}");
    }
}

/// Plain OKF bundles are Level 0, as the reference reports: no manifest and no ids.
#[test]
fn upstream_okf_bundles_are_level_0() {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(workspace("testdata/upstream"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    dirs.push(workspace("testdata/okfcli-valid"));
    for d in dirs {
        let b = AixfBundle::load(&d).unwrap();
        let lr = conformance_level(&b);
        assert_eq!(lr.level, Some(0), "{}: {:#?}", d.display(), lr.unmet);
        assert!(
            lr.unmet
                .iter()
                .any(|(l, r)| *l == 1 && r.contains("manifest.ai-xf.yaml")),
            "{}",
            d.display()
        );
        let rep = validate(&b, opts());
        assert!(
            rep.findings.iter().any(|f| f.rule == validate::ID_MISSING),
            "{}",
            d.display()
        );
    }
}

/// E15 fixture bundles have no vocabularies: Level 2, as the reference reports.
#[test]
fn e15_fixture_bundles_reach_level_2() {
    for p in [
        "f1/alpha",
        "f1/beta",
        "f1/gamma",
        "f4/outer",
        "f4/outer/team",
    ] {
        let b = AixfBundle::load(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/e15")
                .join(p),
        )
        .unwrap();
        let lr = conformance_level(&b);
        assert_eq!(lr.level, Some(2), "{p}: {:#?}", lr.unmet);
        assert!(
            lr.unmet
                .iter()
                .all(|(l, r)| *l == 3 && r.contains("vocabularies")),
            "{p}"
        );
    }
    let outer = AixfBundle::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/e15/f4/outer"),
    )
    .unwrap();
    assert_eq!(
        outer.okf.concepts.len(),
        2,
        "the nested team bundle is excluded (§9.1)"
    );
    assert!(outer.duplicate_ids().is_empty());
}

const MANIFEST: &str = "ai-xf: \"0.6\"\nname: t\nnamespace: t\nvocabularies:\n  types: ./types.json\n  rels: ./rels.json\n";
const TARGET: &str = "---\ntype: Note\nid: target\nstatus: stable\n---\n# Target\n";

fn bundle(manifest: Option<&str>, concept: &str) -> AixfBundle {
    let mut files = vec![
        InputFile::text("target.md", TARGET),
        InputFile::text("a.md", concept),
    ];
    if let Some(m) = manifest {
        files.push(InputFile::text("manifest.ai-xf.yaml", m));
    }
    AixfBundle::from_files("mem", files)
}

fn check(b: &AixfBundle, level: Option<u8>, rule: Option<&str>) {
    let lr = conformance_level(b);
    assert_eq!(lr.level, level, "{:#?}", lr.unmet);
    if let Some(rule) = rule {
        let rep = validate(b, opts());
        assert!(
            rep.findings.iter().any(|f| f.rule == rule),
            "missing {rule}: {:#?}",
            rep.findings
        );
    }
}

#[test]
fn ladder_requirements() {
    let ok = "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: depends-on\n    to: target\n---\nSee [t](target.md).\n";
    check(&bundle(Some(MANIFEST), ok), Some(3), None);
    // Level 0: a repeated key.
    check(
        &bundle(Some(MANIFEST), "---\ntype: Note\nid: a\nid: b\n---\nx\n"),
        None,
        None,
    );
    // Level 1.
    check(&bundle(None, ok), Some(0), Some(validate::MANIFEST_MISSING));
    check(
        &bundle(Some("name: t\nnamespace: t\n"), ok),
        Some(0),
        Some(validate::MANIFEST_VERSION_MISSING),
    );
    check(
        &bundle(Some(MANIFEST), "---\ntype: Note\nstatus: stable\n---\nx\n"),
        Some(0),
        Some(validate::ID_MISSING),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: target\nstatus: stable\n---\nx\n",
        ),
        Some(0),
        Some(validate::ID_DUPLICATE),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a/b\nstatus: stable\n---\nx\n",
        ),
        Some(0),
        Some(validate::ID_CONTAINS_SLASH),
    );
    // Level 2.
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: depends-on\n    to: target\n---\nNo link.\n",
        ),
        Some(1),
        Some(validate::LINKS_NOT_MIRRORED),
    );
    check(
        &bundle(Some(MANIFEST), "---\ntype: Note\nid: a\n---\nx\n"),
        Some(1),
        Some(validate::TRUST_SIGNALS_MISSING),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: depends-on\n---\nx\n",
        ),
        Some(1),
        Some(validate::LINKS_ENTRY_INVALID),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: contradicts\n    to: target\n    state: closed\n---\n[t](target.md)\n",
        ),
        Some(1),
        Some(validate::CONTRADICTION_STATE_INVALID),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: contradicts\n    to: target\n    state: resolved\n    resolved: { outcome: reconciled }\n---\n[t](target.md)\n",
        ),
        Some(1),
        Some(validate::CONTRADICTION_RESOLVED_WITHOUT_BY),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nmedia:\n  - hash: sha256:00\n---\nx\n",
        ),
        Some(1),
        Some(validate::MEDIA_URI_MISSING),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - withheld: 0\n---\nx\n",
        ),
        Some(1),
        Some(validate::LINKS_WITHHELD_INVALID),
    );
    // Broken links never lower the level (§11.1), but an unqualified one must still be mirrored.
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: depends-on\n    to: nowhere\n---\n[n](nowhere.md)\n",
        ),
        Some(3),
        Some(validate::LINKS_UNRESOLVED),
    );
    // Level 3.
    check(
        &bundle(
            Some("ai-xf: \"0.6\"\nname: t\nvocabularies: { types: a, rels: b }\n"),
            ok,
        ),
        Some(2),
        Some(validate::MANIFEST_NAMESPACE_MISSING),
    );
    check(
        &bundle(
            Some(
                "ai-xf: \"0.6\"\nname: t\nnamespace: Bad_NS\nvocabularies: { types: a, rels: b }\n",
            ),
            ok,
        ),
        Some(2),
        Some(validate::MANIFEST_NAMESPACE_INVALID),
    );
    check(
        &bundle(Some("ai-xf: \"0.6\"\nname: t\nnamespace: t\n"), ok),
        Some(2),
        Some(validate::MANIFEST_VOCABULARIES_MISSING),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: depends-on\n    to: Data/Orders\n---\n[d](Data/Orders)\n",
        ),
        Some(2),
        Some(validate::LINKS_QUALIFIED_MALFORMED),
    );
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: depends-on\n    to: t/target\n---\n[t](target.md)\n",
        ),
        Some(1),
        Some(validate::LINKS_SELF_QUALIFIED),
    );
    // A qualified reference to another bundle is tolerated without mirroring.
    check(
        &bundle(
            Some(MANIFEST),
            "---\ntype: Note\nid: a\nstatus: stable\nlinks:\n  - rel: depends-on\n    to: data-eng/orders\n---\nx\n",
        ),
        Some(3),
        None,
    );
}

#[test]
fn findings_for_guidance() {
    let b = bundle(
        Some("ai-xf: \"0.6\"\nname: t\nnamespace: t\nconformance: 3\ndigest: sha256:00\n"),
        "---\ntype: Note\nid: Bad_Id\nstatus: active\naliases: [target]\nprovenance: { confidence: certain, source: hearsay, verified: true }\nsources:\n  - uri: https://x\n  - withheld: 2\n    resource: y\ngenerated: { by: \"agent:bot\", at: 2026-01-01T00:00:00Z }\nmedia:\n  - uri: x.png\n    hash: md5\nlinks:\n  - rel: owns\n    to: target\n    at: 2026-01-01\n  - rel: depends-on\n    to: target\n    state: open\n  - rel: contradicts\n    to: target\n  - rel: imported\n    to: target\n  - rel: references\n    to: aix://other/x\n  - rel: references\n    to: target\n    at: 2026-01-01T00:00:00\n    verified:\n      - by: human:j\n---\n[t](target.md)\n",
    );
    let rep = validate(&b, opts());
    let got: Vec<&str> = rep.findings.iter().map(|f| f.rule.as_str()).collect();
    for want in [
        validate::ID_PATTERN,
        validate::ALIASES_COLLISION,
        validate::LEGACY_STATUS_ACTIVE,
        validate::LEGACY_SOURCE_URI,
        validate::LEGACY_ACTOR_PREFIX,
        validate::PROVENANCE_CONFIDENCE_INVALID,
        validate::PROVENANCE_SOURCE_INVALID,
        validate::PROVENANCE_DEPRECATED_KEY,
        validate::SOURCES_WITHHELD_INVALID,
        validate::MEDIA_HASH_INVALID,
        validate::LINKS_UNKNOWN_REL,
        validate::LINKS_TIMESTAMP_DATE_ONLY,
        validate::LINKS_TIMESTAMP_INVALID,
        validate::LINKS_VERIFIED_INCOMPLETE,
        validate::CONTRADICTION_STATE_IGNORED,
        validate::CONTRADICTION_NO_STATE,
        validate::LINKS_IMPORTED_NOT_QUALIFIED,
        validate::LINKS_LEGACY_SCHEME,
        validate::MANIFEST_DIGEST,
        validate::MANIFEST_CONFORMANCE_OVERCLAIMED,
    ] {
        assert!(got.contains(&want), "missing {want}: {got:#?}");
    }
    for f in &rep.findings {
        assert_eq!(Some(f.severity), validate::severity(&f.rule), "{}", f.rule);
    }
    assert!(
        akb_okf::rules::catalog(akb_okf::bundle::SpecVersion::V03)
            .iter()
            .any(|r| r.id == validate::LINKS_NOT_MIRRORED)
    );
    assert_eq!(
        validate::severity(validate::LINKS_NOT_MIRRORED),
        Some(Severity::Warning)
    );
}

#[test]
fn lifecycle_findings() {
    let b = AixfBundle::from_files(
        "mem",
        [
            InputFile::text("manifest.ai-xf.yaml", MANIFEST),
            InputFile::text(
                "old.md",
                "---\ntype: Note\nid: old\nstatus: deprecated\nsuperseded_by: ./new.md\nlinks:\n  - rel: superseded-by\n    to: other\n---\n[n](new.md) [o](other.md)\n",
            ),
            InputFile::text(
                "older.md",
                "---\ntype: Note\nid: older\nstatus: deprecated\nlinks:\n  - rel: merged-into\n    to: new\n---\n[n](new.md)\n",
            ),
            InputFile::text(
                "new.md",
                "---\ntype: Note\nid: new\nstatus: stable\nlinks:\n  - rel: supersedes\n    to: other\n---\n[o](other.md)\n",
            ),
            InputFile::text(
                "other.md",
                "---\ntype: Note\nid: other\nstatus: stable\n---\nx\n",
            ),
        ],
    );
    let got: Vec<String> = validate(&b, opts())
        .findings
        .into_iter()
        .map(|f| format!("{} {}", f.rule, f.path))
        .collect();
    for want in [
        "aixf/lifecycle/successor-disagreement old.md",
        "aixf/lifecycle/successor-field-missing older.md",
        "aixf/lifecycle/replaced-not-deprecated other.md",
    ] {
        assert!(got.iter().any(|g| g == want), "missing {want}: {got:#?}");
    }
}
