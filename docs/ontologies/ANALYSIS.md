# Default ontologies for akb: analysis and selection

This document records which third-party ontologies akb ships as **built-ins** (embedded in the
binary and registered with `akb ontology import <bundle> <name>`), which ones it leaves to be
**imported by URL** (downloaded by the user, then imported as a file), and which ones it
**rejects**, with the evidence for each decision.

## Contents

- [Inclusion rules](#inclusion-rules)
- [Method](#method)
- [SPDX licence identifiers](#spdx-licence-identifiers)
- [Curated built-ins](#curated-built-ins)
- [Ranked summary](#ranked-summary)
- [Security](#security)
- [IT service management and the software lifecycle](#it-service-management-and-the-software-lifecycle)
- [Software packaging and development](#software-packaging-and-development)
- [Automation and workflow](#automation-and-workflow)
- [Cross-cutting vocabularies](#cross-cutting-vocabularies)
- [Known gaps](#known-gaps)
- [Recommended follow-up: an akb-native `itsm` vocabulary](#recommended-follow-up-an-akb-native-itsm-vocabulary)
- [Importing the URL-only ontologies](#importing-the-url-only-ontologies)
- [Verification of the built-ins](#verification-of-the-built-ins)

## Inclusion rules

A built-in must have:

1. **An open licence that allows redistribution:** CC0, CC-BY, Apache-2.0, MIT, BSD or a W3C
   licence. Public-domain dedications such as PDDL count with CC0.
2. **A published RDF/OWL/SKOS form that is maintained, or stable and standardised.**
3. **At most about 1 MB of Turtle.**

Two built-ins are exceptions to rule 3: **MITRE D3FEND** (`d3fend`) and the **Software Ontology**
(`swo`) are included at the maintainer's direction, above the ~1 MB guideline, and embedded
gzip-compressed (835,626 and 332,503 bytes in the binary).

One built-in is an exception to rule 1: **SPDX 3.0.1** (`spdx`) is licensed Community-Spec-1.0,
which the maintainer accepted for it. akb uses the file under the licence's copyright terms
(section 1) and gives the attribution section 1.2 requires in the file's header; it does not opt
into the section 2 patent terms, so the licence text is kept out of the repository root and no
`Notices.md` is filed (Community-Spec-1.0 section 2.1.3).

These rules apply to the vendored built-ins. The curated `schema` subset predates them and is
licensed CC-BY-SA-3.0, as Schema.org is; see [Curated built-ins](#curated-built-ins).

Anything else is *importable by URL only* (it fails a rule but is useful and legally usable by the
person who downloads it) or *rejected* (unclear or incompatible licence, no RDF, off-topic or
abandoned). Security and IT service management were weighted highest, because they are the
domains akb users asked for and the ones with the fewest open vocabularies.

## Method

- **Access date.** Every source was accessed on **2027-01-02** (the session clock). Each
  candidate section ends with its sources; all of them carry that access date.
- **Research.** Four research passes covered security, ITSM/OSLC, packaging and software
  development, and automation plus cross-cutting vocabularies. They read licence statements in
  the ontology files themselves (or, where a file states none, in the repository LICENSE or the
  specification), checked versions and repository activity, and mapped classes to akb concept
  types. The lead then decided a verdict for every candidate; this document applies those
  verdicts.
- **Re-verification of the built-ins.** Each built-in was downloaded with `curl` on 2027-01-02
  and its licence statement re-read in the downloaded file (or in the LICENSE or specification
  page the file relies on). None had to move to URL-only: every file allows redistribution as
  claimed. OSLC Automation 2.1, whose verdict was conditional on the file stating Apache-2.0,
  does: `# Licensed under the Apache License, Version 2.0` in its header.
- **How sizes were measured.**
  - *Upstream bytes*: `curl -sSfL <url> | wc -c` on 2027-01-02, for every built-in and every
    URL-only candidate. For multi-module ontologies, the sum of the modules.
  - *Vendored bytes*: the size of `crates/ontology/builtin/<name>.ttl`, which adds a provenance
    header (and, for RDF/XML sources, is the Turtle conversion). For the gzip-compressed
    `d3fend.ttl.gz` and `swo.ttl.gz` it is the decompressed size, with the compressed size next to
    it.
  - Sizes of rejected candidates come from the research passes, which used the GitHub git-trees
    API (exact blob bytes, marked **[git]**) or the character count of the fetched file
    (≈ bytes for ASCII, marked **≈**).
  - Class and property counts are akb's own: `akb ontology import` then `classes`/`properties`
    in its output (terms typed `owl:Class`, `rdfs:Class` or `skos:Concept`, and
    `rdf:Property`/`owl:*Property`, including terms from other namespaces that the file
    declares).
- **Vendoring.** [`vendor.sh`](vendor.sh) rebuilds every vendored file from pinned upstream URLs
  (git tags or commit SHAs where the host allows it). Files are unmodified except for a
  provenance header (source, version, licence, attribution, retrieval date), CRLF → LF, RDF/XML →
  Turtle with `rapper` 2.0.16 (DOAP, FOAF), RDF/XML → N-Triples with `rapper` (SWO; see below),
  and the merge of modules into one Turtle document with `rapper` (UCO, CASE, ITSMO). Merges keep
  module blank nodes apart and were checked to contain exactly the union of the modules' triples
  (UCO 13,523, CASE 230, ITSMO 753). D3FEND and SWO are written as `<name>.ttl.gz` with
  `gzip -n -9` (no file name or time stamp), so a rebuild with GNU gzip reproduces them byte for
  byte; akb decompresses them with `flate2` when they are imported.
- **Licence texts.** Where a licence asks for its full text on every copy, the text follows the
  header as comments: MIT (STONES, D3FEND), the D3FEND, ATT&CK, SPARTA and CWE terms and the
  ATLAS Apache-2.0 licence (D3FEND), Community-Spec-1.0 §1 (SPDX), W3C-20150513 (SOSA, ODRL),
  OGC-1.0 (SOSA) and the W3C Document License (vCard, DQV). The SPDX-listed texts are fetched
  from `spdx/license-list-data` pinned to its v3.29.0 commit (`text/<id>.txt`); the W3C Document
  License, which has no SPDX text, is quoted verbatim in `vendor.sh` from its 2023 version
  (<https://www.w3.org/copyright/document-license-2023/>), the page the Notes' undated
  `copyright-documents` link now resolves to. The curated built-ins carry the same kind of header
  (see [Curated built-ins](#curated-built-ins)).
- **SPDX headers.** Every vendored header also carries `SPDX-License-Identifier: <expression>`
  and one `SPDX-FileCopyrightText: <years> <holder>` line for each copyright holder the source
  states (see [SPDX licence identifiers](#spdx-licence-identifiers)); the curated built-ins carry
  the same lines. A unit test (`builtin_headers_carry_their_spdx_license_identifier`) checks, for
  curated and vendored files, that the expression equals the `license` that
  `akb ontology builtins` reports.
- **Lossless conversion. `rapper`'s Turtle writer abbreviates `rdf:List`s as `( … )` and
  silently drops any other triple on a list node. SWO's 23 SWRL rules type their list nodes
  `swrl:AtomList`, so its Turtle conversion lost 79 of 34,428 triples; SWO is therefore vendored
  as N-Triples, which is valid Turtle and keeps all 34,428. The two other RDF/XML conversions were
  checked the same way on 2027-01-02: DOAP keeps all 741 triples (the same non-blank triples and
  the same 13 blank-node triples up to relabelling), and FOAF keeps all 631 distinct triples (the
  RDF/XML states 4 of them twice, so `rapper -c` counts 635 there).

## SPDX licence identifiers

Each vendored file's header states its licence as an SPDX licence expression
(`SPDX-License-Identifier`), using identifiers from the
[SPDX License List](https://spdx.org/licenses/) (checked against `spdx/license-list-data` v3.29.0,
`json/licenses.json`). A licence that is not on the list is written `LicenseRef-<name>`, and the
header that uses it defines it on a `# LicenseRef-<name>: …` line; NOTICE defines them too.

| File | SPDX-License-Identifier | SPDX-FileCopyrightText |
|---|---|---|
| `cwe`, `capec`, `cve`, `cvss`, `attack` | `CC-BY-4.0` | none stated |
| `uco`, `case` | `Apache-2.0` | none stated |
| `stix` | `MIT` | 2026 Ryan Hohimer |
| `d3fend` | `MIT AND LicenseRef-D3FEND-Terms-of-Use AND LicenseRef-MITRE-ATTACK-Terms-of-Use AND Apache-2.0 AND LicenseRef-Aerospace-SPARTA-Terms-of-Service AND LicenseRef-CWE-Terms-of-Use` | 2022 The MITRE Corporation (D3FEND); 2026 The MITRE Corporation (ATT&CK); 2021-2026 MITRE (ATLAS); 2023 The Aerospace Corporation (SPARTA); 2006-2027 The MITRE Corporation (CWE) |
| `oslc`, `oslc_cm`, `oslc_rm` | `Apache-2.0` | 2021 OASIS Open |
| `oslc_qm`, `oslc_am` | `Apache-2.0` | 2022 OASIS Open |
| `oslc_config` | `Apache-2.0` | 2023 OASIS Open |
| `oslc_auto` | `Apache-2.0` | 2020 OASIS Open |
| `itsmo`, `adms` | `CC-BY-4.0` | none stated |
| `doap` | `Apache-2.0` | 2004-2016 Edd Dumbill; 2016-2017 Edd Wilder-James; 2018- The DOAP Authors |
| `swo` | `CC-BY-4.0` | none stated |
| `spdx` | `Community-Spec-1.0` | 2024 SPDX Project |
| `time` | `CC-BY-4.0` | 2006-2026 W3C, OGC |
| `sosa` | `W3C-20150513 AND OGC-1.0` | 2017 W3C/OGC |
| `org` | `PDDL-1.0` | none stated |
| `foaf` | `CC-BY-1.0` | 2000-2014 Dan Brickley and Libby Miller |
| `vcard` | `LicenseRef-W3C-Document-License` | 2014 W3C (MIT, ERCIM, Keio, Beihang) |
| `odrl` | `W3C-20150513` | 2018 W3C (MIT, ERCIM, Keio, Beihang) |
| `dqv` | `LicenseRef-W3C-Document-License` | 2016 W3C (MIT, ERCIM, Keio, Beihang) |

The `LicenseRef`s: `LicenseRef-D3FEND-Terms-of-Use` (<https://d3fend.mitre.org/tou/>),
`LicenseRef-MITRE-ATTACK-Terms-of-Use`
(<https://attack.mitre.org/resources/legal-and-branding/terms-of-use/>),
`LicenseRef-Aerospace-SPARTA-Terms-of-Service` (<https://sparta.aerospace.org/terms-of-service>),
`LicenseRef-CWE-Terms-of-Use` (<https://cwe.mitre.org/about/termsofuse.html>), whose texts the
D3FEND header quotes, and `LicenseRef-W3C-Document-License`
(<https://www.w3.org/Consortium/Legal/copyright-documents>), whose 2023 version
(<https://www.w3.org/copyright/document-license-2023/>, the page that undated link now redirects
to) the vCard and DQV files quote in full. The W3C Notes and Recommendations link to the undated
address; neither file names a version (neither has a `dcterms:license` or `dcterms:rights`).

Decisions behind the expressions:

- **W3C files.** The SPDX list has `W3C` (the 2002 Software Notice), `W3C-19980720` and
  `W3C-20150513` (the Software and Document Notice and License), but not the W3C Document
  License. vCard and DQV fall under the Notes' "document use rules", which link to
  `copyright-documents`, so they use `LicenseRef-W3C-Document-License`. SOSA's file names the 2015
  Software and Document License (`W3C-20150513`). ODRL's file points to the W3C IPR notice, and the
  ODRL 2.2 Recommendation's copyright line applies the "permissive document license", which links
  to the same 2015 licence, so ODRL is `W3C-20150513` (earlier notes called it the W3C Document
  License).
- **SOSA** states two `dcterms:license`s, the W3C licence and the OGC Software License
  (<http://www.opengeospatial.org/ogc/Software>, now a page listing OGC Software License 1.0,
  `OGC-1.0`). W3C and OGC hold the copyright jointly, so both licences apply: `AND`.
- **SWO** declares CC-BY-4.0 for the whole file (`terms:license`), so its expression is
  `CC-BY-4.0`, not `CC-BY-4.0 AND CC-BY-SA-4.0`. The 25 EDAM classes it includes come from EDAM,
  which is CC-BY-SA-4.0. akb does not relicense
  the file, so it records the licence SWO declares and states the EDAM share-alike caveat in the
  header's attribution and in NOTICE.
- **D3FEND** is MIT and the D3FEND Terms of Use, and embeds ATT&CK, ATLAS (Apache-2.0), SPARTA and
  CWE content under their own terms: all of them apply, joined with `AND`.

## Curated built-ins

`skos`, `dcterms`, `dcat`, `prov` and `schema` are Turtle files written for akb with the core
terms of each vocabulary. They copy the official IRIs, labels and definitions, so they are
derivatives of the upstream vocabularies and carry the upstream licence. Their headers have the
same fields as the vendored ones (source, version, licence, `SPDX-License-Identifier`, one
`SPDX-FileCopyrightText` for the upstream holder and one for akb's contributors, attribution), the
date the licence was verified (2027-01-02), and a line saying the file is a curated subset.

| File | SPDX-License-Identifier | SPDX-FileCopyrightText | Evidence |
|---|---|---|---|
| `skos` | `LicenseRef-W3C-Document-License` | 2009 W3C (MIT, ERCIM, Keio); akb contributors | The RDF schema (`http://www.w3.org/2004/02/skos/core.rdf`) states no licence; the SKOS Reference Recommendation (<https://www.w3.org/TR/2009/REC-skos-reference-20090818/>) says "W3C liability, trademark and document use rules apply" |
| `dcterms` | `CC-BY-4.0` | 1995-2026 DCMI; akb contributors | The specification page (<https://www.dublincore.org/specifications/dublin-core/dcmi-terms/>): "Unless indicated otherwise, DCMI documents are licensed under a Creative Commons Attribution 4.0 International License" |
| `dcat` | `CC-BY-4.0` | 2024 World Wide Web Consortium; akb contributors | The DCAT 3 RDF (<https://www.w3.org/ns/dcat.ttl>) states `dcterms:license <https://creativecommons.org/licenses/by/4.0/>`. The Recommendation text is under the W3C Software and Document License 2023 ("permissive document license"), which has no SPDX identifier of its own; the file derives from the RDF terms, so the RDF's licence is used |
| `prov` | `LicenseRef-W3C-Document-License` | 2011-2013 W3C (MIT, ERCIM, Keio, Beihang); akb contributors | The OWL file (<http://www.w3.org/ns/prov-o>) states no licence; the PROV-O Recommendation (<https://www.w3.org/TR/2013/REC-prov-o-20130430/>) says "document use rules apply" |
| `schema` | `CC-BY-SA-3.0` | Google, Inc., Yahoo, Inc., Microsoft Corporation and Yandex (the Schema.org sponsors); akb contributors | Schema.org Terms of Service (<https://schema.org/docs/terms.html>): "The Sponsors' copyrights in the schema are licensed to website publishers and other third parties under the Creative Commons Attribution-ShareAlike License (version 3.0)" |

- **W3C Document License** (`skos`, `prov`). It allows derivative works "in software, in
  supporting materials accompanying software", provided they include the notice "Copyright © 2023
  W3C®. This software or document includes material copied from or derived from [title and URI of
  the W3C document]"; each header carries that notice with the Recommendation's title and URI, and
  the licence text itself (the licence asks for it "when space permits").
- **CC BY 4.0** (`dcterms`, `dcat`). Attribution, the licence URI and an indication of changes
  ("curated … (modified)") are in the header; the licence does not ask for its text.
- **CC BY-SA 3.0** (`schema`). The header gives the attribution "Schema.org, https://schema.org/,
  CC BY-SA 3.0" and the licence URI, and states that the subset itself is offered under
  CC BY-SA 3.0, as section 4(b) requires of an adaptation. The akb binary embeds the file unchanged
  alongside other works: a collection in the licence's terms, not an adaptation, so the share-alike
  terms do not extend to akb's code.

## Ranked summary

Ranked by value to akb users, security and ITSM first. "Size" is the vendored Turtle for
built-ins and the upstream file for the others.

### Built-in (28)

| # | Name | Domain | Licence | Size (bytes) | Why |
|---|---|---|---|---|---|
| 1 | `oslc_cm` | ITSM | Apache-2.0 | 14,745 | ChangeRequest, Defect, Task, Enhancement: the core ITSM change classes, OASIS Standard |
| 2 | `cve` | Security | CC-BY-4.0 | 7,587 | The only open class for a CVE vulnerability record |
| 3 | `cwe` | Security | CC-BY-4.0 | 21,971 | The only open class for a CWE weakness |
| 4 | `capec` | Security | CC-BY-4.0 | 18,789 | The only open class for a CAPEC attack pattern |
| 5 | `attack` | Security | CC-BY-4.0 | 11,138 | ATT&CK schema: Technique, Tactic, Mitigation, AdversaryGroup |
| 6 | `d3fend` | Security | MIT + D3FEND Terms of Use | 3,780,935 (835,626 gzip) | DefensiveTechnique, OffensiveTechnique, DigitalArtifact: the countermeasure knowledge graph. Above the size guideline, at the maintainer's direction |
| 7 | `stix` | Security | MIT | 178,088 | STIX 2.1 SDOs and SCOs: ThreatActor, Malware, Indicator, CourseOfAction |
| 8 | `itsmo` | ITSM | CC-BY-4.0 | 39,649 | The only open ConfigurationItem and ITService classes |
| 9 | `oslc_qm` | ITSM | Apache-2.0 | 10,538 | TestCase, TestPlan, TestResult |
| 10 | `oslc_rm` | ITSM | Apache-2.0 | 8,235 | Requirement, RequirementCollection |
| 11 | `oslc_config` | ITSM | Apache-2.0 | 11,679 | Baseline, Stream, ChangeSet, Component |
| 12 | `cvss` | Security | CC-BY-4.0 | 9,777 | CVSS v2/v3 metrics (no v4) |
| 13 | `uco` | Security | Apache-2.0 | 574,168 | Cyber observables, tools, actions, identities, with SHACL shapes |
| 14 | `case` | Security | Apache-2.0 | 15,023 | Investigation and investigative actions (uses UCO) |
| 15 | `oslc` | ITSM | Apache-2.0 | 28,252 | OSLC Core: the namespace the other OSLC vocabularies build on |
| 16 | `oslc_auto` | ITSM | Apache-2.0 | 13,698 | AutomationPlan, AutomationRequest, AutomationResult (draft) |
| 17 | `oslc_am` | ITSM | Apache-2.0 | 2,902 | Architecture Resource and LinkType |
| 18 | `org` | Cross-cutting | PDDL-1.0 | 84,713 | Organization, OrganizationalUnit (team), Membership, Post |
| 19 | `foaf` | Cross-cutting | CC-BY-1.0 | 23,694 | Person, Organization, Group, Project: referenced by DOAP, ODRL, vCard |
| 20 | `odrl` | Cross-cutting | W3C | 93,735 | Policy, Permission, Prohibition, Duty |
| 21 | `time` | Cross-cutting | CC-BY-4.0 | 88,476 | Instant, Interval, Duration |
| 22 | `sosa` | Cross-cutting | W3C + OGC | 32,281 | Observation, Sensor, Platform (monitoring) |
| 23 | `dqv` | Cross-cutting | W3C | 16,444 | Metric, Dimension, QualityMeasurement |
| 24 | `spdx` | Packaging | Community-Spec-1.0 | 184,060 | Package, Sbom, Build, File, Vulnerability and licences: the SBOM standard, OWL with SHACL shapes. Licence accepted by the maintainer |
| 25 | `doap` | Packaging | Apache-2.0 | 32,856 | Project, Version (release), Repository |
| 26 | `swo` | Packaging | CC-BY-4.0 | 4,265,925 N-Triples (332,503 gzip) | Software and a licence hierarchy with licence clauses. Above the size guideline, at the maintainer's direction |
| 27 | `vcard` | Cross-cutting | W3C | 36,388 | Individual, Organization, Address (contacts) |
| 28 | `adms` | Packaging | CC-BY-4.0 | 13,109 | Asset, AssetDistribution, Identifier (DCAT companion) |

`d3fend` and `swo` are included at the maintainer's direction, above the ~1 MB guideline, and
embedded gzip-compressed. `spdx` is licensed Community-Spec-1.0, accepted by the maintainer; the
§2 patent terms are not opted into, so the licence text is kept out of the repository root.
Together the vendored files are 9,605,582 bytes of Turtle (1,558,722 for the other 26), embedded
as 2,726,851 bytes; the release `akb` binary grows by 1,186,216 bytes for D3FEND and SWO (see
[Verification](#verification-of-the-built-ins)).

### Importable by URL only (14)

| # | Name | Domain | Licence | Upstream bytes | Why not built-in |
|---|---|---|---|---|---|
| 1 | SPDX 3.1-RC1 | Packaging | Community-Spec-1.0 | 267,844 | Pre-release; the built-in `spdx` is 3.0.1, the latest stable release |
| 2 | PackageGraph core 0.15.0 | Packaging | CC0-1.0 | 98,608 | One maintainer, project from 2025 |
| 3 | gist 14.1.0 | Cross-cutting | CC-BY-4.0 | 141,140 | Upper ontology; not needed by default |
| 4 | SSN (2017) | Cross-cutting | W3C + OGC | 22,714 | SOSA covers the default need |
| 5 | DCMI Type | Cross-cutting | CC-BY-4.0 | 6,958 | Tiny and optional |
| 6 | P-Plan 1.3 | Automation | CC-BY-4.0 | 16,658 | Unmaintained since 2014 |
| 7 | wfdesc | Automation | CC-BY-4.0 | 24,317 | Stale (2016) |
| 8 | wfprov | Automation | CC-BY-4.0 | 17,561 | Stale (2016) |
| 9 | Workflow Run terms (wfrun) 0.6.0 | Automation | Apache-2.0 | 9,419 | Niche (container images, parameter connections) |
| 10 | DevOps Infrastructure core | ITSM | CC-BY-4.0 | 14,876 | Stale (2021) |
| 11 | SD 1.9.0 | Packaging | CC-BY-2.0 (file) / Apache-2.0 (repo) | 67,311 | Conflicting licence statements |
| 12 | SPDX 2.3 | Packaging | CC-BY-3.0 (repo) | 144,138 | Superseded by SPDX 3 |
| 13 | OSLC PLM | ITSM | Apache-2.0 | 17,081 | Working draft |
| 14 | CWL RDFS | Automation | none in file (repo Apache-2.0) | 15,681 | Invalid Turtle as published |

### Rejected

| Name | Domain | Reason |
|---|---|---|
| OASIS TAC / STIX-spec OWL | Security | Licence unclear (OASIS IPR, no open licence), unmaintained since 2021 |
| IEEE Common Core Cyber Ontology (C3O) | Security | Licence unverified (host blocked), heavy CCO/BFO dependency |
| Ebiquity "Unified Cybersecurity Ontology" | Security | No licence; dormant since 2019 |
| MITRE ATT&CK (official) | Security | No RDF published; covered by `attack` and `stix` |
| VERIS | Security | No OWL; CC BY-SA reported |
| OSLC Asset, Performance Monitoring, Estimation & Measurement, Reconciliation | ITSM | No licence in the files; "old specs… not actively developed" |
| NORIA-O | ITSM | BSD-4-Clause (advertising clause) is not on the allowed list |
| Linked USDL Core | ITSM | No licence; dormant since 2014 |
| GoodRelations | ITSM | Off-topic (e-commerce), stale |
| TM Forum SID / ODA / TIO | ITSM | Not open (UML or member-gated) |
| schema.org (full) | Cross-cutting | CC-BY-SA-3.0 and over 1 MB; akb already ships a curated subset |
| CycloneDX, Package URL, CodeMeta, ForgeFed, OpenAPI | Packaging | No OWL/RDFS vocabulary (JSON Schema or JSON-LD contexts only) |
| SEON | Packaging | Licence unclear, stale |
| ADMS.SW | Packaging | Non-standard licence (ISA Open Metadata Licence 1.1), 2012 |
| Software Heritage (SwhPkg) | Packaging | Early draft, not implemented |
| Hydra Core | Packaging | Weak maintenance; Web APIs, not packaging |
| Git2PROV / GitHub2PROV | Packaging | Converters emitting PROV; no ontology of their own |
| ProvONE | Automation | Licence unclear for the OWL file |
| BBO (BPMN-based ontology) | Automation | GPL-3.0; unmaintained since 2019 |
| EDAM | Automation | CC-BY-SA-4.0 and ≈3.5 MB (SWO includes 25 EDAM classes; see SWO) |

## Security

| Candidate | Verdict | Licence | Version | Size (bytes) | Namespace |
|---|---|---|---|---|---|
| SEPSES CWE | built-in `cwe` | CC-BY-4.0 | 2.0.0 (2024-04-24) | 21,390 up / 21,971 vendored | `http://w3id.org/sepses/vocab/ref/cwe#` |
| SEPSES CAPEC | built-in `capec` | CC-BY-4.0 | 2.0.0 | 18,179 / 18,789 | `http://w3id.org/sepses/vocab/ref/capec#` |
| SEPSES CVE | built-in `cve` | CC-BY-4.0 | 2.0.0 | 6,997 / 7,587 | `http://w3id.org/sepses/vocab/ref/cve#` |
| SEPSES CVSS | built-in `cvss` | CC-BY-4.0 | 2.0.0 | 9,199 / 9,777 | `http://w3id.org/sepses/vocab/ref/cvss#` |
| SEPSES ATT&CK | built-in `attack` | CC-BY-4.0 | 2.0.0 | 10,566 / 11,138 | `http://w3id.org/sepses/vocab/ref/attack#` |
| UCO | built-in `uco` | Apache-2.0 | 1.5.0 (2026-07-24) | 537,371 (18 modules) / 574,168 | `https://ontology.unifiedcyberontology.org/uco/<module>/` |
| CASE | built-in `case` | Apache-2.0 | 1.5.0 (2026-07-24) | 14,029 (3 modules) / 15,023 | `https://ontology.caseontology.org/case/investigation/` |
| STONES (STIX 2.1) | built-in `stix` | MIT | 0.3.1 | 176,203 / 178,088 | `https://cyberterrain.org/ns/stones#` |
| MITRE D3FEND | built-in `d3fend` | MIT + ToU | 1.7.0 (2026-12-21) | 3,774,399 / 3,780,935 (835,626 gzip) | `http://d3fend.mitre.org/ontologies/d3fend.owl#` |
| OASIS TAC | rejected | unclear | none (2021) | ≈88 RDF/XML modules | — |
| IEEE C3O | rejected | unverified | v1.5 (2025) | ≈285.77 KiB (UI) | — |
| Ebiquity UCO | rejected | none | 2019 | ≈65.7 KB (stix2.ttl) | — |
| MITRE ATT&CK official | rejected | ATT&CK ToU | — | no RDF | — |
| VERIS | rejected | CC BY-SA 4.0 (reported) | — | no OWL | — |

### The SEPSES vocabularies (shared facts)

- **Publisher:** the SEPSES project, TU Wien (Andreas Ekelhart, Elmar Kiesling, Fajar J.
  Ekaputra, Kabul Kurniawan; Kurniawan alone for ATT&CK).
- **Licence:** each `ref/*/ontology.ttl` states
  `<http://purl.org/dc/elements/1.1/rights> "http://creativecommons.org/licenses/by/4.0/"`
  (re-read in the downloaded files). The repository README carries a "License: CC BY 4.0" badge.
- **Version and maintenance:** `owl:versionIRI https://w3id.org/sepses/vocab/ref/<x>/2.0.0`. The
  vocab repository's last commits are from 2024-04-24 (the one before is from 2019): stable, low
  maintenance. Vendored from commit `f5e18a785c0c4d8f5b9717dc1f69e4d274a9ba53`.
- **Formats:** Turtle, RDF/XML, N-Triples, JSON-LD; WIDOCO HTML documentation.
- **Content:** schemas only. The CWE, CAPEC, CVE and ATT&CK catalogue data (which falls under
  MITRE's terms of use) is **not** vendored, so CC-BY attribution to SEPSES suffices.
- **Quirks:** ontology IRIs use `http://w3id.org/…` and version IRIs `https://w3id.org/…`; akb
  registers the `http` form, which the terms use. Classes are named after the catalogue
  (`cwe:CWE`, not "Weakness"), so akb's suggestions rank them through a curated synonym table
  (see [`synonyms.rs`](../../crates/ontology/src/synonyms.rs)). Datatype properties are almost
  all `xsd:string`.
- **Not selected:** SEPSES also publishes CPE 1.0.0 (6,398 bytes **[git]**, same licence); it is
  not part of the verdicts and can be imported from
  `https://raw.githubusercontent.com/sepses/vocab/master/ref/cpe/ontology.ttl` like the URL-only
  entries.
- **Sources (accessed 2027-01-02):** [sepses/vocab](https://github.com/sepses/vocab),
  [commits API](https://api.github.com/repos/sepses/vocab/commits?per_page=3),
  [LOV cwe entry](https://lov.linkeddata.es/dataset/vocabs/cwe),
  [ISWC 2019 paper](https://link.springer.com/chapter/10.1007/978-3-030-30796-7_13).

#### SEPSES CWE (`cwe`)

- **Domain:** security (weaknesses). **Publisher, licence, maintenance:** as above.
- **Canonical IRI:** `http://w3id.org/sepses/vocab/ref/cwe#`. **Download:**
  <https://raw.githubusercontent.com/sepses/vocab/master/ref/cwe/ontology.ttl>.
- **Size:** 21,390 bytes upstream, 21,971 vendored; 11 classes, 65 properties.
- **Overlap with existing built-ins:** none.
- **akb concept types:** Weakness → `cwe:CWE`; Countermeasure → `cwe:PotentialMitigation`;
  `cwe:DetectionMethod`, `cwe:CommonConsequence`.
- **Verdict: built-in.** The only open schema for CWE weaknesses; CC-BY-4.0, tiny.

#### SEPSES CAPEC (`capec`)

- **Domain:** security (attack patterns). **Canonical IRI:**
  `http://w3id.org/sepses/vocab/ref/capec#`. **Download:** `…/ref/capec/ontology.ttl`.
- **Size:** 18,179 bytes upstream, 18,789 vendored; 11 classes, 54 properties.
- **Overlap:** none with existing built-ins; `stix:AttackPattern` (STONES) models the same
  concept as a STIX object.
- **akb concept types:** AttackPattern → `capec:CAPEC`; Mitigation → `capec:Mitigation`;
  `capec:ExecutionFlow`, `capec:RelatedWeakness`.
- **Verdict: built-in.**

#### SEPSES CVE (`cve`)

- **Domain:** security (vulnerabilities). **Canonical IRI:**
  `http://w3id.org/sepses/vocab/ref/cve#`. **Download:** `…/ref/cve/ontology.ttl`.
- **Size:** 6,997 bytes upstream, 7,587 vendored; 9 classes (3 of its own), 16 properties.
- **Overlap:** none with existing built-ins; `stix:Vulnerability` is the STIX counterpart.
- **akb concept types:** Vulnerability → `cve:CVE`; `cve:VulnerableConfiguration`; links to
  CWE, CPE and CVSS (`cve:hasCWE`, `cve:hasCVSS3BaseMetric`).
- **Verdict: built-in.**

#### SEPSES CVSS (`cvss`)

- **Domain:** security (severity scores). **Canonical IRI:**
  `http://w3id.org/sepses/vocab/ref/cvss#`. **Download:** `…/ref/cvss/ontology.ttl`.
- **Size:** 9,199 bytes upstream, 9,777 vendored; 7 classes, 26 properties.
- **Overlap:** none.
- **akb concept types:** a score or severity type → `cvss:CVSS3BaseMetric` (or
  `cvss:CVSS2BaseMetric`, `cvss:CVSSTemporalMetric`, `cvss:CVSSEnvironmentalMetric`).
- **Verdict: built-in**, with a gap: it predates CVSS 3.1 and has no CVSS 4.0 metrics, and no
  maintained open CVSS 3.1/4.0 ontology exists (see [Known gaps](#known-gaps)).

#### SEPSES ATT&CK (`attack`)

- **Domain:** security (adversary behaviour). **Canonical IRI:**
  `http://w3id.org/sepses/vocab/ref/attack#`. **Download:** `…/ref/attack/ontology.ttl`.
- **Size:** 10,566 bytes upstream, 11,138 vendored; 13 classes, 30 properties.
- **Overlap:** none with existing built-ins; STONES covers the same objects in STIX form.
- **akb concept types:** Technique → `attack:Technique` (`attack:SubTechnique`); Tactic →
  `attack:Tactic`; Mitigation → `attack:Mitigation`; ThreatActor → `attack:AdversaryGroup`;
  `attack:Malware`, `attack:Software`, `attack:Campaign`, `attack:DataSource`.
- **Verdict: built-in.** MITRE publishes ATT&CK only as STIX JSON; this is the open RDF schema
  for it. It contains no ATT&CK content, so the ATT&CK terms of use do not apply to the file.

### UCO: Unified Cyber Ontology 1.5.0 (`uco`)

- **Domain:** security (cyber observables, tools, actions, identities, markings).
- **Publisher:** the UCO community, Cyber Domain Ontology project at the Linux Foundation.
- **Licence:** the repository LICENSE at the tag is the full "Apache License Version 2.0,
  January 2004" text (re-read); the TTL modules state no licence of their own.
- **Version and maintenance:** 1.5.0 published 2026-07-24, 1.4.0 on 2025-05-28; about one SemVer
  release a year, backward compatible since 1.0.0. Active.
- **Formats:** Turtle only; OWL classes and SHACL `sh:NodeShape`s in the same files.
- **Size:** 18 modules (`uco/*`, plus the `co` and `owl` shape modules and the master) total
  537,371 bytes upstream; the merged vendored file is 574,168 bytes. The SHACL shapes **are
  kept**: the merged file is well under 1 MB. 420 classes, 757 properties.
- **Canonical IRI:** one namespace per module, `https://ontology.unifiedcyberontology.org/uco/<module>/`
  (ontology IRI `https://ontology.unifiedcyberontology.org/uco/uco`). akb registers the common
  base `https://ontology.unifiedcyberontology.org/uco/`, so classes are written
  `uco:core/UcoObject`, `uco:tool/Tool` or as full IRIs (suggestions show full IRIs, because a
  CURIE local name cannot contain `/`).
- **Download:** `https://raw.githubusercontent.com/ucoProject/UCO/1.5.0/ontology/uco/<module>/<module>.ttl`
  (the master `ontology/uco/master/uco.ttl` only imports the modules).
- **Overlap:** `uco:identity/Person` and `Organization` overlap `prov:`/`schema:`/`foaf:`
  Person and Organization; `uco:action/Action` overlaps `prov:Activity`; observables overlap
  STONES SCOs.
- **akb concept types:** Tool → `uco:tool/Tool`; Observable/Asset → `uco:observable/ObservableObject`
  and its ≈300 subclasses (File, Device, Account…); Action → `uco:action/Action`;
  `uco:identity/Identity`, `uco:location/Location`, `uco:marking/MarkingDefinition`. It has no
  Vulnerability, Malware or Indicator classes.
- **Verdict: built-in.**
- **Sources (accessed 2027-01-02):** [UCO repository](https://github.com/ucoProject/UCO),
  [LICENSE @1.5.0](https://raw.githubusercontent.com/ucoProject/UCO/1.5.0/LICENSE),
  [releases API](https://api.github.com/repos/ucoProject/UCO/releases?per_page=2),
  [git tree @1.5.0](https://api.github.com/repos/ucoProject/UCO/git/trees/1.5.0?recursive=1),
  [UCO site](https://unifiedcyberontology.org/ontology/start.html).

### CASE: Cyber-investigation Analysis Standard Expression 1.5.0 (`case`)

- **Domain:** security (investigations, incident response, digital forensics).
- **Publisher:** the CASE community (casework), the UCO sister project.
- **Licence:** the repository LICENSE at the tag is the full Apache License 2.0 text (re-read).
- **Version and maintenance:** 1.5.0 published 2026-07-24; 1.4.0 on 2025-05-29. Active.
- **Formats:** Turtle, OWL + SHACL.
- **Size:** investigation 11,227 + vocabulary 793 + master 2,009 = 14,029 bytes upstream; merged
  vendored file 15,023 bytes; 11 classes, 10 properties.
- **Canonical IRI:** `https://ontology.caseontology.org/case/investigation/` (the registered
  namespace; the vocabulary module is `…/case/vocabulary/`).
- **Download:** `https://raw.githubusercontent.com/casework/CASE/1.5.0/ontology/investigation/investigation.ttl`
  (and `…/vocabulary/vocabulary.ttl`, `…/master/case.ttl`).
- **Overlap:** `case:InvestigativeAction` and `case:ProvenanceRecord` parallel `prov:Activity`
  and `prov:Entity`. It subclasses UCO classes, so import `uco` with it.
- **akb concept types:** Investigation → `case:Investigation` (its `investigationForm` vocabulary
  is "case", "incident" or "suspicious-activity"); `case:InvestigativeAction`,
  `case:Authorization`; roles `case:Investigator`, `case:Examiner`, `case:Subject`.
- **Verdict: built-in.** Note that `case:Investigation` is a security investigation, not an ITIL
  Incident record.
- **Sources (accessed 2027-01-02):** [CASE repository](https://github.com/casework/CASE),
  [LICENSE @1.5.0](https://raw.githubusercontent.com/casework/CASE/1.5.0/LICENSE),
  [releases API](https://api.github.com/repos/casework/CASE/releases?per_page=2).

### STONES 0.3.1: STIX 2.1 in OWL (`stix`)

- **Domain:** security (cyber threat intelligence).
- **Publisher:** `dcterms:creator "Hohimer Intelligence Strategies LLC"`; GitHub organisation
  Cyber-Terrain-Ontology.
- **Licence:** the file states `dcterms:license <https://opensource.org/licenses/MIT>`
  (re-read); the LICENSE at tag `v0.3.1` is the MIT License, "Copyright (c) 2026 Ryan Hohimer".
  The vendored file carries the full MIT text in its header, as MIT requires.
- **Version and maintenance:** `owl:versionInfo "0.3.1"`; last commit 2026-11-21, pushed
  2026-12-18; repository created 2026-02-16. **Young project with one main author**: a
  maintenance risk.
- **Formats:** OWL 2 DL in Turtle, with SKOS vocabularies.
- **Size:** `stones-merged.ttl` 176,203 bytes upstream, 178,088 vendored; 96 classes,
  293 properties.
- **Canonical IRI:** `https://cyberterrain.org/ns/stones#`. **Download:**
  <https://raw.githubusercontent.com/Cyber-Terrain-Ontology/stones/v0.3.1/ontologies/stones-merged.ttl>.
- **Overlap:** `stix:Vulnerability`, `stix:AttackPattern` parallel `cve:CVE`, `capec:CAPEC`;
  `stix:Identity` overlaps `prov:Agent`; imports SKOS.
- **akb concept types:** AttackPattern → `stix:AttackPattern`; Vulnerability →
  `stix:Vulnerability`; ThreatActor → `stix:ThreatActor`; Malware → `stix:Malware`; Indicator →
  `stix:Indicator`; Countermeasure → `stix:CourseOfAction`; `stix:Campaign`. No Incident class
  (STIX 2.1 Incident is a stub).
- **Verdict: built-in**, with the maturity caveat. It is the only openly licensed, maintained
  STIX 2.1 OWL rendering.
- **Sources (accessed 2027-01-02):** [repository](https://github.com/Cyber-Terrain-Ontology/stones),
  [namespace document](https://cyberterrain.org/ns/stones.html),
  [stones.ttl](https://cyberterrain.org/ns/stones.ttl),
  [downloads page](https://cyberterrain.org/downloads/),
  [tags API](https://api.github.com/repos/Cyber-Terrain-Ontology/stones/tags).

### MITRE D3FEND 1.7.0 (`d3fend`)

- **Domain:** security (defensive techniques, digital artefacts, offensive techniques).
- **Publisher:** The MITRE Corporation, funded by the NSA Cybersecurity Directorate.
- **Licence:** repository LICENSE.md "MIT License — Copyright (c) 2022 The MITRE Corporation";
  ontology header `dcterms:license "MIT"` (re-read in the download), plus the D3FEND Terms of Use
  ("Any copy you make for such purposes is authorized provided that you reproduce MITRE's
  copyright designation and this license in any such copy"); embedded ATT&CK, ATLAS and SPARTA
  content is under their own terms.
- **Version and maintenance:** `owl:versionInfo "1.7.0"`, `d3f:release-date
  "2026-12-21T00:12:00+00:00"`; last commit 2026-12-22. Very active.
- **Formats:** Turtle, RDF/XML (`.owl`), JSON-LD.
- **Size:** 3,774,399 bytes of Turtle upstream, 3,780,935 vendored, embedded as 835,626 bytes of
  gzip; 4,496 classes, 295 properties (akb's count), 47,824 triples (the same as `rapper -c` on
  the download).
- **Canonical IRI:** `http://d3fend.mitre.org/ontologies/d3fend.owl#`. **Download:**
  <https://d3fend.mitre.org/ontologies/d3fend.ttl>.
- **Prefix:** akb registers it as `d3fend` (the built-in's name), so classes are written
  `d3fend:DefensiveTechnique`; D3FEND itself uses `d3f:`, which `akb ontology import <bundle>
  d3fend --prefix d3f` gives.
- **Embedded third-party content** (counted in the 1.7.0 file): 1,160 MITRE ATT&CK techniques
  (`d3f:attack-id "T…"`, with ATT&CK names and definitions), 189 MITRE ATLAS techniques
  (`AML.T…`), 226 Aerospace SPARTA techniques (ids `DE-`, `EX-`, `EXF-`, `IA-`, `IMP-`, `LM-`,
  `PER-`, `RD-`, `REC-`), 956 CWE weaknesses (`d3f:CWE-<n>` classes labelled with the CWE names)
  and 2 CAPEC ids. D3FEND's own Terms of Use list ATT&CK, ATLAS and SPARTA; the CWE content is
  covered by the CWE Terms of Use.
- **Notices reproduced:** the vendored header carries, verbatim, the MIT licence text
  (LICENSE.md at tag 1.7.0), the LICENSE and THIRD-PARTY LICENSES sections of the D3FEND Terms of
  Use, the ATT&CK Terms of Use licence paragraph with "© 2026 The MITRE Corporation. This work is
  reproduced and distributed with the permission of The MITRE Corporation.", the SPARTA notice
  ("©2023 The Aerospace Corporation. This work is reproduced and distributed with the permission
  of The Aerospace Corporation." and its licence paragraph, quoted from the D3FEND Terms of Use
  page because sparta.aerospace.org serves an incomplete TLS certificate chain), the CWE Terms of
  Use licence paragraph with MITRE's copyright designation, and the MITRE ATLAS LICENSE
  (Apache-2.0, pinned to atlas-data commit `da9ebf9b`; the ATLAS terms link on the D3FEND page,
  <https://atlas.mitre.org/terms>, returned 404). NOTICE lists them too.
- **Overlap:** `d3f:Vulnerability`, `d3f:Weakness`, `d3f:OffensiveTechnique` parallel `cve:`,
  `cwe:`, `attack:`.
- **akb concept types:** Countermeasure → `d3fend:DefensiveTechnique`; Offensive Technique →
  `d3fend:OffensiveTechnique`; Artifact/Digital Artifact → `d3fend:DigitalArtifact` (these three
  are curated suggestions); Tactic → `d3fend:DefensiveTactic`/`d3fend:OffensiveTactic`; Weakness,
  Vulnerability.
- **Verdict: built-in**, included at the maintainer's direction, above the ~1 MB guideline (3.7×)
  and embedded gzip-compressed. It is the strongest and best-maintained security ontology.
- **Sources (accessed 2027-01-02):** [ontology resources](https://d3fend.mitre.org/resources/ontology/),
  [d3fend.ttl](https://d3fend.mitre.org/ontologies/d3fend.ttl),
  [LICENSE.md @1.7.0](https://raw.githubusercontent.com/d3fend/d3fend-ontology/1.7.0/LICENSE.md),
  [Terms of Use](https://d3fend.mitre.org/tou/),
  [commits API](https://api.github.com/repos/d3fend/d3fend-ontology/commits?per_page=1),
  [ATT&CK Terms of Use](https://attack.mitre.org/resources/legal-and-branding/terms-of-use/),
  [ATLAS LICENSE](https://raw.githubusercontent.com/mitre-atlas/atlas-data/da9ebf9b66e6902ad97c267e2a20af0bd996a60f/LICENSE),
  [SPARTA Terms of Service](https://sparta.aerospace.org/terms-of-service),
  [CWE Terms of Use](https://cwe.mitre.org/about/termsofuse.html).

### OASIS TAC / STIX-spec OWL (rejected)

- **Domain:** security (STIX). **Publisher:** OASIS Threat Actor Context TC.
- **Licence:** LICENSE.md: "Content in this GitHub code repository has been contributed by OASIS
  TC Members, and is governed by the OASIS policies, including the Intellectual Property Rights
  (IPR) Policy … (Non-Assertion Mode)"; GitHub reports NOASSERTION.
- **Version/maintenance:** no release; last commit 2021-10-27. **Formats/size:** ≈88 modular
  RDF/XML `.owl` files, each a few KB **[git]**. **IRI/download:**
  <https://github.com/oasis-tcs/tac-ontology>.
- **Overlap:** superseded by STONES (same principal author). **Types:** STIX objects.
- **Verdict: rejected**: licence unclear, unmaintained.
- **Sources (accessed 2027-01-02):** [LICENSE.md](https://raw.githubusercontent.com/oasis-tcs/tac-ontology/master/LICENSE.md),
  [commits API](https://api.github.com/repos/oasis-tcs/tac-ontology/commits?per_page=1).

### IEEE Common Core Cyber Ontology, C3O (rejected)

- **Domain:** security. **Publisher:** IEEE Cyber Ontology Working Group.
- **Licence:** BSD-3-Clause according to a commit message ("Updated the license statement to
  BSD-3-Clause"); **not verified in the file** (the IEEE GitLab returned HTTP 418).
- **Version:** v1.5 for CCO 1.5, August 2025 (search snippets). **Size:** ≈285.77 KiB in the
  GitLab UI, plus CCO and BFO imports. **IRI:**
  `http://www.ontologyrepository.com/CommonCoreOntologies/Domain/CyberOntology`.
- **Overlap/types:** upper-ontology (BFO/CCO) modelling of cyber artefacts.
- **Verdict: rejected**: licence unverified, heavy upper-ontology dependency.
- **Sources (accessed 2027-01-02):** [commit f349367e](https://opensource.ieee.org/alexander.cox/cyber-ontology-releases/-/commit/f349367e420e4af0019424f2217b755143599e3a),
  [releases](https://opensource.ieee.org/cyber-ontology-working-group/cyber-ontology-releases).

### Ebiquity "Unified Cybersecurity Ontology" (rejected)

- **Domain:** security (UMBC; not the Linux Foundation UCO). **Licence:** none (GitHub shows no
  licence object). **Maintenance:** last push 2019-05-06. **Size:** stix2.ttl ≈65.7 KB (GitHub
  UI). **Download:** <https://github.com/Ebiquity/Unified-Cybersecurity-Ontology>.
- **Verdict: rejected**: no licence, dormant.

### MITRE ATT&CK, official (rejected)

- **Domain:** security. **Licence:** ATT&CK Terms of Use, royalty-free with the copyright notice
  "© 2026 The MITRE Corporation. This work is reproduced and distributed with the permission of
  The MITRE Corporation."
- **Formats:** STIX 2.1 JSON only: **no RDF/OWL published**.
- **Verdict: rejected**: covered by `attack` (SEPSES schema) and `stix` (STONES).
- **Sources (accessed 2027-01-02):** [ATT&CK Terms of Use](https://attack.mitre.org/resources/legal-and-branding/terms-of-use/).

### VERIS (rejected)

- **Domain:** security incidents. **Licence:** "The VERIS schema … is under CC BY-SA 4.0" per a
  third-party NOTICE, not verified at the source (GitHub: "Other").
- **Formats:** JSON schema; **no OWL**.
- **Verdict: rejected**: no OWL; share-alike.
- **Sources (accessed 2027-01-02):** [vz-risk/veris](https://github.com/vz-risk/veris),
  [CRGO NOTICE](https://github.com/ITriskMgr/CyberRiskGuardian-Ontology/blob/main/NOTICE.md).

## IT service management and the software lifecycle

| Candidate | Verdict | Licence | Version | Size (bytes) | Namespace |
|---|---|---|---|---|---|
| OSLC Core 3.0 | built-in `oslc` | Apache-2.0 | OS 2021-08-26 | 27,734 / 28,252 | `http://open-services.net/ns/core#` |
| OSLC Change Management 3.0 | built-in `oslc_cm` | Apache-2.0 | OS 2021-05-27 | 14,210 / 14,745 | `http://open-services.net/ns/cm#` |
| OSLC Quality Management 2.1 | built-in `oslc_qm` | Apache-2.0 | OS 2022-01-19 | 9,994 / 10,538 | `http://open-services.net/ns/qm#` |
| OSLC Requirements Management 2.1 | built-in `oslc_rm` | Apache-2.0 | OS 2021-06-21 | 7,681 / 8,235 | `http://open-services.net/ns/rm#` |
| OSLC Configuration Management 1.0 | built-in `oslc_config` | Apache-2.0 | OS 2023-07-23 | 11,108 / 11,679 | `http://open-services.net/ns/config#` |
| OSLC Architecture Management 3.0 | built-in `oslc_am` | Apache-2.0 | OS 2022-07-11 | 2,348 / 2,902 | `http://open-services.net/ns/am#` |
| OSLC Automation 2.1 | built-in `oslc_auto` | Apache-2.0 | PSD01 2021-01-21 | 13,149 / 13,698 | `http://open-services.net/ns/auto#` |
| ITSMO v2 | built-in `itsmo` | CC-BY-4.0 | v2.0.0-RC.6 (2026-01-01) | 52,675 (2 files) / 39,649 | `https://w3id.org/itsmo#` |
| OSLC PLM | URL only | Apache-2.0 | WD 2024-08-01 | 17,081 | `http://open-services.net/ns/plm#` |
| DevOps Infrastructure core | URL only | CC-BY-4.0 | 1.0.0 (2021) | 14,876 | `http://w3id.org/devops-infra/core#` |
| OSLC Asset / PerfMon / EMS / Recon | rejected | none in file | 2.0-era | 8,743 / 26,006 / 9,956 / 21,815 ≈ | `http://open-services.net/ns/{asset,perfmon,ems,crtv}#` |
| NORIA-O | rejected | BSD-4-Clause | v0.3 (2023-06-06) | ≈183,043 | `https://w3id.org/noria/ontology/` |
| Linked USDL Core | rejected | none | 1.1 (2014) | ≈15,857 | `http://www.linked-usdl.org/ns/usdl-core#` |
| GoodRelations | rejected | CC-BY-3.0 | v1 (stale) | not measured | `http://purl.org/goodrelations/v1#` |
| TM Forum SID / ODA / TIO | rejected | not open | — | — | — |
| schema.org (full) | rejected | CC-BY-SA-3.0 | 29.4 | 1,095,357 | `https://schema.org/` |

### The OSLC vocabularies (shared facts)

- **Publisher:** OASIS Open Services for Lifecycle Collaboration (OSLC) Open Project.
- **Licence:** each vocabulary file starts with "# Copyright <year> OASIS Open … Licensed under the
  Apache License, Version 2.0" and states `dcterms:license
  <http://www.apache.org/licenses/LICENSE-2.0>` (re-read in every downloaded file, including
  Automation 2.1). The project LICENSE adds "Specification documentation is licensed under
  Attribution 4.0 International" and a Specification NonAssertion Covenant; the "may not be
  modified" clause belongs to the HTML specification notices, not to the TTL files. The
  vendored files keep their Apache headers unchanged.
- **Maintenance:** the `oslc-op/oslc-specs` repository had commits from March to June 2026; the
  vocabularies were last published between 2021 and 2023.
- **Formats:** RDFS/OWL Turtle, plus OSLC ResourceShapes (not SHACL) and HTML.
- **Quirks:** OSLC defines no Incident, Problem, ITIL ConfigurationItem or Release class, and
  `oslc:Service` means a service *endpoint* of a ServiceProvider, not an IT service (akb's
  suggestions therefore prefer `itsmo:ITService` for a Service type).
- **Sources (accessed 2027-01-02):** [OASIS OP docs index](https://docs.oasis-open-projects.org/oslc-op/),
  [oslc-admin LICENSE.md](https://github.com/oslc-op/oslc-admin/blob/master/LICENSE.md),
  [CM 3.0 spec notices](https://docs.oasis-open-projects.org/oslc-op/cm/v3.0/os/change-mgt-spec.html),
  [oslc-specs README and commits](https://github.com/oslc-op/oslc-specs/commits/master).

#### OSLC Core 3.0 (`oslc`)

- **Domain:** ITSM / lifecycle integration (protocol terms). **Version:** OASIS Standard,
  `dcterms:issued 2021-08-26`.
- **Size:** 27,734 bytes upstream, 28,252 vendored; 27 classes, 81 properties.
- **Canonical IRI:** `http://open-services.net/ns/core#`. **Download:**
  <https://docs.oasis-open-projects.org/oslc-op/core/v3.0/os/core-vocab.ttl>.
- **Overlap:** uses `dcterms:` properties; `oslc:Comment` parallels `schema:Comment`.
- **akb concept types:** Discussion → `oslc:Discussion`; Comment → `oslc:Comment`;
  `oslc:ServiceProvider`, `oslc:ResourceShape`.
- **Verdict: built-in**, the base namespace of the OSLC domain vocabularies.

#### OSLC Change Management 3.0 (`oslc_cm`)

- **Domain:** ITSM (change, defects, tasks). **Version:** OASIS Standard, issued 2021-05-27.
- **Size:** 14,210 bytes upstream, 14,745 vendored; 9 classes, 27 properties.
- **Canonical IRI:** `http://open-services.net/ns/cm#`. **Download:**
  <https://docs.oasis-open-projects.org/oslc-op/cm/v3.0/os/change-mgt-vocab.ttl>.
- **Overlap:** none.
- **akb concept types:** ChangeRequest → `oslc_cm:ChangeRequest`; Defect/Bug → `oslc_cm:Defect`;
  Task → `oslc_cm:Task`; Enhancement → `oslc_cm:Enhancement`; `oslc_cm:ChangeNotice`,
  `oslc_cm:ReviewTask`; enumerations `State`, `Priority`, `Severity`.
- **Verdict: built-in**, the top-ranked ITSM vocabulary.

#### OSLC Quality Management 2.1 (`oslc_qm`)

- **Domain:** ITSM / testing. **Version:** OASIS Standard, issued 2022-01-19.
- **Size:** 9,994 bytes upstream, 10,538 vendored; 5 classes, 16 properties.
- **Canonical IRI:** `http://open-services.net/ns/qm#`. **Download:**
  <https://docs.oasis-open-projects.org/oslc-op/qm/v2.1/os/quality-management-vocab.ttl>.
- **Overlap:** none.
- **akb concept types:** TestCase → `oslc_qm:TestCase`; TestPlan, TestResult, TestScript,
  TestExecutionRecord.
- **Verdict: built-in.**

#### OSLC Requirements Management 2.1 (`oslc_rm`)

- **Domain:** ITSM / requirements. **Version:** OASIS Standard, issued 2021-06-21.
- **Size:** 7,681 bytes upstream, 8,235 vendored; 2 classes, 15 properties.
- **Canonical IRI:** `http://open-services.net/ns/rm#`. **Download:**
  <https://docs.oasis-open-projects.org/oslc-op/rm/v2.1/os/requirements-management-vocab.ttl>.
- **Overlap:** none.
- **akb concept types:** Requirement → `oslc_rm:Requirement`; `oslc_rm:RequirementCollection`.
- **Verdict: built-in.**

#### OSLC Configuration Management 1.0 (`oslc_config`)

- **Domain:** ITSM / configuration and versions. **Version:** OASIS Standard folder (issued
  2023-07-23; the file itself says `hasVersion "PS"`).
- **Size:** 11,108 bytes upstream, 11,679 vendored; 15 classes, 23 properties.
- **Canonical IRI:** `http://open-services.net/ns/config#`. **Download:**
  <https://docs.oasis-open-projects.org/oslc-op/config/v1.0/os/config-vocab.ttl>.
- **Overlap:** `oslc_config:Activity` parallels `prov:Activity`.
- **akb concept types:** Baseline → `oslc_config:Baseline`; Stream, ChangeSet, Component,
  Configuration. It has a `release` property but **no Release class**.
- **Verdict: built-in.**

#### OSLC Architecture Management 3.0 (`oslc_am`)

- **Domain:** ITSM / architecture. **Version:** OASIS Standard, issued 2022-07-11.
- **Size:** 2,348 bytes upstream, 2,902 vendored; 2 classes, no properties of its own.
- **Canonical IRI:** `http://open-services.net/ns/am#`. **Download:**
  <https://docs.oasis-open-projects.org/oslc-op/am/v3.0/os/architecture-management-vocab.ttl>.
- **Overlap:** none.
- **akb concept types:** an architecture element → `oslc_am:Resource`; `oslc_am:LinkType`.
- **Verdict: built-in** (tiny).

#### OSLC Automation 2.1 (`oslc_auto`)

- **Domain:** ITSM / automation (CI/CD jobs). **Version:** Project Specification Draft 01,
  issued 2021-01-21 (**draft status**).
- **Licence check:** the downloaded file's header says "# Copyright 2020 OASIS Open … Licensed
  under the Apache License, Version 2.0", so it stays a built-in as the verdict required.
- **Size:** 13,149 bytes upstream, 13,698 vendored; 6 classes, 14 properties.
- **Canonical IRI:** `http://open-services.net/ns/auto#`. **Download:**
  <https://docs.oasis-open-projects.org/oslc-op/auto/v2.1/psd01/automation-vocab.ttl>.
- **Overlap:** `oslc_auto:AutomationPlan` parallels `prov:Plan`.
- **akb concept types:** AutomationPlan/Job → `oslc_auto:AutomationPlan`; Run →
  `oslc_auto:AutomationRequest`/`AutomationResult`; `State`, `Verdict`.
- **Verdict: built-in.**

### ITSMO v2: IT Service Management Ontology (`itsmo`)

- **Domain:** ITSM (assets, configuration items, IT services, builds, deployments).
- **Publisher:** Enrico Fagnoni / LinkedData.Center, maintained at gitlab.com/linkeddatacenter/itsmo.
- **Licence:** both `core.ttl` and `vocabularies.ttl` state `dcterms:license
  <http://creativecommons.org/licenses/by/4.0/>` on their dataset descriptions (re-read).
- **Version and maintenance:** v2.0.0-RC.6, issued 2026-01-01, the documentation page is marked
  "draft".
- **Formats:** OWL + SKOS; Turtle, JSON-LD, RDF/XML, N-Triples.
- **Size:** core 17,089 + vocabularies 35,586 = 52,675 bytes upstream; the merged vendored file is
  39,649 bytes (rapper's Turtle is more compact than the OWL-API output); 105 classes (most are
  SKOS concepts of its controlled vocabularies), 54 properties.
- **Canonical IRI:** `https://w3id.org/itsmo#` (the `owl:Ontology` IRI in `core.ttl` is the
  download URL `https://itsmo-efe4e5.gitlab.io/core.ttl`). **Download:**
  <https://itsmo-efe4e5.gitlab.io/core.ttl>, <https://itsmo-efe4e5.gitlab.io/vocabularies.ttl>.
- **Overlap:** `itsmo:ITService` ⊂ `schema:Service`; `Build` and `Deployment` ⊂ `prov:Activity`;
  reuses `dcat:` and `foaf:`.
- **akb concept types:** ConfigurationItem → `itsmo:ConfigurationItem`; Service →
  `itsmo:ITService`; Asset → `itsmo:Asset`; Build → `itsmo:Build`; Deployment →
  `itsmo:Deployment`; Artifact, SoftwareConfiguration. **No Incident, Problem, Change or Release
  classes.**
- **Verdict: built-in**, despite its draft status: it is the only open ontology with
  ITService and ConfigurationItem terms.
- **Sources (accessed 2027-01-02):** [ITSMO documentation](https://itsmo-efe4e5.gitlab.io/),
  [core.ttl](https://itsmo-efe4e5.gitlab.io/core.ttl),
  [vocabularies.ttl](https://itsmo-efe4e5.gitlab.io/vocabularies.ttl).

### OSLC PLM (URL only)

- **Domain:** ITSM / product lifecycle. **Licence:** Apache-2.0 header in the file.
- **Version:** Working Draft, issued 2024-08-01; work continued in 2026.
- **Size:** 17,081 bytes; 9 classes, 33 properties. **IRI:** `http://open-services.net/ns/plm#`.
- **Download:** <https://raw.githubusercontent.com/oslc-op/oslc-specs/master/specs/plm/plm-vocab.ttl>.
- **Overlap/types:** product and part management; overlaps `oslc_config`.
- **Verdict: importable by URL only**: working draft.

### DevOps Infrastructure ontology network (URL only)

- **Domain:** ITSM / infrastructure. **Publisher:** OEG-UPM and Huawei Research Ireland.
- **Licence:** `dcterms:license "https://creativecommons.org/licenses/by/4.0"` in each file.
- **Version:** 1.0.0 modules, 2021 (core issued 2021-02-17). **Stale.**
- **Size:** core 14,876 bytes; 6 classes, 20 properties. **IRI:** `http://w3id.org/devops-infra/core#`
  (plus `/product#`, `/software#`).
- **Download:** <https://raw.githubusercontent.com/oeg-upm/devops-infra/master/ontology/core/ontology.ttl>.
- **Overlap:** its `ConfigurationItem` duplicates `itsmo:ConfigurationItem`.
- **akb concept types:** ConfigurationItem, Service/MicroService (product module).
- **Verdict: importable by URL only**: not maintained since 2021.
- **Sources (accessed 2027-01-02):** [catalogue](https://oeg-upm.github.io/devops-infra/index.html).

### OSLC Asset, Performance Monitoring, Estimation & Measurement, Reconciliation (rejected)

- **Domain:** ITSM. **Licence:** the four TTL files have **no licence header and no
  `dcterms:license`**; the repository README lists them as "Old specs… not actively developed
  (help needed!)".
- **Size:** ≈8,743, ≈26,006, ≈9,956 and ≈21,815 bytes. The Reconciliation vocabulary has the
  closest CI-like terms (`crtv:ComputerSystem`, `crtv:ServiceInstance`).
- **Download:** `https://raw.githubusercontent.com/oslc-op/oslc-specs/master/specs/{asset,perfmon,ems,recon}/…-vocab.ttl`.
- **Verdict: rejected**: licence unclear, old.
- **Sources (accessed 2027-01-02):** [reconciliation-vocab.ttl](https://raw.githubusercontent.com/oslc-op/oslc-specs/master/specs/recon/reconciliation-vocab.ttl),
  [asset-management-vocab.ttl](https://raw.githubusercontent.com/oslc-op/oslc-specs/master/specs/asset/asset-management-vocab.ttl).

### NORIA-O (rejected)

- **Domain:** ITSM / network operations (Orange, EURECOM). **Licence:** `dcterms:license
  <https://spdx.org/licenses/BSD-4-Clause>`; LICENSE.txt clause 3 is the advertising clause.
- **Version:** v0.3 (issued 2022-05-10, modified 2023-06-06). **Size:** ≈183,043 bytes.
- **IRI:** `https://w3id.org/noria/ontology/`. It has `ChangeRequest` and `TroubleTicket`: the
  closest open Incident-like class.
- **Verdict: rejected**: BSD-4-Clause is not on the allowed list.
- **Sources (accessed 2027-01-02):** [repository](https://github.com/Orange-OpenSource/noria-ontology),
  [LICENSE.txt](https://raw.githubusercontent.com/Orange-OpenSource/noria-ontology/master/LICENSE.txt).

### Linked USDL, GoodRelations, TM Forum SID/ODA (rejected)

- **Linked USDL Core** 1.1 (last modified 2014-11-13, ≈15,857 bytes): no licence in the file or
  repository; depends on GoodRelations. Rejected.
  [usdl-core.ttl](https://raw.githubusercontent.com/linked-usdl/usdl-core/master/usdl-core.ttl).
- **GoodRelations** v1: "available under the Creative Commons Attribution 3.0 license", but
  e-commerce-focused and stale. Rejected.
  [heppnetz.de](https://www.heppnetz.de/projects/goodrelations/).
- **TM Forum SID/ODA/TIO:** SID is a UML model; the TIO RDF is member-gated. Rejected.
  [TIO product page](https://www.tmforum.org/resources/introductory-guide/tm-forum-intent-ontology-tio-v3-4-0-tr292/).
- Sources accessed 2027-01-02.

### schema.org, full release (rejected)

- **Licence:** "The Sponsors' copyrights in the schema are licensed … under the Creative Commons
  Attribution-ShareAlike License (version 3.0)."
- **Size:** release 29.4 Turtle is 1,095,357 bytes; no Incident, Problem or ChangeRequest types.
- **Overlap:** akb already ships a curated `schema` subset (46 classes).
- **Verdict: rejected**: share-alike and over 1 MB.
- **Sources (accessed 2027-01-02):** [terms](https://schema.org/docs/terms.html),
  [release file](https://raw.githubusercontent.com/schemaorg/schemaorg/main/data/releases/29.4/schemaorg-current-https.ttl).

## Software packaging and development

| Candidate | Verdict | Licence | Version | Size (bytes) | Namespace |
|---|---|---|---|---|---|
| DOAP | built-in `doap` | Apache-2.0 | schema 2020-04-03 | 55,660 RDF/XML / 32,856 TTL | `http://usefulinc.com/ns/doap#` |
| ADMS 2.0 | built-in `adms` | CC-BY-4.0 | issued 2023-04-05 | 12,687 / 13,109 | `http://www.w3.org/ns/adms#` |
| SPDX 3.0.1 | built-in `spdx` | Community-Spec-1.0 | 3.0.1 (2024-12-17) | 182,034 / 184,060 | `https://spdx.org/rdf/3.0.1/terms/<profile>/` |
| SPDX 3.1-RC1 | URL only | Community-Spec-1.0 | 3.1-RC1 (2026-01-24, pre-release) | 267,844 | `https://spdx.org/rdf/3.1/terms/<profile>/` |
| PackageGraph core | URL only | CC0-1.0 | 0.15.0 (2026-09-02) | 98,608 | `https://purl.org/packagegraph/ontology/core#` |
| SWO | built-in `swo` | CC-BY-4.0 | 2023-03-05 | 3,132,540 RDF/XML / 4,265,925 N-Triples (332,503 gzip) | `http://www.ebi.ac.uk/swo/` |
| SD 1.9.0 | URL only | CC-BY-2.0 / Apache-2.0 | 1.9.0 | 67,311 | `https://w3id.org/okn/o/sd#` |
| SPDX 2.3 | URL only | CC-BY-3.0 (repo) | 2.3 (2022) | 144,138 | `http://spdx.org/rdf/terms#` |
| CycloneDX, purl, CodeMeta, ForgeFed, OpenAPI | rejected | various | — | no OWL | — |
| SEON, ADMS.SW, SwhPkg, Hydra, Git2PROV | rejected | see below | — | — | — |

### DOAP: Description of a Project (`doap`)

- **Domain:** software projects and releases.
- **Publisher:** Edd Wilder-James (Dumbill) and the DOAP authors.
- **Licence:** the file header says "Copyright © 2004-2016 Edd Dumbill … 2018- The DOAP Authors
  … Licensed under the Apache License, Version 2.0" (re-read; the vendored Turtle keeps this
  comment).
- **Version and maintenance:** no version number; last schema change 2020-04-03; lightly
  maintained. Vendored from commit `d164b82d38f7636fe78ff1ef025ef7502fb8538e` (2022-03-13).
- **Formats:** RDF/XML only; converted to Turtle with rapper.
- **Size:** 55,660 bytes of RDF/XML upstream, 32,856 bytes of Turtle vendored; 13 classes,
  43 properties.
- **Canonical IRI:** `http://usefulinc.com/ns/doap#`. **Download:**
  <https://raw.githubusercontent.com/ewilderj/doap/master/schema/doap.rdf>.
- **Overlap:** `doap:Project` parallels `schema:SoftwareSourceCode` and `foaf:Project`; imports
  FOAF.
- **akb concept types:** Project → `doap:Project`; Release → `doap:Version`; Repository →
  `doap:Repository` (Git, Svn, Hg…); Specification → `doap:Specification`.
- **Verdict: built-in.** `doap:Version` is the closest open Release class.
- **Sources (accessed 2027-01-02):** [doap.rdf](https://raw.githubusercontent.com/ewilderj/doap/master/schema/doap.rdf),
  [repository](https://github.com/ewilderj/doap).

### ADMS 2.0 (`adms`)

- **Domain:** asset and release metadata (semantic assets).
- **Publisher:** SEMIC (European Commission), served at the W3C namespace.
- **Licence:** `<http://purl.org/dc/terms/license> <https://creativecommons.org/licenses/by/4.0/>`
  (re-read).
- **Version:** `dcterms:issued 2023-04-05`; SEMIC repository active (pushed 2026-05-26).
- **Formats:** Turtle, RDF/XML, JSON-LD.
- **Size:** 12,687 bytes upstream, 13,109 vendored; 4 classes, 14 properties.
- **Canonical IRI:** `http://www.w3.org/ns/adms#`. **Download:** <https://www.w3.org/ns/adms.ttl>.
- **Overlap:** a companion to `dcat:` (Asset / AssetDistribution parallel Dataset /
  Distribution).
- **akb concept types:** Asset → `adms:Asset`; `adms:AssetDistribution`, `adms:AssetRepository`,
  `adms:Identifier`.
- **Verdict: built-in.**
- **Sources (accessed 2027-01-02):** [adms.ttl](https://www.w3.org/ns/adms.ttl),
  [SEMICeu/ADMS](https://github.com/SEMICeu/ADMS).

### SPDX 3.0.1 (`spdx`)

- **Domain:** software packages, SBOMs, builds, vulnerabilities, licences.
- **Publisher:** the SPDX Project (Linux Foundation), the SPDX working group.
- **Licence:** the file states `dcterms:license <https://spdx.org/licenses/Community-Spec-1.0.html>`
  and `omg-ann:copyright "Copyright (C) 2024 SPDX Project"` (re-read). Community-Spec-1.0 §1.1
  allows reproduction and distribution; §1.2 requires attribution to the Working Group with "the
  material's name, version number, and source". **Licence accepted by the maintainer; the §2
  patent terms are not opted into, so the licence text is kept out of the repository root** and
  no `Notices.md` is filed (§2.1.3 extends the patent grants only to those who do one of these).
  The vendored header names the material ("System Package Data Exchange (SPDX) 3.0.1 model"),
  its version, its source URL and the SPDX working group, and quotes §1 verbatim from the SPDX
  licence list (`spdx/license-list-data` v3.29.0, commit
  `31ba1a50e5397e00a304dbadc76531740e89ee48`); NOTICE repeats the attribution.
- **Version and maintenance:** 3.0.1 (released 2024-12-17) is the latest stable release; 3.1-RC1
  (2026-01-24) is a pre-release and stays importable by URL only. Very active.
- **Formats:** Turtle (OWL + SHACL in one file), JSON-LD context.
- **Size:** 182,034 bytes upstream, 184,060 vendored; 90 classes, 159 properties, 3,735 triples
  (the same as `rapper -c` on the upstream file).
- **Canonical IRI:** `https://spdx.org/rdf/3.0.1/terms/`. Classes sit under one namespace per
  profile (`…/terms/Core/Element`, `…/terms/Software/Package`, `…/terms/Build/Build`,
  `…/terms/Security/Vulnerability`), so, as with UCO, akb registers the common base and classes
  are written `spdx:Software/Package` or as full IRIs (suggestions show full IRIs).
  **Download:** <https://spdx.org/rdf/3.0.1/spdx-model.ttl>.
- **Overlap:** `Core/Person`, `Core/Organization` parallel `prov:`/`foaf:`; `Security/Vulnerability`
  parallels `cve:CVE`.
- **akb concept types:** Package → `spdx:Software/Package`, SBOM → `spdx:Software/Sbom`, Build →
  `spdx:Build/Build` (all three curated suggestions); File → `spdx:Software/File`; Vulnerability
  (`spdx:Security/Vulnerability`, a curated candidate after `cve:CVE` and `stix:Vulnerability`);
  License (`spdx:ExpandedLicensing/License`, a curated candidate after `swo:SWO_0000002`, whose
  licence hierarchy names concrete licences, while SPDX's class is the abstract licence node of
  its licence expressions); Relationship; Agent. SPDX has no release class: Release stays
  `doap:Version`.
- **Verdict: built-in.** Maintained, small and the strongest packaging/SBOM ontology; its licence
  was accepted by the maintainer (see above).
- **Sources (accessed 2027-01-02):** [spdx-model.ttl 3.0.1](https://spdx.org/rdf/3.0.1/spdx-model.ttl),
  [Community-Spec-1.0 in the SPDX licence list](https://raw.githubusercontent.com/spdx/license-list-data/31ba1a50e5397e00a304dbadc76531740e89ee48/text/Community-Spec-1.0.txt),
  [3.1-RC1 model](https://spdx.org/rdf/3.1/spdx-model.ttl),
  [spdx-spec LICENSE](https://raw.githubusercontent.com/spdx/spdx-spec/main/LICENSE),
  [spdx-3-model License.md](https://github.com/spdx/spdx-3-model/blob/main/License.md),
  [releases](https://github.com/spdx/spdx-spec/releases).

### PackageGraph core (URL only)

- **Domain:** packages, versions, dependencies, repositories, distributions.
- **Licence:** `dcterms:license <https://creativecommons.org/publicdomain/zero/1.0/>` (CC0, re-read
  at tag v0.15.0).
- **Version:** `owl:versionInfo "0.15.0"`, `dcterms:modified 2026-09-02`, created 2025-09-05;
  heavy 2026 activity, **one maintainer**.
- **Size:** 98,608 bytes at tag v0.15.0; 41 classes, 166 properties.
- **Canonical IRI:** `https://purl.org/packagegraph/ontology/core#`. **Download:**
  <https://raw.githubusercontent.com/packagegraph/ontology/v0.15.0/core/core.ttl>.
- **Overlap:** aligned to PROV-O, FOAF, SPDX and DOAP.
- **akb concept types:** Package, BinaryPackage, SourcePackage, Version, Dependency, Repository,
  License, Maintainer.
- **Verdict: importable by URL only**: single maintainer, new.
- **Sources (accessed 2027-01-02):** [repository](https://github.com/packagegraph/ontology),
  [core.ttl](https://raw.githubusercontent.com/packagegraph/ontology/main/core/core.ttl).

### SWO: Software Ontology (`swo`)

- **Domain:** software, software versions and licences (mainly bioinformatics software).
- **Publisher:** Allyson Lister, Andy Brown, Duncan Hull, Helen Parkinson, James Malone, Jon Ison,
  Nandini Badarinarayan and Robert Stevens (`terms:creator` in the file).
- **Licence:** `terms:license https://creativecommons.org/licenses/by/4.0/` (re-read);
  `owl:versionInfo 2023-03-05`. Imports BFO, IAO, OBI, EDAM.
- **Embedded third-party terms:** the file includes terms from OBI, IAO, RO, BFO, UO, GO and
  NCBITaxon (and a few APOLLO, OMO and PATO terms), and **25 EDAM classes**
  (`http://edamontology.org/…`), all as published by SWO under CC-BY-4.0. **EDAM itself is
  licensed CC-BY-SA-4.0** (see [EDAM](#provone-bbo-edam-rejected)); whoever reuses those EDAM
  classes beyond SWO may be bound by its share-alike terms. The vendored header and NOTICE say so.
- **Version and maintenance:** last release 2023-03-05; not actively maintained since.
- **Size:** 3,132,540 bytes of RDF/XML upstream; vendored as 4,265,925 bytes of N-Triples
  (lossless; `rapper`'s Turtle writer would drop 79 `swrl:AtomList` triples, see
  [Method](#method)), embedded as 332,503 bytes of gzip; 1,971 classes, 240 properties,
  34,428 triples. 661 of the classes are deprecated duplicates under
  `http://www.ebi.ac.uk/efo/swo/`.
- **Canonical IRI:** `http://www.ebi.ac.uk/swo/` (classes `swo:SWO_0000001`; licences
  `swo:license/SWO_…`, shown as full IRIs by suggestions because a CURIE local name cannot
  contain `/`). **Download:** <http://purl.obolibrary.org/obo/swo.owl>.
- **Overlap:** `swo:SWO_0000001` (software) parallels `doap:Project`, `attack:Software` and
  `uco:observable/Software`; the licence classes parallel SPDX licences.
- **akb concept types:** Software → `swo:SWO_0000001` ("software"); License/Licence →
  `swo:SWO_0000002` ("licence"), with a licence-clause hierarchy (both are curated suggestions);
  SoftwareVersion.
- **Verdict: built-in**, included at the maintainer's direction, above the ~1 MB guideline and
  embedded gzip-compressed.
- **Sources (accessed 2027-01-02):** [swo.owl](http://purl.obolibrary.org/obo/swo.owl),
  [repository](https://github.com/allysonlister/swo).

### SD: Software Description Ontology 1.9.0 (URL only)

- **Licence:** the TTL says `dcterms:license <http://creativecommons.org/licenses/by/2.0/>`; the
  repository LICENSE is Apache-2.0: **conflicting statements**.
- **Version:** 1.9.0 (1.8.0 was 2020-09-29); low maintenance. **Size:** 67,311 bytes; 33 classes,
  142 properties. **IRI:** `https://w3id.org/okn/o/sd#`.
- **Download:** <https://raw.githubusercontent.com/KnowledgeCaptureAndDiscovery/SoftwareDescriptionOntology/master/release/1.9.0/ontology.ttl>.
- **Overlap:** extends schema.org and CodeMeta. **Types:** Software, SoftwareVersion,
  SoftwareConfiguration, SourceCode.
- **Verdict: importable by URL only**.
- **Sources (accessed 2027-01-02):** [repository](https://github.com/KnowledgeCaptureAndDiscovery/SoftwareDescriptionOntology).

### SPDX 2.3 (URL only)

- **Licence:** the file has no licence triple; the `support/2.3` LICENSE is "Creative Commons
  Attribution 3.0 Unported". **Version:** 2.3 (2022-08), **superseded** by SPDX 3.
- **Size:** 144,138 bytes; 42 classes, 106 properties. **IRI:** `http://spdx.org/rdf/terms#`.
- **Download:** <https://raw.githubusercontent.com/spdx/spdx-spec/support/2.3/ontology/spdx-ontology.owl.ttl>.
- **Verdict: importable by URL only**, for reading existing SPDX 2.3 RDF SBOMs.
- **Sources (accessed 2027-01-02):** [LICENSE](https://raw.githubusercontent.com/spdx/spdx-spec/support/2.3/LICENSE).

### CycloneDX, Package URL, CodeMeta, ForgeFed, OpenAPI (rejected)

- **CycloneDX** 1.7 / ECMA-424: JSON Schema, XSD and Protobuf under Apache-2.0; no RDF.
  [specification](https://github.com/CycloneDX/specification).
- **Package URL** (ECMA-427): an identifier syntax; no RDF vocabulary. [purl-spec](https://github.com/package-url/purl-spec).
- **CodeMeta** 4.0: a JSON-LD context mapping to schema.org; no OWL/RDFS. [codemeta](https://github.com/codemeta/codemeta).
- **ForgeFed:** CC0, but only a JSON-LD context. [forgefed.org/ns](https://forgefed.org/ns).
- **OpenAPI:** no official RDF vocabulary found.
- **Verdict: rejected**: no OWL/RDFS vocabulary to import. Sources accessed 2027-01-02.

### SEON, ADMS.SW, Software Heritage, Hydra, Git2PROV (rejected)

- **SEON** (UZH, c. 2012): no licence stated; dormant. [se-on.org](http://se-on.org/).
- **ADMS.SW** 1.00 (2012-06-29): `dcterms:license` "ISA Open Metadata Licence v1.1", a
  non-standard licence. [purl.org/adms/sw](http://purl.org/adms/sw/).
- **Software Heritage SwhPkg:** "an early draft and hasn't been implemented yet".
- **Hydra Core:** CC BY 4.0, but a 2012–2014 Community Group draft about Web APIs.
  [core.jsonld](https://www.w3.org/ns/hydra/core.jsonld).
- **Git2PROV / GitHub2PROV:** converters that emit PROV; no ontology. [Git2PROV](https://github.com/IDLabResearch/Git2PROV).
- **Verdict: rejected.** Sources accessed 2027-01-02.

## Automation and workflow

| Candidate | Verdict | Licence | Version | Size (bytes) | Namespace |
|---|---|---|---|---|---|
| P-Plan 1.3 | URL only | CC-BY-4.0 | 1.3 (2014-03-12) | 16,658 RDF/XML | `http://purl.org/net/p-plan#` |
| wfdesc | URL only | CC-BY-4.0 | 1.0.0-SNAPSHOT (2016) | 24,317 RDF/XML | `http://purl.org/wf4ever/wfdesc#` |
| wfprov | URL only | CC-BY-4.0 | 1.0.0-SNAPSHOT (2016) | 17,561 RDF/XML | `http://purl.org/wf4ever/wfprov#` |
| Workflow Run terms | URL only | Apache-2.0 | 0.6.0 | 9,419 | `https://w3id.org/ro/terms/workflow-run#` |
| CWL RDFS | URL only | none in file | v1.2 terms | 15,681 | `https://w3id.org/cwl/cwl#` |
| ProvONE | rejected | unclear | v1.0 (2015) | 20,302 **[git]** | `http://purl.dataone.org/provone/2015/01/15/ontology#` |
| BBO | rejected | GPL-3.0 | 1.0.0 (2019) | 234,086 **[git]** | not verified |
| EDAM | rejected | CC-BY-SA-4.0 | 1.25 (2026-06-27) | 3,475,749 **[git]** | `http://edamontology.org/` |

OSLC Automation (built-in `oslc_auto`) is described under ITSM.

### P-Plan 1.3 (URL only)

- **Domain:** plans and steps (workflow templates). **Publisher:** Daniel Garijo, Yolanda Gil.
- **Licence:** the 1.3 file states `<terms:license>https://creativecommons.org/licenses/by/4.0/</terms:license>`
  (re-read). The older 1.2 at opmw.org was CC BY-NC-SA 2.0: only 1.3 is usable.
- **Version:** 1.3, modified 2014-03-12; **unmaintained** but stable and cited by SSN 2023.
- **Size:** 16,658 bytes RDF/XML; 11 classes, 21 properties. **IRI:** `http://purl.org/net/p-plan#`.
- **Download:** <https://raw.githubusercontent.com/dgarijo/Vocabularies/master/P-PLAN/Releases/Release12032014/p-plan.owl>.
- **Overlap:** extends `prov:Plan`, `prov:Activity`, `prov:Entity`.
- **akb concept types:** Plan/Runbook → `p-plan:Plan`; Step → `p-plan:Step`; Variable.
- **Verdict: importable by URL only**: unmaintained since 2014.
- **Sources (accessed 2027-01-02):** [documentation](https://vocab.linkeddata.es/p-plan/index.html),
  [opmw.org 1.2](https://www.opmw.org/model/p-plan/).

### wfdesc and wfprov (URL only)

- **Domain:** workflow descriptions and runs (wf4ever Research Object).
- **Licence:** both files state `<dct:license rdf:resource="http://creativecommons.org/licenses/by/4.0/"/>`
  (re-read). **Version:** 1.0.0-SNAPSHOT, 2016-01-28; repository last pushed 2022: **stale**.
- **Size:** wfdesc 24,317 bytes (11 classes, 11 properties); wfprov 17,561 bytes (4 classes,
  10 properties). **IRIs:** `http://purl.org/wf4ever/wfdesc#`, `http://purl.org/wf4ever/wfprov#`.
- **Download:** <https://raw.githubusercontent.com/wf4ever/ro/master/wfdesc.owl>,
  <https://raw.githubusercontent.com/wf4ever/ro/master/wfprov.owl>.
- **Overlap:** aligned with PROV (`wfprov:ProcessRun` ⊂ `prov:Activity`).
- **akb concept types:** Workflow → `wfdesc:Workflow`; Process; Run → `wfprov:WorkflowRun`.
- **Verdict: importable by URL only**: stale.
- **Sources (accessed 2027-01-02):** [wf4ever/ro](https://github.com/wf4ever/ro).

### Workflow Run terms, wfrun (URL only)

- **Licence:** `dct:license <http://spdx.org/licenses/Apache-2.0>` (re-read). **Version:** 0.6.0;
  ro-terms repository pushed 2026-12-04.
- **Size:** 9,419 bytes; 4 classes (ContainerImage, DockerImage, SIFImage, ParameterConnection),
  12 properties. **IRI:** `https://w3id.org/ro/terms/workflow-run#`.
- **Download:** <https://raw.githubusercontent.com/ResearchObject/ro-terms/master/workflow-run/wfrun.ttl>.
- **Verdict: importable by URL only**: tiny and niche (no Workflow, Step or Run classes).
- **Sources (accessed 2027-01-02):** [ro-terms](https://github.com/ResearchObject/ro-terms).

### CWL RDFS (URL only)

- **Licence:** **none in the file**; the cwl-v1.2 specification repository is Apache-2.0.
- **Version:** v1.2 terms (generated by schema-salad). **Size:** 15,681 bytes.
- **IRI:** `https://w3id.org/cwl/cwl#`. **Download:** <https://w3id.org/cwl/cwl.ttl>.
- **Defect:** the published file starts with `@prefix @base: <https://w3id.org/cwl/cwl#> .`,
  which is **invalid Turtle**; akb's parser rejects it (verified below).
- **akb concept types:** Workflow → `cwl:Workflow`; Step → `cwl:WorkflowStep`; CommandLineTool.
- **Verdict: importable by URL only**, after repairing the prefix (see the import example).
- **Sources (accessed 2027-01-02):** [cwl.ttl](https://w3id.org/cwl/cwl.ttl),
  [cwl-v1.2](https://github.com/common-workflow-language/cwl-v1.2).

### ProvONE, BBO, EDAM (rejected)

- **ProvONE** v1.0: the OWL file states no licence, the specification HTML is CC BY 3.0 and the
  repository has none: licence unclear. [provone.owl](https://raw.githubusercontent.com/DataONEorg/sem-prov-ontologies/main/provenance/ProvONE/v1/owl/provone.owl).
- **BBO** (BPMN-based ontology) 1.0.0: GPL-3.0 repository, last push 2019-06-26; 234,086 bytes
  plus a 630,263-byte import. [repository](https://github.com/AminaANNANE/BBO_BPMNbasedOntology).
- **EDAM** 1.25.20260626T1230Z: CC-BY-SA-4.0, 3,475,749 bytes of RDF/XML.
  [releases](https://github.com/edamontology/edamontology/releases). The built-in `swo` includes
  25 EDAM classes as published by SWO under CC-BY-4.0 (see [SWO](#swo-software-ontology-swo)).
- **Verdict: rejected.** Sources accessed 2027-01-02.

## Cross-cutting vocabularies

| Candidate | Verdict | Licence | Version | Size (bytes) | Namespace |
|---|---|---|---|---|---|
| OWL-Time | built-in `time` | CC-BY-4.0 | versionIRI `#2026` (2026-10-06) | 87,925 / 88,476 | `http://www.w3.org/2006/time#` |
| SOSA (2017) | built-in `sosa` | W3C Software and Document + OGC | Rec 2017-10-19 | 27,326 / 32,281 | `http://www.w3.org/ns/sosa/` |
| ORG | built-in `org` | PDDL-1.0 | 0.8, Rec 2014-01-16 | 84,162 / 84,713 | `http://www.w3.org/ns/org#` |
| FOAF | built-in `foaf` | CC-BY-1.0 | 0.99 (2014-01-14) | 44,209 RDF/XML / 23,694 TTL | `http://xmlns.com/foaf/0.1/` |
| vCard | built-in `vcard` | W3C Document License | Note 2014-05-22 | 32,183 / 36,388 | `http://www.w3.org/2006/vcard/ns#` |
| ODRL 2.2 | built-in `odrl` | W3C | Rec 2018-02-15 | 91,012 / 93,735 | `http://www.w3.org/ns/odrl/2/` |
| DQV | built-in `dqv` | W3C Document License | Note 2016-12-15 | 12,246 / 16,444 | `http://www.w3.org/ns/dqv#` |
| gist | URL only | CC-BY-4.0 | 14.1.0 (2026-04-17) | 141,140 | `https://w3id.org/semanticarts/ns/ontology/gist/` |
| SSN (2017) | URL only | W3C + OGC | Rec 2017-10-19 | 22,714 | `http://www.w3.org/ns/ssn/` |
| DCMI Type | URL only | CC-BY-4.0 | 2012-06-14 | 6,958 | `http://purl.org/dc/dcmitype/` |

### OWL-Time (`time`)

- **Domain:** time (instants, intervals, durations, schedules).
- **Publisher:** W3C Spatial Data on the Web WG with OGC.
- **Licence:** `dct:license <https://creativecommons.org/licenses/by/4.0/>`, `dct:rights
  "Copyright © 2006-2026 W3C, OGC. W3C and OGC liability, trademark and document use rules
  apply."` (re-read).
- **Version and maintenance:** `owl:versionIRI <http://www.w3.org/2006/time#2026>`, modified
  2026-10-06; the TR page is a Candidate Recommendation Draft (15 November 2022). Active.
  Vendored from `w3c/sdw-time` commit `8b5b456f1b8c739418d3e7c8dab5057ae3dc20ae`.
- **Formats:** Turtle, RDF/XML, JSON-LD, N-Triples.
- **Size:** 87,925 bytes upstream, 88,476 vendored; 20 classes, 66 properties.
- **Canonical IRI:** `http://www.w3.org/2006/time#`. **Download:**
  <https://raw.githubusercontent.com/w3c/sdw-time/gh-pages/rdf/time.ttl>.
- **Overlap:** `time:Interval` parallels `dcterms:PeriodOfTime`; `time:Instant` parallels
  `prov:InstantaneousEvent`.
- **akb concept types:** Interval/Period → `time:Interval`, `time:ProperInterval`; Instant;
  Duration; DayOfWeek (schedules).
- **Verdict: built-in.**
- **Sources (accessed 2027-01-02):** [time.ttl](https://raw.githubusercontent.com/w3c/sdw-time/gh-pages/rdf/time.ttl),
  [TR](https://www.w3.org/TR/owl-time/),
  [listing](https://api.github.com/repos/w3c/sdw-time/contents/rdf).

### SOSA (`sosa`)

- **Domain:** monitoring and observations.
- **Publisher:** W3C Spatial Data on the Web WG / OGC.
- **Licence:** `dcterms:license <http://www.w3.org/Consortium/Legal/2015/copyright-software-and-document>`
  and `dcterms:license <http://www.opengeospatial.org/ogc/Software>`, `dcterms:rights "Copyright
  2017 W3C/OGC."` (re-read).
- **Version and maintenance:** the **2017 single-file edition**, the W3C Recommendation of
  19 October 2017 and the file served at the namespace (`Accept: text/turtle`). The 2023 modular
  edition (101,772 bytes over six modules **[git]**) is a Working Draft; the verdict allowed either,
  and the Recommendation was chosen for stability (it is also what the namespace serves).
- **Formats:** Turtle, RDF/XML.
- **Size:** 27,326 bytes upstream, 32,281 vendored; 16 classes, 37 properties.
- **Canonical IRI:** `http://www.w3.org/ns/sosa/`. **Download:** <https://www.w3.org/ns/sosa/>.
- **Overlap:** `sosa:Observation` is activity-like (`prov:Activity`); `sosa:Procedure` parallels
  `prov:Plan`.
- **akb concept types:** Observation → `sosa:Observation`; Sensor/Monitor → `sosa:Sensor`;
  Platform; ObservableProperty; FeatureOfInterest; Actuation.
- **Verdict: built-in.**
- **Sources (accessed 2027-01-02):** [namespace](https://www.w3.org/ns/sosa/),
  [TR vocab-ssn](https://www.w3.org/TR/vocab-ssn/),
  [TR vocab-ssn-2023](https://www.w3.org/TR/vocab-ssn-2023/),
  [w3c/sdw-sosa-ssn](https://github.com/w3c/sdw-sosa-ssn).

### ORG: the Organization Ontology (`org`)

- **Domain:** organisations and teams.
- **Licence:** `dct:license <http://www.opendatacommons.org/licenses/pddl/1.0/>` in the file
  (re-read); the Recommendation document is under the W3C Document License.
- **Version:** `owl:versionInfo "0.8"`; W3C Recommendation 16 January 2014. Stable, not active.
- **Size:** 84,162 bytes upstream (multilingual labels), 84,713 vendored; 9 classes, 35 properties.
- **Canonical IRI:** `http://www.w3.org/ns/org#`. **Download:** <https://www.w3.org/ns/org.ttl>.
- **Overlap:** `org:Organization` parallels `schema:Organization`, `prov:Organization`.
- **akb concept types:** Organization → `org:Organization`/`FormalOrganization`; Team →
  `org:OrganizationalUnit`; Membership, Role, Post, Site.
- **Verdict: built-in.**
- **Sources (accessed 2027-01-02):** [org.ttl](https://www.w3.org/ns/org.ttl),
  [TR](https://www.w3.org/TR/vocab-org/).

### FOAF (`foaf`)

- **Domain:** people, groups, accounts.
- **Licence:** the specification page: "This work is licensed under a Creative Commons
  Attribution License [http://creativecommons.org/licenses/by/1.0/]. This copyright applies to the
  FOAF Vocabulary Specification and accompanying documentation in RDF" (re-read on
  xmlns.com/foaf/spec). The RDF file itself has no licence triple.
- **Version:** 0.99, Namespace Document 14 January 2014 (Paddington Edition). **Frozen.**
- **Formats:** RDF/XML (and RDFa); converted to Turtle with rapper.
- **Size:** 44,209 bytes RDF/XML upstream, 23,694 bytes Turtle vendored; 15 classes,
  68 properties.
- **Canonical IRI:** `http://xmlns.com/foaf/0.1/`. **Download:** <http://xmlns.com/foaf/spec/index.rdf>.
- **Overlap:** `foaf:Person`, `foaf:Organization` parallel `schema:`/`prov:`; referenced by DOAP,
  ODRL and vCard.
- **akb concept types:** Person → `foaf:Person`; Group; Organization; Project; OnlineAccount.
- **Verdict: built-in**: frozen but ubiquitous.
- **Sources (accessed 2027-01-02):** [FOAF specification](http://xmlns.com/foaf/spec/),
  [index.rdf](http://xmlns.com/foaf/spec/index.rdf).

### vCard (`vcard`)

- **Domain:** contacts, addresses.
- **Licence:** no triple in the file; the W3C Interest Group Note (22 May 2014) states
  "Copyright © 2014 W3C® (MIT, ERCIM, Keio, Beihang), All Rights Reserved. W3C liability,
  trademark and document use rules apply", which is the W3C Document License (re-read on the TR
  page). It permits copying and distributing unmodified copies with the notice, link and status,
  which the vendored header carries. It is not on the SPDX License List:
  `LicenseRef-W3C-Document-License`.
- **Version:** `owl:versionInfo "Final"`. The served file contains six non-IETF Solid terms
  (AddressBook, WebID…), each commented "not part of vCard as defined by the IETF".
- **Size:** 32,183 bytes upstream, 36,388 vendored; 62 classes (many telephone/email type
  classes), 84 properties.
- **Canonical IRI:** `http://www.w3.org/2006/vcard/ns#`. **Download:** <https://www.w3.org/2006/vcard/ns.ttl>.
- **Overlap:** `vcard:Individual`, `vcard:Organization` parallel `foaf:`/`org:`/`schema:`.
- **akb concept types:** Contact → `vcard:Individual`; Organization; Group; Address.
- **Verdict: built-in.**
- **Sources (accessed 2027-01-02):** [ns.ttl](https://www.w3.org/2006/vcard/ns.ttl),
  [TR](https://www.w3.org/TR/vcard-rdf/),
  [W3C Document License](https://www.w3.org/Consortium/Legal/copyright-documents).

### ODRL 2.2 (`odrl`)

- **Domain:** policies, permissions, obligations.
- **Licence:** `dct:license <https://www.w3.org/Consortium/Legal/2002/ipr-notice-20021231#Copyright/>`
  in the file (re-read): the W3C IPR notice. The Recommendation's copyright line applies the
  "permissive document license", which links to the W3C Software and Document License
  (`https://www.w3.org/Consortium/Legal/2015/copyright-software-and-document`, SPDX
  `W3C-20150513`, re-read on the TR page); earlier notes called it the W3C Document License.
- **Version:** 2.2, W3C Recommendation 15 February 2018; the ODRL Community Group remains active.
- **Size:** 91,012 bytes upstream, 93,735 vendored; 160 classes (its actions, operators and left
  operands are typed `skos:Concept`), 73 properties. ODRL types every property as a
  `skos:Concept` too; akb now reads a term declared both a property and a concept as a property.
- **Canonical IRI:** `http://www.w3.org/ns/odrl/2/`. **Download:**
  <https://www.w3.org/ns/odrl/2/ODRL22.ttl>.
- **Overlap:** `odrl:Policy` parallels `dcterms:Policy`; `odrl:Asset` parallels `adms:Asset`.
- **akb concept types:** Policy → `odrl:Policy` (Set, Offer, Agreement); Permission →
  `odrl:Permission`; Prohibition; Duty.
- **Verdict: built-in.**
- **Sources (accessed 2027-01-02):** [ODRL22.ttl](https://www.w3.org/ns/odrl/2/ODRL22.ttl),
  [TR](https://www.w3.org/TR/odrl-vocab/), [w3c/odrl](https://github.com/w3c/odrl).

### DQV: Data Quality Vocabulary (`dqv`)

- **Domain:** metrics and quality measurements.
- **Licence:** no triple in the file; the W3C Working Group Note (15 December 2016) is "Copyright
  © 2016 W3C® (MIT, ERCIM, Keio, Beihang). W3C liability, trademark and document use rules
  apply": the W3C Document License (re-read on the TR page), `LicenseRef-W3C-Document-License`.
- **Version:** modified 2016-08-26; static. **Formats:** Turtle, RDF/XML, JSON-LD.
- **Size:** 12,246 bytes upstream, 16,444 vendored; 10 classes, 9 properties.
- **Canonical IRI:** `http://www.w3.org/ns/dqv#`. **Download:** <https://www.w3.org/ns/dqv.ttl>.
- **Overlap:** extends DCAT and PROV; `dqv:QualityPolicy` parallels `dcterms:Policy`.
- **akb concept types:** Metric → `dqv:Metric`; QualityMeasurement; Dimension; Category.
- **Verdict: built-in.**
- **Sources (accessed 2027-01-02):** [dqv.ttl](https://www.w3.org/ns/dqv.ttl),
  [TR](https://www.w3.org/TR/vocab-dqv/).

### gist 14.1.0 (URL only)

- **Domain:** upper enterprise ontology. **Publisher:** Semantic Arts.
- **Licence:** `gist:license "https://creativecommons.org/licenses/by/4.0/"` (re-read), with the
  condition that gist terms stay in the gist namespace.
- **Version:** 14.1.0 released 2026-04-17; very active. The `develop` branch has a placeholder
  versionIRI, so import the release tag.
- **Size:** 141,140 bytes at tag v14.1.0; 96 classes, 127 properties.
- **IRI:** `https://w3id.org/semanticarts/ns/ontology/gist/` (confirmed by akb's namespace
  detection). **Download:** <https://raw.githubusercontent.com/semanticarts/gist/v14.1.0/ontologies/gistCore.ttl>.
- **akb concept types:** Organization, Person, Task, Project, Event, ScheduledEvent, Agreement,
  Permission, Requirement, Specification.
- **Verdict: importable by URL only**: an upper ontology is not needed by default.
- **Sources (accessed 2027-01-02):** [gist](https://www.semanticarts.com/gist/),
  [repository](https://github.com/semanticarts/gist).

### SSN (URL only)

- **Licence:** same as SOSA (W3C Software and Document License + OGC). **Version:** W3C
  Recommendation 2017-10-19. **Size:** 22,714 bytes; 11 classes, 26 properties.
- **IRI:** `http://www.w3.org/ns/ssn/`. **Download:** <https://www.w3.org/ns/ssn/> (Turtle by
  content negotiation). It imports SOSA.
- **Verdict: importable by URL only**: SOSA covers the default need.

### DCMI Type Vocabulary (URL only)

- **Licence:** the DCMI copyright page: "RDF and XML schemas that are made available on the DCMI
  Web site … are licensed under a Creative Commons Attribution 4.0 International License".
- **Version:** modified 2012-06-14. **Size:** 6,958 bytes; 12 classes.
- **IRI:** `http://purl.org/dc/dcmitype/`. **Download:**
  <https://www.dublincore.org/specifications/dublin-core/dcmi-terms/dublin_core_type.ttl>.
- **Overlap:** pairs with `dcterms:type`. **Types:** Dataset, Software, Service, Event, Text…
- **Verdict: importable by URL only**: tiny and optional.
- **Sources (accessed 2027-01-02):** [DCMI copyright](https://www.dublincore.org/about/copyright/).

## Known gaps

- **No open, maintained ontology defines an ITIL Incident or Problem class**, nor Known Error,
  Postmortem or Service Level Objective. The closest, NORIA-O `TroubleTicket`, is BSD-4-Clause.
  `case:Investigation` (CASE) is a security investigation, and STIX 2.1 Incident is a stub. akb's
  suggestions leave these types unmatched rather than propose a misleading class.
- **No dedicated Runbook class anywhere.** The nearest are `p-plan:Plan` (URL only),
  `prov:Plan` and `schema:HowTo` (built-in subsets).
- **No Release class** in OSLC; `doap:Version` is the closest open class and is what akb
  suggests for a Release type.
- **CVSS v3.1 and v4.0 are not covered**: SEPSES CVSS models v2 and v3 only, and no maintained
  open CVSS 3.1/4.0 ontology was found.
- **Packaging/SBOM** is covered by SPDX 3.0.1 (`spdx`, Community-Spec-1.0, accepted by the
  maintainer without the §2 patent terms). SPDX 3.1 is still a release candidate (3.1-RC1) and
  importable by URL only.
- **ITSMO is a release candidate** and STONES is version 0.x from one author; both may change.
- **UCO and SPDX CURIEs:** UCO spans one namespace per module and SPDX 3 one per profile, so their
  classes are written `uco:<module>/<Class>` and `spdx:<Profile>/<Class>` or as full IRIs. SWO
  licence classes likewise are `swo:license/SWO_…`.
- **D3FEND and SWO exceed the ~1 MB guideline.** They are built-ins at the maintainer's direction
  and embedded gzip-compressed; importing them writes 3.8 MB and 4.3 MB into the bundle's
  `.okf/ontologies/`. D3FEND also embeds ATT&CK, ATLAS, SPARTA and CWE content under their own
  terms (notices in its header and NOTICE).
- **SWO's EDAM classes:** SWO publishes 25 EDAM classes under CC-BY-4.0, but EDAM is CC-BY-SA-4.0;
  reusing them beyond SWO may carry share-alike obligations. SWO's class IRIs are opaque
  (`SWO_0000001`), so suggestions rely on labels and the curated synonyms, and SWO has had no
  release since 2023.
- **The curated `schema` built-in** reproduces schema.org labels and definitions; schema.org is
  licensed CC-BY-SA-3.0. Resolved by labelling: the file's header states `CC-BY-SA-3.0`, gives
  the Schema.org attribution and offers the subset itself under CC-BY-SA-3.0, and the crate, the
  akb binary and NOTICE list the licence (see [Curated built-ins](#curated-built-ins)).

## Recommended follow-up: an akb-native `itsm` vocabulary

Define a small akb-owned vocabulary (Apache-2.0, for example under
`https://w3id.org/akb/itsm#`) for the ITIL concepts no open ontology covers, aligned to the
built-ins instead of duplicating them:

| Class | Aligned to | Notes |
|---|---|---|
| `itsm:Incident` | `prov:Activity`; affects `itsmo:ITService` / `itsmo:ConfigurationItem` | An unplanned interruption or degradation |
| `itsm:Problem` | `prov:Entity`; may be tracked by an `oslc_cm:ChangeRequest` | The cause of one or more incidents |
| `itsm:KnownError` | ⊂ `itsm:Problem` | A problem with a documented root cause and workaround |
| `itsm:Postmortem` | `prov:Entity`, `prov:wasDerivedFrom` an incident | The review written after an incident |
| `itsm:Runbook` | ⊂ `prov:Plan`; steps as `schema:HowToStep` | Operational procedure |
| `itsm:ServiceLevelObjective` | measured by `dqv:Metric` / `sosa:Observation`; about an `itsmo:ITService` | Target for a service level indicator |

It would be a generated or curated built-in like `okf`/`aixf`, and its classes would be added to
the suggestion synonyms (Incident, Problem, Postmortem, Runbook, SLO).

Other follow-ups: move `spdx` to SPDX 3.1 when it is released; revisit SOSA 2023 when it becomes
a Recommendation.

## Importing the URL-only ontologies

`akb ontology import` takes a built-in name or a **file** (Turtle, N-Triples or RDF/XML); it
does not fetch URLs. Download first, then import the file. Pass `--prefix`, and `--iri` where the
detected namespace would be a sub-namespace. D3FEND, SWO and SPDX 3.0.1, once on this list, are
built-ins now (`akb ontology import <bundle> spdx`). Each command below was run on 2027-01-02
against a fresh bundle (`akb init <bundle>`):

```sh
B=./my-bundle
curl -sSfLo spdx-3.1-rc1.ttl https://spdx.org/rdf/3.1/spdx-model.ttl
akb ontology import $B spdx-3.1-rc1.ttl --prefix spdx31 --iri https://spdx.org/rdf/3.1/terms/
curl -sSfLo packagegraph-core.ttl https://raw.githubusercontent.com/packagegraph/ontology/v0.15.0/core/core.ttl
akb ontology import $B packagegraph-core.ttl --prefix pkg
curl -sSfLo gistCore.ttl https://raw.githubusercontent.com/semanticarts/gist/v14.1.0/ontologies/gistCore.ttl
akb ontology import $B gistCore.ttl --prefix gist
curl -sSfLo ssn.ttl -H 'Accept: text/turtle' https://www.w3.org/ns/ssn/
akb ontology import $B ssn.ttl --prefix ssn
curl -sSfLo dcmitype.ttl https://www.dublincore.org/specifications/dublin-core/dcmi-terms/dublin_core_type.ttl
akb ontology import $B dcmitype.ttl --prefix dcmitype
curl -sSfLo p-plan.owl https://raw.githubusercontent.com/dgarijo/Vocabularies/master/P-PLAN/Releases/Release12032014/p-plan.owl
akb ontology import $B p-plan.owl --prefix p-plan
curl -sSfLo wfdesc.owl https://raw.githubusercontent.com/wf4ever/ro/master/wfdesc.owl
akb ontology import $B wfdesc.owl --prefix wfdesc
curl -sSfLo wfprov.owl https://raw.githubusercontent.com/wf4ever/ro/master/wfprov.owl
akb ontology import $B wfprov.owl --prefix wfprov
curl -sSfLo wfrun.ttl https://raw.githubusercontent.com/ResearchObject/ro-terms/master/workflow-run/wfrun.ttl
akb ontology import $B wfrun.ttl --prefix wfrun
curl -sSfLo devops-core.ttl https://raw.githubusercontent.com/oeg-upm/devops-infra/master/ontology/core/ontology.ttl
akb ontology import $B devops-core.ttl --prefix devops
curl -sSfLo sd.ttl https://raw.githubusercontent.com/KnowledgeCaptureAndDiscovery/SoftwareDescriptionOntology/master/release/1.9.0/ontology.ttl
akb ontology import $B sd.ttl --prefix sd
curl -sSfLo spdx-2.3.ttl https://raw.githubusercontent.com/spdx/spdx-spec/support/2.3/ontology/spdx-ontology.owl.ttl
akb ontology import $B spdx-2.3.ttl --prefix spdx2
curl -sSfLo plm-vocab.ttl https://raw.githubusercontent.com/oslc-op/oslc-specs/master/specs/plm/plm-vocab.ttl
akb ontology import $B plm-vocab.ttl --prefix oslc_plm
# CWL: the published file is invalid Turtle (`@prefix @base:`); rename the prefix first.
curl -sSfLo cwl.ttl https://w3id.org/cwl/cwl.ttl
sed 's/@base:/cwl:/g' cwl.ttl > cwl-fixed.ttl
akb ontology import $B cwl-fixed.ttl --prefix cwl --iri 'https://w3id.org/cwl/cwl#'
```

Results (2027-01-02, `target/release/akb`):

| Prefix | Download | Import | Registered namespace | Classes | Properties |
|---|---|---|---|---|---|
| spdx31 | 267,844 bytes | ok | `https://spdx.org/rdf/3.1/terms/` | 166 | 262 |
| pkg | 98,608 | ok | `https://purl.org/packagegraph/ontology/core#` | 41 | 166 |
| gist | 141,140 | ok | `https://w3id.org/semanticarts/ns/ontology/gist/` | 96 | 127 |
| ssn | 22,714 | ok | `http://www.w3.org/ns/ssn/` | 11 | 26 |
| dcmitype | 6,958 | ok | `http://purl.org/dc/dcmitype/` | 12 | 0 |
| p-plan | 16,658 | ok (RDF/XML) | `http://purl.org/net/p-plan#` | 11 | 21 |
| wfdesc | 24,317 | ok (RDF/XML) | `http://purl.org/wf4ever/wfdesc#` | 11 | 11 |
| wfprov | 17,561 | ok (RDF/XML) | `http://purl.org/wf4ever/wfprov#` | 4 | 10 |
| wfrun | 9,419 | ok | `https://w3id.org/ro/terms/workflow-run#` | 4 | 12 |
| devops | 14,876 | ok | `http://w3id.org/devops-infra/core#` | 6 | 20 |
| sd | 67,311 | ok | `https://w3id.org/okn/o/sd#` | 33 | 142 |
| spdx2 | 144,138 | ok | `http://spdx.org/rdf/terms#` | 42 | 106 |
| oslc_plm | 17,081 | ok | `http://open-services.net/ns/plm#` | 9 | 33 |
| cwl | 15,681 | **fails as published**: `ontology parse error: Parser error at line 1 between columns 9 and 14: The PREFIX keyword should be followed by a prefix like 'ex:'`; ok after the `sed` repair | `https://w3id.org/cwl/cwl#` | 116 | 56 |

Every URL was reachable. Only CWL fails, because of the invalid prefix declaration in the
upstream file.

## Verification of the built-ins

- **Parsing.** Every vendored file parses with akb's own parser (`parse_ontology`, used by
  `OntologyManager::import`); no serialisation fix was needed beyond the CRLF normalisation of
  ITSMO's core file. For every file, the triple count in `akb ontology show` equals `rapper -c`.
  For D3FEND (47,824), SWO (34,428) and SPDX (3,735) it also equals `rapper -c` on the upstream
  download, and a unit test (`compressed_builtins_keep_every_upstream_triple`) checks the D3FEND
  and SWO counts.
- **Offline import.** With the release binary, each of the 28 built-ins was imported into its own
  scratch bundle with an unreachable proxy (`https_proxy=http://127.0.0.1:9`, where `curl`
  exits 7), a type was mapped, and `akb ontology check` reported 100% coverage for every one.
  All 28 were also imported inside a network namespace with no interfaces (`unshare -rn`).

  | Built-in | Classes | Properties | Mapped type → class | Coverage |
  |---|---|---|---|---|
  | cwe | 11 | 65 | Weakness → `cwe:CWE` | 100% |
  | capec | 11 | 54 | AttackPattern → `capec:CAPEC` | 100% |
  | cve | 9 | 16 | Vulnerability → `cve:CVE` | 100% |
  | cvss | 7 | 26 | SeverityScore → `cvss:CVSS3BaseMetric` | 100% |
  | attack | 13 | 30 | Technique → `attack:Technique` | 100% |
  | uco | 420 | 757 | Tool → `uco:tool/Tool` | 100% |
  | case | 11 | 10 | Investigation → `case:Investigation` | 100% |
  | d3fend | 4,496 | 295 | Countermeasure → `d3fend:DefensiveTechnique` | 100% |
  | stix | 96 | 293 | Indicator → `stix:Indicator` | 100% |
  | oslc | 27 | 81 | Discussion → `oslc:Discussion` | 100% |
  | oslc_cm | 9 | 27 | ChangeRequest → `oslc_cm:ChangeRequest` | 100% |
  | oslc_qm | 5 | 16 | TestCase → `oslc_qm:TestCase` | 100% |
  | oslc_rm | 2 | 15 | Requirement → `oslc_rm:Requirement` | 100% |
  | oslc_config | 15 | 23 | Baseline → `oslc_config:Baseline` | 100% |
  | oslc_am | 2 | 0 | ArchitectureElement → `oslc_am:Resource` | 100% |
  | oslc_auto | 6 | 14 | AutomationPlan → `oslc_auto:AutomationPlan` | 100% |
  | itsmo | 105 | 54 | ConfigurationItem → `itsmo:ConfigurationItem` | 100% |
  | doap | 13 | 43 | Project → `doap:Project` | 100% |
  | adms | 4 | 14 | Asset → `adms:Asset` | 100% |
  | swo | 1,971 | 240 | Software → `swo:SWO_0000001` | 100% |
  | spdx | 90 | 159 | Package → `spdx:Software/Package` | 100% |
  | time | 20 | 66 | Interval → `time:Interval` | 100% |
  | sosa | 16 | 37 | Observation → `sosa:Observation` | 100% |
  | org | 9 | 35 | Team → `org:OrganizationalUnit` | 100% |
  | foaf | 15 | 68 | Person → `foaf:Person` | 100% |
  | vcard | 62 | 84 | Contact → `vcard:Individual` | 100% |
  | odrl | 160 | 73 | Policy → `odrl:Policy` | 100% |
  | dqv | 10 | 9 | Metric → `dqv:Metric` | 100% |

- **Suggestions.** In a bundle with every built-in registered, `akb ontology suggest`
  proposes first: Vulnerability → `cve:CVE`, Weakness → `cwe:CWE`, AttackPattern →
  `capec:CAPEC`, Technique → `attack:Technique`, ChangeRequest → `oslc_cm:ChangeRequest`,
  Defect → `oslc_cm:Defect`, Requirement → `oslc_rm:Requirement`, TestCase →
  `oslc_qm:TestCase`, ConfigurationItem → `itsmo:ConfigurationItem`, Service →
  `itsmo:ITService`, Organization → `vcard:Organization` (with `foaf:`, `org:`, `prov:` at the
  same score), Person → `foaf:Person`/`prov:Person`, Policy → `dcterms:Policy`/`odrl:Policy`,
  Observation → `sosa:Observation`, Project → `foaf:Project` (then `doap:Project`), Release →
  `doap:Version`, Countermeasure → `d3fend:DefensiveTechnique` (then `stix:CourseOfAction`),
  Mitigation → `stix:CourseOfAction` (then `attack:Mitigation`), Offensive Technique →
  `d3fend:OffensiveTechnique`, Artifact and Digital Artifact → `d3fend:DigitalArtifact`,
  Software → `swo:SWO_0000001`, License → `swo:SWO_0000002` (then
  `spdx:ExpandedLicensing/License`), Package → `spdx:Software/Package`, SBOM →
  `spdx:Software/Sbom`, Build → `spdx:Build/Build` (then `itsmo:Build`). Vulnerability keeps
  `cve:CVE` first, then `stix:Vulnerability` and `spdx:Security/Vulnerability`. D3FEND, SWO and
  SPDX displace none of the earlier first choices. Incident gets no candidate from the vendored built-ins (with the
  curated ones registered too, only `schema:Comment` at 0.06).
- **Speed with D3FEND and SWO** (release binary, 2027-01-02, wall clock): `akb ontology import`
  of `d3fend` 0.10–0.16 s and of `swo` 0.14–0.17 s (decompression, parsing and writing the
  3.8 MB and 4.3 MB copies); `akb ontology suggest` for 8 types 0.12–0.14 s with only
  `d3fend` and `swo` registered and 0.16 s with all 34 built-ins (about 7,800 classes);
  `akb ontology check` 0.13 s.
- **Binary size.** Release `akb`: 29,283,128 bytes before the 25 vendored built-ins, 30,690,032
  bytes after: **+1,406,904 bytes** (+4.8%), about the size of the embedded Turtle. Adding D3FEND
  and SWO (gzip-compressed) took it from 31,224,120 bytes to 32,410,336: **+1,186,216 bytes**
  (+3.8%), the 1,167,890 compressed bytes plus `flate2`'s decoder. `akb-wasm` does not depend on
  `akb-ontology` (only its tests use `akb-oci`, which does), so the WebAssembly build is
  unchanged. `akb-server` links `akb-ontology` but never calls `builtin_turtle`, so the embedded
  ontologies are not linked in: 27,394,632 bytes before D3FEND and SWO, 27,394,696 after (+64).
  Adding SPDX 3.0.1 took the release `akb` from 31,872,488 bytes to 32,061,416: **+188,928 bytes**
  (+0.6%), about its 184,060 bytes of Turtle.
- **Packaging.** `cargo package --list -p akb-ontology` includes `builtin/d3fend.ttl.gz` and
  `builtin/swo.ttl.gz` (the crate's `include` lists `builtin/*.ttl.gz`); with `spdx.ttl` the
  crate packages as 49 files, 2.8 MiB (1.4 MiB compressed), and `cargo publish --workspace
  --dry-run` (CI's `publish-dry-run` job) passes.
- **Crate licence.** `akb-ontology`'s `license` is `Apache-2.0` (akb's code) `AND` every SPDX
  License List identifier of the curated and vendored files: `CC-BY-4.0 AND CC-BY-1.0 AND
  CC-BY-SA-3.0 AND MIT AND PDDL-1.0 AND W3C-20150513 AND OGC-1.0 AND Community-Spec-1.0`. The
  akb binary (`bins/akb`), which embeds the files, declares the same expression. The Cargo
  manual asks for identifiers from the SPDX License List, so the five `LicenseRef`s
  ([SPDX licence identifiers](#spdx-licence-identifiers)) stay in the file headers, the crate
  README and NOTICE, not in `license`. A unit test (`crate_license_covers_every_builtin_licence`)
  checks that the expression names every listed licence of the built-ins and nothing else, and
  that every `LicenseRef` is defined in the crate README and NOTICE. `akb-server` links
  `akb-ontology` but its release binary contains none of the ontology text (`strings` finds no
  `Vendored for akb-ontology`), so it stays `Apache-2.0`.
  The repository has no licence checker (no `cargo-deny` configuration) to update.
