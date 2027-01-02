// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Deterministic packing of a bundle directory into one tar+gzip layer, and safe unpacking
//! (AI-XF Appendix C).
//!
//! Packing walks the directory in byte order of the full relative path and writes GNU tar
//! headers with mtime 0, uid/gid 0, empty user and group names, and mode 0644 for files
//! (0755 for directories and for files with any execute bit). Paths with a component starting
//! with `.` are left out, except the top-level `.okf/` (the ontology registry travels with the
//! bundle); `.git` is never packed. Symbolic links and other hidden paths are skipped and
//! recorded (`.git` is not listed). The gzip stream carries mtime 0, no file name and a fixed
//! OS byte, so identical content gives an identical digest on every run and machine.

use std::io::{self, Read};
use std::path::{Component, Path};

use flate2::Compression;
use flate2::read::GzDecoder;

use crate::digest::{Algorithm, Digest, DigestMismatch};

/// The packed layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed {
    /// The tar+gzip bytes.
    pub layer_bytes: Vec<u8>,
    /// Digest of [`layer_bytes`](Self::layer_bytes) (sha256 from [`pack_bundle`], the chosen
    /// algorithm from [`pack_bundle_with`]).
    pub layer_digest: Digest,
    /// Length of [`layer_bytes`](Self::layer_bytes).
    pub size: u64,
    /// Packed regular files, bundle-relative, in archive order.
    pub entries: Vec<String>,
    /// Symbolic links that were skipped, bundle-relative.
    pub skipped_symlinks: Vec<String>,
    /// Hidden paths (a component starting with `.`, other than the top-level `.okf/`) that
    /// were skipped, bundle-relative; `.git` is not listed.
    pub skipped_hidden: Vec<String>,
}

/// Why packing or unpacking failed.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    /// Filesystem failure.
    #[error("{path}: {source}")]
    Io {
        /// Path involved.
        path: String,
        /// Cause.
        #[source]
        source: io::Error,
    },
    /// The layer did not hash to its descriptor's digest.
    #[error(transparent)]
    Digest(#[from] DigestMismatch),
    /// An archive entry that is refused (traversal, link, device, …).
    #[error("refusing archive entry {path:?}: {reason}")]
    Entry {
        /// Entry path as written in the archive.
        path: String,
        /// Why.
        reason: String,
    },
    /// The archive exceeds the configured limits.
    #[error("archive exceeds the limit: {0}")]
    Limit(String),
    /// The source is not a directory.
    #[error("{0} is not a directory")]
    NotADirectory(String),
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> PackError + '_ {
    move |source| PackError::Io {
        path: path.display().to_string(),
        source,
    }
}

/// `true` when a bundle-relative path is packed: no component starts with `.`, except a
/// leading `.okf`; `.git` is never packed.
pub fn is_packed_path(rel: &str) -> bool {
    let mut parts = rel.split('/');
    let first = parts.next().unwrap_or("");
    if first == ".git" {
        return false;
    }
    if first.starts_with('.') && first != ".okf" {
        return false;
    }
    parts.all(|p| !p.starts_with('.'))
}

#[derive(Debug)]
enum Item {
    Dir(String),
    File {
        rel: String,
        path: std::path::PathBuf,
        exec: bool,
    },
}

impl Item {
    fn key(&self) -> String {
        match self {
            Item::Dir(r) => format!("{r}/"),
            Item::File { rel, .. } => rel.clone(),
        }
    }
}

/// What [`collect`] skipped.
#[derive(Default)]
struct Skipped {
    symlinks: Vec<String>,
    hidden: Vec<String>,
}

fn collect(
    dir: &Path,
    rel: &str,
    items: &mut Vec<Item>,
    skipped: &mut Skipped,
) -> Result<(), PackError> {
    for e in std::fs::read_dir(dir).map_err(io_err(dir))? {
        let e = e.map_err(io_err(dir))?;
        let name = e.file_name().to_string_lossy().to_string();
        let child = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if !is_packed_path(&child) {
            if name != ".git" {
                skipped.hidden.push(child);
            }
            continue;
        }
        let path = e.path();
        let meta = std::fs::symlink_metadata(&path).map_err(io_err(&path))?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            skipped.symlinks.push(child);
        } else if ft.is_dir() {
            items.push(Item::Dir(child.clone()));
            collect(&path, &child, items, skipped)?;
        } else if ft.is_file() {
            items.push(Item::File {
                rel: child,
                path,
                exec: is_executable(&meta),
            });
        }
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_meta: &std::fs::Metadata) -> bool {
    false
}

fn header(kind: tar::EntryType, mode: u32, size: u64) -> tar::Header {
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(kind);
    h.set_mode(mode);
    h.set_size(size);
    h.set_mtime(0);
    h.set_uid(0);
    h.set_gid(0);
    let _ = h.set_username("");
    let _ = h.set_groupname("");
    h
}

/// Pack a bundle directory into a deterministic tar+gzip layer, digested with sha256.
pub fn pack_bundle(dir: impl AsRef<Path>) -> Result<Packed, PackError> {
    pack_bundle_with(dir, Algorithm::Sha256)
}

/// Pack a bundle directory into a deterministic tar+gzip layer, digested with `algorithm`
/// (the bytes are the same whatever the algorithm).
pub fn pack_bundle_with(dir: impl AsRef<Path>, algorithm: Algorithm) -> Result<Packed, PackError> {
    let root = dir.as_ref();
    if !root.is_dir() {
        return Err(PackError::NotADirectory(root.display().to_string()));
    }
    let mut items = vec![];
    let mut skipped = Skipped::default();
    collect(root, "", &mut items, &mut skipped)?;
    items.sort_by_key(Item::key);
    skipped.symlinks.sort();
    skipped.hidden.sort();
    let gz = flate2::GzBuilder::new()
        .mtime(0)
        .operating_system(255)
        .write(Vec::new(), Compression::default());
    let mut tar = tar::Builder::new(gz);
    let mut entries = vec![];
    for item in &items {
        match item {
            Item::Dir(rel) => {
                let mut h = header(tar::EntryType::Directory, 0o755, 0);
                tar.append_data(&mut h, format!("{rel}/"), io::empty())
                    .map_err(io_err(Path::new(rel)))?;
            }
            Item::File { rel, path, exec } => {
                let bytes = std::fs::read(path).map_err(io_err(path))?;
                let mode = if *exec { 0o755 } else { 0o644 };
                let mut h = header(tar::EntryType::Regular, mode, bytes.len() as u64);
                tar.append_data(&mut h, rel, bytes.as_slice())
                    .map_err(io_err(path))?;
                entries.push(rel.clone());
            }
        }
    }
    let gz = tar.into_inner().map_err(io_err(root))?;
    let layer_bytes = gz.finish().map_err(io_err(root))?;
    Ok(Packed {
        layer_digest: Digest::of(algorithm, &layer_bytes),
        size: layer_bytes.len() as u64,
        layer_bytes,
        entries,
        skipped_symlinks: skipped.symlinks,
        skipped_hidden: skipped.hidden,
    })
}

/// Limits applied while unpacking an untrusted layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnpackLimits {
    /// Maximum total uncompressed bytes of file contents.
    pub max_total_bytes: u64,
    /// Maximum number of archive entries.
    pub max_entries: usize,
}

impl Default for UnpackLimits {
    fn default() -> Self {
        UnpackLimits {
            max_total_bytes: 1 << 30,
            max_entries: 100_000,
        }
    }
}

/// Options for [`unpack_bundle`].
#[derive(Debug, Clone, Default)]
pub struct UnpackOptions {
    /// Limits.
    pub limits: UnpackLimits,
    /// Strip this leading directory from every entry (layers packed by `oras push <dir>` carry
    /// the directory name, recorded in the layer's title annotation).
    pub strip_prefix: Option<String>,
}

/// What [`unpack_bundle`] wrote (or [`list_bundle`] found).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct UnpackReport {
    /// Regular files written, bundle-relative, in archive order.
    pub files: Vec<String>,
    /// Directories created.
    pub dirs: usize,
    /// Directory entries, bundle-relative, in archive order.
    pub directories: Vec<String>,
    /// Total bytes of file contents.
    pub bytes: u64,
}

fn refuse(path: &str, reason: impl Into<String>) -> PackError {
    PackError::Entry {
        path: path.to_string(),
        reason: reason.into(),
    }
}

/// Normalise an archive path: `./` prefixes dropped, absolute paths, `..` and backslashes
/// refused. Returns `None` for the archive root itself.
fn entry_rel(raw: &str) -> Result<Option<String>, PackError> {
    if raw.contains('\\') || raw.contains('\0') {
        return Err(refuse(raw, "backslash or NUL in path"));
    }
    let mut parts = vec![];
    for c in Path::new(raw).components() {
        match c {
            Component::Normal(p) => parts.push(p.to_string_lossy().to_string()),
            Component::CurDir => {}
            Component::ParentDir => return Err(refuse(raw, "`..` leaves the bundle")),
            Component::RootDir | Component::Prefix(_) => {
                return Err(refuse(raw, "absolute path"));
            }
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join("/")))
}

/// Verify `bytes` against `expected`, then unpack the tar+gzip layer into `dest` (created if
/// missing). Absolute paths, `..`, symbolic and hard links, devices and FIFOs are refused, as
/// is anything over the limits; every file is written through [`akb_okf::fs::safe_path`] with
/// a temp file and a rename.
pub fn unpack_bundle(
    bytes: &[u8],
    expected: &Digest,
    dest: impl AsRef<Path>,
    opts: &UnpackOptions,
) -> Result<UnpackReport, PackError> {
    expected.verify(bytes)?;
    unpack_unverified(bytes, Some(dest.as_ref()), opts)
}

/// Unpack a tar+gzip layer read from `reader` into `dest`, with the checks and limits of
/// [`unpack_bundle`], streaming every file to disk (memory use does not grow with the layer).
/// The caller has already verified the layer's digest (for example while spooling it).
pub fn unpack_bundle_reader(
    reader: impl Read,
    dest: impl AsRef<Path>,
    opts: &UnpackOptions,
) -> Result<UnpackReport, PackError> {
    unpack_unverified(reader, Some(dest.as_ref()), opts)
}

/// The files and directories a layer holds, with the checks and limits of
/// [`unpack_bundle`], writing nothing.
pub fn list_bundle(bytes: &[u8], opts: &UnpackOptions) -> Result<UnpackReport, PackError> {
    unpack_unverified(bytes, None, opts)
}

fn unpack_unverified(
    reader: impl Read,
    dest: Option<&Path>,
    opts: &UnpackOptions,
) -> Result<UnpackReport, PackError> {
    let err_path = dest.unwrap_or(Path::new("layer"));
    if let Some(dest) = dest {
        std::fs::create_dir_all(dest).map_err(io_err(dest))?;
    }
    let limits = opts.limits;
    let gz = GzDecoder::new(reader);
    // Bound the decompressed stream: content plus headers and padding.
    let cap = limits
        .max_total_bytes
        .saturating_add((limits.max_entries as u64 + 2).saturating_mul(3 * 512));
    let mut archive = tar::Archive::new(gz.take(cap));
    let mut report = UnpackReport::default();
    let mut count = 0usize;
    let entries = archive.entries().map_err(io_err(err_path))?;
    for entry in entries {
        let mut entry = entry.map_err(io_err(err_path))?;
        count += 1;
        if count > limits.max_entries {
            return Err(PackError::Limit(format!(
                "more than {} entries",
                limits.max_entries
            )));
        }
        let raw = String::from_utf8_lossy(&entry.path_bytes()).to_string();
        let kind = entry.header().entry_type();
        // PAX extension headers carry metadata only.
        if matches!(
            kind,
            tar::EntryType::XGlobalHeader | tar::EntryType::XHeader
        ) {
            continue;
        }
        let Some(mut rel) = entry_rel(&raw)? else {
            continue;
        };
        if let Some(prefix) = opts.strip_prefix.as_deref().filter(|p| !p.is_empty()) {
            if rel == prefix {
                continue;
            }
            match rel.strip_prefix(&format!("{prefix}/")) {
                Some(r) => rel = r.to_string(),
                None => return Err(refuse(&raw, format!("not under `{prefix}/`"))),
            }
        }
        match kind {
            tar::EntryType::Directory => {
                if let Some(dest) = dest {
                    let p = akb_okf::fs::safe_path(dest, &rel).map_err(io_err(Path::new(&rel)))?;
                    std::fs::create_dir_all(&p).map_err(io_err(&p))?;
                }
                report.dirs += 1;
                report.directories.push(rel);
            }
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                let size = entry.header().size().map_err(io_err(Path::new(&rel)))?;
                if report.bytes.saturating_add(size) > limits.max_total_bytes {
                    return Err(PackError::Limit(format!(
                        "more than {} bytes of content",
                        limits.max_total_bytes
                    )));
                }
                let exec = entry.header().mode().is_ok_and(|m| m & 0o111 != 0);
                let written = match dest {
                    Some(dest) => write_reader(dest, &rel, &mut entry, exec)?,
                    None => {
                        io::copy(&mut entry, &mut io::sink()).map_err(io_err(Path::new(&rel)))?
                    }
                };
                report.bytes += written;
                report.files.push(rel);
            }
            tar::EntryType::Symlink => return Err(refuse(&raw, "symbolic link")),
            tar::EntryType::Link => return Err(refuse(&raw, "hard link")),
            tar::EntryType::Char | tar::EntryType::Block => {
                return Err(refuse(&raw, "device file"));
            }
            tar::EntryType::Fifo => return Err(refuse(&raw, "FIFO")),
            other => return Err(refuse(&raw, format!("unsupported entry type {other:?}"))),
        }
    }
    Ok(report)
}

/// Stream `reader` to `root/rel` through [`akb_okf::fs::safe_path`] (temp file + rename);
/// returns the bytes written.
fn write_reader(
    root: &Path,
    rel: &str,
    reader: &mut impl Read,
    exec: bool,
) -> Result<u64, PackError> {
    let err = |source| PackError::Io {
        path: rel.to_string(),
        source,
    };
    let p = akb_okf::fs::safe_path(root, rel).map_err(err)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(err)?;
    }
    let p = akb_okf::fs::safe_path(root, rel).map_err(err)?;
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = p.with_file_name(format!(".{name}.akb-tmp"));
    let mut f = std::fs::File::create(&tmp).map_err(err)?;
    let written = io::copy(reader, &mut f).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        err(e)
    })?;
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if exec { 0o755 } else { 0o644 };
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode)).map_err(err)?;
    }
    #[cfg(not(unix))]
    let _ = exec;
    std::fs::rename(&tmp, &p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        err(e)
    })?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use std::io::Write;

    fn write(root: &Path, rel: &str, s: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    fn sample(root: &Path) {
        write(
            root,
            "index.md",
            "---\nokf_version: \"0.3\"\n---\n# Bundle\n",
        );
        write(root, "concepts/b.md", "---\ntype: Note\n---\nB\n");
        write(root, "concepts/a.md", "---\ntype: Note\n---\nA\n");
        write(root, ".okf/ontology.yaml", "ontologies: []\n");
        write(root, ".git/HEAD", "ref: refs/heads/main\n");
        write(root, ".akb/oci/x", "cache");
        write(root, "concepts/.hidden.md", "x");
        write(root, "run.sh", "#!/bin/sh\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(root.join("run.sh"), std::fs::Permissions::from_mode(0o700))
                .unwrap();
        }
    }

    #[test]
    fn packing_is_deterministic() {
        let a = tempfile::tempdir().unwrap();
        sample(a.path());
        let p1 = pack_bundle(a.path()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let p2 = pack_bundle(a.path()).unwrap();
        assert_eq!(p1.layer_digest, p2.layer_digest);
        assert_eq!(
            p1.entries,
            vec![
                ".okf/ontology.yaml",
                "concepts/a.md",
                "concepts/b.md",
                "index.md",
                "run.sh"
            ]
        );
        // A copy written in another order, at another time, packs to the same digest.
        let b = tempfile::tempdir().unwrap();
        write(b.path(), "run.sh", "#!/bin/sh\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                b.path().join("run.sh"),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }
        write(b.path(), "concepts/a.md", "---\ntype: Note\n---\nA\n");
        write(b.path(), "concepts/b.md", "---\ntype: Note\n---\nB\n");
        write(b.path(), ".okf/ontology.yaml", "ontologies: []\n");
        write(
            b.path(),
            "index.md",
            "---\nokf_version: \"0.3\"\n---\n# Bundle\n",
        );
        assert_eq!(pack_bundle(b.path()).unwrap().layer_digest, p1.layer_digest);
        // Changing content changes the digest.
        write(b.path(), "concepts/a.md", "---\ntype: Note\n---\nA!\n");
        assert_ne!(pack_bundle(b.path()).unwrap().layer_digest, p1.layer_digest);
    }

    #[test]
    fn unpack_round_trip_keeps_exec_bit() {
        let a = tempfile::tempdir().unwrap();
        sample(a.path());
        let p = pack_bundle(a.path()).unwrap();
        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join("b");
        let r = unpack_bundle(
            &p.layer_bytes,
            &p.layer_digest,
            &dest,
            &UnpackOptions::default(),
        )
        .unwrap();
        assert_eq!(r.files, p.entries);
        assert_eq!(pack_bundle(&dest).unwrap().layer_digest, p.layer_digest);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(dest.join("run.sh"))
                .unwrap()
                .permissions();
            assert_eq!(m.mode() & 0o777, 0o755);
        }
        let wrong = Digest::sha256(b"other");
        assert!(matches!(
            unpack_bundle(&p.layer_bytes, &wrong, &dest, &UnpackOptions::default()),
            Err(PackError::Digest(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_skipped_when_packing() {
        let a = tempfile::tempdir().unwrap();
        sample(a.path());
        std::os::unix::fs::symlink("/etc/passwd", a.path().join("concepts/leak.md")).unwrap();
        let p = pack_bundle(a.path()).unwrap();
        assert_eq!(p.skipped_symlinks, vec!["concepts/leak.md"]);
        assert!(!p.entries.iter().any(|e| e.contains("leak")));
    }

    #[test]
    fn hidden_paths_are_reported_when_packing() {
        // D4: dotfiles are left out of the layer, and the packer says which.
        let a = tempfile::tempdir().unwrap();
        sample(a.path());
        write(a.path(), ".gitignore", "target/\n");
        let p = pack_bundle(a.path()).unwrap();
        assert_eq!(
            p.skipped_hidden,
            vec![".akb", ".gitignore", "concepts/.hidden.md"]
        );
        assert!(!p.entries.iter().any(|e| e.contains("hidden")));
    }

    #[test]
    fn unpack_from_a_reader_streams_the_same_files() {
        // I1: the server unpacks a spooled layer through a reader.
        let a = tempfile::tempdir().unwrap();
        sample(a.path());
        let p = pack_bundle(a.path()).unwrap();
        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join("b");
        let r = unpack_bundle_reader(
            std::io::Cursor::new(&p.layer_bytes),
            &dest,
            &UnpackOptions::default(),
        )
        .unwrap();
        assert_eq!(r.files, p.entries);
        assert_eq!(
            r.bytes,
            list_bundle(&p.layer_bytes, &UnpackOptions::default())
                .unwrap()
                .bytes
        );
        assert_eq!(pack_bundle(&dest).unwrap().layer_digest, p.layer_digest);
    }

    /// Build a raw tar+gzip with one entry, bypassing the `tar` crate's path checks.
    fn raw_archive(name: &str, kind: tar::EntryType, link: Option<&str>) -> Vec<u8> {
        let mut h = tar::Header::new_gnu();
        {
            let gnu = h.as_gnu_mut().unwrap();
            gnu.name[..name.len()].copy_from_slice(name.as_bytes());
            if let Some(l) = link {
                gnu.linkname[..l.len()].copy_from_slice(l.as_bytes());
            }
        }
        h.set_entry_type(kind);
        h.set_mode(0o644);
        h.set_size(if kind == tar::EntryType::Regular {
            2
        } else {
            0
        });
        h.set_cksum();
        let mut tarbytes = h.as_bytes().to_vec();
        if kind == tar::EntryType::Regular {
            let mut block = vec![0u8; 512];
            block[..2].copy_from_slice(b"hi");
            tarbytes.extend(block);
        }
        tarbytes.extend(vec![0u8; 1024]);
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&tarbytes).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn unpack_refuses_traversal_links_and_devices() {
        let cases = [
            ("../evil.md", tar::EntryType::Regular, None),
            ("a/../../evil.md", tar::EntryType::Regular, None),
            ("/etc/evil.md", tar::EntryType::Regular, None),
            ("link.md", tar::EntryType::Symlink, Some("/etc/passwd")),
            ("hard.md", tar::EntryType::Link, Some("index.md")),
            ("dev", tar::EntryType::Char, None),
            ("fifo", tar::EntryType::Fifo, None),
        ];
        for (name, kind, link) in cases {
            let bytes = raw_archive(name, kind, link);
            let out = tempfile::tempdir().unwrap();
            let dest = out.path().join("b");
            let err = unpack_bundle(
                &bytes,
                &Digest::sha256(&bytes),
                &dest,
                &UnpackOptions::default(),
            )
            .unwrap_err();
            assert!(matches!(err, PackError::Entry { .. }), "{name}: {err}");
            assert!(!out.path().join("evil.md").exists());
        }
        // A symlink already in the destination is not followed.
        #[cfg(unix)]
        {
            let out = tempfile::tempdir().unwrap();
            let outside = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(outside.path(), out.path().join("sub")).unwrap();
            let bytes = raw_archive("sub/x.md", tar::EntryType::Regular, None);
            assert!(
                unpack_bundle(
                    &bytes,
                    &Digest::sha256(&bytes),
                    out.path(),
                    &UnpackOptions::default()
                )
                .is_err()
            );
            assert!(!outside.path().join("x.md").exists());
        }
    }

    #[test]
    fn unpack_enforces_limits() {
        let a = tempfile::tempdir().unwrap();
        sample(a.path());
        let p = pack_bundle(a.path()).unwrap();
        let out = tempfile::tempdir().unwrap();
        let small = UnpackOptions {
            limits: UnpackLimits {
                max_total_bytes: 10,
                max_entries: 1000,
            },
            ..Default::default()
        };
        assert!(matches!(
            unpack_bundle(&p.layer_bytes, &p.layer_digest, out.path(), &small),
            Err(PackError::Limit(_))
        ));
        let few = UnpackOptions {
            limits: UnpackLimits {
                max_total_bytes: 1 << 20,
                max_entries: 2,
            },
            ..Default::default()
        };
        assert!(matches!(
            unpack_bundle(&p.layer_bytes, &p.layer_digest, out.path(), &few),
            Err(PackError::Limit(_))
        ));
    }
}
