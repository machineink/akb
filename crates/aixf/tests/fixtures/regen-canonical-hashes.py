#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
"""Regenerate canonical-hashes.json with the AI-XF reference canonicaliser.

    python3 crates/aixf/tests/fixtures/regen-canonical-hashes.py /path/to/ai-xf-format/tools/ai-xf-canon.py

Run from the workspace root. Needs PyYAML. Every non-reserved `.md` file with a frontmatter
block under testdata/ and crates/aixf/tests/fixtures/ is hashed; keys are workspace-relative paths.
"""
import importlib.util
import json
import sys
from pathlib import Path

spec = importlib.util.spec_from_file_location("canon", sys.argv[1])
canon = importlib.util.module_from_spec(spec)
spec.loader.exec_module(canon)

out = {}
for root in (Path("testdata"), Path("crates/aixf/tests/fixtures")):
    for p in sorted(root.rglob("*.md")):
        if p.name in ("index.md", "log.md") or "/expected/" in p.as_posix():
            continue
        text = p.read_text(encoding="utf-8")
        if canon.split(text) is None:
            continue
        try:
            out[p.as_posix()] = canon.content_hash(text)
        except Exception as e:  # noqa: BLE001
            print(f"skip {p}: {e}", file=sys.stderr)

dest = Path("crates/aixf/tests/fixtures/canonical-hashes.json")
dest.write_text(json.dumps(out, indent=1, sort_keys=True) + "\n", encoding="utf-8")
print(f"{len(out)} hashes -> {dest}")
