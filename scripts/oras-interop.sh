#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# oras <-> akb interoperability against akb-server.
#
#   1. AI-XF bundles are sha512 artifacts on akb-server by default (--bundle-digest sha512):
#      oras pushes sha256 and is refused there. Against a server with --bundle-digest any, oras
#      pushes an AI-XF bundle directory (artifact type application/vnd.ai-xf.bundle.v1);
#      akb-server indexes it; oras pulls it back; akb pulls it too; both validate like the
#      source.
#   2. akb pushes a bundle (sha512 layer and manifest); oras resolves the same sha512 digest,
#      pulls it (the layer is saved as <namespace>.tar.gz) and the unpacked files equal the
#      source; oras sees the AI-XF artifact type and annotations; `oras copy` to a new tag
#      keeps the sha512 digest; `akb push --digest-algorithm sha256` is the opt-out.
#   3. referrers: oras attaches a signature-like artifact to the akb-pushed (sha512) bundle;
#      `oras discover` and `akb discover` list it through the referrers API; `akb push
#      --attach-report` attaches a validation report that `oras discover` lists and `oras pull`
#      fetches (it names the bundle digest).
#   5. the referrers tag schema: against a server started with --disable-referrers-api,
#      `oras attach --distribution-spec v1.1-referrers-tag` and `akb attach` both maintain the
#      `sha512-<hex>` index tag, and `akb discover` / `oras discover` (tag mode and
#      auto-detected) see each other's artifacts.
#   4. scoped tokens through the Docker token flow (`oras -u/-p`): a second, private server
#      with a push token for kb/* and a pull token for one repository; each works inside its
#      scope and is refused outside it.
#
# Environment: ORAS (default: oras on PATH, else /tmp/ocitools/oras), CARGO_PROFILE (dev),
# KEEP=1 to keep the work directory.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
PROFILE=${CARGO_PROFILE:-dev}
ORAS=${ORAS:-$(command -v oras || echo /tmp/ocitools/oras)}
WORK=$(mktemp -d "${TMPDIR:-/tmp}/akb-oras-interop.XXXXXX")
SERVER_PID=
ANY_PID=
SCOPED_PID=
NOREF_PID=
NOW=2026-12-30T00:00:00Z
ARTIFACT_TYPE=application/vnd.ai-xf.bundle.v1
LAYER_TYPE=application/vnd.ai-xf.bundle.layer.v1+tar+gzip

cleanup() {
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
  if [ -n "$SCOPED_PID" ]; then kill "$SCOPED_PID" 2>/dev/null || true; wait "$SCOPED_PID" 2>/dev/null || true; fi
  if [ -n "$ANY_PID" ]; then kill "$ANY_PID" 2>/dev/null || true; wait "$ANY_PID" 2>/dev/null || true; fi
  if [ -n "$NOREF_PID" ]; then kill "$NOREF_PID" 2>/dev/null || true; wait "$NOREF_PID" 2>/dev/null || true; fi
  if [ "${KEEP:-0}" = 1 ]; then echo "work directory kept: $WORK" >&2; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

[ -x "$ORAS" ] || { echo "oras not found (set ORAS)" >&2; exit 2; }
echo "== $("$ORAS" version | head -1)" >&2
(cd "$ROOT" && cargo build -q --profile "$PROFILE" -p akb -p akb-server)
case "$PROFILE" in dev) BIN=$ROOT/target/debug ;; *) BIN=$ROOT/target/$PROFILE ;; esac
AKB=$BIN/akb

RUST_LOG=${RUST_LOG:-warn,akb_server=info} "$BIN/akb-server" --storage "$WORK/storage" --listen 127.0.0.1:0 >"$WORK/server.log" 2>&1 &
SERVER_PID=$!
ADDR=
for _ in $(seq 1 100); do
  ADDR=$(grep -o 'listening addr=[0-9.:]*' "$WORK/server.log" | head -1 | cut -d= -f2 || true)
  if [ -n "$ADDR" ] && curl -fsS "http://$ADDR/v2/" >/dev/null 2>&1; then break; fi
  sleep 0.1
done
[ -n "$ADDR" ] || { echo "akb-server did not start" >&2; cat "$WORK/server.log" >&2; exit 1; }
echo "== akb-server at http://$ADDR" >&2

# A second server that accepts AI-XF bundles with any digest algorithm.
RUST_LOG=${RUST_LOG:-warn,akb_server=info} "$BIN/akb-server" --storage "$WORK/storage-any" --bundle-digest any --listen 127.0.0.1:0 >"$WORK/any.log" 2>&1 &
ANY_PID=$!
ANY=
for _ in $(seq 1 100); do
  ANY=$(grep -o 'listening addr=[0-9.:]*' "$WORK/any.log" | head -1 | cut -d= -f2 || true)
  if [ -n "$ANY" ] && curl -fsS "http://$ANY/v2/" >/dev/null 2>&1; then break; fi
  sleep 0.1
done
[ -n "$ANY" ] || { echo "akb-server (--bundle-digest any) did not start" >&2; cat "$WORK/any.log" >&2; exit 1; }
echo "== akb-server (--bundle-digest any) at http://$ANY" >&2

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
json() { python3 -c "import json,sys; v=json.load(sys.stdin); print(eval(sys.argv[1], {'v': v, 'json': json}))" "$1"; }
findings() {
  "$AKB" validate "$1" --aixf --exit-zero --now "$NOW" |
    python3 -c 'import json,sys; v=json.load(sys.stdin); print(json.dumps([v["errors"], v["warnings"], v["findings"]], sort_keys=True))'
}
same_findings() { [ "$(findings "$1")" = "$(findings "$2")" ]; }

SRC_DE=$ROOT/testdata/aixf-federation/data-eng
SRC_HH=$ROOT/testdata/aixf-federation/household

echo "1. oras push -> akb-server -> oras pull / akb pull"
cp -r "$SRC_DE" "$WORK/data-eng"
oras_push() { # oras_push <registry>
  (cd "$WORK" && "$ORAS" push --plain-http --artifact-type "$ARTIFACT_TYPE" \
    --annotation "org.opencontainers.image.created=2026-09-26T09:00:00Z" \
    "$1/kb/data-eng:oras" "data-eng/:$LAYER_TYPE" >"$WORK/oras-push.txt" 2>&1)
}
refused_sha256() {
  if oras_push "$ADDR"; then return 1; fi
  grep -q 'sha512' "$WORK/oras-push.txt"
}
check "oras push (sha256) of a bundle is refused by the default --bundle-digest sha512" refused_sha256
check "oras push of a bundle directory to --bundle-digest any (artifact type $ARTIFACT_TYPE)" oras_push "$ANY"
ORAS_DIGEST=$(grep -o 'sha256:[0-9a-f]*' "$WORK/oras-push.txt" | tail -1)
check "akb-server holds the oras-pushed bundle as namespace data-eng ($ORAS_DIGEST)" \
  bash -c "[ \"\$(curl -fsS http://$ANY/akb/v1/bundles/data-eng | python3 -c 'import json,sys; print(json.load(sys.stdin)[\"digest\"])')\" = '$ORAS_DIGEST' ]"
check "oras pull unpacks the bundle" "$ORAS" pull --plain-http "$ANY/kb/data-eng:oras" -o "$WORK/oras-pull"
check "oras-pulled files equal the source" diff -r "$SRC_DE" "$WORK/oras-pull/data-eng"
check "akb pull of the oras-pushed bundle (directory prefix stripped)" "$AKB" pull "$ANY/kb/data-eng:oras" "$WORK/akb-pull-oras"
check "akb-pulled files equal the source" diff -r "$SRC_DE" "$WORK/akb-pull-oras"
check "the pulled bundle validates like the source (OKF + AI-XF findings)" same_findings "$SRC_DE" "$WORK/akb-pull-oras"

echo "2. akb push -> akb-server -> oras pull"
check "akb push" bash -c "'$AKB' push '$SRC_HH' '$ADDR/kb/household:akb' --revision 0123abc > '$WORK/akb-push.json'"
AKB_DIGEST=$(json "v['digest']" <"$WORK/akb-push.json")
check "akb push makes a sha512 artifact (manifest $AKB_DIGEST)" bash -c "
  [[ '$AKB_DIGEST' == sha512:* ]] && [[ \$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[\"layer_digest\"])' '$WORK/akb-push.json') == sha512:* ]]"
check "oras manifest fetch sees the AI-XF artifact type and pinned created" bash -c "
  '$ORAS' manifest fetch --plain-http '$ADDR/kb/household:akb' | python3 -c '
import json,sys; m=json.load(sys.stdin)
assert m[\"artifactType\"] == \"$ARTIFACT_TYPE\", m
assert m[\"layers\"][0][\"mediaType\"] == \"$LAYER_TYPE\", m
assert m[\"annotations\"][\"org.opencontainers.image.created\"] == \"2026-09-26T09:00:00Z\", m
assert m[\"annotations\"][\"vnd.ai-xf.bundle.namespace\"] == \"household\", m'"
check "oras resolves the same manifest digest ($AKB_DIGEST)" bash -c "[ \"\$('$ORAS' resolve --plain-http '$ADDR/kb/household:akb')\" = '$AKB_DIGEST' ]"
check "oras pull saves the layer (household.tar.gz)" "$ORAS" pull --plain-http "$ADDR/kb/household:akb" -o "$WORK/oras-pull-akb"
mkdir -p "$WORK/oras-pull-akb/unpacked"
check "the layer unpacks with tar" tar -xzf "$WORK/oras-pull-akb/household.tar.gz" -C "$WORK/oras-pull-akb/unpacked"
check "unpacked files equal the source" diff -r "$SRC_HH" "$WORK/oras-pull-akb/unpacked"
check "the unpacked bundle validates like the source" same_findings "$SRC_HH" "$WORK/oras-pull-akb/unpacked"
check "oras copy to a new tag keeps the sha512 digest; akb pull of the copy by digest" bash -c "
  '$ORAS' copy --from-plain-http --to-plain-http '$ADDR/kb/household:akb' '$ADDR/kb/household:copy' >/dev/null &&
  [ \"\$('$ORAS' resolve --plain-http '$ADDR/kb/household:copy')\" = '$AKB_DIGEST' ] &&
  '$AKB' pull '$ADDR/kb/household@$AKB_DIGEST' '$WORK/akb-pull-copy' >/dev/null &&
  diff -r '$SRC_HH' '$WORK/akb-pull-copy'"
check "the federation pins the sha512 digest" bash -c "
  curl -fsS -H 'accept: application/json' http://$ADDR/akb/v1/federation | python3 -c '
import json,sys; v=json.load(sys.stdin)
assert [b[\"digest\"] for b in v[\"bundles\"] if b[\"namespace\"] == \"household\"] == [\"$AKB_DIGEST\"], v'"
check "akb push --digest-algorithm sha256 (opt-out) to --bundle-digest any; oras resolves sha256" bash -c "
  '$AKB' push '$SRC_HH' '$ANY/kb/household:sha256' --digest-algorithm sha256 > '$WORK/akb-push-256.json' &&
  D=\$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[\"digest\"])' '$WORK/akb-push-256.json') &&
  [[ \$D == sha256:* ]] && [ \"\$('$ORAS' resolve --plain-http '$ANY/kb/household:sha256')\" = \"\$D\" ]"
refused_copy() {
  if "$ORAS" copy --from-plain-http --to-plain-http "$ADDR/kb/household:akb" "$ADDR/mirror/household:copy" >"$WORK/copy.txt" 2>&1; then
    return 1
  fi
  grep -q 'namespace policy' "$WORK/copy.txt"
}
check "oras copy to a repository that does not match the namespace is refused (policy match)" refused_copy

echo "3. referrers: oras attach / discover on an akb-pushed bundle"
echo "signature" >"$WORK/sig.txt"
check "oras attach a signature artifact" bash -c "cd '$WORK' && '$ORAS' attach --plain-http --artifact-type application/vnd.example.signature '$ADDR/kb/household@$AKB_DIGEST' sig.txt >/dev/null"
check "oras discover lists it via the referrers API" bash -c "
  '$ORAS' discover --plain-http --format json '$ADDR/kb/household@$AKB_DIGEST' | python3 -c '
import json,sys; v=json.load(sys.stdin)
refs = v.get(\"referrers\") or v.get(\"manifests\") or []
assert any(r.get(\"artifactType\") == \"application/vnd.example.signature\" for r in refs), v'"

REPORT_TYPE=application/vnd.akb.validation-report.v1+json
check "akb discover lists the oras-attached signature (referrers API)" bash -c "
  '$AKB' discover '$ADDR/kb/household@$AKB_DIGEST' --artifact-type application/vnd.example.signature | python3 -c '
import json,sys; v=json.load(sys.stdin)
assert v[\"source\"] == \"referrers-api\" and v[\"count\"] == 1, v'"
check "akb push --attach-report attaches a validation report" bash -c "
  '$AKB' push '$SRC_HH' '$ADDR/kb/household:akb' --revision 0123abc --attach-report > '$WORK/akb-report.json' &&
  python3 -c '
import json,sys; v=json.load(open(sys.argv[1]))
assert v[\"digest\"] == \"$AKB_DIGEST\", v
assert v[\"report\"][\"artifactType\"] == \"$REPORT_TYPE\" and v[\"report\"][\"digest\"].startswith(\"sha512:\"), v' '$WORK/akb-report.json'"
REPORT_DIGEST=$(json "v['report']['digest']" <"$WORK/akb-report.json" 2>/dev/null || true)
check "oras discover lists the akb-attached report" bash -c "
  '$ORAS' discover --plain-http --format json --artifact-type '$REPORT_TYPE' '$ADDR/kb/household@$AKB_DIGEST' | python3 -c '
import json,sys; v=json.load(sys.stdin)
refs = v.get(\"referrers\") or v.get(\"manifests\") or []
assert [r[\"digest\"] for r in refs] == [\"$REPORT_DIGEST\"], v
assert refs[0][\"annotations\"][\"vnd.akb.report.producer\"] == \"akb\", v'"
check "oras pull of the report referrer gives a report naming the bundle digest" bash -c "
  '$ORAS' pull --plain-http '$ADDR/kb/household@$REPORT_DIGEST' -o '$WORK/report' >/dev/null &&
  python3 -c '
import json,sys; v=json.load(open(sys.argv[1]))
assert v[\"schema\"] == \"$REPORT_TYPE\" and v[\"bundle\"][\"digest\"] == \"$AKB_DIGEST\", v' '$WORK/report/validation-report.json'"

echo "4. scoped tokens: oras through the token flow"
RUST_LOG=${RUST_LOG:-warn,akb_server=info} "$BIN/akb-server" --memory --listen 127.0.0.1:0 --private \
  --token 'ci:s3cret:push:kb/*,reader:r:pull:kb/scoped' >"$WORK/scoped.log" 2>&1 &
SCOPED_PID=$!
SADDR=
for _ in $(seq 1 100); do
  SADDR=$(grep -o 'listening addr=[0-9.:]*' "$WORK/scoped.log" | head -1 | cut -d= -f2 || true)
  if [ -n "$SADDR" ] && curl -sS -o /dev/null "http://$SADDR/healthz" 2>/dev/null; then break; fi
  sleep 0.1
done
[ -n "$SADDR" ] || { echo "scoped akb-server did not start" >&2; cat "$WORK/scoped.log" >&2; exit 1; }
echo "scoped" >"$WORK/scoped.txt"
oras_as() { # oras_as <user> <password> <oras args...>
  local u=$1 p=$2; shift 2
  (cd "$WORK" && "$ORAS" "$@" --plain-http -u "$u" -p "$p")
}
fails() { ! "$@"; }
check "push token pushes inside its scope (kb/scoped)" oras_as ci s3cret push "$SADDR/kb/scoped:v1" scoped.txt
check "push token is refused outside its scope (other/scoped)" fails oras_as ci s3cret push "$SADDR/other/scoped:v1" scoped.txt
check "pull token pulls its repository" oras_as reader r pull "$SADDR/kb/scoped:v1" -o "$WORK/scoped-pull"
check "the pulled file is intact" diff "$WORK/scoped.txt" "$WORK/scoped-pull/scoped.txt"
check "pull token cannot push" fails oras_as reader r push "$SADDR/kb/scoped:v2" scoped.txt
check "anonymous pulls of a private registry are refused" fails bash -c "cd '$WORK' && '$ORAS' pull --plain-http '$SADDR/kb/scoped:v1' -o '$WORK/anon'"
check "a wrong password gets no token" fails oras_as ci wrong pull "$SADDR/kb/scoped:v1" -o "$WORK/wrong"

echo "5. referrers tag schema: a registry without the referrers API"
RUST_LOG=${RUST_LOG:-warn,akb_server=info} "$BIN/akb-server" --memory --disable-referrers-api --listen 127.0.0.1:0 >"$WORK/noref.log" 2>&1 &
NOREF_PID=$!
NOREF=
for _ in $(seq 1 100); do
  NOREF=$(grep -o 'listening addr=[0-9.:]*' "$WORK/noref.log" | head -1 | cut -d= -f2 || true)
  if [ -n "$NOREF" ] && curl -fsS "http://$NOREF/v2/" >/dev/null 2>&1; then break; fi
  sleep 0.1
done
[ -n "$NOREF" ] || { echo "akb-server (--disable-referrers-api) did not start" >&2; cat "$WORK/noref.log" >&2; exit 1; }
"$AKB" push "$SRC_HH" "$NOREF/kb/household:v1" >"$WORK/noref-push.json"
NOREF_DIGEST=$(json "v['digest']" <"$WORK/noref-push.json")
NOREF_TAG=sha512-$(echo "${NOREF_DIGEST#sha512:}" | cut -c1-64)
check "the referrers API answers 404" bash -c "[ \"\$(curl -s -o /dev/null -w '%{http_code}' http://$NOREF/v2/kb/household/referrers/$NOREF_DIGEST)\" = 404 ]"
check "oras attach --distribution-spec v1.1-referrers-tag" bash -c "cd '$WORK' && '$ORAS' attach --plain-http --distribution-spec v1.1-referrers-tag --artifact-type application/vnd.example.signature '$NOREF/kb/household@$NOREF_DIGEST' sig.txt >/dev/null"
check "oras maintains the $NOREF_TAG index tag" bash -c "'$ORAS' repo tags --plain-http '$NOREF/kb/household' | grep -qx '$NOREF_TAG'"
check "akb discover falls back to the tag and sees the oras artifact" bash -c "
  '$AKB' discover '$NOREF/kb/household:v1' | python3 -c '
import json,sys; v=json.load(sys.stdin)
assert v[\"source\"] == \"referrers-tag\", v
assert [r[\"artifactType\"] for r in v[\"referrers\"]] == [\"application/vnd.example.signature\"], v'"
check "akb push --attach-report updates the same tag index" bash -c "
  '$AKB' push '$SRC_HH' '$NOREF/kb/household:v1' --attach-report > '$WORK/noref-report.json' &&
  python3 -c '
import json,sys; v=json.load(open(sys.argv[1]))
assert v[\"report\"][\"source\"] == \"referrers-tag\" and v[\"report\"][\"referrers_tag\"] == \"$NOREF_TAG\", v' '$WORK/noref-report.json'"
oras_discover_types() { # oras_discover_types <extra oras flags...>
  "$ORAS" discover --plain-http --format json "$@" "$NOREF/kb/household@$NOREF_DIGEST" |
    python3 -c 'import json,sys; v=json.load(sys.stdin); print(" ".join(sorted(r["artifactType"] for r in (v.get("referrers") or v.get("manifests") or []))))'
}
WANT_TYPES="$REPORT_TYPE application/vnd.example.signature"
sees_both() { [ "$(oras_discover_types "$@")" = "$WANT_TYPES" ]; }
check "oras discover --distribution-spec v1.1-referrers-tag sees the akb report and the oras signature" \
  sees_both --distribution-spec v1.1-referrers-tag
check "oras discover (auto-detected fallback) sees both" sees_both
check "akb attach (tag schema) is seen by oras discover" bash -c "
  echo sbom > '$WORK/sbom.json' &&
  '$AKB' attach '$NOREF/kb/household:v1' --artifact-type application/spdx+json '$WORK/sbom.json:application/spdx+json' >/dev/null &&
  '$ORAS' discover --plain-http --format json --distribution-spec v1.1-referrers-tag --artifact-type application/spdx+json '$NOREF/kb/household@$NOREF_DIGEST' | python3 -c '
import json,sys; v=json.load(sys.stdin)
assert len(v.get(\"referrers\") or v.get(\"manifests\") or []) == 1, v'"

echo
echo "oras interop: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
