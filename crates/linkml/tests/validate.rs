// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Validation of OKF and AI-XF frontmatter.

mod common;

use akb_linkml::{
    Issue, Severity, aixf_view, okf_view, validate_instance, validate_okf_frontmatter,
};
use common::{REVENUE_FRONTMATTER, frontmatter_text, testdata, yaml_map};
use serde_json::{Value, json};

fn errors(issues: &[Issue]) -> Vec<&Issue> {
    issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .collect()
}

fn warnings(issues: &[Issue]) -> Vec<&Issue> {
    issues
        .iter()
        .filter(|i| i.severity == Severity::Warning)
        .collect()
}

#[test]
fn revenue_example_is_valid() {
    let view = okf_view().expect("okf");
    let (class, issues) = validate_okf_frontmatter(&view, &yaml_map(REVENUE_FRONTMATTER));
    assert_eq!(class, "AttestedComputation");
    assert!(issues.is_empty(), "{issues:#?}");
}

#[test]
fn declared_rels_extend_only_an_open_vocabulary() {
    let fm = yaml_map(
        "type: Service\nid: checkout\ntitle: Checkout\ndescription: d\ntags: [a]\nlinks:\n  - {rel: runs-as, to: x}\n  - {rel: other-rel, to: y}\n",
    );
    let rel_warnings = |view: &akb_linkml::SchemaView| -> Vec<String> {
        validate_okf_frontmatter(view, &fm)
            .1
            .into_iter()
            .map(|i| i.message)
            .filter(|m| m.contains("RelationshipType"))
            .collect()
    };
    let mut view = aixf_view().expect("aixf");
    assert_eq!(rel_warnings(&view).len(), 2);
    view.add_declared_rels(["runs-as"]);
    let left = rel_warnings(&view);
    assert_eq!(left.len(), 1, "{left:#?}");
    assert!(left[0].contains("`other-rel` is not a known"), "{left:#?}");

    // A schema that closes the vocabulary keeps its list, whatever the bundle declares.
    let mut closed = akb_linkml::view_for(
        "id: https://example.org/c\nname: c\nenums:\n  RelationshipType:\n    permissible_values:\n      owns: {}\n",
    )
    .expect("schema");
    closed.add_declared_rels(["runs-as"]);
    assert_eq!(closed.permissible_values("RelationshipType"), ["owns"]);
}

#[test]
fn missing_runtime_is_an_error() {
    let view = okf_view().expect("okf");
    let mut fm = yaml_map(REVENUE_FRONTMATTER);
    fm.remove("runtime");
    let (_, issues) = validate_okf_frontmatter(&view, &fm);
    let errs = errors(&issues);
    assert_eq!(errs.len(), 1, "{issues:#?}");
    assert_eq!(errs[0].path, "/runtime");
    assert_eq!(errs[0].slot.as_deref(), Some("runtime"));
    assert_eq!(errs[0].class, "AttestedComputation");
}

#[test]
fn empty_values_count_as_absent() {
    let view = okf_view().expect("okf");
    let mut fm = yaml_map(REVENUE_FRONTMATTER);
    fm.insert("runtime".into(), Value::String(String::new()));
    fm.insert("stale_after".into(), Value::Null);
    fm.insert("tags".into(), json!([]));
    let (_, issues) = validate_okf_frontmatter(&view, &fm);
    assert_eq!(errors(&issues).len(), 1, "{issues:#?}");
    assert_eq!(errors(&issues)[0].path, "/runtime");
}

#[test]
fn unknown_status_is_a_warning() {
    let view = okf_view().expect("okf");
    let mut fm = yaml_map(REVENUE_FRONTMATTER);
    fm.insert("status".into(), json!("active"));
    let (_, issues) = validate_okf_frontmatter(&view, &fm);
    assert!(errors(&issues).is_empty(), "{issues:#?}");
    let w = warnings(&issues);
    assert_eq!(w.len(), 1, "{issues:#?}");
    assert_eq!(w[0].path, "/status");
}

#[test]
fn bad_actor_is_an_error() {
    let view = okf_view().expect("okf");
    let mut fm = yaml_map(REVENUE_FRONTMATTER);
    fm.insert(
        "generated".into(),
        json!({ "by": "just a name", "at": "2026-06-20T14:00:00Z" }),
    );
    let (_, issues) = validate_okf_frontmatter(&view, &fm);
    let errs = errors(&issues);
    assert_eq!(errs.len(), 1, "{issues:#?}");
    assert_eq!(errs[0].path, "/generated/by");
    assert_eq!(errs[0].class, "GenerationEvent");
}

#[test]
fn bare_mapping_and_list_verified_are_accepted() {
    let view = okf_view().expect("okf");
    let bare =
        json!({ "type": "Metric", "verified": { "by": "human:a", "at": "2026-06-25T09:00:00Z" } });
    assert!(validate_instance(&view, "Concept", &bare).is_empty());
    let list = json!({ "type": "Metric", "verified": [{ "by": "human:a", "at": "2026-06-25" }], "tags": "finance, revenue" });
    assert!(validate_instance(&view, "Concept", &list).is_empty());
    let missing_at = json!({ "type": "Metric", "verified": { "by": "human:a" } });
    let issues = validate_instance(&view, "Concept", &missing_at);
    assert_eq!(errors(&issues).len(), 1);
    assert_eq!(issues[0].path, "/verified/at");
}

#[test]
fn type_and_shape_errors() {
    let view = okf_view().expect("okf");
    let fm = json!({
        "type": "Metric",
        "title": ["a", "b"],
        "stale_after": "2026-06-30T14:00:00",
        "sources": [{ "title": "no resource", "usage_count": -1 }, "not a mapping"],
        "x-acme-owner": { "anything": true }
    });
    let issues = validate_instance(&view, "Concept", &fm);
    let paths: Vec<&str> = errors(&issues).iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "/title",
            "/sources/0/resource",
            "/sources/0/usage_count",
            "/sources/1",
            "/stale_after"
        ],
        "{issues:#?}"
    );
}

#[test]
fn missing_type_is_an_error() {
    let view = okf_view().expect("okf");
    let (class, issues) = validate_okf_frontmatter(&view, &yaml_map("title: x\n"));
    assert_eq!(class, "Concept");
    assert_eq!(errors(&issues).len(), 1);
    assert_eq!(issues[0].path, "/type");
}

#[test]
fn deprecated_timestamp_is_a_warning() {
    let view = okf_view().expect("okf");
    let issues = validate_instance(
        &view,
        "Concept",
        &json!({ "type": "Metric", "timestamp": "2024-01-01T00:00:00" }),
    );
    assert!(errors(&issues).is_empty());
    assert_eq!(warnings(&issues).len(), 1);
}

#[test]
fn closed_annotation_warns_on_unknown_keys() {
    let src = "id: https://ex.org/s\nname: s\nimports: [linkml:types]\nclasses:\n  A:\n    annotations: { closed: true }\n    attributes:\n      a: {}\n";
    let schema = akb_linkml::SchemaDefinition::from_yaml_str(src).expect("schema");
    let view =
        akb_linkml::SchemaView::new(schema, &akb_linkml::DefaultImportResolver).expect("view");
    let issues = validate_instance(&view, "A", &json!({ "a": "x", "b": 1 }));
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].severity, Severity::Warning);
    assert_eq!(issues[0].path, "/b");
}

#[test]
fn aixf_example_concepts_are_valid() {
    let view = aixf_view().expect("aixf");
    let dir = testdata("aixf-examples/concepts");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).expect("concepts dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let doc = std::fs::read_to_string(&path).expect("read");
        let fm = yaml_map(&frontmatter_text(&doc));
        let (class, issues) = validate_okf_frontmatter(&view, &fm);
        assert_eq!(class, "AixfConcept", "{}", path.display());
        assert!(
            errors(&issues).is_empty(),
            "{}: {issues:#?}",
            path.display()
        );
        let direct = validate_instance(&view, "AixfConcept", &Value::Object(fm));
        assert!(
            errors(&direct).is_empty(),
            "{}: {direct:#?}",
            path.display()
        );
        count += 1;
    }
    assert!(count >= 4, "found {count} concepts");
}

#[test]
fn aixf_other_examples_are_valid() {
    let view = aixf_view().expect("aixf");
    for rel in [
        "aixf-examples/claims/orders-db-is-not-the-bottleneck.md",
        "aixf-examples/people/jane-doe.md",
    ] {
        let doc = std::fs::read_to_string(testdata(rel)).expect("read");
        let (_, issues) = validate_okf_frontmatter(&view, &yaml_map(&frontmatter_text(&doc)));
        assert!(errors(&issues).is_empty(), "{rel}: {issues:#?}");
    }
    let index = std::fs::read_to_string(testdata("aixf-examples/index.md")).expect("index");
    let issues = validate_instance(
        &view,
        "BundleMetadata",
        &Value::Object(yaml_map(&frontmatter_text(&index))),
    );
    assert!(issues.is_empty(), "{issues:#?}");
}

#[test]
fn aixf_manifests_are_valid() {
    let view = aixf_view().expect("aixf");
    let manifest =
        std::fs::read_to_string(testdata("aixf-examples/manifest.ai-xf.yaml")).expect("manifest");
    let issues = validate_instance(&view, "BundleManifest", &Value::Object(yaml_map(&manifest)));
    assert!(issues.is_empty(), "{issues:#?}");
    let federation = std::fs::read_to_string(testdata("aixf-federation/federation.ai-xf.yaml"))
        .expect("federation");
    let issues = validate_instance(
        &view,
        "FederationManifest",
        &Value::Object(yaml_map(&federation)),
    );
    assert!(issues.is_empty(), "{issues:#?}");

    let bad = json!({ "name": "x", "conformance": 4, "namespace": "Not Kebab" });
    let issues = validate_instance(&view, "BundleManifest", &bad);
    let paths: Vec<&str> = errors(&issues).iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["/ai-xf", "/namespace", "/conformance"],
        "{issues:#?}"
    );
}

#[test]
fn aixf_withheld_markers_and_link_checks() {
    let view = aixf_view().expect("aixf");
    let fm = json!({
        "type": "Claim",
        "id": "a-claim",
        "sources": [{ "resource": "https://x" }, { "withheld": 2 }],
        "links": [
            { "rel": "depends-on", "to": "x" },
            { "rel": "custom-rel", "to": "y" },
            { "withheld": 3 }
        ]
    });
    let issues = validate_instance(&view, "AixfConcept", &fm);
    assert!(errors(&issues).is_empty(), "{issues:#?}");
    let w = warnings(&issues);
    assert_eq!(w.len(), 1, "{issues:#?}");
    assert_eq!(w[0].path, "/links/1/rel");

    let bad = json!({
        "type": "Claim",
        "id": "Bad/Id",
        "links": [{ "rel": "depends-on" }, { "rel": "Not Kebab", "to": "x", "state": "closed" }],
        "media": [{ "hash": "md5:zz" }],
        "provenance": { "confidence": "certain" }
    });
    let issues = validate_instance(&view, "AixfConcept", &bad);
    let paths: Vec<&str> = errors(&issues).iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "/id",
            "/provenance/confidence",
            "/links/0/to",
            "/links/1/rel",
            "/links/1/state",
            "/media/0/uri",
            "/media/0/hash"
        ],
        "{issues:#?}"
    );
}

#[test]
fn issues_serialize_with_lowercase_severity() {
    let view = okf_view().expect("okf");
    let issues = validate_instance(&view, "Concept", &json!({}));
    let v = serde_json::to_value(&issues).expect("json");
    assert_eq!(v[0]["severity"], "error");
    assert_eq!(v[0]["path"], "/type");
}

fn markdown_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            markdown_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

#[test]
fn okf_testdata_bundles_have_no_errors() {
    let view = okf_view().expect("okf");
    let mut files = Vec::new();
    markdown_files(&testdata("upstream"), &mut files);
    markdown_files(&testdata("okfcli-valid"), &mut files);
    let mut checked = 0;
    for path in files {
        let doc = std::fs::read_to_string(&path).expect("read");
        if !doc.starts_with("---") {
            continue;
        }
        let fm = yaml_map(&frontmatter_text(&doc));
        let issues = if path.file_name().and_then(|n| n.to_str()) == Some("index.md") {
            validate_instance(&view, "BundleMetadata", &Value::Object(fm))
        } else {
            validate_okf_frontmatter(&view, &fm).1
        };
        assert!(
            errors(&issues).is_empty(),
            "{}: {issues:#?}",
            path.display()
        );
        checked += 1;
    }
    assert!(checked > 20, "checked {checked} documents");
}
