#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# A local S3 emulator (moto) for akb-server's S3/R2 storage tests and conformance runs.
#
#   eval "$(scripts/s3-emulator.sh start)"   # start in the background, export the endpoint
#   cargo test -p akb-server                  # the S3 storage tests now run
#   scripts/s3-emulator.sh stop
#
# `start` installs `moto[server]` into a virtualenv when moto_server is missing, starts it on a
# free loopback port, creates the bucket and prints shell exports:
#   AKB_TEST_S3_ENDPOINT, AKB_TEST_S3_BUCKET           (the test suites)
#   AKB_SERVER_S3_ENDPOINT, AKB_SERVER_S3_ALLOW_HTTP,
#   AKB_SERVER_S3_ACCESS_KEY_ID, AKB_SERVER_S3_SECRET_ACCESS_KEY  (akb-server itself)
#   S3_EMULATOR_PID
# The emulator keeps everything in memory; `stop` discards it.
#
# Environment:
#   S3_EMULATOR_VENV    virtualenv holding moto (default: /tmp/ocitools/s3venv when it has
#                       moto_server, else ${XDG_CACHE_HOME:-~/.cache}/akb/s3venv)
#   S3_EMULATOR_PORT    port (default: a free one)
#   S3_EMULATOR_BUCKET  bucket to create (default: akb-test)
#   S3_EMULATOR_STATE   directory for the pid file and log (default: ${TMPDIR:-/tmp}/akb-s3-emulator)
set -euo pipefail

cmd=${1:-start}
STATE=${S3_EMULATOR_STATE:-${TMPDIR:-/tmp}/akb-s3-emulator}
BUCKET=${S3_EMULATOR_BUCKET:-akb-test}

if [ -z "${S3_EMULATOR_VENV:-}" ]; then
  if [ -x /tmp/ocitools/s3venv/bin/moto_server ]; then
    S3_EMULATOR_VENV=/tmp/ocitools/s3venv
  else
    S3_EMULATOR_VENV=${XDG_CACHE_HOME:-$HOME/.cache}/akb/s3venv
  fi
fi
MOTO=$S3_EMULATOR_VENV/bin/moto_server

stop() {
  if [ -f "$STATE/pid" ]; then
    kill "$(cat "$STATE/pid")" 2>/dev/null || true
    rm -f "$STATE/pid"
    echo "s3 emulator stopped" >&2
  fi
}

case "$cmd" in
  stop) stop; exit 0 ;;
  start) ;;
  *) echo "usage: $0 [start|stop]" >&2; exit 2 ;;
esac

if [ ! -x "$MOTO" ]; then
  echo "== installing moto[server] into $S3_EMULATOR_VENV" >&2
  command -v python3 >/dev/null || { echo "python3 is required" >&2; exit 2; }
  python3 -m venv "$S3_EMULATOR_VENV" >&2
  "$S3_EMULATOR_VENV/bin/pip" install -q 'moto[server]' >&2
fi

mkdir -p "$STATE"
stop 2>/dev/null
PORT=${S3_EMULATOR_PORT:-$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')}
ENDPOINT=http://127.0.0.1:$PORT
nohup "$MOTO" -H 127.0.0.1 -p "$PORT" >"$STATE/moto.log" 2>&1 &
PID=$!
echo "$PID" >"$STATE/pid"
for _ in $(seq 1 100); do
  if curl -fsS -o /dev/null "$ENDPOINT/moto-api/" 2>/dev/null; then break; fi
  if ! kill -0 "$PID" 2>/dev/null; then echo "moto_server exited:" >&2; cat "$STATE/moto.log" >&2; exit 1; fi
  sleep 0.1
done
curl -fsS -o /dev/null "$ENDPOINT/moto-api/" || { echo "moto_server did not start:" >&2; cat "$STATE/moto.log" >&2; exit 1; }
# moto accepts unsigned requests: create the bucket with a plain PUT.
curl -fsS -o /dev/null -X PUT "$ENDPOINT/$BUCKET" || { echo "could not create bucket $BUCKET" >&2; exit 1; }
echo "s3 emulator (moto, pid $PID) at $ENDPOINT, bucket $BUCKET; log $STATE/moto.log" >&2

cat <<EOF
export AKB_TEST_S3_ENDPOINT=$ENDPOINT
export AKB_TEST_S3_BUCKET=$BUCKET
export AKB_SERVER_S3_ENDPOINT=$ENDPOINT
export AKB_SERVER_S3_ALLOW_HTTP=true
export AKB_SERVER_S3_ACCESS_KEY_ID=test
export AKB_SERVER_S3_SECRET_ACCESS_KEY=test
export S3_EMULATOR_PID=$PID
EOF
