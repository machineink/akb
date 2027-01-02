---
type: Software Component
id: akb-ontology
title: akb-ontology
description: "Ontology crate: registry, built-in vocabularies, type mapping, coverage checks, suggestions, SKOS/OWL export and diffs."
resource: https://github.com/machineink/akb/tree/main/crates/ontology
tags:
  - crate
  - ontology
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: depends-on
    to: akb-rdf
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: depends-on
    to: akb-linkml
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Responsibilities

State lives in `.okf/ontology.yaml` and `.okf/ontologies/`.

# Built-in ontologies

`akb ontology builtins` lists 35, importable by name without a network:

- curated by akb: SKOS, DCTERMS, DCAT, PROV and a schema.org subset; OKF and AI-XF are generated
  from LinkML;
- security: SEPSES CWE, CAPEC, CVE, CVSS and ATT&CK (`cwe`, `capec`, `cve`, `cvss`,
  `attack`), UCO (`uco`), CASE (`case`), STIX 2.1 as OWL (`stix`, from STONES) and
  MITRE D3FEND (`d3fend`);
- IT service management: OSLC Core, Change, Quality, Requirements, Configuration, Architecture and
  Automation (`oslc`, `oslc_cm`, `oslc_qm`, `oslc_rm`, `oslc_config`, `oslc_am`,
  `oslc_auto`) and ITSMO (`itsmo`);
- software and cross-cutting: DOAP, ADMS, the Software Ontology (`swo`), SPDX 3.0.1 (`spdx`),
  OWL-Time, SOSA, ORG, FOAF, vCard, ODRL and DQV.

The third-party ones are vendored unmodified apart from a provenance header (and RDF/XML to
Turtle or module merges) by `docs/ontologies/vendor.sh`; `docs/ontologies/ANALYSIS.md` records
the selection, the ontologies left to import from a downloaded file (SPDX 3.1-RC1, gist, …) and
the gaps. D3FEND and SWO, above the ~1 MB guideline, are embedded gzip-compressed. No open ontology
defines an ITIL Incident or Problem.

# Suggestions

`akb ontology suggest` ranks classes by token similarity. For types the built-ins name
differently, a curated synonym table ranks a class first: Vulnerability → `cve:CVE`, Weakness →
`cwe:CWE`, AttackPattern → `capec:CAPEC`, Service → `itsmo:ITService`, Release →
`doap:Version`.

## Related

- depends-on: [akb-rdf](akb-rdf.md)
- depends-on: [akb-linkml](akb-linkml.md)
