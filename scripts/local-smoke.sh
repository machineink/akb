#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Start akb-server locally with temporary storage and run scripts/smoke-test.sh against it.
#
# Needs no network, Go or Docker, so it runs on any machine that builds akb.
#
# Environment: CARGO_PROFILE (default: dev), PORT (default: a free loopback port),
# AKB_SERVER_ARGS (extra akb-server flags), KEEP=1 to keep the work directory.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
PROFILE=${CARGO_PROFILE:-dev}
WORK=$(mktemp -d "${TMPDIR:-/tmp}/akb-local-smoke.XXXXXX")
SERVER_PID=
cleanup() {
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
  if [ "${KEEP:-0}" = 1 ]; then echo "work directory kept: $WORK" >&2; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

echo "== building akb and akb-server ($PROFILE)" >&2
(cd "$ROOT" && cargo build -q --profile "$PROFILE" -p akb -p akb-server)
case "$PROFILE" in dev) DIR=$ROOT/target/debug ;; *) DIR=$ROOT/target/$PROFILE ;; esac

PORT=${PORT:-$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')}
BASE=http://127.0.0.1:$PORT

echo "== starting akb-server on $BASE" >&2
# shellcheck disable=SC2086
"$DIR/akb-server" --storage "$WORK/storage" --listen "127.0.0.1:$PORT" --public-url "$BASE" \
  ${AKB_SERVER_ARGS:-} > "$WORK/server.log" 2>&1 &
SERVER_PID=$!

if ! AKB=$DIR/akb "$ROOT/scripts/smoke-test.sh" "$BASE"; then
  echo "== akb-server log" >&2
  tail -50 "$WORK/server.log" >&2
  exit 1
fi
