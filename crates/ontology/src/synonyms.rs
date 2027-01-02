// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Curated classes for concept types whose best class is not found by name.
//!
//! [`OntologyManager::suggest`](crate::OntologyManager::suggest) ranks classes by
//! token similarity. Some catalogue-named classes of the built-ins never match by
//! name (`cve:CVE` for a `Vulnerability`), and some names match a class with
//! another meaning (`oslc:Service` is an OSLC service endpoint, not an IT
//! service). For these types, the classes listed here get a bonus when a
//! registered ontology defines them, in the order given.
//!
//! No open ontology defines an ITIL Incident, Problem, Known Error, Postmortem,
//! Runbook or Service Level Objective (docs/ontologies/ANALYSIS.md, "Known
//! gaps"), so those types have no entry and stay unmatched.

/// Normalised type names (lowercase, alphanumerics only) and their curated class IRIs, best first.
pub const TYPE_SYNONYMS: &[(&[&str], &[&str])] = &[
    (
        &["vulnerability", "cve"],
        &[
            "http://w3id.org/sepses/vocab/ref/cve#CVE",
            "https://cyberterrain.org/ns/stones#Vulnerability",
            "https://spdx.org/rdf/3.0.1/terms/Security/Vulnerability",
        ],
    ),
    (
        &["weakness", "cwe"],
        &["http://w3id.org/sepses/vocab/ref/cwe#CWE"],
    ),
    (
        &["attackpattern", "capec"],
        &[
            "http://w3id.org/sepses/vocab/ref/capec#CAPEC",
            "https://cyberterrain.org/ns/stones#AttackPattern",
        ],
    ),
    (
        &["technique", "attacktechnique"],
        &["http://w3id.org/sepses/vocab/ref/attack#Technique"],
    ),
    (
        &["tactic", "attacktactic"],
        &["http://w3id.org/sepses/vocab/ref/attack#Tactic"],
    ),
    (
        &["threatactor", "adversary", "adversarygroup"],
        &[
            "https://cyberterrain.org/ns/stones#ThreatActor",
            "http://w3id.org/sepses/vocab/ref/attack#AdversaryGroup",
        ],
    ),
    (
        &["mitigation", "courseofaction"],
        &[
            "https://cyberterrain.org/ns/stones#CourseOfAction",
            "http://w3id.org/sepses/vocab/ref/attack#Mitigation",
            "http://d3fend.mitre.org/ontologies/d3fend.owl#DefensiveTechnique",
        ],
    ),
    (
        &["countermeasure", "defensivetechnique"],
        &[
            "http://d3fend.mitre.org/ontologies/d3fend.owl#DefensiveTechnique",
            "https://cyberterrain.org/ns/stones#CourseOfAction",
            "http://w3id.org/sepses/vocab/ref/attack#Mitigation",
        ],
    ),
    (
        &["offensivetechnique"],
        &[
            "http://d3fend.mitre.org/ontologies/d3fend.owl#OffensiveTechnique",
            "http://w3id.org/sepses/vocab/ref/attack#Technique",
        ],
    ),
    (
        &["digitalartifact", "artifact", "artefact"],
        &["http://d3fend.mitre.org/ontologies/d3fend.owl#DigitalArtifact"],
    ),
    (&["software"], &["http://www.ebi.ac.uk/swo/SWO_0000001"]),
    // SWO's "licence" heads a hierarchy of concrete licences; SPDX's License is the abstract
    // licence node of its licence expressions.
    (
        &["license", "licence", "softwarelicense", "softwarelicence"],
        &[
            "http://www.ebi.ac.uk/swo/SWO_0000002",
            "https://spdx.org/rdf/3.0.1/terms/ExpandedLicensing/License",
        ],
    ),
    (
        &["package", "softwarepackage"],
        &["https://spdx.org/rdf/3.0.1/terms/Software/Package"],
    ),
    (
        &["sbom", "softwarebillofmaterials"],
        &["https://spdx.org/rdf/3.0.1/terms/Software/Sbom"],
    ),
    (
        &["build"],
        &["https://spdx.org/rdf/3.0.1/terms/Build/Build"],
    ),
    (
        &["release", "version", "softwarerelease"],
        &["http://usefulinc.com/ns/doap#Version"],
    ),
    (
        &["service", "itservice"],
        &[
            "https://w3id.org/itsmo#ITService",
            "https://schema.org/Service",
        ],
    ),
    (
        &["configurationitem", "ci"],
        &["https://w3id.org/itsmo#ConfigurationItem"],
    ),
    (
        &["team", "organizationalunit", "organisationalunit"],
        &["http://www.w3.org/ns/org#OrganizationalUnit"],
    ),
    (
        &["monitor", "sensor"],
        &["http://www.w3.org/ns/sosa/Sensor"],
    ),
];

/// The curated class IRIs for a concept type, best first (empty when there are none).
pub fn synonym_classes(type_name: &str) -> &'static [&'static str] {
    let norm: String = type_name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    TYPE_SYNONYMS
        .iter()
        .find(|(names, _)| names.contains(&norm.as_str()))
        .map_or(&[], |(_, classes)| classes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::{BUILTINS, builtin_turtle};
    use crate::parse::{OntologyFormat, parse_ontology};

    #[test]
    fn lookups_normalise_the_type_name() {
        assert_eq!(
            synonym_classes("Attack Pattern"),
            [
                "http://w3id.org/sepses/vocab/ref/capec#CAPEC",
                "https://cyberterrain.org/ns/stones#AttackPattern"
            ]
        );
        assert_eq!(
            synonym_classes("weakness")[0],
            "http://w3id.org/sepses/vocab/ref/cwe#CWE"
        );
        assert_eq!(
            synonym_classes("Software License")[0],
            "http://www.ebi.ac.uk/swo/SWO_0000002"
        );
        assert_eq!(
            synonym_classes("SBOM"),
            ["https://spdx.org/rdf/3.0.1/terms/Software/Sbom"]
        );
        // SPDX's Vulnerability is a later candidate: a CVE record stays first.
        assert_eq!(
            synonym_classes("Vulnerability"),
            [
                "http://w3id.org/sepses/vocab/ref/cve#CVE",
                "https://cyberterrain.org/ns/stones#Vulnerability",
                "https://spdx.org/rdf/3.0.1/terms/Security/Vulnerability"
            ]
        );
        // A countermeasure is a D3FEND defensive technique first; a mitigation stays STIX/ATT&CK.
        assert_eq!(
            synonym_classes("Countermeasure")[0],
            "http://d3fend.mitre.org/ontologies/d3fend.owl#DefensiveTechnique"
        );
        assert_eq!(
            synonym_classes("mitigation")[0],
            "https://cyberterrain.org/ns/stones#CourseOfAction"
        );
        assert!(synonym_classes("Incident").is_empty());
    }

    /// Every curated class is a class of a built-in ontology.
    #[test]
    fn every_curated_class_is_a_builtin_class() {
        let infos: Vec<_> = BUILTINS
            .iter()
            .map(|b| {
                let text = builtin_turtle(b.name).expect("generate").expect("known");
                parse_ontology(&text, OntologyFormat::Turtle).expect("parse")
            })
            .collect();
        for (_, classes) in TYPE_SYNONYMS {
            for iri in *classes {
                assert!(
                    infos
                        .iter()
                        .any(|i| i.terms.get(*iri).is_some_and(|t| t.is_class())),
                    "{iri}"
                );
            }
        }
    }
}
