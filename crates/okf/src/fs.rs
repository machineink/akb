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
pub fn write_file(root: impl AsRef<Path>, rel: &str, contents: &str) -> io::Result<PathBuf> {
    let p = safe_path(&root, rel)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Re-check after creating directories: nothing on the way may be a link.
    let p = safe_path(&root, rel)?;
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = p.with_file_name(format!(".{name}.okf-tmp"));
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, &p).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(p)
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
    fn safe_paths() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        assert!(safe_path(root, "a/b.md").is_ok());
        for bad in ["../x.md", "/etc/passwd", "a/../../x", "a\\..\\x", ""] {
            assert!(safe_path(root, bad).is_err(), "{bad}");
        }
        write_file(root, "t/x.md", "x").unwrap();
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
