#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Build the akb NuGet packages from release archives.
#
#   packaging/nuget/pack.sh <archives-dir> <version> [out-dir]     # default out-dir: ./nupkg
#
# <archives-dir> holds akb-<version>-<target>.tar.gz / .zip for all six release targets. Produces:
#   akb.<version>.nupkg          .NET tool pointer package (RID-specific tool, .NET 10 SDK+)
#   akb.<rid>.<version>.nupkg    the native akb executable for <rid>, run with Runner="executable"
#   Akb.Native.<version>.nupkg   akb and akb-server for every RID under runtimes/<rid>/native/
#
# Requires the .NET 10 SDK (`dotnet`), tar and unzip. Environment: AKB_COMMIT (repository commit
# recorded in the packages; default: `git rev-parse HEAD`, else empty).
set -euo pipefail
[ $# -ge 2 ] && [ $# -le 3 ] || { echo "usage: $0 <archives-dir> <version> [out-dir]" >&2; exit 2; }
ARCHIVES=$(cd "$1" && pwd)
VERSION=$2
OUT=$(mkdir -p "${3:-nupkg}" && cd "${3:-nupkg}" && pwd)
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
COMMIT=${AKB_COMMIT:-$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || true)}

# Release target -> .NET runtime identifier.
TARGETS=(
  x86_64-unknown-linux-musl:linux-x64
  aarch64-unknown-linux-musl:linux-arm64
  x86_64-apple-darwin:osx-x64
  aarch64-apple-darwin:osx-arm64
  x86_64-pc-windows-msvc:win-x64
  aarch64-pc-windows-msvc:win-arm64
)

# The RID-specific packages put the tool under tools/net10.0/<rid>/, not tools/any/<rid>/ as
# `dotnet pack` does for self-contained tools: for a tool framework below net6.0 (and `any` counts
# as 0.0) `dotnet tool install` on macOS arm64 and Windows arm64 first downloads the x64 apphost
# package (microsoft.netcore.app.host.osx-x64 / win-x64) from the configured feeds, and fails
# when they do not include nuget.org, even though an executable tool needs no apphost.
TOOL_TFM=net10.0

WORK=$(mktemp -d "${TMPDIR:-/tmp}/akb-nuget.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

# docs <dir> <readme>: package README, NOTICE and LICENSE at the package root. LICENSE is the
# nuspecs' licence file (<license type="file">): akb's LICENSE followed by NOTICE, which lists the
# licences of the ontologies the akb binary embeds.
docs() {
  cp "$2" "$1/README.md"
  cp "$ROOT/NOTICE" "$1/"
  { cat "$ROOT/LICENSE"; printf '\n'; cat "$ROOT/NOTICE"; } >"$1/LICENSE"
}

pack() { # pack <nuspec> <stage-dir> [extra NuspecProperties]
  local props="version=$VERSION;commit=$COMMIT${3:+;$3}"
  dotnet pack "$HERE/Pack.csproj" --nologo -v quiet -o "$OUT" \
    -p:NuspecFile="$HERE/$1" -p:NuspecBasePath="$2" -p:NuspecProperties="\"$props\"" \
    -p:BaseIntermediateOutputPath="$WORK/obj/" -p:MSBuildProjectExtensionsPath="$WORK/obj/"
}

dotnet restore "$HERE/Pack.csproj" --nologo -v quiet \
  -p:BaseIntermediateOutputPath="$WORK/obj/" -p:MSBuildProjectExtensionsPath="$WORK/obj/"

native="$WORK/Akb.Native"
mkdir -p "$native"
docs "$native" "$HERE/Akb.Native.README.md"
rid_packages=""
for entry in "${TARGETS[@]}"; do
  target=${entry%%:*} rid=${entry##*:}
  name="akb-$VERSION-$target"
  mkdir -p "$WORK/x/$target"
  case "$target" in
    *windows*) exe=.exe; unzip -q "$ARCHIVES/$name.zip" -d "$WORK/x/$target" ;;
    *) exe=; tar -xzf "$ARCHIVES/$name.tar.gz" -C "$WORK/x/$target" ;;
  esac
  bin="$WORK/x/$target/$name"

  # akb.<rid>: tools/$TOOL_TFM/<rid>/akb[.exe] + DotnetToolSettings.xml (Runner="executable").
  stage="$WORK/akb.$rid"
  mkdir -p "$stage/tools/$TOOL_TFM/$rid"
  cp "$bin/akb$exe" "$stage/tools/$TOOL_TFM/$rid/"
  cat >"$stage/tools/$TOOL_TFM/$rid/DotnetToolSettings.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<DotNetCliTool Version="2">
  <Commands>
    <Command Name="akb" EntryPoint="akb$exe" Runner="executable" />
  </Commands>
</DotNetCliTool>
EOF
  docs "$stage" "$HERE/README.md"
  pack akb.rid.nuspec "$stage" "rid=$rid"
  rid_packages+="    <RuntimeIdentifierPackage RuntimeIdentifier=\"$rid\" Id=\"akb.$rid\" />"$'\n'

  mkdir -p "$native/runtimes/$rid/native"
  cp "$bin/akb$exe" "$bin/akb-server$exe" "$native/runtimes/$rid/native/"
done

# akb: the pointer package, tools/any/any/DotnetToolSettings.xml only.
stage="$WORK/akb"
mkdir -p "$stage/tools/any/any"
cat >"$stage/tools/any/any/DotnetToolSettings.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<DotNetCliTool Version="2">
  <Commands>
    <Command Name="akb" />
  </Commands>
  <RuntimeIdentifierPackages>
${rid_packages}  </RuntimeIdentifierPackages>
</DotNetCliTool>
EOF
docs "$stage" "$HERE/README.md"
pack akb.nuspec "$stage"

pack Akb.Native.nuspec "$native"

ls -l "$OUT"/*.nupkg
