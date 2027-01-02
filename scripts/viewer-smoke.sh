#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Smoke test of a running akb ontology viewer (local, or deployed behind Cloudflare). Read-only:
# it pushes nothing, so the registry behind the viewer must already hold at least one bundle.
#
#   scripts/viewer-smoke.sh <viewer-url>
#
#   scripts/viewer-smoke.sh http://127.0.0.1:3000
#   scripts/viewer-smoke.sh https://akb-ontology-viewer.example.workers.dev
#
# It checks, through the viewer:
#   1. GET /healthz, then waits for /readyz (the viewer reaches its registry);
#   2. the app's index HTML, with the Content-Security-Policy and nosniff headers;
#   3. GET /api/bundles is JSON listing at least one bundle;
#   4. the first bundle (/api/bundles/<ns>, with describe counts) and its first concept
#      (/api/concepts/<ns>/<id>, with backlinks and successors);
#   5. /api/bundles/<ns>/graph and /api/bundles/<ns>/ontology;
#   6. the bundle layer through /oci/<repository>/blobs/<digest> (what akb-wasm reads) and
#      /akb-wasm/akb_wasm.js when the image carries akb-wasm;
#   7. that no response carries a WWW-Authenticate challenge, and that writes are refused (405).
# Exits non-zero if any check fails.
#
# Environment: SMOKE_READY_TIMEOUT (seconds to wait for /readyz, default 180, which covers a cold
# start of the viewer and the registry), KEEP=1 to keep the work directory.
set -euo pipefail

usage() { echo "usage: $0 <viewer-url>" >&2; exit 2; }
[ $# -eq 1 ] || usage
BASE=${1%/}
case "$BASE" in http://*|https://*) ;; *) usage ;; esac

WORK=$(mktemp -d "${TMPDIR:-/tmp}/akb-viewer-smoke.XXXXXX")
cleanup() {
  if [ "${KEEP:-0}" = 1 ]; then echo "work directory kept: $WORK" >&2; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

CURL=(curl -fsS --retry 3 --retry-all-errors --max-time 60)
echo "== akb ontology viewer at $BASE" >&2

PASS=0
FAIL=0
check() { # check <description> <command...>
  local what=$1; shift
  if "$@" >"$WORK/check.out" 2>&1; then
    PASS=$((PASS + 1)); echo "  ok    $what"
  else
    FAIL=$((FAIL + 1)); echo "  FAIL  $what"; sed 's/^/        /' "$WORK/check.out" | tail -20
  fi
}
json() { # json <python expression over v> < document
  python3 -c 'import json,sys; v=json.load(sys.stdin); r=eval(sys.argv[1], {"v": v}); print(r if isinstance(r, str) else json.dumps(r))' "$1"
}
# get <path> <name>: body to $WORK/<name>, headers to $WORK/<name>.headers
get() { "${CURL[@]}" -D "$WORK/$2.headers" -o "$WORK/$2" "$BASE$1"; }
header() { # header <name> <header>: its value (lower-case name match)
  sed -n "s/^$2: *//Ip" "$WORK/$1.headers" | tr -d '\r' | tail -1
}
no_challenge() { ! grep -qi '^www-authenticate:' "$WORK/$1.headers"; }
enc() { python3 -c 'import sys, urllib.parse; print("/".join(urllib.parse.quote(s, safe="") for s in sys.argv[1].split("/")))' "$1"; }

healthz() { [ "$("${CURL[@]}" "$BASE/healthz")" = ok ]; }

# A cold container (Cloudflare) can take a while; /readyz turns 200 once the registry answers.
readyz() {
  local deadline=$((SECONDS + ${SMOKE_READY_TIMEOUT:-180}))
  while [ "$SECONDS" -lt "$deadline" ]; do
    if curl -fsS --max-time 30 "$BASE/readyz" >/dev/null 2>&1; then return 0; fi
    sleep 2
  done
  curl -fsS --max-time 30 "$BASE/readyz"
}

index_html() {
  get / index.html
  grep -q '<div id="root"></div>' "$WORK/index.html"
  local csp
  csp=$(header index.html content-security-policy)
  echo "CSP: $csp"
  case "$csp" in *"default-src 'none'"*"script-src 'self' 'wasm-unsafe-eval'"*"connect-src 'self'"*) ;; *) return 1 ;; esac
  [ "$(header index.html x-content-type-options)" = nosniff ]
}

bundles() {
  get /api/bundles bundles.json
  case "$(header bundles.json content-type)" in application/json*) ;; *) return 1 ;; esac
  json '[b["namespace"] for b in v["bundles"]]' <"$WORK/bundles.json"
  [ "$(json 'v["count"]' <"$WORK/bundles.json")" -ge 1 ]
  NS=$(json 'sorted(b["namespace"] for b in v["bundles"])[0]' <"$WORK/bundles.json")
  no_challenge bundles.json
}

bundle() {
  get "/api/bundles/$(enc "$NS")" bundle.json
  json '{"namespace": v["namespace"], "concepts": len(v["concepts"]), "by_type": v["describe"]["by_type"]}' <"$WORK/bundle.json"
  [ "$(json 'len(v["concepts"])' <"$WORK/bundle.json")" -ge 1 ]
  CONCEPT=$(json 'v["concepts"][0]["id"]' <"$WORK/bundle.json")
  REPOSITORY=$(json 'v["repository"]' <"$WORK/bundle.json")
  LAYER=$(json 'v["layer_digest"]' <"$WORK/bundle.json")
}

concept() {
  get "/api/concepts/$(enc "$NS")/$(enc "$CONCEPT")" concept.json
  json '{"ref": v["ref"], "title": v["title"], "backlinks": len(v["backlinks"]), "successors": v["successors"]}' <"$WORK/concept.json"
  [ "$(json 'v["id"]' <"$WORK/concept.json")" = "$CONCEPT" ]
}

graph() {
  get "/api/bundles/$(enc "$NS")/graph" graph.json
  json '{"nodes": len(v["nodes"]), "edges": len(v["edges"])}' <"$WORK/graph.json"
  [ "$(json 'len(v["nodes"])' <"$WORK/graph.json")" -ge 1 ]
}

ontology() {
  get "/api/bundles/$(enc "$NS")/ontology" ontology.json
  json '{"ontologies": len(v["ontologies"]), "mappings": len(v["mappings"]), "coverage": (v["coverage"] or {}).get("coverage_pct"), "error": v.get("error")}' <"$WORK/ontology.json"
  json 'v["trees"]["owl"] is not None and v["trees"]["skos"] is not None' <"$WORK/ontology.json" | grep -q true
}

layer() {
  get "/oci/$REPOSITORY/blobs/$(enc "$LAYER")" layer.tar.gz
  local alg=${LAYER%%:*} want=${LAYER#*:} have
  have=$(python3 -c 'import hashlib, sys; print(hashlib.new(sys.argv[1], open(sys.argv[2], "rb").read()).hexdigest())' "$alg" "$WORK/layer.tar.gz")
  echo "$(wc -c <"$WORK/layer.tar.gz") bytes, $alg ok"
  [ "$have" = "$want" ]
  no_challenge layer.tar.gz
}

akb_wasm() {
  local code
  code=$(curl -sS --max-time 60 -o /dev/null -w '%{http_code}' "$BASE/akb-wasm/akb_wasm.js")
  echo "GET /akb-wasm/akb_wasm.js: $code"
  [ "$code" = 200 ]
}

read_only() {
  local code
  code=$(curl -sS --max-time 60 -o /dev/null -w '%{http_code}' -X POST "$BASE/api/bundles")
  echo "POST /api/bundles: $code"
  [ "$code" = 405 ]
}

check "GET /healthz" healthz
check "GET /readyz (the viewer reaches its registry)" readyz
check "index HTML with Content-Security-Policy" index_html
check "GET /api/bundles is JSON with at least one bundle" bundles
if [ -n "${NS:-}" ]; then
  check "GET /api/bundles/$NS (describe counts, concepts)" bundle
fi
if [ -n "${CONCEPT:-}" ]; then
  check "GET /api/concepts/$NS/$CONCEPT (backlinks, successors)" concept
  check "GET /api/bundles/$NS/graph" graph
  check "GET /api/bundles/$NS/ontology" ontology
  check "bundle layer through /oci (digest verified)" layer
fi
check "akb-wasm is served" akb_wasm
check "writes are refused" read_only

echo "== $PASS passed, $FAIL failed" >&2
[ "$FAIL" -eq 0 ]
