// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The vendored built-in ontologies: each parses, imports without a network, maps a type that
//! survives a reopen, and gives full coverage; suggestions use their classes.

use std::fs;
use std::path::Path;

use akb_ontology::{BUILTINS, BuiltinOrigin, MappingStatus, OntologyManager, TermKind};

/// One vendored built-in: classes and a property it must define, and a type to map.
struct Case {
    name: &'static str,
    namespace: &'static str,
    classes: &'static [&'static str],
    property: Option<&'static str>,
    map: (&'static str, &'static str),
}

const CASES: &[Case] = &[
    Case {
        name: "cwe",
        namespace: "http://w3id.org/sepses/vocab/ref/cwe#",
        classes: &["cwe:CWE", "cwe:PotentialMitigation", "cwe:DetectionMethod"],
        property: Some("cwe:abstraction"),
        map: ("Weakness", "cwe:CWE"),
    },
    Case {
        name: "capec",
        namespace: "http://w3id.org/sepses/vocab/ref/capec#",
        classes: &["capec:CAPEC", "capec:Mitigation", "capec:ExecutionFlow"],
        property: Some("capec:attackStep"),
        map: ("AttackPattern", "capec:CAPEC"),
    },
    Case {
        name: "cve",
        namespace: "http://w3id.org/sepses/vocab/ref/cve#",
        classes: &["cve:CVE", "cve:VulnerableConfiguration"],
        property: Some("cve:hasCWE"),
        map: ("Vulnerability", "cve:CVE"),
    },
    Case {
        name: "cvss",
        namespace: "http://w3id.org/sepses/vocab/ref/cvss#",
        classes: &["cvss:CVSS", "cvss:CVSS3BaseMetric", "cvss:CVSS2BaseMetric"],
        property: Some("cvss:attackVector"),
        map: ("Severity Score", "cvss:CVSS3BaseMetric"),
    },
    Case {
        name: "attack",
        namespace: "http://w3id.org/sepses/vocab/ref/attack#",
        classes: &[
            "attack:Technique",
            "attack:Tactic",
            "attack:Mitigation",
            "attack:AdversaryGroup",
        ],
        property: Some("attack:accomplishesTactic"),
        map: ("Technique", "attack:Technique"),
    },
    Case {
        name: "uco",
        namespace: "https://ontology.unifiedcyberontology.org/uco/",
        classes: &[
            "uco:core/UcoObject",
            "uco:tool/Tool",
            "uco:identity/Person",
            "uco:action/Action",
        ],
        property: Some("uco:configuration/itemName"),
        map: ("Tool", "uco:tool/Tool"),
    },
    Case {
        name: "case",
        namespace: "https://ontology.caseontology.org/case/investigation/",
        classes: &[
            "case:Investigation",
            "case:InvestigativeAction",
            "case:ProvenanceRecord",
        ],
        property: Some("case:focus"),
        map: ("Investigation", "case:Investigation"),
    },
    Case {
        name: "stix",
        namespace: "https://cyberterrain.org/ns/stones#",
        classes: &[
            "stix:AttackPattern",
            "stix:Vulnerability",
            "stix:ThreatActor",
            "stix:Malware",
            "stix:Indicator",
            "stix:CourseOfAction",
        ],
        property: Some("stix:accountCreated"),
        map: ("Indicator", "stix:Indicator"),
    },
    Case {
        name: "d3fend",
        namespace: "http://d3fend.mitre.org/ontologies/d3fend.owl#",
        classes: &[
            "d3fend:DefensiveTechnique",
            "d3fend:OffensiveTechnique",
            "d3fend:DigitalArtifact",
            "d3fend:DefensiveTactic",
        ],
        property: Some("d3fend:counters"),
        map: ("Countermeasure", "d3fend:DefensiveTechnique"),
    },
    Case {
        name: "oslc",
        namespace: "http://open-services.net/ns/core#",
        classes: &["oslc:ServiceProvider", "oslc:Discussion", "oslc:Comment"],
        property: Some("oslc:partOfDiscussion"),
        map: ("Discussion", "oslc:Discussion"),
    },
    Case {
        name: "oslc_cm",
        namespace: "http://open-services.net/ns/cm#",
        classes: &[
            "oslc_cm:ChangeRequest",
            "oslc_cm:Defect",
            "oslc_cm:Task",
            "oslc_cm:Enhancement",
        ],
        property: Some("oslc_cm:affectedByDefect"),
        map: ("ChangeRequest", "oslc_cm:ChangeRequest"),
    },
    Case {
        name: "oslc_qm",
        namespace: "http://open-services.net/ns/qm#",
        classes: &["oslc_qm:TestCase", "oslc_qm:TestResult", "oslc_qm:TestPlan"],
        property: Some("oslc_qm:executesTestScript"),
        map: ("TestCase", "oslc_qm:TestCase"),
    },
    Case {
        name: "oslc_rm",
        namespace: "http://open-services.net/ns/rm#",
        classes: &["oslc_rm:Requirement", "oslc_rm:RequirementCollection"],
        property: Some("oslc_rm:constrainedBy"),
        map: ("Requirement", "oslc_rm:Requirement"),
    },
    Case {
        name: "oslc_config",
        namespace: "http://open-services.net/ns/config#",
        classes: &[
            "oslc_config:Baseline",
            "oslc_config:Stream",
            "oslc_config:ChangeSet",
        ],
        property: Some("oslc_config:baselineOfStream"),
        map: ("Baseline", "oslc_config:Baseline"),
    },
    Case {
        name: "oslc_am",
        namespace: "http://open-services.net/ns/am#",
        classes: &["oslc_am:Resource", "oslc_am:LinkType"],
        property: None,
        map: ("Architecture Element", "oslc_am:Resource"),
    },
    Case {
        name: "oslc_auto",
        namespace: "http://open-services.net/ns/auto#",
        classes: &[
            "oslc_auto:AutomationPlan",
            "oslc_auto:AutomationRequest",
            "oslc_auto:AutomationResult",
        ],
        property: Some("oslc_auto:executesAutomationPlan"),
        map: ("AutomationPlan", "oslc_auto:AutomationPlan"),
    },
    Case {
        name: "itsmo",
        namespace: "https://w3id.org/itsmo#",
        classes: &[
            "itsmo:ConfigurationItem",
            "itsmo:ITService",
            "itsmo:Deployment",
        ],
        property: Some("itsmo:builtFrom"),
        map: ("ConfigurationItem", "itsmo:ConfigurationItem"),
    },
    Case {
        name: "doap",
        namespace: "http://usefulinc.com/ns/doap#",
        classes: &["doap:Project", "doap:Version", "doap:GitRepository"],
        property: Some("doap:maintainer"),
        map: ("Project", "doap:Project"),
    },
    Case {
        name: "adms",
        namespace: "http://www.w3.org/ns/adms#",
        classes: &["adms:Asset", "adms:AssetDistribution", "adms:Identifier"],
        property: Some("adms:identifier"),
        map: ("Asset", "adms:Asset"),
    },
    // SWO classes have opaque identifiers: SWO_0000001 is "software", SWO_0000002 "licence".
    Case {
        name: "swo",
        namespace: "http://www.ebi.ac.uk/swo/",
        classes: &[
            "swo:SWO_0000001",
            "swo:SWO_0000002",
            "swo:license/SWO_1000005",
        ],
        property: Some("swo:SWO_9001002"),
        map: ("Software", "swo:SWO_0000001"),
    },
    // SPDX 3 classes sit under one namespace per profile: `spdx:Software/Package`.
    Case {
        name: "spdx",
        namespace: "https://spdx.org/rdf/3.0.1/terms/",
        classes: &[
            "spdx:Software/Package",
            "spdx:Software/Sbom",
            "spdx:Core/Element",
            "spdx:Build/Build",
            "spdx:Security/Vulnerability",
            "spdx:ExpandedLicensing/License",
        ],
        property: Some("spdx:Software/packageVersion"),
        map: ("Package", "spdx:Software/Package"),
    },
    Case {
        name: "time",
        namespace: "http://www.w3.org/2006/time#",
        classes: &["time:Interval", "time:Instant", "time:Duration"],
        property: Some("time:before"),
        map: ("Interval", "time:Interval"),
    },
    Case {
        name: "sosa",
        namespace: "http://www.w3.org/ns/sosa/",
        classes: &["sosa:Observation", "sosa:Sensor", "sosa:Platform"],
        property: Some("sosa:hasResult"),
        map: ("Observation", "sosa:Observation"),
    },
    Case {
        name: "org",
        namespace: "http://www.w3.org/ns/org#",
        classes: &[
            "org:Organization",
            "org:OrganizationalUnit",
            "org:Membership",
        ],
        property: Some("org:hasMember"),
        map: ("Team", "org:OrganizationalUnit"),
    },
    Case {
        name: "foaf",
        namespace: "http://xmlns.com/foaf/0.1/",
        classes: &["foaf:Person", "foaf:Organization", "foaf:Project"],
        property: Some("foaf:account"),
        map: ("Person", "foaf:Person"),
    },
    Case {
        name: "vcard",
        namespace: "http://www.w3.org/2006/vcard/ns#",
        classes: &["vcard:Individual", "vcard:Organization", "vcard:Address"],
        property: Some("vcard:adr"),
        map: ("Contact", "vcard:Individual"),
    },
    Case {
        name: "odrl",
        namespace: "http://www.w3.org/ns/odrl/2/",
        classes: &["odrl:Policy", "odrl:Permission", "odrl:Prohibition"],
        property: Some("odrl:permission"),
        map: ("Policy", "odrl:Policy"),
    },
    Case {
        name: "dqv",
        namespace: "http://www.w3.org/ns/dqv#",
        classes: &["dqv:QualityMeasurement", "dqv:Metric", "dqv:Dimension"],
        property: Some("dqv:computedOn"),
        map: ("Metric", "dqv:Metric"),
    },
];

/// A bundle with one concept of each type.
fn bundle_with_types(root: &Path, types: &[&str]) {
    for (i, t) in types.iter().enumerate() {
        let dir = root.join("concepts");
        fs::create_dir_all(&dir).expect("mkdir");
        fs::write(
            dir.join(format!("c{i}.md")),
            format!("---\ntype: {t}\ntitle: A {t}\ndescription: An example {t}.\n---\n\nBody.\n"),
        )
        .expect("write concept");
    }
}

#[test]
fn every_vendored_builtin_has_a_case() {
    let vendored: Vec<&str> = BUILTINS
        .iter()
        .filter(|b| b.origin == BuiltinOrigin::Vendored)
        .map(|b| b.name)
        .collect();
    let cases: Vec<&str> = CASES.iter().map(|c| c.name).collect();
    assert_eq!(vendored, cases);
}

#[test]
fn each_vendored_builtin_imports_maps_and_covers() {
    for case in CASES {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("b");
        bundle_with_types(&root, &[case.map.0]);
        let mut mgr = OntologyManager::open(&root).expect("open");
        let s = mgr
            .import(case.name, None, None)
            .unwrap_or_else(|e| panic!("{}: {e}", case.name));
        assert_eq!(
            (s.prefix.as_str(), s.iri.as_str()),
            (case.name, case.namespace)
        );
        assert!(s.error.is_none() && s.classes >= 2, "{}: {s:?}", case.name);
        assert!(
            root.join(format!(".okf/ontologies/{}.ttl", case.name))
                .is_file()
        );
        for class in case.classes {
            let iri = mgr.expand(class).expect("registered prefix");
            let (prefix, term) = mgr
                .lookup(&iri)
                .unwrap_or_else(|| panic!("{}: no {class}", case.name));
            assert_eq!(prefix, case.name);
            assert!(term.is_class(), "{class} is not a class");
        }
        if let Some(p) = case.property {
            let iri = mgr.expand(p).expect("registered prefix");
            let term = mgr.lookup(&iri).map(|(_, t)| t);
            assert_eq!(
                term.and_then(|t| t.kind),
                Some(TermKind::Property),
                "{}: {p}",
                case.name
            );
        }

        let (type_name, class) = case.map;
        let m = mgr.map(type_name, class, false).expect("map");
        assert!(m.known && !m.deprecated, "{}: {m:?}", case.name);
        let reopened = OntologyManager::open(&root).expect("reopen");
        assert_eq!(
            reopened.class_iri_for_type(type_name),
            Some(m.class_iri.clone())
        );
        assert!(m.class_iri.starts_with(case.namespace));

        let bundle = akb_okf::fs::load(&root).expect("load");
        let rep = reopened.check(&bundle);
        assert_eq!(rep.unmapped_count, 0, "{}", case.name);
        assert_eq!(rep.coverage_pct, 100.0, "{}", case.name);
        assert!(
            rep.types.iter().all(|t| t.status == MappingStatus::Mapped),
            "{}: {rep:?}",
            case.name
        );
    }
}

#[test]
fn all_builtins_together_cover_every_mapped_type() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("b");
    let types: Vec<&str> = CASES.iter().map(|c| c.map.0).collect();
    bundle_with_types(&root, &types);
    let mut mgr = OntologyManager::open(&root).expect("open");
    for b in BUILTINS {
        mgr.import(b.name, None, None)
            .unwrap_or_else(|e| panic!("{}: {e}", b.name));
    }
    assert_eq!(mgr.list().len(), BUILTINS.len());
    assert!(mgr.list().iter().all(|o| o.error.is_none()));
    for c in CASES {
        mgr.map(c.map.0, c.map.1, false).expect("map");
    }
    let bundle = akb_okf::fs::load(&root).expect("load");
    let rep = OntologyManager::open(&root).expect("reopen").check(&bundle);
    assert_eq!(rep.types.len(), CASES.len());
    assert_eq!(rep.coverage_pct, 100.0, "{rep:?}");
}

#[test]
fn suggestions_use_the_new_builtins() {
    let expected = [
        ("Vulnerability", "cve:CVE"),
        ("Weakness", "cwe:CWE"),
        ("AttackPattern", "capec:CAPEC"),
        ("Technique", "attack:Technique"),
        ("ChangeRequest", "oslc_cm:ChangeRequest"),
        ("Defect", "oslc_cm:Defect"),
        ("Requirement", "oslc_rm:Requirement"),
        ("TestCase", "oslc_qm:TestCase"),
        ("ConfigurationItem", "itsmo:ConfigurationItem"),
        ("Service", "itsmo:ITService"),
        ("Observation", "sosa:Observation"),
        ("Release", "doap:Version"),
        ("Countermeasure", "d3fend:DefensiveTechnique"),
        ("Defensive Technique", "d3fend:DefensiveTechnique"),
        ("Offensive Technique", "d3fend:OffensiveTechnique"),
        ("Digital Artifact", "d3fend:DigitalArtifact"),
        ("Artifact", "d3fend:DigitalArtifact"),
        ("Mitigation", "stix:CourseOfAction"),
        ("Software", "swo:SWO_0000001"),
        ("License", "swo:SWO_0000002"),
        // SPDX classes are shown as full IRIs: a CURIE local name cannot contain `/`.
        (
            "Package",
            "https://spdx.org/rdf/3.0.1/terms/Software/Package",
        ),
        ("SBOM", "https://spdx.org/rdf/3.0.1/terms/Software/Sbom"),
        ("Build", "https://spdx.org/rdf/3.0.1/terms/Build/Build"),
    ];
    // Any of these is a good first choice.
    let expected_any = [
        (
            "Organization",
            &[
                "org:Organization",
                "foaf:Organization",
                "vcard:Organization",
            ][..],
        ),
        ("Person", &["foaf:Person", "vcard:Individual"][..]),
        ("Policy", &["odrl:Policy"][..]),
        ("Project", &["doap:Project", "foaf:Project"][..]),
    ];
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("b");
    let mut types: Vec<&str> = expected.iter().map(|(t, _)| *t).collect();
    types.extend(expected_any.iter().map(|(t, _)| *t));
    types.push("Incident");
    bundle_with_types(&root, &types);
    let mut mgr = OntologyManager::open(&root).expect("open");
    for b in BUILTINS
        .iter()
        .filter(|b| b.origin == BuiltinOrigin::Vendored)
    {
        mgr.import(b.name, None, None).expect("import");
    }
    let bundle = akb_okf::fs::load(&root).expect("load");
    let first = |t: &str| {
        let s = mgr.suggest(&bundle, Some(t), 5);
        let c = s[0].candidates.first().cloned();
        (c, s)
    };
    for (t, class) in expected {
        let (c, s) = first(t);
        assert_eq!(c.map(|c| c.curie), Some(class.to_string()), "{t}: {s:#?}");
    }
    for (t, classes) in expected_any {
        let (c, s) = first(t);
        let c = c.map(|c| c.curie).unwrap_or_default();
        assert!(classes.contains(&c.as_str()), "{t}: {s:#?}");
    }
    // No open ontology defines an ITIL Incident: nothing scores like a match.
    let (c, s) = first("Incident");
    assert!(c.is_none_or(|c| c.score < 1.0), "{s:#?}");
    // A class several ontologies declare (schema:Service in ITSMO) is listed once.
    let all = mgr.suggest(&bundle, Some("Service"), 0);
    let mut iris: Vec<&str> = all[0].candidates.iter().map(|c| c.iri.as_str()).collect();
    let n = iris.len();
    iris.sort_unstable();
    iris.dedup();
    assert_eq!(iris.len(), n);
}
