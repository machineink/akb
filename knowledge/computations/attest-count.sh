#!/usr/bin/env sh
# Attester for computations/concepts-by-type.md: re-run the sanctioned query bound to the
# claimed type and compare with the receipt's result. Prints {"ok": bool, "reason": ...}.
set -eu
bundle=$1 type=$2 claimed=$3
q="SELECT (COUNT(?c) AS ?n) WHERE { ?c okf:conceptType ?t . FILTER(?t = \"$type\") }"
n=$(okf sparql "$bundle" "$q" | sed -n 's/.*"value": "\([0-9]*\)".*/\1/p' | head -n1)
if [ "$n" = "$claimed" ]; then echo '{"ok": true}'; else echo "{\"ok\": false, \"reason\": \"expected $n, receipt says $claimed\"}"; fi
