//! Native filesystem loading and writing (feature `fs`).

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::bundle::{Bundle, Skipped};

/// Options for [`load`].
#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    /// When set, a subdirectory containing this file is the root of a separate
    /// bundle and is not descended into (AI-XF §9.1: `manifest.ai-xf.yaml`).
    pub nested_bundle_marker: Option<String>,
}

/// Errors loading a bundle from disk.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The root does not exist or cannot be read.
    #[error("bundle root {path}: {source}")]
    Root {
        /// Root path.
        path: String,
        /// Cause.
        #[source]
        source: io::Error,
    },
    /// The root is not a directory.
    #[error("bundle root {0} is not a directory")]
    NotADirectory(String),
    /// A file could not be read.
    #[error("read {path}: {source}")]
    Read {
        /// Path.
        path: String,
        /// Cause.
        #[source]
        source: io::Error,
    },
}

/// Load a bundle from a directory.
pub fn load(root: impl AsRef<Path>) -> Result<Bundle, LoadError> {
    load_with(root, &LoadOptions::default())
}

/// Load a bundle with options.
#[allow(clippy::field_reassign_with_default)] // private index fields rule out a struct literal
pub fn load_with(root: impl AsRef<Path>, opts: &LoadOptions) -> Result<Bundle, LoadError> {
    let root = root.as_ref();
    let disp = root.display().to_string();
    let canon = std::fs::canonicalize(root).map_err(|source| LoadError::Root {
        path: disp.clone(),
        source,
    })?;
    if !canon.is_dir() {
        return Err(LoadError::NotADirectory(disp));
    }
    let mut b = Bundle::default();
    b.root = canon.display().to_string();
    b.dirs.insert(String::new());
    let mut seen = HashSet::new();
    seen.insert(canon.clone());
    walk(&mut b, &canon, &canon, "", opts, &mut seen)?;
    b.finish();
    Ok(b)
}

fn walk(
    b: &mut Bundle,
    root: &Path,
    dir: &Path,
    rel: &str,
    opts: &LoadOptions,
    seen: &mut HashSet<PathBuf>,
) -> Result<(), LoadError> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|source| LoadError::Read {
            path: dir.display().to_string(),
            source,
        })?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let rel_path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let path = e.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            b.skipped.push(Skipped {
                path: rel_path,
                reason: "unreadable".into(),
            });
            continue;
        };
        let (target, is_dir) = if meta.file_type().is_symlink() {
            match std::fs::canonicalize(&path) {
                Ok(t) if t.starts_with(root) => {
                    let d = t.is_dir();
                    (t, d)
                }
                Ok(_) => {
                    b.skipped.push(Skipped {
                        path: rel_path,
                        reason: "symlink-outside-root".into(),
                    });
                    continue;
                }
                Err(_) => {
                    b.skipped.push(Skipped {
                        path: rel_path,
                        reason: "broken-symlink".into(),
                    });
                    continue;
                }
            }
        } else {
            (path.clone(), meta.is_dir())
        };
        if is_dir {
            if let Some(marker) = &opts.nested_bundle_marker
                && target.join(marker).is_file()
            {
                b.skipped.push(Skipped {
                    path: rel_path,
                    reason: "nested-bundle".into(),
                });
                continue;
            }
            let canon = std::fs::canonicalize(&target).unwrap_or(target.clone());
            if !seen.insert(canon) {
                b.skipped.push(Skipped {
                    path: rel_path,
                    reason: "symlink-cycle".into(),
                });
                continue;
            }
            b.dirs.insert(rel_path.clone());
            walk(b, root, &target, &rel_path, opts, seen)?;
        } else if name.ends_with(".md") {
            let bytes = std::fs::read(&target).map_err(|source| LoadError::Read {
                path: target.display().to_string(),
                source,
            })?;
            b.add_file(&rel_path, Some(&bytes), Some(path.display().to_string()));
        } else {
            b.add_file(&rel_path, None, None);
        }
    }
    Ok(())
}

fn denied(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, msg)
}

/// Resolve a bundle-relative path for reading or writing, refusing anything that could
/// leave the bundle root: absolute paths, `..` above the root, backslashes, and symbolic
/// links anywhere on the way (the loader does not follow links out of the root either,
/// OKF §3.2 rule 5). The path need not exist.
pub fn safe_path(root: impl AsRef<Path>, rel: &str) -> io::Result<PathBuf> {
    let root = root.as_ref();
    if rel.contains('\\')
        || rel.contains('\0')
        || Path::new(rel).is_absolute()
        || rel.starts_with('/')
    {
        return Err(denied(format!(
            "refusing path {rel:?}: must be a relative path inside the bundle"
        )));
    }
    let norm = crate::paths::normalize(rel)
        .ok_or_else(|| denied(format!("refusing path {rel:?}: it leaves the bundle root")))?;
    if norm.is_empty() {
        return Err(denied(format!(
            "refusing path {rel:?}: names the bundle root"
        )));
    }
    let canon_root = std::fs::canonicalize(root)?;
    let mut cur = canon_root.clone();
    for seg in norm.split('/') {
        cur.push(seg);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(denied(format!(
                    "refusing path {rel:?}: {} is a symbolic link",
                    cur.display()
                )));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(e),
        }
    }
    Ok(canon_root.join(norm))
}

/// Write `contents` to `root/rel` atomically (temp file + rename), creating parent
/// directories, through [`safe_path`].
///
/// The temp file name is unique per process and call, so concurrent writers never share
/// one; the file is fsync'd before the rename and the directory after it.
pub fn write_file(root: impl AsRef<Path>, rel: &str, contents: &str) -> io::Result<PathBuf> {
    let p = prepare(&root, rel)?;
    let tmp = write_temp(&p, contents)?;
    std::fs::rename(&tmp, &p).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    sync_parent(&p);
    Ok(p)
}

/// Create `root/rel` with `contents`, failing with [`io::ErrorKind::AlreadyExists`] when it
/// exists. Readers never see a partial file: the content is written to a temp file and then
/// hard-linked into place (or, where hard links are unsupported, the name is reserved with
/// `create_new` and the temp file renamed over it).
pub fn create_file(root: impl AsRef<Path>, rel: &str, contents: &str) -> io::Result<PathBuf> {
    let p = prepare(&root, rel)?;
    let tmp = write_temp(&p, contents)?;
    let res = match std::fs::hard_link(&tmp, &p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
            .and_then(|_| std::fs::rename(&tmp, &p)),
    };
    let _ = std::fs::remove_file(&tmp);
    res?;
    sync_parent(&p);
    Ok(p)
}

fn prepare(root: &impl AsRef<Path>, rel: &str) -> io::Result<PathBuf> {
    let p = safe_path(root, rel)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Re-check after creating directories: nothing on the way may be a link.
    safe_path(root, rel)
}

/// Suffix of temp files written by this module (git-ignore `*.okf-tmp`).
pub const TEMP_SUFFIX: &str = ".okf-tmp";

fn write_temp(p: &Path, contents: &str) -> io::Result<PathBuf> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp = p.with_file_name(format!(
        ".{name}.{}.{nanos:x}{:x}{TEMP_SUFFIX}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let res = f.write_all(contents.as_bytes()).and_then(|_| f.sync_all());
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(tmp)
}

/// Make a rename durable (best effort; directories cannot be opened on Windows).
fn sync_parent(p: &Path) {
    #[cfg(unix)]
    if let Some(dir) = p.parent()
        && let Ok(d) = std::fs::File::open(dir)
    {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = p;
}

/// Directory, inside a bundle, for akb's coordination state (dot-prefixed, so the loader
/// skips it; git-ignore it).
pub const STATE_DIR: &str = ".akb";

/// An exclusive, advisory, per-bundle write lock (`<bundle>/.akb/lock`), held until dropped.
///
/// Every writer that follows the protocol (CLI, MCP server, daemon) holds it for a whole
/// operation (load, check, write files, append the log, bump the generation). Readers do
/// not lock; atomic renames keep files whole. Uses `flock` on Unix and `LockFileEx` on
/// Windows; locks are per open file, so threads of one process exclude each other too.
/// Advisory locks are unreliable on network filesystems.
#[derive(Debug)]
pub struct BundleLock {
    file: std::fs::File,
    dir: PathBuf,
}

/// The current generation of a bundle: incremented under [`BundleLock`] after every committed
/// write; `0` when the bundle has never been written under the protocol.
pub fn generation(root: impl AsRef<Path>) -> u64 {
    std::fs::read_to_string(root.as_ref().join(STATE_DIR).join("generation"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

impl BundleLock {
    /// Acquire the lock, waiting up to `timeout`. On timeout the error kind is
    /// [`io::ErrorKind::WouldBlock`] and the message names the holder when known.
    /// `holder` is recorded in `.akb/lock.json` for diagnostics.
    pub fn acquire(
        root: impl AsRef<Path>,
        holder: &str,
        timeout: std::time::Duration,
    ) -> io::Result<Self> {
        let root = root.as_ref();
        let canon = std::fs::canonicalize(root)?;
        let dir = canon.join(STATE_DIR);
        if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(denied(format!("{} is a symbolic link", dir.display())));
        }
        std::fs::create_dir_all(&dir)?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("lock"))?;
        let start = std::time::Instant::now();
        let mut wait = std::time::Duration::from_millis(1);
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {
                    if start.elapsed() >= timeout {
                        let who =
                            std::fs::read_to_string(dir.join("lock.json")).unwrap_or_default();
                        return Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            format!(
                                "bundle {} is locked by another writer (waited {} ms){}",
                                root.display(),
                                timeout.as_millis(),
                                if who.trim().is_empty() {
                                    String::new()
                                } else {
                                    format!("; holder: {}", who.trim())
                                }
                            ),
                        ));
                    }
                    std::thread::sleep(wait);
                    wait = (wait * 2).min(std::time::Duration::from_millis(25));
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let info = serde_json::json!({"pid": std::process::id(), "holder": holder, "since": since});
        let _ = std::fs::write(dir.join("lock.json"), format!("{info}\n"));
        Ok(Self { file, dir })
    }

    /// The generation as of now (stable while the lock is held).
    pub fn generation(&self) -> u64 {
        std::fs::read_to_string(self.dir.join("generation"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Increment the generation after a committed write; returns the new value.
    pub fn bump(&self) -> io::Result<u64> {
        let g = self.generation() + 1;
        let p = self.dir.join("generation");
        let tmp = write_temp(&p, &format!("{g}\n"))?;
        std::fs::rename(&tmp, &p).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        Ok(g)
    }
}

impl Drop for BundleLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// Remove `root/rel` through [`safe_path`].
pub fn remove_file(root: impl AsRef<Path>, rel: &str) -> io::Result<()> {
    std::fs::remove_file(safe_path(root, rel)?)
}

/// Read `root/rel` through [`safe_path`].
pub fn read_file(root: impl AsRef<Path>, rel: &str) -> io::Result<String> {
    std::fs::read_to_string(safe_path(root, rel)?)
}

/// Options for [`init_bundle`].
#[derive(Debug, Clone, Default)]
pub struct InitOptions {
    /// Bundle title (§8.1).
    pub title: Option<String>,
    /// Bundle description (§8.1).
    pub description: Option<String>,
    /// SPDX license (§8.1).
    pub license: Option<String>,
    /// Subdirectories to create (default: tables, datasets, playbooks).
    pub subdirs: Option<Vec<String>>,
    /// Date for the initial log entry (`YYYY-MM-DD`); no log when `None`.
    pub log_date: Option<String>,
}

/// Files written by [`init_bundle`].
#[derive(Debug, Clone, serde::Serialize)]
pub struct InitReport {
    /// Directories created, relative, with trailing `/`.
    pub created: Vec<String>,
    /// Files written, relative.
    pub files: Vec<String>,
}

/// Default subdirectories, matching the okfcli reference.
pub const DEFAULT_SUBDIRS: [&str; 3] = ["tables", "datasets", "playbooks"];

/// Create a new bundle. Fails if `dir` already exists.
pub fn init_bundle(dir: impl AsRef<Path>, opts: &InitOptions) -> io::Result<InitReport> {
    let dir = dir.as_ref();
    if dir.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("path already exists: {}", dir.display()),
        ));
    }
    std::fs::create_dir_all(dir)?;
    let subdirs: Vec<String> = opts
        .subdirs
        .clone()
        .unwrap_or_else(|| DEFAULT_SUBDIRS.iter().map(|s| s.to_string()).collect());
    let mut created = vec![];
    for s in &subdirs {
        std::fs::create_dir_all(dir.join(s))?;
        created.push(format!("{s}/"));
    }
    let mut files = vec![];
    std::fs::write(
        dir.join("index.md"),
        crate::index::root_index_template(
            opts.title.as_deref(),
            opts.description.as_deref(),
            opts.license.as_deref(),
            &subdirs,
        ),
    )?;
    files.push("index.md".to_string());
    if let Some(date) = &opts.log_date {
        std::fs::write(
            dir.join("log.md"),
            format!(
                "# Directory Update Log\n\n## {date}\n* **Initialization**: Created the bundle.\n"
            ),
        )?;
        files.push("log.md".to_string());
    }
    std::fs::write(dir.join(".gitignore"), "# OKF bundle\n*.bak\n.DS_Store\n")?;
    files.push(".gitignore".to_string());
    Ok(InitReport { created, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_lock_excludes_and_counts() {
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().to_path_buf();
        assert_eq!(generation(&root), 0);
        let held = BundleLock::acquire(&root, "test", Duration::from_secs(1)).unwrap();
        let e = BundleLock::acquire(&root, "other", Duration::from_millis(20)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        assert!(e.to_string().contains("holder"), "{e}");
        assert_eq!(held.bump().unwrap(), 1);
        drop(held);
        // A read-modify-write counter under the lock loses no increments.
        let counter = root.join("n");
        std::fs::write(&counter, "0").unwrap();
        let order = Arc::new(Mutex::new(0));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (root, counter, order) = (root.clone(), counter.clone(), order.clone());
                std::thread::spawn(move || {
                    for _ in 0..25 {
                        let l = BundleLock::acquire(&root, "t", Duration::from_secs(30)).unwrap();
                        let n: u64 = std::fs::read_to_string(&counter).unwrap().parse().unwrap();
                        std::thread::yield_now();
                        write_file(&root, "n", &(n + 1).to_string()).unwrap();
                        l.bump().unwrap();
                        *order.lock().unwrap() += 1;
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(std::fs::read_to_string(&counter).unwrap(), "200");
        assert_eq!(generation(&root), 201);
        // The loader ignores the state directory.
        assert!(load(&root).unwrap().concepts.is_empty());
    }

    #[test]
    fn safe_paths() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        assert!(safe_path(root, "a/b.md").is_ok());
        for bad in ["../x.md", "/etc/passwd", "a/../../x", "a\\..\\x", ""] {
            assert!(safe_path(root, bad).is_err(), "{bad}");
        }
        write_file(root, "t/x.md", "x").unwrap();
        assert_eq!(
            create_file(root, "t/x.md", "y").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        create_file(root, "t/y.md", "y").unwrap();
        assert_eq!(std::fs::read_to_string(root.join("t/y.md")).unwrap(), "y");
        let leftovers: Vec<_> = std::fs::read_dir(root.join("t"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(TEMP_SUFFIX))
            .collect();
        assert!(leftovers.is_empty());
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            let victim = outside.path().join("victim");
            std::fs::write(&victim, "keep").unwrap();
            std::os::unix::fs::symlink(&victim, root.join("t/index.md")).unwrap();
            assert!(write_file(root, "t/index.md", "pwned").is_err());
            std::os::unix::fs::symlink(outside.path(), root.join("linkdir")).unwrap();
            assert!(write_file(root, "linkdir/x.md", "pwned").is_err());
            assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        }
    }
}
