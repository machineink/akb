//! Built-in ontologies.
//!
//! Three kinds:
//!
//! - curated: `skos`, `dcterms`, `dcat`, `prov` and `schema` are small Turtle
//!   documents written for akb with the core terms of each vocabulary (official
//!   IRIs, labels and definitions);
//! - generated: `okf` and `aixf` come from the embedded LinkML schemas at
//!   runtime, through [`akb_linkml::to_owl_turtle`];
//! - vendored: every other built-in is a third-party ontology copied
//!   unmodified (except for a provenance header, and where needed RDF/XML to
//!   Turtle conversion or a merge of modules into one document) by
//!   `docs/ontologies/vendor.sh`. Licences and the reasons for the selection
//!   are in `docs/ontologies/ANALYSIS.md`; attributions in `NOTICE`.

use serde::Serialize;

use crate::Result;

/// How a built-in ontology is produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BuiltinOrigin {
    /// A core subset written for akb.
    Curated,
    /// Generated from an embedded LinkML schema.
    Generated,
    /// A third-party ontology copied into akb.
    Vendored,
}

/// A built-in ontology.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Builtin {
    /// Name accepted by `import` (also the default prefix).
    pub name: &'static str,
    /// Namespace IRI.
    pub namespace: &'static str,
    /// Title.
    pub title: &'static str,
    /// How it is produced.
    pub origin: BuiltinOrigin,
    /// Licence of a vendored ontology (SPDX identifier where one exists).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<&'static str>,
    /// Where the vendored copy, or the specification of a curated subset, comes from.
    pub source: &'static str,
}

const fn curated(
    name: &'static str,
    namespace: &'static str,
    title: &'static str,
    source: &'static str,
) -> Builtin {
    Builtin {
        name,
        namespace,
        title,
        origin: BuiltinOrigin::Curated,
        license: None,
        source,
    }
}

const fn vendored(
    name: &'static str,
    namespace: &'static str,
    title: &'static str,
    license: &'static str,
    source: &'static str,
) -> Builtin {
    Builtin {
        name,
        namespace,
        title,
        origin: BuiltinOrigin::Vendored,
        license: Some(license),
        source,
    }
}

const SEPSES: &str =
    "https://github.com/sepses/vocab/tree/f5e18a785c0c4d8f5b9717dc1f69e4d274a9ba53/ref";
const OSLC: &str = "https://docs.oasis-open-projects.org/oslc-op";

/// Every built-in ontology.
pub const BUILTINS: [Builtin; 32] = [
    curated(
        "skos",
        "http://www.w3.org/2004/02/skos/core#",
        "SKOS Vocabulary (core)",
        "https://www.w3.org/TR/skos-reference/",
    ),
    curated(
        "dcterms",
        "http://purl.org/dc/terms/",
        "DCMI Metadata Terms (core)",
        "https://www.dublincore.org/specifications/dublin-core/dcmi-terms/",
    ),
    curated(
        "dcat",
        "http://www.w3.org/ns/dcat#",
        "Data Catalog Vocabulary (DCAT) 3 (core)",
        "https://www.w3.org/TR/vocab-dcat-3/",
    ),
    curated(
        "prov",
        "http://www.w3.org/ns/prov#",
        "PROV-O (core)",
        "https://www.w3.org/TR/prov-o/",
    ),
    curated(
        "schema",
        "https://schema.org/",
        "Schema.org (curated subset)",
        "https://schema.org/",
    ),
    Builtin {
        name: "okf",
        namespace: "https://w3id.org/okf/ns#",
        title: "Open Knowledge Format (OKF) v0.3",
        origin: BuiltinOrigin::Generated,
        license: None,
        source: "the embedded OKF LinkML schema",
    },
    Builtin {
        name: "aixf",
        namespace: "https://w3id.org/ai-xf/ns#",
        title: "AI eXchange Format (AI-XF) v0.6.2",
        origin: BuiltinOrigin::Generated,
        license: None,
        source: "the embedded AI-XF LinkML schema",
    },
    // Security.
    vendored(
        "cwe",
        "http://w3id.org/sepses/vocab/ref/cwe#",
        "SEPSES CWE vocabulary 2.0.0 (Common Weakness Enumeration schema)",
        "CC-BY-4.0",
        SEPSES,
    ),
    vendored(
        "capec",
        "http://w3id.org/sepses/vocab/ref/capec#",
        "SEPSES CAPEC vocabulary 2.0.0 (Common Attack Pattern Enumeration and Classification schema)",
        "CC-BY-4.0",
        SEPSES,
    ),
    vendored(
        "cve",
        "http://w3id.org/sepses/vocab/ref/cve#",
        "SEPSES CVE vocabulary 2.0.0 (Common Vulnerabilities and Exposures schema)",
        "CC-BY-4.0",
        SEPSES,
    ),
    vendored(
        "cvss",
        "http://w3id.org/sepses/vocab/ref/cvss#",
        "SEPSES CVSS vocabulary 2.0.0 (CVSS v2 and v3 metrics)",
        "CC-BY-4.0",
        SEPSES,
    ),
    vendored(
        "attack",
        "http://w3id.org/sepses/vocab/ref/attack#",
        "SEPSES ATT&CK vocabulary 2.0.0 (MITRE ATT&CK schema)",
        "CC-BY-4.0",
        SEPSES,
    ),
    // UCO and CASE span one namespace per module (`…/uco/core/`, `…/uco/observable/`, …),
    // so their namespace is the common base and classes are named `uco:core/UcoObject`
    // or by full IRI.
    vendored(
        "uco",
        "https://ontology.unifiedcyberontology.org/uco/",
        "Unified Cyber Ontology (UCO) 1.5.0, all modules",
        "Apache-2.0",
        "https://github.com/ucoProject/UCO/tree/1.5.0/ontology",
    ),
    vendored(
        "case",
        "https://ontology.caseontology.org/case/investigation/",
        "Cyber-investigation Analysis Standard Expression (CASE) 1.5.0",
        "Apache-2.0",
        "https://github.com/casework/CASE/tree/1.5.0/ontology",
    ),
    vendored(
        "stix",
        "https://cyberterrain.org/ns/stones#",
        "STONES 0.3.1: STIX 2.1 in OWL 2",
        "MIT",
        "https://github.com/Cyber-Terrain-Ontology/stones/blob/v0.3.1/ontologies/stones-merged.ttl",
    ),
    // IT service management and the software lifecycle (OASIS OSLC).
    vendored(
        "oslc",
        "http://open-services.net/ns/core#",
        "OSLC Core Vocabulary 3.0",
        "Apache-2.0",
        OSLC,
    ),
    vendored(
        "oslc_cm",
        "http://open-services.net/ns/cm#",
        "OSLC Change Management Vocabulary 3.0",
        "Apache-2.0",
        OSLC,
    ),
    vendored(
        "oslc_qm",
        "http://open-services.net/ns/qm#",
        "OSLC Quality Management Vocabulary 2.1",
        "Apache-2.0",
        OSLC,
    ),
    vendored(
        "oslc_rm",
        "http://open-services.net/ns/rm#",
        "OSLC Requirements Management Vocabulary 2.1",
        "Apache-2.0",
        OSLC,
    ),
    vendored(
        "oslc_config",
        "http://open-services.net/ns/config#",
        "OSLC Configuration Management Vocabulary 1.0",
        "Apache-2.0",
        OSLC,
    ),
    vendored(
        "oslc_am",
        "http://open-services.net/ns/am#",
        "OSLC Architecture Management Vocabulary 3.0",
        "Apache-2.0",
        OSLC,
    ),
    vendored(
        "oslc_auto",
        "http://open-services.net/ns/auto#",
        "OSLC Automation Vocabulary 2.1 (PSD01 draft)",
        "Apache-2.0",
        OSLC,
    ),
    vendored(
        "itsmo",
        "https://w3id.org/itsmo#",
        "IT Service Management Ontology (ITSMO) v2.0.0-RC.6 (draft)",
        "CC-BY-4.0",
        "https://itsmo-efe4e5.gitlab.io/",
    ),
    // Software projects and assets.
    vendored(
        "doap",
        "http://usefulinc.com/ns/doap#",
        "Description of a Project (DOAP)",
        "Apache-2.0",
        "https://github.com/ewilderj/doap/blob/d164b82d38f7636fe78ff1ef025ef7502fb8538e/schema/doap.rdf",
    ),
    vendored(
        "adms",
        "http://www.w3.org/ns/adms#",
        "Asset Description Metadata Schema (ADMS) 2.0",
        "CC-BY-4.0",
        "https://www.w3.org/ns/adms.ttl",
    ),
    // Cross-cutting W3C vocabularies.
    vendored(
        "time",
        "http://www.w3.org/2006/time#",
        "Time Ontology in OWL (OWL-Time)",
        "CC-BY-4.0",
        "https://github.com/w3c/sdw-time/blob/8b5b456f1b8c739418d3e7c8dab5057ae3dc20ae/rdf/time.ttl",
    ),
    vendored(
        "sosa",
        "http://www.w3.org/ns/sosa/",
        "Sensor, Observation, Sample, and Actuator (SOSA) Ontology (2017)",
        "W3C-20150513",
        "https://www.w3.org/ns/sosa/",
    ),
    vendored(
        "org",
        "http://www.w3.org/ns/org#",
        "The Organization Ontology (W3C ORG)",
        "PDDL-1.0",
        "https://www.w3.org/ns/org.ttl",
    ),
    vendored(
        "foaf",
        "http://xmlns.com/foaf/0.1/",
        "Friend of a Friend (FOAF) 0.99",
        "CC-BY-1.0",
        "http://xmlns.com/foaf/spec/index.rdf",
    ),
    vendored(
        "vcard",
        "http://www.w3.org/2006/vcard/ns#",
        "vCard Ontology (W3C)",
        "W3C Document License",
        "https://www.w3.org/2006/vcard/ns.ttl",
    ),
    vendored(
        "odrl",
        "http://www.w3.org/ns/odrl/2/",
        "ODRL Vocabulary 2.2",
        "W3C Document License",
        "https://www.w3.org/ns/odrl/2/ODRL22.ttl",
    ),
    vendored(
        "dqv",
        "http://www.w3.org/ns/dqv#",
        "Data Quality Vocabulary (DQV)",
        "W3C Document License",
        "https://www.w3.org/ns/dqv.ttl",
    ),
];

/// Look up a built-in by name (case-insensitive).
pub fn builtin(name: &str) -> Option<Builtin> {
    BUILTINS
        .iter()
        .copied()
        .find(|b| b.name.eq_ignore_ascii_case(name.trim()))
}

/// The built-in names, comma-separated (for messages and help).
pub fn builtin_names() -> String {
    BUILTINS.map(|b| b.name).join(", ")
}

/// The Turtle text of a built-in ontology; `None` for an unknown name.
pub fn builtin_turtle(name: &str) -> Result<Option<String>> {
    let Some(b) = builtin(name) else {
        return Ok(None);
    };
    let text = match b.name {
        "okf" => return Ok(Some(akb_linkml::to_owl_turtle(&akb_linkml::okf_view()?))),
        "aixf" => return Ok(Some(akb_linkml::to_owl_turtle(&akb_linkml::aixf_view()?))),
        "skos" => include_str!("../builtin/skos.ttl"),
        "dcterms" => include_str!("../builtin/dcterms.ttl"),
        "dcat" => include_str!("../builtin/dcat.ttl"),
        "prov" => include_str!("../builtin/prov.ttl"),
        "schema" => include_str!("../builtin/schema.ttl"),
        "cwe" => include_str!("../builtin/cwe.ttl"),
        "capec" => include_str!("../builtin/capec.ttl"),
        "cve" => include_str!("../builtin/cve.ttl"),
        "cvss" => include_str!("../builtin/cvss.ttl"),
        "attack" => include_str!("../builtin/attack.ttl"),
        "uco" => include_str!("../builtin/uco.ttl"),
        "case" => include_str!("../builtin/case.ttl"),
        "stix" => include_str!("../builtin/stix.ttl"),
        "oslc" => include_str!("../builtin/oslc.ttl"),
        "oslc_cm" => include_str!("../builtin/oslc_cm.ttl"),
        "oslc_qm" => include_str!("../builtin/oslc_qm.ttl"),
        "oslc_rm" => include_str!("../builtin/oslc_rm.ttl"),
        "oslc_config" => include_str!("../builtin/oslc_config.ttl"),
        "oslc_am" => include_str!("../builtin/oslc_am.ttl"),
        "oslc_auto" => include_str!("../builtin/oslc_auto.ttl"),
        "itsmo" => include_str!("../builtin/itsmo.ttl"),
        "doap" => include_str!("../builtin/doap.ttl"),
        "adms" => include_str!("../builtin/adms.ttl"),
        "time" => include_str!("../builtin/time.ttl"),
        "sosa" => include_str!("../builtin/sosa.ttl"),
        "org" => include_str!("../builtin/org.ttl"),
        "foaf" => include_str!("../builtin/foaf.ttl"),
        "vcard" => include_str!("../builtin/vcard.ttl"),
        "odrl" => include_str!("../builtin/odrl.ttl"),
        "dqv" => include_str!("../builtin/dqv.ttl"),
        other => unreachable!("built-in `{other}` has no Turtle source"),
    };
    Ok(Some(text.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{OntologyFormat, parse_ontology};

    #[test]
    fn every_builtin_parses_and_matches_its_namespace() {
        for b in BUILTINS {
            let text = builtin_turtle(b.name).expect("generate").expect("known");
            let info = parse_ontology(&text, OntologyFormat::Turtle)
                .unwrap_or_else(|e| panic!("{}: {e}", b.name));
            let classes = info.classes().count();
            assert!(classes >= 2, "{}: {classes} classes", b.name);
            assert!(
                info.terms
                    .keys()
                    .filter(|k| k.starts_with(b.namespace))
                    .count()
                    * 2
                    > info.terms.len(),
                "{}",
                b.name
            );
            assert_eq!(
                b.license.is_some(),
                b.origin == BuiltinOrigin::Vendored,
                "{}",
                b.name
            );
            match b.origin {
                BuiltinOrigin::Generated => {}
                // UCO spans one namespace per module under its base.
                _ if b.name == "uco" => assert!(
                    info.detected_namespace()
                        .is_some_and(|n| n.starts_with(b.namespace)),
                    "uco"
                ),
                BuiltinOrigin::Curated | BuiltinOrigin::Vendored => {
                    assert_eq!(
                        info.detected_namespace().as_deref(),
                        Some(b.namespace),
                        "{}",
                        b.name
                    );
                }
            }
            if b.origin == BuiltinOrigin::Curated {
                assert!(
                    classes >= 4 && info.terms.len() >= 30,
                    "{}: {} terms",
                    b.name,
                    info.terms.len()
                );
            }
            if b.origin == BuiltinOrigin::Vendored {
                assert!(text.starts_with("# "), "{}: provenance header", b.name);
                assert!(text.len() <= 1_048_576, "{}: {} bytes", b.name, text.len());
            }
        }
        assert!(builtin("nope").is_none());
        assert!(builtin_names().starts_with("skos, dcterms, "));
    }
}
