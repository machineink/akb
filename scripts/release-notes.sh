#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
# Generate the GitHub Release notes for akb <version> (Markdown on stdout).
#
#   scripts/release-notes.sh <version> [ref]      # ref: default v<version> if it exists, else HEAD
#
# The notes start with highlights taken from README.md (the opening paragraph and the Install
# section), then list the release assets and how to verify them, then the commits since the
# previous v* tag (all history for the first release), grouped by area from the subject prefix.
set -euo pipefail
[ $# -ge 1 ] && [ $# -le 2 ] || { echo "usage: $0 <version> [ref]" >&2; exit 2; }
VERSION=$1
cd "$(dirname "$0")/.."
REPO=https://github.com/machineink/akb
if [ $# -eq 2 ]; then REF=$2
elif git rev-parse -q --verify "refs/tags/v$VERSION" >/dev/null; then REF=v$VERSION
else REF=HEAD
fi
PREV=$(git describe --tags --abbrev=0 --match 'v*' "$REF^" 2>/dev/null || true)
RANGE=${PREV:+$PREV..}$REF

# Relative README links point into the repository at the release tag.
absolute_links() { sed -E "s#\]\(([^):#][^):]*)\)#]($REPO/blob/v$VERSION/\1)#g"; }
# Highlights: the README between the `# akb` title and the first `## ` heading.
intro=$(awk 'NR == 1 { next } /^## / { exit } { print }' README.md | sed -e '/./,$!d' | absolute_links)
# The README's `## Install` section, without its heading.
install=$(awk '/^## / { if (on) exit; if ($0 == "## Install") { on = 1; next } } on' README.md | absolute_links)
if [ -z "$install" ]; then
  install=$(cat <<EOF
| Channel | Command |
|---|---|
| Homebrew (macOS, Linux) | \`brew install machineink/tap/akb\` |
| .NET global tool | \`dotnet tool install -g akb\` |
| Cargo (from source) | \`cargo install --git $REPO akb akb-server\` |
| Container (GitHub Packages) | \`docker run --rm ghcr.io/machineink/akb:$VERSION version\` |
| GitHub Actions | \`uses: machineink/akb@v$VERSION\` |
| pi | \`pi install npm:@machineink/pi-akb-memory\` |
EOF
)
fi

cat <<EOF
# akb $VERSION

$intro

## Install
$install

## Assets

| Asset | What |
|---|---|
| \`akb-$VERSION-x86_64-unknown-linux-musl.tar.gz\`, \`akb-$VERSION-aarch64-unknown-linux-musl.tar.gz\` | Linux x86_64 / arm64, statically linked (musl) |
| \`akb-$VERSION-x86_64-apple-darwin.tar.gz\`, \`akb-$VERSION-aarch64-apple-darwin.tar.gz\` | macOS Intel / Apple silicon |
| \`akb-$VERSION-x86_64-pc-windows-msvc.zip\`, \`akb-$VERSION-aarch64-pc-windows-msvc.zip\` | Windows x64 / arm64 |
| \`akb-wasm-$VERSION.tgz\` | npm package \`@machineink/akb-wasm\` (Node and web builds) |
| \`pi-akb-memory-$VERSION.tgz\` | pi package \`@machineink/pi-akb-memory\` (\`pi install npm:@machineink/pi-akb-memory\`) |
| \`akb.$VERSION.nupkg\`, \`akb.<rid>.$VERSION.nupkg\`, \`Akb.Native.$VERSION.nupkg\` | NuGet .NET tool and native runtime packages |
| \`SHA256SUMS\` | SHA-256 of every asset |

Each archive holds \`akb-$VERSION-<target>/\` with \`akb\`, \`akb-server\`, LICENSE, NOTICE and README.md.
Verify downloads with \`sha256sum -c SHA256SUMS --ignore-missing\` (macOS: \`shasum -a 256 -c SHA256SUMS --ignore-missing\`).

## Changes ${PREV:+since $PREV}${PREV:-(first release)}
EOF

git log --reverse --no-merges --format='%H%x09%s' "$RANGE" | awk -F '\t' -v repo="$REPO" '
  {
    subject = $2
    word = tolower(subject); sub(/[: ].*/, "", word)
    if (word ~ /^(ci|publishing|release)$/ || subject ~ /^CI /) group = 3
    else if (word ~ /^(readme|docs)$/) group = 4
    else if (word ~ /^(akb-server|cloudflare|deploy-cloudflare|referrers)$/) group = 2
    else group = 1
    lines[group] = lines[group] sprintf("- %s ([%s](%s/commit/%s))\n", subject, substr($1, 1, 7), repo, $1)
  }
  END {
    names[1] = "Features and changes"; names[2] = "Registry and deployment"
    names[3] = "CI and packaging"; names[4] = "Documentation"
    for (g = 1; g <= 4; g++) if (g in lines) printf "\n### %s\n\n%s", names[g], lines[g]
  }'
echo
echo "**Full history:** $REPO/${PREV:+compare/$PREV...v$VERSION}${PREV:-commits/v$VERSION}"
