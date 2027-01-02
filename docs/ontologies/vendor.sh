#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Rebuild the third-party built-in ontologies in crates/ontology/builtin/ from their
# upstream sources (see docs/ontologies/ANALYSIS.md for the selection and licences).
#
# Every file is vendored unmodified except for a provenance header and, where noted,
# CRLF -> LF, RDF/XML -> Turtle (rapper), RDF/XML -> N-Triples (rapper; SWO) or a merge of several modules into one Turtle
# document (rapper: each module to N-Triples with module-scoped blank nodes, then one
# Turtle serialisation; the owl:Ontology block of the master module is moved first so
# that akb reads its title and version).
#
# The two large ontologies (d3fend, swo) are stored gzip-compressed as <name>.ttl.gz, written
# with `gzip -n -9` (no file name or time stamp) so that a rebuild is byte-for-byte identical.
#
# Every header carries an SPDX-License-Identifier (identifiers from the SPDX License List; a
# licence without one is a LicenseRef-<name> that the header defines) and an
# SPDX-FileCopyrightText line for each copyright holder the source states. Where a licence asks for
# its full text on every copy (MIT, the W3C licences, OGC-1.0, the D3FEND and related terms), the
# text follows the header as comments.
#
# Usage: docs/ontologies/vendor.sh [output dir]   (needs bash 4, curl, rapper and gzip)
# RETRIEVED=<yyyy-mm-dd> overrides the retrieval date written into the headers.
set -euo pipefail

OUT=${1:-crates/ontology/builtin}
RETRIEVED=${RETRIEVED:-2027-01-02}
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$OUT"

fetch() { curl -sSfL --retry 3 -o "$2" "$1"; }

# The licences that are not on the SPDX License List, as LicenseRef-<name>, and what each stands for.
declare -A LICENSE_REF=(
    [LicenseRef-D3FEND-Terms-of-Use]="the D3FEND Terms of Use, https://d3fend.mitre.org/tou/ (quoted below)"
    [LicenseRef-MITRE-ATTACK-Terms-of-Use]="the MITRE ATT&CK Terms of Use, https://attack.mitre.org/resources/legal-and-branding/terms-of-use/ (quoted below)"
    [LicenseRef-Aerospace-SPARTA-Terms-of-Service]="the Aerospace SPARTA Terms of Service, https://sparta.aerospace.org/terms-of-service (quoted below)"
    [LicenseRef-CWE-Terms-of-Use]="the CWE Terms of Use, https://cwe.mitre.org/about/termsofuse.html (quoted below)"
    [LicenseRef-W3C-Document-License]="the W3C Document License, https://www.w3.org/Consortium/Legal/copyright-documents (the 'document use rules' of the W3C Note; now the 2023 version, https://www.w3.org/copyright/document-license-2023/, quoted below)"
)

# Full licence texts come from the SPDX License List data, pinned to its v3.29.0 commit.
SPDX_TEXT=https://raw.githubusercontent.com/spdx/license-list-data/31ba1a50e5397e00a304dbadc76531740e89ee48/text

# The W3C Document License has no SPDX identifier and no plain-text form. The vCard and DQV Notes
# link to https://www.w3.org/Consortium/Legal/copyright-documents, which redirects to the current
# version, https://www.w3.org/copyright/document-license-2023/; its text is quoted verbatim below
# (one paragraph or list item per line), from the status line to the end of the disclaimers.
W3C_DOCUMENT_LICENSE=https://www.w3.org/copyright/document-license-2023/
w3c_document_license() {
    cat <<'EOF'
Status: This document is in effect since 1 January 2023.

Public documents on the W3C site are provided by the copyright holders under the following license.

License

By using and/or copying this document, or the W3C document from which this statement is linked, you (the licensee) agree that you have read, understood, and will comply with the following terms and conditions:

Permission to copy, and distribute the contents of this document, or the W3C document from which this statement is linked, in any medium for any purpose and without fee or royalty is hereby granted, provided that you include the following on ALL copies of the document, or portions thereof, that you use:

- A link or URL to the original W3C document.
- The pre-existing copyright notice of the original author, or if it doesn't exist, a notice (hypertext is preferred, but a textual representation is permitted) of the form: "Copyright © [$date-of-document] World Wide Web Consortium. https://www.w3.org/copyright/document-license-2023/"
- If it exists, the STATUS of the W3C document.

When space permits, inclusion of the full text of this NOTICE should be provided. We request that authorship attribution be provided in any software, documents, or other items or products that you create pursuant to the implementation of the contents of this document, or any portion thereof.

No right to create modifications or derivatives of W3C documents is granted pursuant to this license, except as follows: To facilitate implementation of the technical specifications set forth in this document, anyone may prepare and distribute derivative works and portions of this document in software, in supporting materials accompanying software, and in documentation of software, PROVIDED that all such works include the notice below. HOWEVER, the publication of derivative works of this document for use as a technical specification is expressly prohibited.

In addition, "Code Components" —Web IDL in sections clearly marked as Web IDL; and W3C-defined markup (HTML, CSS, etc.) and computer programming language code clearly marked as code examples— are licensed under the W3C Software License.

The notice is:

"Copyright © 2023 W3C®. This software or document includes material copied from or derived from [title and URI of the W3C document]."

Disclaimers

THIS DOCUMENT IS PROVIDED "AS IS," AND COPYRIGHT HOLDERS MAKE NO REPRESENTATIONS OR WARRANTIES, EXPRESS OR IMPLIED, INCLUDING, BUT NOT LIMITED TO, WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE, NON-INFRINGEMENT, OR TITLE; THAT THE CONTENTS OF THE DOCUMENT ARE SUITABLE FOR ANY PURPOSE; NOR THAT THE IMPLEMENTATION OF SUCH CONTENTS WILL NOT INFRINGE ANY THIRD PARTY PATENTS, COPYRIGHTS, TRADEMARKS OR OTHER RIGHTS.

COPYRIGHT HOLDERS WILL NOT BE LIABLE FOR ANY DIRECT, INDIRECT, SPECIAL OR CONSEQUENTIAL DAMAGES ARISING OUT OF ANY USE OF THE DOCUMENT OR THE PERFORMANCE OR IMPLEMENTATION OF THE CONTENTS THEREOF.

The name and trademarks of copyright holders may NOT be used in advertising or publicity pertaining to this document or its contents without specific, written prior permission. Title to copyright in this document will at all times remain with copyright holders.
EOF
}

# header <title> <version> <licence> <attribution> <processing> <source URL>...
# The caller sets SPDX_LICENSE (an SPDX licence expression) and, when the source states copyright
# holders, SPDX_COPYRIGHT (one "<years> <holder>" per line).
header() {
    local title=$1 version=$2 licence=$3 attribution=$4 processing=$5 id c
    shift 5
    echo "# $title"
    for u in "$@"; do echo "# Source: $u"; done
    echo "# Version: $version"
    echo "# Licence: $licence"
    echo "# SPDX-License-Identifier: ${SPDX_LICENSE:?header: SPDX_LICENSE is not set}"
    if [ -n "${SPDX_COPYRIGHT:-}" ]; then
        while IFS= read -r c; do echo "# SPDX-FileCopyrightText: $c"; done <<<"$SPDX_COPYRIGHT"
    fi
    for id in $SPDX_LICENSE; do
        case $id in
        LicenseRef-*) echo "# $id: ${LICENSE_REF[$id]:?header: $id is not defined}" ;;
        esac
    done
    echo "# Attribution: $attribution"
    echo "# Retrieved: $RETRIEVED"
    echo "# Vendored for akb-ontology unmodified except $processing."
    echo
}

# ttl <name> <url> <title> <version> <licence> <attribution> [<licence text>...]
# Each licence text (for licences whose notice must travel with every copy; see licence_text) is
# copied after the header as comments.
ttl() {
    local name=$1 url=$2 notice
    fetch "$url" "$WORK/$name.src"
    {
        header "$3" "$4" "$5" "$6" "this header (line endings normalised to LF)" "$url"
        for notice in "${@:7}"; do
            licence_text "$notice"
            echo
        done
        tr -d '\r' <"$WORK/$name.src"
    } >"$OUT/$name.ttl"
}

# licence_text <URL | W3C-Document-License>: the full text of a licence as Turtle comments, after a
# line naming its source: fetched from the URL, or the W3C Document License quoted above.
licence_text() {
    case $1 in
    W3C-Document-License)
        echo "# Licence text (the W3C Document License, 2023 version, $W3C_DOCUMENT_LICENSE, quoted verbatim):"
        w3c_document_license | sed -e 's/^/# /' -e 's/[ \t]*$//'
        ;;
    *)
        echo "# Licence text ($1):"
        comment_text "$1"
        ;;
    esac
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

# rdfxml_nt <name> <url> <title> <version> <licence> <attribution>
# RDF/XML to N-Triples, which is valid Turtle, for sources with triples on rdf:List nodes:
# rapper's Turtle writer abbreviates lists as ( … ) and drops those triples, N-Triples keeps all.
# The header says the file is stored gzip-compressed: follow with `compress <name>`.
rdfxml_nt() {
    local name=$1 url=$2
    fetch "$url" "$WORK/$name.rdf"
    {
        header "$3" "$4" "$5" "$6" "this header and format conversion (RDF/XML to N-Triples, a subset of Turtle, with rapper $(rapper --version); lossless, unlike rapper's Turtle writer, which drops triples on rdf:List nodes); stored gzip-compressed" "$url"
        rapper -q -i rdfxml -o ntriples "$WORK/$name.rdf" "$url"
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

# compress <name>: replace <name>.ttl by <name>.ttl.gz (deterministic: no name, no time stamp).
compress() {
    gzip -n -9 -f "$OUT/$1.ttl"
}

# comment_text <url>: a plain-text notice fetched from <url>, as Turtle comments.
comment_text() {
    fetch "$1" "$WORK/notice"
    tr -d '\r' <"$WORK/notice" | sed -e 's/^/# /' -e 's/[ \t]*$//'
}

CCBY4="CC-BY-4.0 (http://creativecommons.org/licenses/by/4.0/)"
APACHE="Apache-2.0 (http://www.apache.org/licenses/LICENSE-2.0)"

# Security: SEPSES vocabularies (TU Wien), schemas only; no MITRE catalogue content.
SEPSES=https://raw.githubusercontent.com/sepses/vocab/f5e18a785c0c4d8f5b9717dc1f69e4d274a9ba53/ref
SEPSES_BY="SEPSES project, TU Wien (A. Ekelhart, E. Kiesling, F. J. Ekaputra, K. Kurniawan), https://github.com/sepses/vocab"
SPDX_LICENSE=CC-BY-4.0 ttl cwe "$SEPSES/cwe/ontology.ttl" "SEPSES CWE vocabulary (Common Weakness Enumeration schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"
SPDX_LICENSE=CC-BY-4.0 ttl capec "$SEPSES/capec/ontology.ttl" "SEPSES CAPEC vocabulary (Common Attack Pattern Enumeration and Classification schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"
SPDX_LICENSE=CC-BY-4.0 ttl cve "$SEPSES/cve/ontology.ttl" "SEPSES CVE vocabulary (Common Vulnerabilities and Exposures schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"
SPDX_LICENSE=CC-BY-4.0 ttl cvss "$SEPSES/cvss/ontology.ttl" "SEPSES CVSS vocabulary (CVSS v2 and v3 metrics schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"
SPDX_LICENSE=CC-BY-4.0 ttl attack "$SEPSES/attack/ontology.ttl" "SEPSES ATT&CK vocabulary (MITRE ATT&CK schema)" "2.0.0 (sepses/vocab f5e18a7, 2024-04-24)" "$CCBY4" "$SEPSES_BY"

UCO=https://raw.githubusercontent.com/ucoProject/UCO/1.5.0/ontology
UCO_NS=https://ontology.unifiedcyberontology.org
uco_prefixes="uco-co=$UCO_NS/co/ uco-owl=$UCO_NS/owl/ co=http://purl.org/co/ owl=http://www.w3.org/2002/07/owl# rdfs=http://www.w3.org/2000/01/rdf-schema# sh=http://www.w3.org/ns/shacl# xsd=http://www.w3.org/2001/XMLSchema# dct=http://purl.org/dc/terms/ skos=http://www.w3.org/2004/02/skos/core#"
uco_urls=("$UCO/uco/master/uco.ttl" "$UCO/co/co.ttl" "$UCO/owl/owl.ttl")
for m in action analysis configuration core identity location marking observable pattern role time tool types victim vocabulary; do
    uco_prefixes+=" uco-$m=$UCO_NS/uco/$m/"
    uco_urls+=("$UCO/uco/$m/$m.ttl")
done
SPDX_LICENSE=Apache-2.0 merge uco "Unified Cyber Ontology (UCO), all modules with their SHACL shapes" "1.5.0 (2026-07-24)" \
    "$APACHE; LICENSE at https://raw.githubusercontent.com/ucoProject/UCO/1.5.0/LICENSE" \
    "Unified Cyber Ontology community (Cyber Domain Ontology project, Linux Foundation), https://github.com/ucoProject/UCO" \
    "$UCO_NS/uco/uco" "$uco_prefixes" "${uco_urls[@]}"

CASE=https://raw.githubusercontent.com/casework/CASE/1.5.0/ontology
CASE_NS=https://ontology.caseontology.org/case
SPDX_LICENSE=Apache-2.0 merge case "Cyber-investigation Analysis Standard Expression (CASE): investigation and vocabulary modules (imports UCO)" "1.5.0 (2026-07-24)" \
    "$APACHE; LICENSE at https://raw.githubusercontent.com/casework/CASE/1.5.0/LICENSE" \
    "CASE community (Cyber Domain Ontology project, Linux Foundation), https://github.com/casework/CASE" \
    "$CASE_NS/case" \
    "case-investigation=$CASE_NS/investigation/ case-vocabulary=$CASE_NS/vocabulary/ uco-action=$UCO_NS/uco/action/ uco-core=$UCO_NS/uco/core/ uco-role=$UCO_NS/uco/role/ uco-types=$UCO_NS/uco/types/ owl=http://www.w3.org/2002/07/owl# rdfs=http://www.w3.org/2000/01/rdf-schema# sh=http://www.w3.org/ns/shacl# xsd=http://www.w3.org/2001/XMLSchema# dct=http://purl.org/dc/terms/" \
    "$CASE/master/case.ttl" "$CASE/investigation/investigation.ttl" "$CASE/vocabulary/vocabulary.ttl"

SPDX_LICENSE=MIT SPDX_COPYRIGHT="2026 Ryan Hohimer" \
    ttl stix https://raw.githubusercontent.com/Cyber-Terrain-Ontology/stones/v0.3.1/ontologies/stones-merged.ttl \
    "STONES: STIX ONtology Expression System (STIX 2.1 in OWL 2), merged file" "0.3.1" \
    "MIT (https://opensource.org/licenses/MIT); LICENSE at https://raw.githubusercontent.com/Cyber-Terrain-Ontology/stones/v0.3.1/LICENSE" \
    "Copyright (c) 2026 Ryan Hohimer (Hohimer Intelligence Strategies LLC), https://github.com/Cyber-Terrain-Ontology/stones" \
    https://raw.githubusercontent.com/Cyber-Terrain-Ontology/stones/v0.3.1/LICENSE

# MITRE D3FEND. Its Terms of Use authorise copies that reproduce MITRE's copyright designation
# and the licence, and the file embeds ATT&CK, ATLAS, SPARTA and CWE content whose terms ask the
# same; all of these notices are reproduced in the header. Plain-text licences are fetched; the
# notices that exist only as web pages are quoted verbatim from the pages as retrieved (the SPARTA
# paragraph from the D3FEND Terms of Use page, because sparta.aerospace.org serves an incomplete
# TLS certificate chain). Stored gzip-compressed (3.7 MB of Turtle).
D3FEND_URL=https://d3fend.mitre.org/ontologies/d3fend.ttl
D3FEND_LICENSE=https://raw.githubusercontent.com/d3fend/d3fend-ontology/1.7.0/LICENSE.md
ATLAS_LICENSE=https://raw.githubusercontent.com/mitre-atlas/atlas-data/da9ebf9b66e6902ad97c267e2a20af0bd996a60f/LICENSE
fetch "$D3FEND_URL" "$WORK/d3fend.src"
{
    # D3FEND itself (MIT, Terms of Use), then the embedded ATT&CK, ATLAS, SPARTA and CWE content.
    SPDX_LICENSE="MIT AND LicenseRef-D3FEND-Terms-of-Use AND LicenseRef-MITRE-ATTACK-Terms-of-Use AND Apache-2.0 AND LicenseRef-Aerospace-SPARTA-Terms-of-Service AND LicenseRef-CWE-Terms-of-Use" \
        SPDX_COPYRIGHT=$'2022 The MITRE Corporation (D3FEND)\n2026 The MITRE Corporation (MITRE ATT&CK)\n2021-2026 MITRE (MITRE ATLAS)\n2023 The Aerospace Corporation (SPARTA)\n2006-2027 The MITRE Corporation (CWE)' \
        header "MITRE D3FEND: A knowledge graph of cybersecurity countermeasures" \
        "1.7.0 (versionIRI http://d3fend.mitre.org/ontologies/d3fend/1.7.0/d3fend.owl, release date 2026-12-21)" \
        "MIT (https://opensource.org/licenses/MIT; LICENSE.md at $D3FEND_LICENSE) and the D3FEND Terms of Use (https://d3fend.mitre.org/tou/); embedded MITRE ATT&CK, MITRE ATLAS, Aerospace SPARTA and CWE content is under its own terms (below)" \
        "Copyright (c) 2022 The MITRE Corporation, https://d3fend.mitre.org/" \
        "this header (line endings normalised to LF); stored gzip-compressed" "$D3FEND_URL"
    echo "# Licence text ($D3FEND_LICENSE):"
    comment_text "$D3FEND_LICENSE"
    echo "#"
    cat <<'EOF'
# D3FEND Terms of Use (https://d3fend.mitre.org/tou/), quoted verbatim:
#
# LICENSE
# The MITRE Corporation (MITRE) hereby grants you a non-exclusive,
# royalty-free license to use D3FEND for research, development, and commercial
# purposes. Any copy you make for such purposes is authorized provided that
# you reproduce MITRE's copyright designation and this license in any such
# copy.
#
# THIRD-PARTY LICENSES
# This project makes use of MITRE ATT&CK®.
# MITRE ATT&CK® and ATT&CK® are registered trademarks of
# The MITRE Corporation. MITRE ATT&CK content is subject to the MITRE ATT&CK terms of use
# (https://attack.mitre.org/resources/terms-of-use/).
#
# This project makes use of MITRE ATLAS™.
# MITRE ATLAS™ and MITRE ATT&CK® are a trademark and registered trademark of The MITRE Corporation.
# MITRE ATLAS content is subject to the ATLAS terms of use (https://atlas.mitre.org/terms).
#
# This project makes use of the Aerospace SPARTA ®.
# ©2023 The Aerospace Corporation. This work is reproduced and distributed with the permission of The Aerospace Corporation.
# SPARTA® Terms of Service - https://sparta.aerospace.org/terms-of-service
# License
# The Aerospace Corporation hereby grants you a non-exclusive, royalty-free license to use
# SPARTA for research, development, and commercial purposes. Any copy you make for such purposes
# is authorized provided that you reproduce Aerospace's copyright designation and this license
# in any such copy.
#
# MITRE ATT&CK Terms of Use (https://attack.mitre.org/resources/legal-and-branding/terms-of-use/),
# quoted verbatim:
#
# LICENSE
# The MITRE Corporation (MITRE) hereby grants you a non-exclusive, royalty-free license to use
# ATT&CK® for research, development, and commercial purposes. Any copy you make for such purposes
# is authorized provided that you reproduce MITRE's copyright designation and this license in
# any such copy.
# "© 2026 The MITRE Corporation. This work is reproduced and distributed with the permission of
# The MITRE Corporation."
#
# CWE Terms of Use (https://cwe.mitre.org/about/termsofuse.html), quoted verbatim (the file
# embeds CWE weakness names as d3f:CWE-<n> classes):
#
# CWE™ is free to use by any organization or individual for any research, development, and/or
# commercial purposes, per these CWE Terms of Use. Accordingly, The MITRE Corporation hereby
# grants you a non-exclusive, royalty-free license to use CWE for research, development, and
# commercial purposes. Any copy you make for such purposes is authorized on the condition that
# you reproduce MITRE’s copyright designation and this license in any such copy. CWE is a
# trademark of The MITRE Corporation.
# Copyright © 2006–2027, The MITRE Corporation. CWE, CWSS, CWRAF, and the CWE logo are
# trademarks of The MITRE Corporation.
#
EOF
    echo "# MITRE ATLAS licence ($ATLAS_LICENSE):"
    comment_text "$ATLAS_LICENSE"
    echo
    tr -d '\r' <"$WORK/d3fend.src"
} >"$OUT/d3fend.ttl"
compress d3fend

# ITSM and lifecycle: OASIS OSLC (Apache-2.0 header inside each file).
OSLC=https://docs.oasis-open-projects.org/oslc-op
OSLC_BY="Copyright OASIS Open (year in the file header below), https://open-services.net"
SPDX_LICENSE=Apache-2.0 SPDX_COPYRIGHT="2021 OASIS Open" \
    ttl oslc "$OSLC/core/v3.0/os/core-vocab.ttl" "OSLC Core Vocabulary 3.0" "3.0 OASIS Standard (issued 2021-08-26)" "$APACHE" "$OSLC_BY"
SPDX_LICENSE=Apache-2.0 SPDX_COPYRIGHT="2021 OASIS Open" \
    ttl oslc_cm "$OSLC/cm/v3.0/os/change-mgt-vocab.ttl" "OSLC Change Management Vocabulary 3.0" "3.0 OASIS Standard (issued 2021-05-27)" "$APACHE" "$OSLC_BY"
SPDX_LICENSE=Apache-2.0 SPDX_COPYRIGHT="2022 OASIS Open" \
    ttl oslc_qm "$OSLC/qm/v2.1/os/quality-management-vocab.ttl" "OSLC Quality Management Vocabulary 2.1" "2.1 OASIS Standard (issued 2022-01-19)" "$APACHE" "$OSLC_BY"
SPDX_LICENSE=Apache-2.0 SPDX_COPYRIGHT="2021 OASIS Open" \
    ttl oslc_rm "$OSLC/rm/v2.1/os/requirements-management-vocab.ttl" "OSLC Requirements Management Vocabulary 2.1" "2.1 OASIS Standard (issued 2021-06-21)" "$APACHE" "$OSLC_BY"
SPDX_LICENSE=Apache-2.0 SPDX_COPYRIGHT="2023 OASIS Open" \
    ttl oslc_config "$OSLC/config/v1.0/os/config-vocab.ttl" "OSLC Configuration Management Vocabulary 1.0" "1.0 OASIS Standard (issued 2023-07-23; the file says hasVersion PS)" "$APACHE" "$OSLC_BY"
SPDX_LICENSE=Apache-2.0 SPDX_COPYRIGHT="2022 OASIS Open" \
    ttl oslc_am "$OSLC/am/v3.0/os/architecture-management-vocab.ttl" "OSLC Architecture Management Vocabulary 3.0" "3.0 OASIS Standard (issued 2022-07-11)" "$APACHE" "$OSLC_BY"
SPDX_LICENSE=Apache-2.0 SPDX_COPYRIGHT="2020 OASIS Open" \
    ttl oslc_auto "$OSLC/auto/v2.1/psd01/automation-vocab.ttl" "OSLC Automation Vocabulary 2.1" "2.1 Project Specification Draft 01 (issued 2021-01-21)" "$APACHE" "$OSLC_BY"

SPDX_LICENSE=CC-BY-4.0 merge itsmo "IT Service Management Ontology (ITSMO) v2: core and controlled vocabularies" "v2.0.0-RC.6 (issued 2026-01-01, draft)" "$CCBY4" \
    "Enrico Fagnoni, LinkedData.Center, https://gitlab.com/linkeddatacenter/itsmo" \
    "https://itsmo-efe4e5.gitlab.io/core.ttl" \
    "itsmo=https://w3id.org/itsmo# owl=http://www.w3.org/2002/07/owl# rdfs=http://www.w3.org/2000/01/rdf-schema# skos=http://www.w3.org/2004/02/skos/core# schema=https://schema.org/ dcterms=http://purl.org/dc/terms/ dcat=http://www.w3.org/ns/dcat# prov=http://www.w3.org/ns/prov# foaf=http://xmlns.com/foaf/0.1/ xsd=http://www.w3.org/2001/XMLSchema#" \
    https://itsmo-efe4e5.gitlab.io/core.ttl https://itsmo-efe4e5.gitlab.io/vocabularies.ttl

# Software projects and assets.
SPDX_LICENSE=Apache-2.0 SPDX_COPYRIGHT=$'2004-2016 Edd Dumbill\n2016-2017 Edd Wilder-James\n2018- The DOAP Authors' \
    rdfxml doap https://raw.githubusercontent.com/ewilderj/doap/d164b82d38f7636fe78ff1ef025ef7502fb8538e/schema/doap.rdf \
    "Description of a Project (DOAP) vocabulary" "ewilderj/doap d164b82 (2022-03-13; last schema change 2020-04-03)" "$APACHE" \
    "Copyright (c) 2004-2016 Edd Dumbill (Wilder-James), 2018- The DOAP Authors, https://github.com/ewilderj/doap"
SPDX_LICENSE=CC-BY-4.0 ttl adms https://www.w3.org/ns/adms.ttl "Asset Description Metadata Schema (ADMS) 2.0" "2.0 (issued 2023-04-05)" "$CCBY4" \
    "SEMIC (European Commission) and W3C, https://www.w3.org/ns/adms"
# SWO publishes its imported OBO and EDAM terms inside swo.owl under CC-BY-4.0; EDAM itself is
# CC-BY-SA-4.0 (docs/ontologies/ANALYSIS.md). The SPDX expression is the licence SWO declares
# (terms:license), CC-BY-4.0, not CC-BY-4.0 AND CC-BY-SA-4.0: akb does not relicense the file, and
# the header's attribution notes the EDAM share-alike terms. Its SWRL rules type their list nodes
# swrl:AtomList, hence N-Triples; stored gzip-compressed (4.3 MB of N-Triples).
SPDX_LICENSE=CC-BY-4.0 rdfxml_nt swo http://purl.obolibrary.org/obo/swo.owl "The Software Ontology (SWO)" \
    "2023-03-05 (versionIRI http://www.ebi.ac.uk/swo/swo/releases/2023-03-05/swo.owl)" \
    "$CCBY4 (terms:license in the file)" \
    "Allyson Lister, Andy Brown, Duncan Hull, Helen Parkinson, James Malone, Jon Ison, Nandini Badarinarayan, Robert Stevens (the file's creators), https://github.com/allysonlister/swo. The file includes terms from OBI, IAO, RO, BFO, UO, GO and NCBITaxon (and a few APOLLO, OMO and PATO terms) and 25 EDAM classes, as published by SWO under CC-BY-4.0; EDAM itself is licensed CC-BY-SA-4.0 (https://edamontology.org), so reusing those classes beyond SWO may be subject to its share-alike terms. The SPDX licence expression above is the licence SWO declares for the whole file"
compress swo

# SPDX 3.0.1 (OWL and SHACL in one file). Community-Spec-1.0 §1.2 requires attribution to the
# Working Group with the material's name, version number and source; the header gives them and
# quotes §1 (the copyright licence) from the SPDX licence list ($SPDX_TEXT). akb
# uses the file under §1 only and does not opt into the §2 patent terms, so the licence text is
# not added to the repository root (Community-Spec-1.0 §2.1.3).
SPDX_MODEL=https://spdx.org/rdf/3.0.1/spdx-model.ttl
COMMUNITY_SPEC=$SPDX_TEXT/Community-Spec-1.0.txt
fetch "$SPDX_MODEL" "$WORK/spdx.src"
fetch "$COMMUNITY_SPEC" "$WORK/community-spec.txt"
{
    SPDX_LICENSE=Community-Spec-1.0 SPDX_COPYRIGHT="2024 SPDX Project" \
        header "System Package Data Exchange (SPDX) 3.0.1 model" \
        "3.0.1 (released 2024-12-17; owl:versionIRI https://spdx.org/rdf/3.0.1/terms/)" \
        "Community-Spec-1.0 (https://spdx.org/licenses/Community-Spec-1.0.html; dcterms:license in the file)" \
        "the SPDX working group (the SPDX Project, a Linux Foundation project, https://spdx.dev/): Copyright (C) 2024 SPDX Project" \
        "this header (line endings normalised to LF)" "$SPDX_MODEL"
    echo "# Community Specification License 1.0, section 1, quoted verbatim from $COMMUNITY_SPEC"
    echo "# (akb uses this file under section 1 only and does not opt into the patent terms of section 2):"
    echo "#"
    awk '/^1\. Copyright\./ { p = 1 } /^2\. Patents\./ { exit } p' "$WORK/community-spec.txt" |
        tr -d '\r' | sed -e 's/^/# /' -e 's/[ \t]*$//'
    echo
    tr -d '\r' <"$WORK/spdx.src"
} >"$OUT/spdx.ttl"

# Cross-cutting W3C vocabularies. W3C-20150513 and OGC-1.0 require their full text ("the full text
# of this NOTICE") on every copy, and the W3C Document License asks for it "when space permits", so
# each of these headers is followed by the texts of its licences.
W3CDOC="W3C Document License (https://www.w3.org/Consortium/Legal/copyright-documents)"
SPDX_LICENSE=CC-BY-4.0 SPDX_COPYRIGHT="2006-2026 W3C, OGC" \
    ttl time https://raw.githubusercontent.com/w3c/sdw-time/8b5b456f1b8c739418d3e7c8dab5057ae3dc20ae/rdf/time.ttl "Time Ontology in OWL (OWL-Time)" "2026 (versionIRI time#2026, modified 2026-10-06)" "$CCBY4" \
    "Copyright (c) 2006-2026 W3C, OGC, https://www.w3.org/TR/owl-time/"
SPDX_LICENSE="W3C-20150513 AND OGC-1.0" SPDX_COPYRIGHT="2017 W3C/OGC" \
    ttl sosa https://www.w3.org/ns/sosa/ "Sensor, Observation, Sample, and Actuator (SOSA) Ontology" "W3C Recommendation 2017-10-19 (the file served at the namespace)" \
    "W3C Software and Document License (http://www.w3.org/Consortium/Legal/2015/copyright-software-and-document) and OGC Software License (http://www.opengeospatial.org/ogc/Software)" \
    "Copyright 2017 W3C/OGC, https://www.w3.org/TR/vocab-ssn/" \
    "$SPDX_TEXT/W3C-20150513.txt" "$SPDX_TEXT/OGC-1.0.txt"
SPDX_LICENSE=PDDL-1.0 ttl org https://www.w3.org/ns/org.ttl "The Organization Ontology (W3C ORG)" "0.8 (W3C Recommendation 2014-01-16)" \
    "PDDL-1.0 (http://www.opendatacommons.org/licenses/pddl/1.0/); the Recommendation is under the $W3CDOC" \
    "W3C Government Linked Data Working Group, https://www.w3.org/TR/vocab-org/"
SPDX_LICENSE=CC-BY-1.0 SPDX_COPYRIGHT="2000-2014 Dan Brickley and Libby Miller" \
    rdfxml foaf http://xmlns.com/foaf/spec/index.rdf "Friend of a Friend (FOAF) vocabulary" "0.99 (Namespace Document 2014-01-14, Paddington Edition)" \
    "CC-BY-1.0 (http://creativecommons.org/licenses/by/1.0/), stated on http://xmlns.com/foaf/spec/ for the specification and its accompanying documentation in RDF" \
    "Copyright (c) 2000-2014 Dan Brickley and Libby Miller, http://xmlns.com/foaf/spec/"
SPDX_LICENSE=LicenseRef-W3C-Document-License SPDX_COPYRIGHT="2014 W3C (MIT, ERCIM, Keio, Beihang)" \
    ttl vcard https://www.w3.org/2006/vcard/ns.ttl "vCard Ontology (W3C)" "Final (W3C Interest Group Note 2014-05-22)" "$W3CDOC" \
    "Copyright (c) 2014 W3C (MIT, ERCIM, Keio, Beihang), https://www.w3.org/TR/vcard-rdf/" \
    W3C-Document-License
SPDX_LICENSE=W3C-20150513 SPDX_COPYRIGHT="2018 W3C (MIT, ERCIM, Keio, Beihang)" \
    ttl odrl https://www.w3.org/ns/odrl/2/ODRL22.ttl "ODRL Vocabulary and Expression 2.2" "2.2 (W3C Recommendation 2018-02-15)" \
    "W3C Software and Document License (https://www.w3.org/Consortium/Legal/2015/copyright-software-and-document), the 'permissive document license' of the Recommendation; dct:license https://www.w3.org/Consortium/Legal/2002/ipr-notice-20021231#Copyright/ (the W3C IPR notice) in the file" \
    "Copyright (c) 2018 W3C (MIT, ERCIM, Keio, Beihang), https://www.w3.org/TR/odrl-vocab/" \
    "$SPDX_TEXT/W3C-20150513.txt"
SPDX_LICENSE=LicenseRef-W3C-Document-License SPDX_COPYRIGHT="2016 W3C (MIT, ERCIM, Keio, Beihang)" \
    ttl dqv https://www.w3.org/ns/dqv.ttl "Data Quality Vocabulary (DQV)" "W3C Working Group Note 2016-12-15" "$W3CDOC" \
    "Copyright (c) 2016 W3C (MIT, ERCIM, Keio, Beihang), https://www.w3.org/TR/vocab-dqv/" \
    W3C-Document-License
