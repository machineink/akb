// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The RDF tools with a schema file.

use std::path::PathBuf;

use akb_mcp::tools::{Config, Toolbox};
use serde_json::{Value, json};

const SCHEMA: &str = include_str!("../../../testdata/linkml/service.linkml.yaml");

fn call(tb: &Toolbox, tool: &str, args: Value) -> Result<Value, String> {
    tb.call(tool, args.as_object().expect("object"))
        .map_err(|e| e.to_string())
}

#[test]
fn rdf_tools_take_a_schema_inside_the_bundle() {
    let d = tempfile::tempdir().unwrap();
    let bundle = d.path().join("shop");
    let write = |p: PathBuf, text: &str| {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(bundle.join("index.md"), "---\nokf_version: \"0.3\"\n---\n");
    write(
        bundle.join("services/checkout.md"),
        "---\ntype: Service\ntitle: Checkout\ntier: gold\n---\n\nText.\n",
    );
    write(bundle.join("service.linkml.yaml"), SCHEMA);
    write(d.path().join("outside.linkml.yaml"), SCHEMA);
    let tb = Toolbox::new(Config {
        bundle: Some(bundle.clone()),
        ..Config::default()
    });
    let inside = bundle.join("service.linkml.yaml").display().to_string();
    let outside = d.path().join("outside.linkml.yaml").display().to_string();

    let q = "SELECT ?s WHERE { ?s svc:tier \"gold\" }";
    let r = call(&tb, "sparql_query", json!({"query": q, "schema": inside})).unwrap();
    assert!(r.to_string().contains("services/checkout"), "{r}");
    let r = call(&tb, "rdf_export", json!({"schema": inside})).unwrap();
    assert!(r.to_string().contains("svc:tier"), "{r}");
    let r = call(&tb, "shacl_validate", json!({"schema": inside})).unwrap();
    assert!(r.to_string().contains("\"violations\":0"), "{r}");

    for (tool, args) in [
        ("sparql_query", json!({"query": q, "schema": outside})),
        ("rdf_export", json!({"schema": outside})),
        ("shacl_validate", json!({"schema": outside})),
    ] {
        let e = call(&tb, tool, args).unwrap_err();
        assert!(e.contains("outside"), "{tool}: {e}");
    }
}
