// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Appendix D canonical form, cross-checked byte for byte with `tools/ai-xf-canon.py`.
//!
//! `tests/fixtures/canonical-hashes.json` holds the reference content hash of every concept
//! file under `testdata/` and `tests/fixtures/` (regenerate with
//! `tests/fixtures/regen-canonical-hashes.py`). `tests/fixtures/canonical/` holds E13's
//! adversarial, KnowledgeX and frontmatter-end fixtures.
#![cfg(feature = "fs")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use akb_aixf::AixfBundle;
use akb_aixf::canonical::{
    canonicalize_text, concept_hash, content_hash_text, is_canonical, split,
};

fn workspace() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn md_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            md_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "md")
            && !matches!(
                p.file_name().and_then(|n| n.to_str()),
                Some("index.md" | "log.md")
            )
        {
            out.push(p);
        }
    }
}

fn concept_files() -> Vec<PathBuf> {
    let mut out = vec![];
    md_files(&workspace().join("testdata"), &mut out);
    md_files(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"),
        &mut out,
    );
    out.into_iter()
        .filter(|p| split(&std::fs::read_to_string(p).unwrap()).is_some())
        .collect()
}

#[test]
fn hashes_match_the_reference() {
    let expected: BTreeMap<String, String> = serde_json::from_str(
        &std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/canonical-hashes.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(expected.len() >= 100);
    let mut mismatches = vec![];
    for (rel, want) in &expected {
        let text = std::fs::read_to_string(workspace().join(rel)).unwrap();
        match content_hash_text(&text) {
            Ok(got) if &got == want => {}
            Ok(got) => mismatches.push(format!(
                "{rel}: got {got}, want {want}\n{}",
                canonicalize_text(&text).unwrap()
            )),
            Err(e) => mismatches.push(format!("{rel}: {e}")),
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} differ:\n{}",
        mismatches.len(),
        expected.len(),
        mismatches.join("\n")
    );
}

#[test]
fn frontmatter_end_fixtures_match_expected_bytes() {
    let dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/canonical/frontmatter-end");
    let mut n = 0;
    for e in std::fs::read_dir(dir.join("in")).unwrap() {
        let p = e.unwrap().path();
        let want =
            std::fs::read_to_string(dir.join("expected").join(p.file_name().unwrap())).unwrap();
        let got = canonicalize_text(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(got, want, "{}", p.display());
        assert!(is_canonical(&want));
        n += 1;
    }
    assert_eq!(n, 10);
}

#[test]
fn canonical_form_is_idempotent_on_every_concept() {
    let files = concept_files();
    assert!(files.len() >= 100);
    for p in files {
        let once = canonicalize_text(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let twice = canonicalize_text(&once).unwrap();
        assert_eq!(once, twice, "{}", p.display());
    }
}

#[test]
fn loaded_concepts_hash_like_their_files() {
    for dir in [
        "testdata/aixf-examples",
        "testdata/aixf-federation/data-eng",
        "testdata/upstream/acme_retail",
    ] {
        let b = AixfBundle::load(workspace().join(dir)).unwrap();
        for c in &b.okf.concepts {
            let text = std::fs::read_to_string(workspace().join(dir).join(&c.path)).unwrap();
            assert_eq!(
                concept_hash(c),
                content_hash_text(&text).unwrap(),
                "{dir}/{}",
                c.path
            );
        }
    }
}

#[test]
fn examples_are_already_canonical() {
    let mut out = vec![];
    md_files(&workspace().join("testdata/aixf-examples"), &mut out);
    for p in out {
        assert!(
            is_canonical(&std::fs::read_to_string(&p).unwrap()),
            "{}",
            p.display()
        );
    }
}
