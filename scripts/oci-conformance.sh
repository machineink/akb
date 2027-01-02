#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Run the OCI Distribution Spec conformance suite against akb-server.
#
# Builds akb-server, starts it on a free loopback port with a temporary storage, builds the
# conformance suite of opencontainers/distribution-spec and runs every category: pull, push,
# content discovery and content management.
#
# Environment:
#   DSPEC_DIR    a distribution-spec checkout to use (default: clone DSPEC_REF)
#   DSPEC_REF    tag or branch to clone (default: v1.1.1)
#   CARGO_PROFILE  cargo profile for akb-server (default: dev)
#   KEEP=1       keep the work directory (reports, server log)
#   AKB_CONFORMANCE_STORAGE  fs (default: a temporary directory) or s3: a fresh prefix in an
#                S3-compatible bucket. With s3, AKB_SERVER_S3_ENDPOINT (plus the usual
#                AKB_SERVER_S3_* credentials) and AKB_CONFORMANCE_S3_BUCKET (default
#                akb-test) select the bucket; without an endpoint, scripts/s3-emulator.sh
#                starts a local moto emulator for the run.
#
# Two suite generations are supported:
#   - v1.1.x (Ginkgo, `go test`): OCI_ROOT_URL, OCI_NAMESPACE, OCI_TEST_{PULL,PUSH,
#     CONTENT_DISCOVERY,CONTENT_MANAGEMENT}; summary per category from junit.xml;
#   - main (a standalone program): OCI_REGISTRY, OCI_REPO1/2 plus the optional APIs
#     (upload cancel, tag parameters, digest headers); summary from its report.
# Exit status is non-zero when any test fails.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
DSPEC_REF=${DSPEC_REF:-v1.1.1}
PROFILE=${CARGO_PROFILE:-dev}
WORK=$(mktemp -d "${TMPDIR:-/tmp}/akb-oci-conformance.XXXXXX")
SERVER_PID=

STORAGE_KIND=${AKB_CONFORMANCE_STORAGE:-fs}
EMULATOR_STARTED=

cleanup() {
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
  if [ -n "$EMULATOR_STARTED" ]; then S3_EMULATOR_STATE="$WORK/s3" "$ROOT/scripts/s3-emulator.sh" stop || true; fi
  if [ "${KEEP:-0}" = 1 ]; then echo "work directory kept: $WORK" >&2; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

command -v go >/dev/null || { echo "go is required (https://go.dev/dl/)" >&2; exit 2; }
command -v curl >/dev/null || { echo "curl is required" >&2; exit 2; }

if [ -z "${DSPEC_DIR:-}" ]; then
  echo "== cloning distribution-spec $DSPEC_REF" >&2
  git clone -q --depth 1 --branch "$DSPEC_REF" https://github.com/opencontainers/distribution-spec "$WORK/dspec"
  DSPEC_DIR=$WORK/dspec
fi

echo "== building akb-server ($PROFILE)" >&2
(cd "$ROOT" && cargo build -q --profile "$PROFILE" -p akb-server)
case "$PROFILE" in dev) BIN=$ROOT/target/debug/akb-server ;; *) BIN=$ROOT/target/$PROFILE/akb-server ;; esac

case "$STORAGE_KIND" in
  fs) STORAGE_ARGS=(--storage "$WORK/storage") ;;
  s3)
    if [ -z "${AKB_SERVER_S3_ENDPOINT:-}" ]; then
      echo "== starting the S3 emulator" >&2
      EMULATOR_STARTED=1
      eval "$(S3_EMULATOR_STATE="$WORK/s3" S3_EMULATOR_BUCKET="${AKB_CONFORMANCE_S3_BUCKET:-akb-test}" "$ROOT/scripts/s3-emulator.sh" start)"
    fi
    S3_URL="s3://${AKB_CONFORMANCE_S3_BUCKET:-akb-test}/conformance-$(date +%s)-$$"
    STORAGE_ARGS=(--storage "$S3_URL")
    echo "   storage $S3_URL at $AKB_SERVER_S3_ENDPOINT" >&2
    ;;
  *) echo "AKB_CONFORMANCE_STORAGE must be fs or s3, not $STORAGE_KIND" >&2; exit 2 ;;
esac

echo "== starting akb-server ($STORAGE_KIND storage)" >&2
RUST_LOG=${RUST_LOG:-warn,akb_server=info} "$BIN" "${STORAGE_ARGS[@]}" --listen 127.0.0.1:0 >"$WORK/server.log" 2>&1 &
SERVER_PID=$!
ADDR=
for _ in $(seq 1 100); do
  ADDR=$(grep -o 'listening addr=[0-9.:]*' "$WORK/server.log" | head -1 | cut -d= -f2 || true)
  if [ -n "$ADDR" ] && curl -fsS "http://$ADDR/v2/" >/dev/null 2>&1; then break; fi
  sleep 0.1
done
[ -n "$ADDR" ] || { echo "akb-server did not start:" >&2; cat "$WORK/server.log" >&2; exit 1; }
echo "   http://$ADDR" >&2

# Legacy (v1.1.x) variables; the current suite reads them too.
export OCI_ROOT_URL="http://$ADDR"
export OCI_NAMESPACE=conformance/test
export OCI_CROSSMOUNT_NAMESPACE=conformance/other
export OCI_TEST_PULL=1 OCI_TEST_PUSH=1 OCI_TEST_CONTENT_DISCOVERY=1 OCI_TEST_CONTENT_MANAGEMENT=1
export OCI_AUTOMATIC_CROSSMOUNT=1   # mount without `from` succeeds when the blob exists
export OCI_HIDE_SKIPPED_WORKFLOWS=0 OCI_DEBUG=0 OCI_DELETE_MANIFEST_BEFORE_BLOBS=1
export OCI_REPORT_DIR="$WORK/report"
mkdir -p "$OCI_REPORT_DIR"

cd "$DSPEC_DIR/conformance"
status=0
if [ -f 00_conformance_suite_test.go ]; then
  echo "== running the Ginkgo suite ($(git -C "$DSPEC_DIR" describe --tags --always 2>/dev/null || echo unknown))" >&2
  go test -c -o "$WORK/conformance.test" .
  (cd "$WORK" && "$WORK/conformance.test" -test.v >"$WORK/suite.log" 2>&1) || status=$?
  tail -5 "$WORK/suite.log" | sed 's/\x1b\[[0-9;]*m//g'
  python3 - "$OCI_REPORT_DIR/junit.xml" <<'PY'
import sys, xml.etree.ElementTree as ET
root = ET.parse(sys.argv[1]).getroot()
cats = ["Pull", "Push", "Content Discovery", "Content Management"]
counts = {c: {"pass": 0, "fail": 0, "skip": 0} for c in cats}
failed = []
for tc in root.iter("testcase"):
    name = tc.get("name", "")
    cat = next((c for c in cats if name.startswith(f"OCI Distribution Conformance Tests {c} ")), None)
    if cat is None:
        continue
    if tc.find("failure") is not None or tc.find("error") is not None:
        counts[cat]["fail"] += 1; failed.append(name)
    elif tc.find("skipped") is not None:
        counts[cat]["skip"] += 1
    else:
        counts[cat]["pass"] += 1
print("\nOCI conformance (distribution-spec Ginkgo suite)")
for c in cats:
    k = counts[c]
    print(f"  {c:<20} pass {k['pass']:>3}  fail {k['fail']:>3}  skip {k['skip']:>3}")
for f in failed:
    print("  FAILED:", f)
PY
else
  echo "== running the conformance program ($(git -C "$DSPEC_DIR" rev-parse --short HEAD 2>/dev/null || echo unknown))" >&2
  export OCI_REGISTRY="$ADDR" OCI_TLS=disabled
  export OCI_REPO1=conformance/repo1 OCI_REPO2=conformance/repo2
  export OCI_VERSION=${OCI_VERSION:-1.1}
  export OCI_API_BLOBS_UPLOAD_CANCEL=true OCI_API_MANIFESTS_TAG_PARAM=true
  export OCI_API_BLOBS_DIGEST_HEADER=true OCI_API_MANIFESTS_DIGEST_HEADER=true
  export OCI_RESULTS_DIR="$OCI_REPORT_DIR"
  go build -o "$WORK/conformance" .
  (cd "$WORK" && "$WORK/conformance" >"$WORK/suite.log" 2>&1) || status=$?
  sed -n '/^OCI Conformance Result/,$p' "$WORK/suite.log"
fi

if [ "$status" -ne 0 ]; then
  echo "conformance suite failed (exit $status); server log:" >&2
  tail -50 "$WORK/server.log" >&2
fi
exit "$status"
