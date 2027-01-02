// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Built-in ontologies.
//!
//! Three kinds:
//!
//! - curated: `skos`, `dcterms`, `dcat`, `prov` and `schema` are small Turtle
//!   documents written for akb with the core terms of each vocabulary (official
//!   IRIs, labels and definitions). They derive from the upstream vocabularies, so
//!   each is under its upstream licence, stated in its header like a vendored one;
//! - generated: `okf` and `aixf` come from the embedded LinkML schemas at
//!   runtime, through [`akb_linkml::to_owl_turtle`];
//! - vendored: every other built-in is a third-party ontology copied
//!   unmodified (except for a provenance header, and where needed RDF/XML to
//!   Turtle conversion or a merge of modules into one document) by
//!   `docs/ontologies/vendor.sh`. Licences and the reasons for the selection
//!   are in `docs/ontologies/ANALYSIS.md`; attributions in `NOTICE`. The two
//!   large ones, `d3fend` and `swo`, are embedded gzip-compressed and
//!   decompressed on use.
//!
//! The header of every curated and vendored file carries an `SPDX-License-Identifier`
//! equal to [`Builtin::license`].

use std::io::Read;

use serde::Serialize;

use crate::{OntologyError, Result};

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
    /// Licence of a curated or vendored ontology: the SPDX licence expression of its file
    /// header (`LicenseRef-<name>` for a licence that is not on the SPDX License List).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<&'static str>,
    /// Where the vendored copy, or the specification of a curated subset, comes from.
    pub source: &'static str,
}

const fn curated(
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
        origin: BuiltinOrigin::Curated,
        license: Some(license),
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
pub const BUILTINS: [Builtin; 35] = [
    curated(
        "skos",
        "http://www.w3.org/2004/02/skos/core#",
        "SKOS Vocabulary (core)",
        "LicenseRef-W3C-Document-License",
        "https://www.w3.org/TR/skos-reference/",
    ),
    curated(
        "dcterms",
        "http://purl.org/dc/terms/",
        "DCMI Metadata Terms (core)",
        "CC-BY-4.0",
        "https://www.dublincore.org/specifications/dublin-core/dcmi-terms/",
    ),
    curated(
        "dcat",
        "http://www.w3.org/ns/dcat#",
        "Data Catalog Vocabulary (DCAT) 3 (core)",
        "CC-BY-4.0",
        "https://www.w3.org/TR/vocab-dcat-3/",
    ),
    curated(
        "prov",
        "http://www.w3.org/ns/prov#",
        "PROV-O (core)",
        "LicenseRef-W3C-Document-License",
        "https://www.w3.org/TR/prov-o/",
    ),
    curated(
        "schema",
        "https://schema.org/",
        "Schema.org (curated subset)",
        "CC-BY-SA-3.0",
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
    vendored(
        "d3fend",
        "http://d3fend.mitre.org/ontologies/d3fend.owl#",
        "MITRE D3FEND 1.7.0: a knowledge graph of cybersecurity countermeasures",
        "MIT AND LicenseRef-D3FEND-Terms-of-Use AND LicenseRef-MITRE-ATTACK-Terms-of-Use AND Apache-2.0 AND LicenseRef-Aerospace-SPARTA-Terms-of-Service AND LicenseRef-CWE-Terms-of-Use",
        "https://d3fend.mitre.org/ontologies/d3fend.ttl",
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
    // SWO classes are `swo:SWO_0000001` (software); licences `swo:license/SWO_1000005` (Apache-2.0).
    vendored(
        "swo",
        "http://www.ebi.ac.uk/swo/",
        "The Software Ontology (SWO) 2023-03-05",
        "CC-BY-4.0",
        "http://purl.obolibrary.org/obo/swo.owl",
    ),
    // SPDX 3 has one namespace per profile (`…/terms/Core/`, `…/terms/Software/`, …), so its
    // namespace is the common base and classes are named `spdx:Software/Package` or by full IRI.
    vendored(
        "spdx",
        "https://spdx.org/rdf/3.0.1/terms/",
        "System Package Data Exchange (SPDX) 3.0.1 model",
        "Community-Spec-1.0",
        "https://spdx.org/rdf/3.0.1/spdx-model.ttl",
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
        "W3C-20150513 AND OGC-1.0",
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
        "LicenseRef-W3C-Document-License",
        "https://www.w3.org/2006/vcard/ns.ttl",
    ),
    vendored(
        "odrl",
        "http://www.w3.org/ns/odrl/2/",
        "ODRL Vocabulary 2.2",
        "W3C-20150513",
        "https://www.w3.org/ns/odrl/2/ODRL22.ttl",
    ),
    vendored(
        "dqv",
        "http://www.w3.org/ns/dqv#",
        "Data Quality Vocabulary (DQV)",
        "LicenseRef-W3C-Document-License",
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

/// The built-ins embedded gzip-compressed (by `vendor.sh`, `gzip -n -9`): each is several MB of
/// Turtle, above the ~1 MB guideline for built-ins.
const COMPRESSED: [(&str, &[u8]); 2] = [
    ("d3fend", include_bytes!("../builtin/d3fend.ttl.gz")),
    ("swo", include_bytes!("../builtin/swo.ttl.gz")),
];

/// Decompress an embedded built-in; an error names its file.
fn gunzip(name: &str, gz: &[u8]) -> Result<String> {
    let mut text = String::new();
    flate2::read::GzDecoder::new(gz)
        .read_to_string(&mut text)
        .map_err(|source| OntologyError::Io {
            path: format!("embedded crates/ontology/builtin/{name}.ttl.gz"),
            source,
        })?;
    Ok(text)
}

/// The Turtle text of a built-in ontology; `None` for an unknown name.
pub fn builtin_turtle(name: &str) -> Result<Option<String>> {
    let Some(b) = builtin(name) else {
        return Ok(None);
    };
    if let Some((_, gz)) = COMPRESSED.iter().find(|(n, _)| *n == b.name) {
        return gunzip(b.name, gz).map(Some);
    }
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
        "spdx" => include_str!("../builtin/spdx.ttl"),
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
                b.origin != BuiltinOrigin::Generated,
                "{}",
                b.name
            );
            match b.origin {
                BuiltinOrigin::Generated => {}
                // UCO and SPDX span one namespace per module or profile under their base.
                _ if b.name == "uco" || b.name == "spdx" => assert!(
                    info.detected_namespace()
                        .is_some_and(|n| n.starts_with(b.namespace)),
                    "{}",
                    b.name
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
            if b.origin != BuiltinOrigin::Generated {
                assert!(text.starts_with("# "), "{}: provenance header", b.name);
            }
            if b.origin == BuiltinOrigin::Vendored {
                // Larger ontologies are embedded compressed; either way, at most 1 MiB each.
                let embedded = COMPRESSED
                    .iter()
                    .find(|(n, _)| *n == b.name)
                    .map_or(text.len(), |(_, gz)| gz.len());
                assert!(embedded <= 1_048_576, "{}: {embedded} bytes", b.name);
            }
        }
        assert!(builtin("nope").is_none());
        assert!(builtin_names().starts_with("skos, dcterms, "));
    }

    #[test]
    fn compressed_builtins_decompress_to_their_vendored_turtle() {
        for (name, gz) in COMPRESSED {
            assert_eq!(gz[..3], [0x1f, 0x8b, 8], "{name}: gzip, deflate");
            // `gzip -n`: no file name, no time stamp, so vendor.sh rebuilds it byte for byte.
            assert_eq!(gz[3] & 0x08, 0, "{name}: stored file name");
            assert_eq!(gz[4..8], [0, 0, 0, 0], "{name}: time stamp");
            let b = builtin(name).expect("registered");
            assert_eq!(b.origin, BuiltinOrigin::Vendored);
            let text = builtin_turtle(name).expect("decompress").expect("known");
            assert!(text.len() > 4 * gz.len(), "{name}: {} bytes", text.len());
            assert!(text.starts_with("# "), "{name}");
            assert!(text.contains(b.namespace), "{name}");
        }
        let err = gunzip("broken", b"not gzip").expect_err("not gzip");
        assert!(err.to_string().contains("broken.ttl.gz"), "{err}");
    }

    /// Identifiers from the SPDX License List that the built-ins use (checked against its v3.29.0
    /// JSON); every other identifier is a `LicenseRef-`.
    const SPDX_LISTED: [&str; 9] = [
        "Apache-2.0",
        "CC-BY-1.0",
        "CC-BY-4.0",
        "CC-BY-SA-3.0",
        "Community-Spec-1.0",
        "MIT",
        "OGC-1.0",
        "PDDL-1.0",
        "W3C-20150513",
    ];

    /// The header (the comment lines before the first blank line) of each curated and vendored
    /// file states its licence once as `SPDX-License-Identifier`, defines every `LicenseRef-` it
    /// uses, and the rest of the file states none.
    #[test]
    fn builtin_headers_carry_their_spdx_license_identifier() {
        let mut curated = 0;
        for b in BUILTINS
            .iter()
            .filter(|b| b.origin != BuiltinOrigin::Generated)
        {
            let license = b.license.expect("curated or vendored");
            curated += usize::from(b.origin == BuiltinOrigin::Curated);
            let text = builtin_turtle(b.name).expect("read").expect("known");
            let header: Vec<&str> = text.lines().take_while(|l| !l.is_empty()).collect();
            assert!(header.iter().all(|l| l.starts_with('#')), "{}", b.name);
            let tag = format!("# SPDX-License-Identifier: {license}");
            assert_eq!(
                header.iter().filter(|l| **l == tag).count(),
                1,
                "{}: {tag}",
                b.name
            );
            assert_eq!(
                text.matches("SPDX-License-Identifier:").count(),
                1,
                "{}",
                b.name
            );
            for id in license.split(' ').filter(|t| t.starts_with("LicenseRef-")) {
                let definition = format!("# {id}: ");
                assert!(
                    header.iter().any(|l| l.starts_with(&definition)),
                    "{}: {id} is not defined",
                    b.name
                );
            }
            for t in license.split(' ') {
                assert!(
                    t == "AND" || t.starts_with("LicenseRef-") || SPDX_LISTED.contains(&t),
                    "{}: {t}",
                    b.name
                );
            }
            // A curated file derives from its upstream vocabulary and is written by akb.
            if b.origin == BuiltinOrigin::Curated {
                assert!(
                    header.contains(
                        &"# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors"
                    ),
                    "{}",
                    b.name
                );
                assert!(
                    header
                        .iter()
                        .filter(|l| l.starts_with("# SPDX-FileCopyrightText: "))
                        .count()
                        >= 2,
                    "{}: upstream copyright holder",
                    b.name
                );
            }
        }
        assert_eq!(curated, 5);
    }

    /// The crate's `license` (Cargo.toml) is `Apache-2.0` for akb's code `AND` every SPDX License
    /// List identifier of the curated and vendored files; Cargo accepts only listed identifiers, so
    /// each `LicenseRef-` is defined in the crate README and, in the repository, in NOTICE instead.
    #[test]
    fn crate_license_covers_every_builtin_licence() {
        let crate_license: Vec<&str> = env!("CARGO_PKG_LICENSE").split(" AND ").collect();
        assert_eq!(crate_license[0], "Apache-2.0", "akb's own code");
        for id in &crate_license {
            assert!(
                SPDX_LISTED.contains(id),
                "not on the SPDX License List: {id}"
            );
        }
        let readme = include_str!("../README.md");
        // NOTICE is at the repository root, outside the published crate.
        let notice =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../NOTICE")).ok();
        let mut used = Vec::new();
        for (name, license) in BUILTINS
            .iter()
            .filter_map(|b| b.license.map(|l| (b.name, l)))
        {
            for id in license.split(" AND ") {
                used.push(id);
                if id.starts_with("LicenseRef-") {
                    assert!(
                        readme.contains(&format!("`{id}`: ")),
                        "{name}: {id} in README.md"
                    );
                    if let Some(notice) = &notice {
                        assert!(
                            notice.contains(&format!("- {id}: ")),
                            "{name}: {id} in NOTICE"
                        );
                    }
                } else {
                    assert!(crate_license.contains(&id), "{name}: {id}");
                }
            }
        }
        // And names nothing that no built-in uses.
        for id in &crate_license[1..] {
            assert!(used.contains(id), "unused: {id}");
        }
    }

    /// Every upstream triple survives vendoring (`rapper -c` on d3fend.ttl and swo.owl). SWO is
    /// stored as N-Triples because rapper's Turtle writer drops the 79 `rdf:type swrl:AtomList`
    /// triples of its SWRL rule lists.
    #[test]
    fn compressed_builtins_keep_every_upstream_triple() {
        for (name, upstream) in [("d3fend", 47_824), ("swo", 34_428)] {
            let text = builtin_turtle(name).expect("decompress").expect("known");
            let info = parse_ontology(&text, OntologyFormat::Turtle).expect("parse");
            assert_eq!(info.triples.len(), upstream, "{name}");
        }
    }
}
