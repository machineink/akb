#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# End-to-end smoke test of a running akb-server (local, or deployed behind Cloudflare).
#
#   scripts/smoke-test.sh <base-url> [token]
#
#   scripts/smoke-test.sh http://127.0.0.1:5099
#   scripts/smoke-test.sh https://akb-registry.example.workers.dev "$AKB_TOKEN"
#
# With the `akb` CLI it:
#   1. checks GET /healthz, /readyz and /v2/;
#   2. pushes knowledge/ as ai-xf://akb:<tag> (a sha512 manifest digest), pulls it back and
#      diffs it against the source;
#   3. attaches a validation report referrer (`akb push --attach-report`) and finds it with
#      `akb discover`;
#   4. fetches GET /akb/v1/federation and checks the akb bundle is listed (with the pushed
#      digest when the federation lists this tag) and every `digest:` is sha512;
#   5. runs `akb federation pull` into a scratch cache, then `akb aixf resolve` offline;
#   6. runs `akb get ai-xf://akb/trust-tier --registry <base-url>`;
#   7. checks GET /akb/v1/concepts/akb/trust-tier with `Accept: application/ld+json` is JSON-LD
#      (`@context`, `@id`) and GET /akb/v1/schemas/okf.jsonld is a JSON-LD context;
#   8. checks GET /metrics counts the push.
# Exits non-zero if any check fails.
#
# Plain-HTTP URLs get --insecure (loopback registries always use HTTP). The token, if any, is
# sent as `Authorization: Bearer` (curl) and through AKB_REGISTRY_TOKEN (akb).
#
# Environment: AKB (akb binary; default: akb on PATH, else target/{release,debug}/akb, else
# `cargo build -p akb`), SMOKE_TAG (default: smoke), SMOKE_READY_TIMEOUT (seconds to wait for
# /readyz, default 180), KEEP=1 to keep the work directory.
set -euo pipefail

usage() { echo "usage: $0 <base-url> [token]" >&2; exit 2; }
[ $# -ge 1 ] && [ $# -le 2 ] || usage
BASE=${1%/}
TOKEN=${2:-${AKB_REGISTRY_TOKEN:-}}
case "$BASE" in http://*|https://*) ;; *) usage ;; esac

ROOT=$(cd "$(dirname "$0")/.." && pwd)
TAG=${SMOKE_TAG:-smoke}
NAMESPACE=akb
CONCEPT=trust-tier
WORK=$(mktemp -d "${TMPDIR:-/tmp}/akb-smoke.XXXXXX")
cleanup() {
  if [ "${KEEP:-0}" = 1 ]; then echo "work directory kept: $WORK" >&2; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

if [ -n "${AKB:-}" ]; then :
elif command -v akb >/dev/null 2>&1; then AKB=$(command -v akb)
elif [ -x "$ROOT/target/release/akb" ]; then AKB=$ROOT/target/release/akb
elif [ -x "$ROOT/target/debug/akb" ]; then AKB=$ROOT/target/debug/akb
else
  echo "== building akb" >&2
  (cd "$ROOT" && cargo build -q -p akb)
  AKB=$ROOT/target/debug/akb
fi

AKB_FLAGS=(--registry "$BASE")
case "$BASE" in http://*) AKB_FLAGS+=(--insecure) ;; esac
AUTH=()
if [ -n "$TOKEN" ]; then
  export AKB_REGISTRY_TOKEN=$TOKEN
  AUTH=(-H "Authorization: Bearer $TOKEN")
fi
CURL=(curl -fsS --retry 3 --retry-all-errors --max-time 60 ${AUTH[@]+"${AUTH[@]}"})
unset AKB_REGISTRY

echo "== akb-server at $BASE (akb: $AKB, tag: $TAG)" >&2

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

# A cold container (Cloudflare) answers 503 until the federation index is loaded.
wait_ready() {
  local deadline=$((SECONDS + ${SMOKE_READY_TIMEOUT:-180}))
  while [ "$SECONDS" -lt "$deadline" ]; do
    if curl -fsS --max-time 30 ${AUTH[@]+"${AUTH[@]}"} "$BASE/readyz" >/dev/null 2>&1; then return 0; fi
    sleep 2
  done
  curl -fsS --max-time 30 ${AUTH[@]+"${AUTH[@]}"} "$BASE/readyz"
}

healthz() { [ "$("${CURL[@]}" "$BASE/healthz")" = ok ]; }
v2() { "${CURL[@]}" -o /dev/null "$BASE/v2/"; }

push() {
  "$AKB" push "$ROOT/knowledge" "ai-xf://$NAMESPACE:$TAG" "${AKB_FLAGS[@]}" >"$WORK/push.json"
  json 'v["digest"]' <"$WORK/push.json" >"$WORK/digest"
  cat "$WORK/digest"
  grep -q '^sha512:' "$WORK/digest"
}

REPORT_TYPE=application/vnd.akb.validation-report.v1+json
attach_report() {
  "$AKB" push "$ROOT/knowledge" "ai-xf://$NAMESPACE:$TAG" --attach-report "${AKB_FLAGS[@]}" >"$WORK/report.json"
  json 'v["report"]' <"$WORK/report.json"
  [ "$(json 'v["digest"]' <"$WORK/report.json")" = "$(cat "$WORK/digest")" ]
  json 'v["report"]["digest"]' <"$WORK/report.json" >"$WORK/report-digest"
  grep -q '^sha512:' "$WORK/report-digest"
}

discover_report() {
  "$AKB" discover "ai-xf://$NAMESPACE:$TAG" --artifact-type "$REPORT_TYPE" "${AKB_FLAGS[@]}" >"$WORK/discover.json"
  cat "$WORK/discover.json"
  [ "$(json 'v["subject"]' <"$WORK/discover.json")" = "$(cat "$WORK/digest")" ]
  json '[r["digest"] for r in v["referrers"]]' <"$WORK/discover.json" | grep -q "$(cat "$WORK/report-digest")"
}

pull_and_diff() {
  "$AKB" pull "ai-xf://$NAMESPACE:$TAG" "$WORK/pulled" "${AKB_FLAGS[@]}" >"$WORK/pull.json"
  # Bundles never carry dot paths (OKF §3.2), e.g. knowledge/.gitignore.
  diff -r --exclude='.*' "$ROOT/knowledge" "$WORK/pulled"
}

federation() {
  "${CURL[@]}" "$BASE/akb/v1/federation" >"$WORK/federation.ai-xf.yaml"
  cat "$WORK/federation.ai-xf.yaml"
  python3 - "$WORK/federation.ai-xf.yaml" "$NAMESPACE" "$TAG" "$(cat "$WORK/digest")" <<'PY'
import re, sys
text, ns, tag, digest = open(sys.argv[1]).read(), sys.argv[2], sys.argv[3], sys.argv[4]
# federation.ai-xf.yaml lists bundles as `- namespace: "<ns>"` followed by ref and digest.
entries = re.split(r"\n\s*- ", text)
mine = [e for e in entries if re.search(r'namespace:\s*"?%s"?\s*$' % re.escape(ns), e, re.M)]
assert mine, f"namespace {ns} is not in the federation"
for e in mine:
    ref = re.search(r'ref:\s*"?([^"\n]+)"?', e)
    dig = re.search(r'digest:\s*"?([^"\n]+)"?', e)
    assert ref and dig, f"bundle entry without ref/digest: {e!r}"
    if ref.group(1).endswith(":" + tag):
        assert dig.group(1) == digest, f"federation digest {dig.group(1)} != pushed {digest}"
digests = re.findall(r'^\s*(?:- )?digest:\s*"?([^"\n]+)"?', text, re.M)
assert digests, "the federation lists no digest"
weak = [d for d in digests if not d.startswith("sha512:")]
assert not weak, f"federation digests that are not sha512: {weak}"
PY
}

federation_pull() {
  mkdir -p "$WORK/fed"
  "$AKB" federation pull "$BASE/akb/v1/federation" --cache "$WORK/fed" "${AKB_FLAGS[@]}" >"$WORK/fedpull.json"
  cat "$WORK/fedpull.json"
  [ "$(json 'v["failed"]' <"$WORK/fedpull.json")" = 0 ]
  [ "$(json 'v["pulled"] + v["cached"]' <"$WORK/fedpull.json")" -ge 1 ]
}

# Offline: only the saved manifest and the .akb/oci cache are read.
resolve_offline() {
  "$AKB" aixf resolve "$WORK/fed/federation.ai-xf.yaml" --from "$NAMESPACE" "$CONCEPT" >"$WORK/resolve.json"
  cat "$WORK/resolve.json"
  [ "$(json 'v["resolution"]["target"]' <"$WORK/resolve.json")" = "[\"$NAMESPACE\", \"$CONCEPT\"]" ]
}

get_concept() {
  "$AKB" get "ai-xf://$NAMESPACE/$CONCEPT" "${AKB_FLAGS[@]}" >"$WORK/get.json"
  [ "$(json 'v["concept"]["ref"]' <"$WORK/get.json")" = "$NAMESPACE/$CONCEPT" ]
}

concept_jsonld() {
  "${CURL[@]}" -H 'Accept: application/ld+json' -D "$WORK/concept.headers" \
    "$BASE/akb/v1/concepts/$NAMESPACE/$CONCEPT" >"$WORK/concept.jsonld"
  grep -i '^content-type: application/ld+json' "$WORK/concept.headers"
  json '[isinstance(v["@context"], dict), v["@id"], v["@type"]]' <"$WORK/concept.jsonld"
  [ "$(json 'isinstance(v["@context"], dict) and bool(v["@id"])' <"$WORK/concept.jsonld")" = true ]
}

schema_context() {
  "${CURL[@]}" "$BASE/akb/v1/schemas/okf.jsonld" >"$WORK/okf.jsonld"
  [ "$(json 'isinstance(v["@context"], dict) and "okf" in v["@context"]' <"$WORK/okf.jsonld")" = true ]
}

metrics() {
  # AKB_SMOKE_METRICS_TOKEN: bearer token for a server started with --metrics-token.
  local auth=()
  if [ -n "${AKB_SMOKE_METRICS_TOKEN:-}" ]; then auth=(-H "Authorization: Bearer $AKB_SMOKE_METRICS_TOKEN"); fi
  curl -fsS --retry 3 --retry-all-errors --max-time 60 ${auth[@]+"${auth[@]}"} "$BASE/metrics" >"$WORK/metrics.txt"
  grep -E '^akb_manifest_pushes_total [1-9]' "$WORK/metrics.txt"
}

check "GET /readyz (waits for a cold start)" wait_ready
check "GET /healthz" healthz
check "GET /v2/ (OCI API version check)" v2
check "akb push knowledge ai-xf://$NAMESPACE:$TAG (sha512 digest)" push
check "akb pull ai-xf://$NAMESPACE:$TAG is identical to knowledge/" pull_and_diff
check "akb push --attach-report attaches a validation report referrer" attach_report
check "akb discover finds the report referrer" discover_report
check "GET /akb/v1/federation lists $NAMESPACE with sha512 digests" federation
check "akb federation pull" federation_pull
check "akb aixf resolve (offline) $CONCEPT from $NAMESPACE" resolve_offline
check "akb get ai-xf://$NAMESPACE/$CONCEPT" get_concept
check "GET /akb/v1/concepts/$NAMESPACE/$CONCEPT as JSON-LD (@context, @id)" concept_jsonld
check "GET /akb/v1/schemas/okf.jsonld has @context" schema_context
check "GET /metrics counts manifest pushes" metrics

echo "== $PASS passed, $FAIL failed" >&2
[ "$FAIL" -eq 0 ]
