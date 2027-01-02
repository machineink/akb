#!/usr/bin/env bash
# Rebuild the third-party built-in ontologies in crates/ontology/builtin/ from their
# upstream sources (see docs/ontologies/ANALYSIS.md for the selection and licences).
#
# Every file is vendored unmodified except for a provenance header and, where noted,
# CRLF -> LF, RDF/XML -> Turtle (rapper) or a merge of several modules into one Turtle
# document (rapper: each module to N-Triples with module-scoped blank nodes, then one
# Turtle serialisation; the owl:Ontology block of the master module is moved first so
# that akb reads its title and version).
#
# Usage: docs/ontologies/vendor.sh [output dir]   (needs curl and rapper)
# RETRIEVED=<yyyy-mm-dd> overrides the retrieval date written into the headers.
set -euo pipefail

OUT=${1:-crates/ontology/builtin}
RETRIEVED=${RETRIEVED:-2027-01-02}
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$OUT"

fetch() { curl -sSfL --retry 3 -o "$2" "$1"; }

# header <title> <version> <licence> <attribution> <processing> <source URL>...
header() {
    local title=$1 version=$2 licence=$3 attribution=$4 processing=$5
    shift 5
    echo "# $title"
    for u in "$@"; do echo "# Source: $u"; done
    echo "# Version: $version"
    echo "# Licence: $licence"
    echo "# Attribution: $attribution"
    echo "# Retrieved: $RETRIEVED"
    echo "# Vendored for akb-ontology unmodified except $processing."
    echo
}

# ttl <name> <url> <title> <version> <licence> <attribution> [<licence text URL>]
# A licence text URL (for licences whose notice must travel with every copy) is
# copied into the header as comments.
ttl() {
    local name=$1 url=$2 notice=${7:-}
    fetch "$url" "$WORK/$name.src"
    {
        header "$3" "$4" "$5" "$6" "this header (line endings normalised to LF)" "$url"
        if [ -n "$notice" ]; then
            echo "# Licence text ($notice):"
            fetch "$notice" "$WORK/$name.notice"
            tr -d '\r' <"$WORK/$name.notice" | sed -e 's/^/# /' -e 's/[ \t]*$//'
            echo
        fi
        tr -d '\r' <"$WORK/$name.src"
    } >"$OUT/$name.ttl"
}

# rdfxml <name> <url> <title> <version> <licence> <attribution>
# The first XML comment that states a licence is kept as a Turtle comment.
rdfxml() {
    local name=$1 url=$2
    fetch "$url" "$WORK/$name.rdf"
    {
        header "$3" "$4" "$5" "$6" "this header and format conversion (RDF/XML to Turtle with rapper $(rapper --version))" "$url"
        awk '/<!--/ { c = 1 } c { b = b $0 "\n" } /-->/ && c { if (b ~ /Licen[cs]e/) { printf "%s", b; exit } b = ""; c = 0 }' "$WORK/$name.rdf" |
            sed -e 's/<!-- *//' -e 's/ *-->//' -e 's/[ \t]*$//' -e 's/^/# /' -e 's/[ \t]*$//'
        rapper -q -i rdfxml -o turtle "$WORK/$name.rdf" "$url"
    } >"$OUT/$name.ttl"
}

# merge <name> <title> <version> <licence> <attribution> <master ontology IRI> <prefixes> <url>...
# <prefixes>: space-separated `prefix=IRI` pairs for the Turtle output.
merge() {
    local name=$1 title=$2 version=$3 licence=$4 attribution=$5 master=$6 prefixes=$7
    shift 7
    local nt="$WORK/$name.nt" i=0 flags=()
    : >"$nt"
    for url in "$@"; do
        i=$((i + 1))
        fetch "$url" "$WORK/$name.$i.ttl"
        rapper -q -i turtle -o ntriples "$WORK/$name.$i.ttl" "$url" |
            sed -E -e "s/^_:([A-Za-z0-9]+)/_:m${i}\1/" -e "s/ _:([A-Za-z0-9]+) \.\$/ _:m${i}\1 ./" >>"$nt"
    done
    for p in $prefixes; do flags+=(-f "xmlns:${p%%=*}=\"${p#*=}\""); done
    rapper -q -i ntriples -o turtle "${flags[@]}" "$nt" >"$WORK/$name.merged.ttl"
    {
        header "$title" "$version" "$licence" "$attribution" \
            "this header and the merge of its modules into one Turtle document (rapper $(rapper --version); module blank nodes kept apart; the master owl:Ontology block moved first)" "$@"
        # Prefix lines, then the master ontology's block, then every other line as it was.
        awk -v master="<$master>" '
            { line[NR] = $0 }
            $0 == master && !s { s = NR }
            s && !e && NR > s && $0 == "" { e = NR }
            END {
                if (!s || !e) { print "master ontology block not found: " master > "/dev/stderr"; exit 1 }
                p = 0; while (line[p + 1] ~ /^@prefix/) p++
                for (i = 1; i <= p; i++) print line[i]
                print ""
                for (i = s; i < e; i++) print line[i]
                for (i = p + 1; i <= NR; i++) if (i < s || i >= e) print line[i]
            }
        ' "$WORK/$name.merged.ttl"
    } >"$OUT/$name.ttl"
}

CCBY4="CC-BY-4.0 (http://creativecommons.org/licenses/by/4.0/)"
APACHE="Apache-2.0 (http://www.apache.org/licenses/LICENSE-2.0)"

# Security: SEPSES vocabularies (TU Wien), schemas only; no MITRE catalogue content.
SEPSES=https://raw.githubusercontent.com/sepses/vocab/f5e18a785c0c4d8f5b9717dc1f69e4d274a9ba53/ref
SEPSES_BY="SEPSES project, TU Wien (A. Ekelhart, E. Kiesling, F. J. Ekaputra, K. Kurniawan), https://github.com/sepses/vocab"
ttl cwe "$SEPSES/cwe/ontology.ttl" "SEPSES CWE vocabulary (Common Weakness Enumeration schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"
ttl capec "$SEPSES/capec/ontology.ttl" "SEPSES CAPEC vocabulary (Common Attack Pattern Enumeration and Classification schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"
ttl cve "$SEPSES/cve/ontology.ttl" "SEPSES CVE vocabulary (Common Vulnerabilities and Exposures schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"
ttl cvss "$SEPSES/cvss/ontology.ttl" "SEPSES CVSS vocabulary (CVSS v2 and v3 metrics schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"
ttl attack "$SEPSES/attack/ontology.ttl" "SEPSES ATT&CK vocabulary (MITRE ATT&CK schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"

UCO=https://raw.githubusercontent.com/ucoProject/UCO/1.5.0/ontology
UCO_NS=https://ontology.unifiedcyberontology.org
uco_prefixes="uco-co=$UCO_NS/co/ uco-owl=$UCO_NS/owl/ co=http://purl.org/co/ owl=http://www.w3.org/2002/07/owl# rdfs=http://www.w3.org/2000/01/rdf-schema# sh=http://www.w3.org/ns/shacl# xsd=http://www.w3.org/2001/XMLSchema# dct=http://purl.org/dc/terms/ skos=http://www.w3.org/2004/02/skos/core#"
uco_urls=("$UCO/uco/master/uco.ttl" "$UCO/co/co.ttl" "$UCO/owl/owl.ttl")
for m in action analysis configuration core identity location marking observable pattern role time tool types victim vocabulary; do
    uco_prefixes+=" uco-$m=$UCO_NS/uco/$m/"
    uco_urls+=("$UCO/uco/$m/$m.ttl")
done
merge uco "Unified Cyber Ontology (UCO), all modules with their SHACL shapes" "1.5.0 (2026-07-24)" \
    "$APACHE; LICENSE at https://raw.githubusercontent.com/ucoProject/UCO/1.5.0/LICENSE" \
    "Unified Cyber Ontology community (Cyber Domain Ontology project, Linux Foundation), https://github.com/ucoProject/UCO" \
    "$UCO_NS/uco/uco" "$uco_prefixes" "${uco_urls[@]}"

CASE=https://raw.githubusercontent.com/casework/CASE/1.5.0/ontology
CASE_NS=https://ontology.caseontology.org/case
merge case "Cyber-investigation Analysis Standard Expression (CASE): investigation and vocabulary modules (imports UCO)" "1.5.0 (2026-07-24)" \
    "$APACHE; LICENSE at https://raw.githubusercontent.com/casework/CASE/1.5.0/LICENSE" \
    "CASE community (Cyber Domain Ontology project, Linux Foundation), https://github.com/casework/CASE" \
    "$CASE_NS/case" \
    "case-investigation=$CASE_NS/investigation/ case-vocabulary=$CASE_NS/vocabulary/ uco-action=$UCO_NS/uco/action/ uco-core=$UCO_NS/uco/core/ uco-role=$UCO_NS/uco/role/ uco-types=$UCO_NS/uco/types/ owl=http://www.w3.org/2002/07/owl# rdfs=http://www.w3.org/2000/01/rdf-schema# sh=http://www.w3.org/ns/shacl# xsd=http://www.w3.org/2001/XMLSchema# dct=http://purl.org/dc/terms/" \
    "$CASE/master/case.ttl" "$CASE/investigation/investigation.ttl" "$CASE/vocabulary/vocabulary.ttl"

ttl stix https://raw.githubusercontent.com/Cyber-Terrain-Ontology/stones/v0.3.1/ontologies/stones-merged.ttl \
    "STONES: STIX ONtology Expression System (STIX 2.1 in OWL 2), merged file" "0.3.1" \
    "MIT (https://opensource.org/licenses/MIT); LICENSE at https://raw.githubusercontent.com/Cyber-Terrain-Ontology/stones/v0.3.1/LICENSE" \
    "Copyright (c) 2026 Ryan Hohimer (Hohimer Intelligence Strategies LLC), https://github.com/Cyber-Terrain-Ontology/stones" \
    https://raw.githubusercontent.com/Cyber-Terrain-Ontology/stones/v0.3.1/LICENSE

# ITSM and lifecycle: OASIS OSLC (Apache-2.0 header inside each file).
OSLC=https://docs.oasis-open-projects.org/oslc-op
OSLC_BY="Copyright OASIS Open (year in the file header below), https://open-services.net"
ttl oslc "$OSLC/core/v3.0/os/core-vocab.ttl" "OSLC Core Vocabulary 3.0" "3.0 OASIS Standard (issued 2021-08-26)" "$APACHE" "$OSLC_BY"
ttl oslc_cm "$OSLC/cm/v3.0/os/change-mgt-vocab.ttl" "OSLC Change Management Vocabulary 3.0" "3.0 OASIS Standard (issued 2021-05-27)" "$APACHE" "$OSLC_BY"
ttl oslc_qm "$OSLC/qm/v2.1/os/quality-management-vocab.ttl" "OSLC Quality Management Vocabulary 2.1" "2.1 OASIS Standard (issued 2022-01-19)" "$APACHE" "$OSLC_BY"
ttl oslc_rm "$OSLC/rm/v2.1/os/requirements-management-vocab.ttl" "OSLC Requirements Management Vocabulary 2.1" "2.1 OASIS Standard (issued 2021-06-21)" "$APACHE" "$OSLC_BY"
ttl oslc_config "$OSLC/config/v1.0/os/config-vocab.ttl" "OSLC Configuration Management Vocabulary 1.0" "1.0 OASIS Standard (issued 2023-07-23; the file says hasVersion PS)" "$APACHE" "$OSLC_BY"
ttl oslc_am "$OSLC/am/v3.0/os/architecture-management-vocab.ttl" "OSLC Architecture Management Vocabulary 3.0" "3.0 OASIS Standard (issued 2022-07-11)" "$APACHE" "$OSLC_BY"
ttl oslc_auto "$OSLC/auto/v2.1/psd01/automation-vocab.ttl" "OSLC Automation Vocabulary 2.1" "2.1 Project Specification Draft 01 (issued 2021-01-21)" "$APACHE" "$OSLC_BY"

merge itsmo "IT Service Management Ontology (ITSMO) v2: core and controlled vocabularies" "v2.0.0-RC.6 (issued 2026-01-01, draft)" "$CCBY4" \
    "Enrico Fagnoni, LinkedData.Center, https://gitlab.com/linkeddatacenter/itsmo" \
    "https://itsmo-efe4e5.gitlab.io/core.ttl" \
    "itsmo=https://w3id.org/itsmo# owl=http://www.w3.org/2002/07/owl# rdfs=http://www.w3.org/2000/01/rdf-schema# skos=http://www.w3.org/2004/02/skos/core# schema=https://schema.org/ dcterms=http://purl.org/dc/terms/ dcat=http://www.w3.org/ns/dcat# prov=http://www.w3.org/ns/prov# foaf=http://xmlns.com/foaf/0.1/ xsd=http://www.w3.org/2001/XMLSchema#" \
    https://itsmo-efe4e5.gitlab.io/core.ttl https://itsmo-efe4e5.gitlab.io/vocabularies.ttl

# Software projects and assets.
rdfxml doap https://raw.githubusercontent.com/ewilderj/doap/d164b82d38f7636fe78ff1ef025ef7502fb8538e/schema/doap.rdf \
    "Description of a Project (DOAP) vocabulary" "ewilderj/doap d164b82 (2022-03-13; last schema change 2020-04-03)" "$APACHE" \
    "Copyright (c) 2004-2016 Edd Dumbill (Wilder-James), 2018- The DOAP Authors, https://github.com/ewilderj/doap"
ttl adms https://www.w3.org/ns/adms.ttl "Asset Description Metadata Schema (ADMS) 2.0" "2.0 (issued 2023-04-05)" "$CCBY4" \
    "SEMIC (European Commission) and W3C, https://www.w3.org/ns/adms"

# Cross-cutting W3C vocabularies.
W3CDOC="W3C Document License (https://www.w3.org/Consortium/Legal/copyright-documents)"
ttl time https://raw.githubusercontent.com/w3c/sdw-time/8b5b456f1b8c739418d3e7c8dab5057ae3dc20ae/rdf/time.ttl "Time Ontology in OWL (OWL-Time)" "2026 (versionIRI time#2026, modified 2026-10-06)" "$CCBY4" \
    "Copyright (c) 2006-2026 W3C, OGC, https://www.w3.org/TR/owl-time/"
ttl sosa https://www.w3.org/ns/sosa/ "Sensor, Observation, Sample, and Actuator (SOSA) Ontology" "W3C Recommendation 2017-10-19 (the file served at the namespace)" \
    "W3C Software and Document License (http://www.w3.org/Consortium/Legal/2015/copyright-software-and-document) and OGC Software License (http://www.opengeospatial.org/ogc/Software)" \
    "Copyright 2017 W3C/OGC, https://www.w3.org/TR/vocab-ssn/"
ttl org https://www.w3.org/ns/org.ttl "The Organization Ontology (W3C ORG)" "0.8 (W3C Recommendation 2014-01-16)" \
    "PDDL-1.0 (http://www.opendatacommons.org/licenses/pddl/1.0/); the Recommendation is under the $W3CDOC" \
    "W3C Government Linked Data Working Group, https://www.w3.org/TR/vocab-org/"
rdfxml foaf http://xmlns.com/foaf/spec/index.rdf "Friend of a Friend (FOAF) vocabulary" "0.99 (Namespace Document 2014-01-14, Paddington Edition)" \
    "CC-BY-1.0 (http://creativecommons.org/licenses/by/1.0/), stated on http://xmlns.com/foaf/spec/ for the specification and its accompanying documentation in RDF" \
    "Copyright (c) 2000-2014 Dan Brickley and Libby Miller, http://xmlns.com/foaf/spec/"
ttl vcard https://www.w3.org/2006/vcard/ns.ttl "vCard Ontology (W3C)" "Final (W3C Interest Group Note 2014-05-22)" "$W3CDOC" \
    "Copyright (c) 2014 W3C (MIT, ERCIM, Keio, Beihang), https://www.w3.org/TR/vcard-rdf/"
ttl odrl https://www.w3.org/ns/odrl/2/ODRL22.ttl "ODRL Vocabulary and Expression 2.2" "2.2 (W3C Recommendation 2018-02-15)" \
    "W3C IPR notice / $W3CDOC (dct:license https://www.w3.org/Consortium/Legal/2002/ipr-notice-20021231#Copyright/ in the file)" \
    "Copyright (c) 2018 W3C (MIT, ERCIM, Keio, Beihang), https://www.w3.org/TR/odrl-vocab/"
ttl dqv https://www.w3.org/ns/dqv.ttl "Data Quality Vocabulary (DQV)" "W3C Working Group Note 2016-12-15" "$W3CDOC" \
    "Copyright (c) 2016 W3C (MIT, ERCIM, Keio, Beihang), https://www.w3.org/TR/vocab-dqv/"
