#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Check that knowledge/ is exactly what scripts/build-knowledge.sh produces.
#
# Rebuilds the bundle into a temporary directory and compares it with the
# committed one. Exits 1 and prints the differences if they have drifted.
set -euo pipefail
cd "$(dirname "$0")/.."

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

K="$tmp/knowledge" scripts/build-knowledge.sh > /dev/null
# The lock and cache directory is local state, not part of the bundle.
if diff -r -x .akb knowledge "$tmp/knowledge"; then
  echo "knowledge/ matches scripts/build-knowledge.sh"
else
  echo "knowledge/ has drifted from scripts/build-knowledge.sh; rebuild it" >&2
  exit 1
fi
