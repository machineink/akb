// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! An in-process cache of loaded memory bundles (ADR 0001 §7), used by the daemon.
//!
//! An entry is valid while the bundle's [`fingerprint`] is unchanged. The fingerprint covers
//! `.akb/generation` (bumped by every write that follows the lock protocol) and the size and
//! modification time of every file, so edits made without the protocol (git pull, an editor)
//! invalidate the entry too. Disabled by default: direct-mode processes load from disk.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use akb_okf::Bundle;

static ENABLED: AtomicBool = AtomicBool::new(false);
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);

type Entry = (u64, Bundle);

fn map() -> &'static Mutex<HashMap<PathBuf, Entry>> {
    static M: OnceLock<Mutex<HashMap<PathBuf, Entry>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Turn the cache on or off for this process (clears it).
pub fn enable(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
    if let Ok(mut m) = map().lock() {
        m.clear();
    }
}

/// Is the cache on?
pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// `(hits, misses)` since start.
pub fn stats() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}

/// A cheap change detector for a bundle directory: the write generation plus the path, size
/// and modification time of every file (dot-directories other than `.akb` are skipped).
pub fn fingerprint(root: &Path) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    akb_okf::fs::generation(root).hash(&mut h);
    let mut stack = vec![root.to_path_buf()];
    let mut entries = vec![];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.filter_map(Result::ok) {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                stack.push(e.path());
            } else {
                let mt = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                entries.push((e.path(), md.len(), mt));
            }
        }
    }
    entries.sort();
    entries.hash(&mut h);
    h.finish()
}

/// Load through the cache (or directly when disabled).
pub fn load(
    root: &Path,
    load: impl FnOnce() -> Result<Bundle, akb_okf::envelope::OkfError>,
) -> Result<Bundle, akb_okf::envelope::OkfError> {
    if !enabled() {
        return load();
    }
    let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let fp = fingerprint(&key);
    if let Ok(m) = map().lock()
        && let Some((f, b)) = m.get(&key)
        && *f == fp
    {
        HITS.fetch_add(1, Ordering::Relaxed);
        return Ok(b.clone());
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    let b = load()?;
    if let Ok(mut m) = map().lock() {
        m.insert(key, (fp, b.clone()));
    }
    Ok(b)
}
