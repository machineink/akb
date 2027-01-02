#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
"""Package release binaries into akb-<version>-<target>.tar.gz (Unix) or .zip (Windows).

    scripts/package-release.py <version> <target> <bin-dir> <out-dir>

The archive has one top-level directory, akb-<version>-<target>/, holding akb[.exe],
akb-server[.exe], LICENSE, NOTICE and README.md. Entries are sorted, owned by 0:0 and stamped
with SOURCE_DATE_EPOCH (default 0), and the gzip header carries no name or timestamp, so the
same binaries always give the same archive. Prints the archive path.
"""

import gzip
import io
import os
import sys
import tarfile
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCS = ["LICENSE", "NOTICE", "README.md"]


def main() -> int:
    if len(sys.argv) != 5:
        print("usage: package-release.py <version> <target> <bin-dir> <out-dir>", file=sys.stderr)
        return 2
    version, target, bin_dir, out_dir = sys.argv[1:]
    windows = "windows" in target
    exe = ".exe" if windows else ""
    name = f"akb-{version}-{target}"
    mtime = int(os.environ.get("SOURCE_DATE_EPOCH", "0"))

    # (archive path, source path, executable)
    entries = [(f"akb{exe}", Path(bin_dir) / f"akb{exe}", True),
               (f"akb-server{exe}", Path(bin_dir) / f"akb-server{exe}", True)]
    entries += [(doc, ROOT / doc, False) for doc in DOCS]
    entries.sort()
    for _, src, _ in entries:
        if not src.is_file():
            print(f"missing {src}", file=sys.stderr)
            return 1

    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    if windows:
        path = out / f"{name}.zip"
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
            stamp = max(mtime, 315532800)  # zip timestamps start in 1980
            date = time.gmtime(stamp)[:6]
            dir_info = zipfile.ZipInfo(f"{name}/", date)
            dir_info.external_attr = (0o40755 << 16) | 0x10
            dir_info.create_system = 3
            zf.writestr(dir_info, b"")
            for arc, src, executable in entries:
                info = zipfile.ZipInfo(f"{name}/{arc}", date)
                info.external_attr = (0o100755 if executable else 0o100644) << 16
                info.create_system = 3
                info.compress_type = zipfile.ZIP_DEFLATED
                zf.writestr(info, src.read_bytes())
    else:
        path = out / f"{name}.tar.gz"
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w", format=tarfile.PAX_FORMAT) as tf:
            def add(info: tarfile.TarInfo, data: bytes | None = None) -> None:
                info.mtime, info.uid, info.gid, info.uname, info.gname = mtime, 0, 0, "", ""
                tf.addfile(info, io.BytesIO(data) if data is not None else None)

            top = tarfile.TarInfo(name)
            top.type, top.mode = tarfile.DIRTYPE, 0o755
            add(top)
            for arc, src, executable in entries:
                data = src.read_bytes()
                info = tarfile.TarInfo(f"{name}/{arc}")
                info.size, info.mode = len(data), 0o755 if executable else 0o644
                add(info, data)
        with open(path, "wb") as fh:
            with gzip.GzipFile(filename="", mode="wb", fileobj=fh, mtime=0, compresslevel=9) as gz:
                gz.write(buf.getvalue())
    print(path)
    return 0


if __name__ == "__main__":
    sys.exit(main())
