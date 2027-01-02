#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
"""Add or check SPDX headers (https://spdx.dev/learn/handling-license-info/) in akb's own
source files.

    scripts/spdx-headers.py          # add missing headers
    scripts/spdx-headers.py --check  # exit 1 and list files without one (CI)

A header is two comment lines, placed after a shebang, a Dockerfile `# syntax=` line or an
HTML doctype when the file has one:

    SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
    SPDX-License-Identifier: Apache-2.0

Third-party material keeps its own licence and is skipped: testdata/, the generated knowledge/
bundle, the curated and vendored ontologies in crates/ontology/builtin/ (their headers name their
licences; see NOTICE), lock files and build output. A file that already has an
SPDX-License-Identifier in its first lines is left as it is.
"""
import subprocess
import sys
from pathlib import Path

COPYRIGHT = "2026 Machine Ink and akb contributors"
LICENSE = "Apache-2.0"

SKIP_PREFIXES = ("testdata/", "knowledge/", "crates/ontology/builtin/")
SKIP_PARTS = ("node_modules", "/dist/")

# extension (or file name) -> (line comment prefix, block comment (open, close))
STYLES = {
    ".rs": ("//", None),
    ".ts": ("//", None),
    ".tsx": ("//", None),
    ".js": ("//", None),
    ".mjs": ("//", None),
    ".cjs": ("//", None),
    ".sh": ("#", None),
    ".py": ("#", None),
    "Dockerfile": ("#", None),
    ".css": (None, ("/*", " */")),
    ".html": (None, ("<!--", "-->")),
}


def style(path: str):
    name = Path(path).name
    if name == "Dockerfile" or name.endswith(".Dockerfile"):
        return STYLES["Dockerfile"]
    return STYLES.get(Path(path).suffix)


def header(line, block):
    tags = [f"SPDX-FileCopyrightText: {COPYRIGHT}", f"SPDX-License-Identifier: {LICENSE}"]
    if line:
        return "".join(f"{line} {t}\n" for t in tags)
    open_, close = block
    return f"{open_}\n" + "".join(f"  {t}\n" for t in tags) + f"{close}\n"


def keeps_first_line(first: str) -> bool:
    low = first.lower()
    return first.startswith("#!") or low.startswith("# syntax=") or low.startswith("<!doctype")


def candidates():
    out = subprocess.run(["git", "ls-files"], check=True, capture_output=True, text=True).stdout
    for path in out.splitlines():
        if path.startswith(SKIP_PREFIXES) or any(p in path for p in SKIP_PARTS):
            continue
        s = style(path)
        if s:
            yield path, s


def has_header(text: str) -> bool:
    return "SPDX-License-Identifier:" in "\n".join(text.splitlines()[:8])


def main() -> int:
    check = "--check" in sys.argv[1:]
    missing = []
    for path, (line, block) in candidates():
        p = Path(path)
        text = p.read_text(encoding="utf-8")
        if has_header(text):
            continue
        missing.append(path)
        if check:
            continue
        lines = text.splitlines(keepends=True)
        if lines and keeps_first_line(lines[0]):
            new = lines[0] + header(line, block) + "".join(lines[1:])
        else:
            new = header(line, block) + text
        p.write_text(new, encoding="utf-8")
    if check:
        if missing:
            print("files without an SPDX header (run scripts/spdx-headers.py):", file=sys.stderr)
            for m in missing:
                print(f"  {m}", file=sys.stderr)
            return 1
        print("every source file has an SPDX header")
        return 0
    print(f"added SPDX headers to {len(missing)} files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
