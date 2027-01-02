#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Install an akb release for the current runner (used by the repository's action.yml; also works
# locally). Downloads the release archive and SHA256SUMS from GitHub Releases, verifies the
# checksum, extracts akb and akb-server, and prints `version=` and `path=` lines.
#
#   AKB_VERSION=latest|<x.y.z>|v<x.y.z> AKB_REPOSITORY=machineink/akb AKB_DEST=<dir> \
#     GITHUB_TOKEN=… scripts/setup-akb.sh
#
# On GitHub Actions the outputs go to $GITHUB_OUTPUT and the bin directory to $GITHUB_PATH.
set -euo pipefail

REPO=${AKB_REPOSITORY:-machineink/akb}
VERSION=${AKB_VERSION:-latest}
OS=${RUNNER_OS:-$(uname -s)}
ARCH=${RUNNER_ARCH:-$(uname -m)}
auth=()
[ -n "${GITHUB_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GITHUB_TOKEN")

case "$VERSION" in
  latest | "")
    VERSION=$(curl -fsSL ${auth[@]+"${auth[@]}"} -H "Accept: application/vnd.github+json" \
      "https://api.github.com/repos/$REPO/releases/latest" |
      sed -n 's/^ *"tag_name": *"v\{0,1\}\([^"]*\)".*/\1/p' | head -1)
    [ -n "$VERSION" ] || { echo "::error::could not resolve the latest akb release of $REPO" >&2; exit 1; }
    ;;
  v*) VERSION=${VERSION#v} ;;
esac

case "$OS/$ARCH" in
  Linux/X64 | Linux/x86_64) TARGET=x86_64-unknown-linux-musl ;;
  Linux/ARM64 | Linux/aarch64 | Linux/arm64) TARGET=aarch64-unknown-linux-musl ;;
  macOS/X64 | Darwin/x86_64) TARGET=x86_64-apple-darwin ;;
  macOS/ARM64 | Darwin/arm64) TARGET=aarch64-apple-darwin ;;
  Windows/X64 | MINGW*/x86_64 | MSYS*/x86_64) TARGET=x86_64-pc-windows-msvc ;;
  Windows/ARM64 | MINGW*/aarch64 | MSYS*/aarch64) TARGET=aarch64-pc-windows-msvc ;;
  *) echo "::error::akb has no release build for $OS/$ARCH" >&2; exit 1 ;;
esac
case "$TARGET" in *windows*) EXT=zip ;; *) EXT=tar.gz ;; esac
NAME=akb-$VERSION-$TARGET
ASSET=$NAME.$EXT
BASE=https://github.com/$REPO/releases/download/v$VERSION

DEST=${AKB_DEST:-${RUNNER_TOOL_CACHE:-${TMPDIR:-/tmp}}/akb/$VERSION/$TARGET}
BIN=$DEST/$NAME
if [ ! -x "$BIN/akb" ] && [ ! -f "$BIN/akb.exe" ]; then
  work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/setup-akb.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  echo "Downloading $BASE/$ASSET" >&2
  curl -fsSL --retry 3 -o "$work/$ASSET" "$BASE/$ASSET"
  curl -fsSL --retry 3 -o "$work/SHA256SUMS" "$BASE/SHA256SUMS"
  want=$(awk -v f="$ASSET" '$2 == f || $2 == "*" f { print $1 }' "$work/SHA256SUMS")
  [ -n "$want" ] || { echo "::error::$ASSET is not listed in SHA256SUMS" >&2; exit 1; }
  if command -v sha256sum >/dev/null; then have=$(sha256sum "$work/$ASSET" | cut -d' ' -f1)
  else have=$(shasum -a 256 "$work/$ASSET" | cut -d' ' -f1); fi
  # GNU sha256sum prefixes the line with "\\" when the file name has a backslash (Git Bash on Windows).
  have=${have#\\}
  [ "$have" = "$want" ] || { echo "::error::checksum mismatch for $ASSET: $have != $want" >&2; exit 1; }
  mkdir -p "$DEST"
  case "$EXT" in
    zip)
      if command -v unzip >/dev/null; then (cd "$DEST" && unzip -q -o "$work/$ASSET")
      elif command -v powershell >/dev/null || command -v pwsh >/dev/null; then
        # Windows runners have no unzip, and Git Bash's GNU tar reads "D:" as a remote host.
        ps=$(command -v pwsh || command -v powershell)
        win() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi; }
        "$ps" -NoProfile -NonInteractive -Command \
          "Expand-Archive -LiteralPath '$(win "$work/$ASSET")' -DestinationPath '$(win "$DEST")' -Force"
      else tar --force-local -xf "$work/$ASSET" -C "$DEST"; fi
      ;;
    *) tar -xzf "$work/$ASSET" -C "$DEST" ;;
  esac
fi

case "$TARGET" in *windows*) exe="$BIN/akb.exe" ;; *) exe="$BIN/akb" ;; esac
got=$("$exe" version | sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' | head -1)
[ "$got" = "$VERSION" ] || { echo "::error::installed akb reports version '$got', expected $VERSION" >&2; exit 1; }
echo "akb $VERSION ($TARGET) in $BIN" >&2

if [ -n "${GITHUB_PATH:-}" ]; then echo "$BIN" >> "$GITHUB_PATH"; fi
out=${GITHUB_OUTPUT:-/dev/stdout}
{
  echo "version=$VERSION"
  echo "path=$BIN"
  echo "target=$TARGET"
} >> "$out"
