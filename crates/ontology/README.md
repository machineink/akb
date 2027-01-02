# akb-ontology

Ontology management for OKF bundles.

- Registry in `.okf/ontology.yaml`; 35 built-in ontologies (below)
- Import Turtle, N-Triples and RDF/XML files or a built-in by name; search terms; map concept types to classes
- Coverage checks, suggestions, SKOS/OWL export of a bundle's taxonomy, ontology diffs

## Built-in ontologies

`akb ontology import <bundle> <name>` registers one without a network; `akb ontology builtins`
prints this list as JSON. The vendored files in [`builtin/`](builtin/) are third-party ontologies,
unmodified except for a provenance header (and, where noted, RDF/XML→Turtle or →N-Triples
conversion or a merge of modules into one file); the two large ones, D3FEND and SWO, are stored
gzip-compressed (`*.ttl.gz`) and decompressed when imported; [`docs/ontologies/vendor.sh`](../../docs/ontologies/vendor.sh)
rebuilds them and [`docs/ontologies/ANALYSIS.md`](../../docs/ontologies/ANALYSIS.md) explains the
selection. The curated built-ins (`skos`, `dcterms`, `dcat`, `prov`, `schema`) were written for
akb but copy official IRIs, labels and definitions from their vocabularies, so each is under its
upstream licence. Attributions are in the repository's `NOTICE`. Each curated and vendored file's
header states its licence as an `SPDX-License-Identifier`, the same expression as the `license`
of `akb ontology builtins`; `LicenseRef-*` names a licence that is not on the SPDX License List
and is defined in the header and in `NOTICE`. Where a licence asks for its full text on every
copy, the text follows the header.

| Name | Ontology | Namespace | Licence | SPDX-License-Identifier | Source |
|---|---|---|---|---|---|
| `skos` | SKOS (core), curated by akb | `http://www.w3.org/2004/02/skos/core#` | W3C Document License | `LicenseRef-W3C-Document-License` | [W3C SKOS](https://www.w3.org/TR/skos-reference/) |
| `dcterms` | DCMI Metadata Terms (core), curated by akb | `http://purl.org/dc/terms/` | CC-BY-4.0 | `CC-BY-4.0` | [DCMI](https://www.dublincore.org/specifications/dublin-core/dcmi-terms/) |
| `dcat` | DCAT 3 (core), curated by akb | `http://www.w3.org/ns/dcat#` | CC-BY-4.0 (the DCAT RDF's `dcterms:license`) | `CC-BY-4.0` | [W3C DCAT 3](https://www.w3.org/TR/vocab-dcat-3/) |
| `prov` | PROV-O (core), curated by akb | `http://www.w3.org/ns/prov#` | W3C Document License | `LicenseRef-W3C-Document-License` | [W3C PROV-O](https://www.w3.org/TR/prov-o/) |
| `schema` | Schema.org subset, curated by akb | `https://schema.org/` | CC-BY-SA-3.0 (the subset is offered under CC-BY-SA-3.0 too) | `CC-BY-SA-3.0` | [schema.org](https://schema.org/) |
| `okf` | OKF v0.3, generated from LinkML | `https://w3id.org/okf/ns#` | — | — | embedded LinkML schema |
| `aixf` | AI-XF v0.6.2, generated from LinkML | `https://w3id.org/ai-xf/ns#` | — | — | embedded LinkML schema |
| `cwe` | SEPSES CWE 2.0.0 | `http://w3id.org/sepses/vocab/ref/cwe#` | CC-BY-4.0 | `CC-BY-4.0` | [sepses/vocab](https://github.com/sepses/vocab) |
| `capec` | SEPSES CAPEC 2.0.0 | `http://w3id.org/sepses/vocab/ref/capec#` | CC-BY-4.0 | `CC-BY-4.0` | [sepses/vocab](https://github.com/sepses/vocab) |
| `cve` | SEPSES CVE 2.0.0 | `http://w3id.org/sepses/vocab/ref/cve#` | CC-BY-4.0 | `CC-BY-4.0` | [sepses/vocab](https://github.com/sepses/vocab) |
| `cvss` | SEPSES CVSS 2.0.0 (v2/v3) | `http://w3id.org/sepses/vocab/ref/cvss#` | CC-BY-4.0 | `CC-BY-4.0` | [sepses/vocab](https://github.com/sepses/vocab) |
| `attack` | SEPSES ATT&CK 2.0.0 | `http://w3id.org/sepses/vocab/ref/attack#` | CC-BY-4.0 | `CC-BY-4.0` | [sepses/vocab](https://github.com/sepses/vocab) |
| `uco` | Unified Cyber Ontology 1.5.0, modules merged (with SHACL shapes) | `https://ontology.unifiedcyberontology.org/uco/` | Apache-2.0 | `Apache-2.0` | [ucoProject/UCO](https://github.com/ucoProject/UCO) |
| `case` | CASE 1.5.0, modules merged (uses UCO) | `https://ontology.caseontology.org/case/investigation/` | Apache-2.0 | `Apache-2.0` | [casework/CASE](https://github.com/casework/CASE) |
| `stix` | STONES 0.3.1 (STIX 2.1 in OWL) | `https://cyberterrain.org/ns/stones#` | MIT | `MIT` | [Cyber-Terrain-Ontology/stones](https://github.com/Cyber-Terrain-Ontology/stones) |
| `d3fend` | MITRE D3FEND 1.7.0, gzip-compressed (embeds ATT&CK, ATLAS, SPARTA and CWE content) | `http://d3fend.mitre.org/ontologies/d3fend.owl#` | MIT + D3FEND Terms of Use | `MIT AND LicenseRef-D3FEND-Terms-of-Use AND LicenseRef-MITRE-ATTACK-Terms-of-Use AND Apache-2.0 AND LicenseRef-Aerospace-SPARTA-Terms-of-Service AND LicenseRef-CWE-Terms-of-Use` | [d3fend.mitre.org](https://d3fend.mitre.org/resources/ontology/) |
| `oslc` | OSLC Core 3.0 | `http://open-services.net/ns/core#` | Apache-2.0 | `Apache-2.0` | [OASIS OSLC](https://docs.oasis-open-projects.org/oslc-op/) |
| `oslc_cm` | OSLC Change Management 3.0 | `http://open-services.net/ns/cm#` | Apache-2.0 | `Apache-2.0` | [OASIS OSLC](https://docs.oasis-open-projects.org/oslc-op/) |
| `oslc_qm` | OSLC Quality Management 2.1 | `http://open-services.net/ns/qm#` | Apache-2.0 | `Apache-2.0` | [OASIS OSLC](https://docs.oasis-open-projects.org/oslc-op/) |
| `oslc_rm` | OSLC Requirements Management 2.1 | `http://open-services.net/ns/rm#` | Apache-2.0 | `Apache-2.0` | [OASIS OSLC](https://docs.oasis-open-projects.org/oslc-op/) |
| `oslc_config` | OSLC Configuration Management 1.0 | `http://open-services.net/ns/config#` | Apache-2.0 | `Apache-2.0` | [OASIS OSLC](https://docs.oasis-open-projects.org/oslc-op/) |
| `oslc_am` | OSLC Architecture Management 3.0 | `http://open-services.net/ns/am#` | Apache-2.0 | `Apache-2.0` | [OASIS OSLC](https://docs.oasis-open-projects.org/oslc-op/) |
| `oslc_auto` | OSLC Automation 2.1 (PSD01 draft) | `http://open-services.net/ns/auto#` | Apache-2.0 | `Apache-2.0` | [OASIS OSLC](https://docs.oasis-open-projects.org/oslc-op/) |
| `itsmo` | ITSMO v2.0.0-RC.6, core and vocabularies merged | `https://w3id.org/itsmo#` | CC-BY-4.0 | `CC-BY-4.0` | [ITSMO](https://itsmo-efe4e5.gitlab.io/) |
| `doap` | DOAP, converted from RDF/XML | `http://usefulinc.com/ns/doap#` | Apache-2.0 | `Apache-2.0` | [ewilderj/doap](https://github.com/ewilderj/doap) |
| `adms` | ADMS 2.0 | `http://www.w3.org/ns/adms#` | CC-BY-4.0 | `CC-BY-4.0` | [w3.org/ns/adms](https://www.w3.org/ns/adms.ttl) |
| `swo` | Software Ontology 2023-03-05, RDF/XML→N-Triples, gzip-compressed (includes 25 EDAM classes; EDAM is CC-BY-SA-4.0) | `http://www.ebi.ac.uk/swo/` | CC-BY-4.0 | `CC-BY-4.0` | [allysonlister/swo](https://github.com/allysonlister/swo) |
| `spdx` | System Package Data Exchange (SPDX) 3.0.1 model, OWL with SHACL shapes, by the SPDX working group (Linux Foundation) | `https://spdx.org/rdf/3.0.1/terms/` | Community Specification License 1.0 (§1 quoted in the header; §2 patent terms not opted into) | `Community-Spec-1.0` | [spdx.org/rdf/3.0.1](https://spdx.org/rdf/3.0.1/spdx-model.ttl) |
| `time` | OWL-Time (2026) | `http://www.w3.org/2006/time#` | CC-BY-4.0 | `CC-BY-4.0` | [w3c/sdw-time](https://github.com/w3c/sdw-time) |
| `sosa` | SOSA (2017 Recommendation) | `http://www.w3.org/ns/sosa/` | W3C Software and Document + OGC | `W3C-20150513 AND OGC-1.0` | [w3.org/ns/sosa](https://www.w3.org/ns/sosa/) |
| `org` | W3C Organization Ontology | `http://www.w3.org/ns/org#` | PDDL-1.0 | `PDDL-1.0` | [w3.org/ns/org](https://www.w3.org/ns/org.ttl) |
| `foaf` | FOAF 0.99, converted from RDF/XML | `http://xmlns.com/foaf/0.1/` | CC-BY-1.0 | `CC-BY-1.0` | [xmlns.com/foaf](http://xmlns.com/foaf/spec/) |
| `vcard` | W3C vCard Ontology | `http://www.w3.org/2006/vcard/ns#` | W3C Document License | `LicenseRef-W3C-Document-License` | [w3.org/2006/vcard](https://www.w3.org/2006/vcard/ns.ttl) |
| `odrl` | ODRL 2.2 | `http://www.w3.org/ns/odrl/2/` | W3C Software and Document License | `W3C-20150513` | [w3.org/ns/odrl/2](https://www.w3.org/ns/odrl/2/ODRL22.ttl) |
| `dqv` | Data Quality Vocabulary | `http://www.w3.org/ns/dqv#` | W3C Document License | `LicenseRef-W3C-Document-License` | [w3.org/ns/dqv](https://www.w3.org/ns/dqv.ttl) |

UCO and CASE use one namespace per module and SPDX 3 one per profile, so UCO classes are written
`uco:core/UcoObject`, `uco:tool/Tool` and SPDX classes `spdx:Software/Package`, or as full IRIs
(SWO licences likewise: `swo:license/SWO_1000005`). D3FEND and
SWO exceed the ~1 MB guideline for built-ins; they are included at the maintainer's direction.
D3FEND registers under the prefix `d3fend` (pass `--prefix d3f` for D3FEND's own prefix); SWO
classes have opaque names (`swo:SWO_0000001` is "software").

`OntologyManager::suggest` ranks classes by token similarity and, for a few concept types whose
best class the built-ins name differently, ranks curated classes first
([`synonyms`](src/synonyms.rs): Vulnerability → `cve:CVE`, Weakness → `cwe:CWE`,
AttackPattern → `capec:CAPEC`, Countermeasure → `d3fend:DefensiveTechnique`, Artifact →
`d3fend:DigitalArtifact`, Software → `swo:SWO_0000001`, License → `swo:SWO_0000002`, Package →
`spdx:Software/Package`, SBOM → `spdx:Software/Sbom`, Build → `spdx:Build/Build`, Service →
`itsmo:ITService`, Release → `doap:Version`, …). No open
ontology defines an ITIL Incident or Problem; those types stay unmatched.

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. akb's code is
licensed under Apache-2.0; the curated and vendored ontologies keep their own licences (see
above). The crate's `license` is therefore the SPDX expression `Apache-2.0 AND CC-BY-4.0 AND
CC-BY-1.0 AND CC-BY-SA-3.0 AND MIT AND PDDL-1.0 AND W3C-20150513 AND OGC-1.0 AND
Community-Spec-1.0`: akb's code and every SPDX License List identifier of the files. Cargo accepts
only identifiers from that list, so the terms without one, which the file headers write as
`LicenseRef`s, are listed here and in `NOTICE` instead. The akb binary also contains material
under the terms listed in NOTICE, which have no SPDX identifier. They are:

- `LicenseRef-D3FEND-Terms-of-Use`: the D3FEND Terms of Use, <https://d3fend.mitre.org/tou/>
  (`d3fend`);
- `LicenseRef-MITRE-ATTACK-Terms-of-Use`: the MITRE ATT&CK Terms of Use,
  <https://attack.mitre.org/resources/legal-and-branding/terms-of-use/> (ATT&CK content embedded
  in `d3fend`);
- `LicenseRef-Aerospace-SPARTA-Terms-of-Service`: the Aerospace SPARTA Terms of Service,
  <https://sparta.aerospace.org/terms-of-service> (SPARTA content embedded in `d3fend`);
- `LicenseRef-CWE-Terms-of-Use`: the CWE Terms of Use,
  <https://cwe.mitre.org/about/termsofuse.html> (CWE names embedded in `d3fend`);
- `LicenseRef-W3C-Document-License`: the W3C Document License,
  <https://www.w3.org/Consortium/Legal/copyright-documents>, quoted in the headers from its 2023
  version (`vcard`, `dqv`, and the curated `skos` and `prov`).

`spdx` is used under Community-Spec-1.0's copyright licence (section 1) only; akb does not opt
into its section 2 patent terms.

`schema` is a curated subset of Schema.org, which is licensed CC-BY-SA-3.0; as the licence
requires, the subset itself is offered under CC-BY-SA-3.0 (attribution: Schema.org,
<https://schema.org/>, CC BY-SA 3.0). The akb binary embeds it unchanged alongside other works,
as part of a collection, not an adaptation, so the share-alike terms cover that file only.
