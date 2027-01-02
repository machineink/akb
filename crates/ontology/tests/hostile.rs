// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! A hostile `.okf/ontology.yaml` must not make the manager read or delete files outside the bundle.

use akb_ontology::OntologyManager;

#[test]
fn registry_paths_cannot_escape_the_bundle() {
    let d = tempfile::tempdir().unwrap();
    let bundle = d.path().join("b");
    std::fs::create_dir_all(bundle.join(".okf/ontologies")).unwrap();
    let victim = d.path().join("victim.ttl");
    std::fs::write(
        &victim,
        "<http://x/a> a <http://www.w3.org/2002/07/owl#Class> .\n",
    )
    .unwrap();
    std::fs::write(
        bundle.join(".okf/ontology.yaml"),
        "ontologies:\n  - prefix: foo\n    iri: \"http://x/\"\n    file: .okf/ontologies/../../../victim.ttl\n",
    )
    .unwrap();
    let mut m = OntologyManager::open(&bundle).unwrap();
    assert!(m.show("foo").is_err(), "must not read outside the bundle");
    let _ = m.remove("foo");
    assert!(victim.exists(), "must not delete outside the bundle");
}
