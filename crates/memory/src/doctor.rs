// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `akb memory doctor`: checks that a memory setup is safe for concurrent writers (ADR 0001).

use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};

use crate::federation::MemoryFederation;
use crate::{MemoryStore, PROTOCOL};

/// Outcome of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Fine.
    Ok,
    /// Works, but needs attention.
    Warn,
    /// Unsafe or broken.
    Error,
}

/// One check.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    /// What was checked.
    pub name: String,
    /// Outcome.
    pub status: Status,
    /// Details.
    pub message: String,
}

fn check(name: impl Into<String>, status: Status, message: impl Into<String>) -> Check {
    Check {
        name: name.into(),
        status,
        message: message.into(),
    }
}

/// The filesystem type of `path` when it is a network filesystem (Linux `/proc/mounts`), where
/// advisory locks are unreliable.
pub fn network_fs(path: &Path) -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    let p = std::fs::canonicalize(path).ok()?;
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut it = line.split_whitespace();
        let (_, mp, ty) = (it.next()?, it.next()?, it.next()?);
        let mp = mp.replace("\\040", " ");
        if p.starts_with(&mp) && best.as_ref().is_none_or(|(l, _)| mp.len() > *l) {
            best = Some((mp.len(), ty.to_string()));
        }
    }
    let ty = best?.1;
    let network = [
        "nfs",
        "nfs4",
        "cifs",
        "smb3",
        "smbfs",
        "9p",
        "afs",
        "ceph",
        "glusterfs",
    ];
    (network.contains(&ty.as_str()) || ty.contains("sshfs") || ty.starts_with("fuse."))
        .then_some(ty)
}

/// Checks for one bundle (`label` names it in the report).
pub fn check_bundle(label: &str, path: &Path, writable: bool) -> Vec<Check> {
    let mut out = vec![];
    let name = |what: &str| format!("{label}: {what}");
    if !path.join("index.md").is_file() {
        out.push(check(
            name("exists"),
            Status::Ok,
            format!(
                "{} does not exist yet; it is created on first write",
                path.display()
            ),
        ));
        return out;
    }
    let st = match MemoryStore::open(path, "akb-doctor") {
        Ok(s) => s,
        Err(e) => {
            out.push(check(name("open"), Status::Error, e.message));
            return out;
        }
    };
    out.push(match st.protocol() {
        Some(p) if p > PROTOCOL => check(
            name("protocol"),
            Status::Error,
            format!("bundle uses write protocol {p}; this akb implements {PROTOCOL}: upgrade akb"),
        ),
        Some(p) => check(name("protocol"), Status::Ok, format!("write protocol {p}")),
        None => check(
            name("protocol"),
            Status::Warn,
            "no x-akb-memory.protocol yet; it is added on the next write. Writers older than this akb do not lock",
        ),
    });
    let gi = std::fs::read_to_string(path.join(".gitignore")).unwrap_or_default();
    out.push(if gi.lines().any(|l| l.trim() == ".akb/") {
        check(name("gitignore"), Status::Ok, ".akb/ is ignored")
    } else {
        check(
            name("gitignore"),
            Status::Warn,
            ".akb/ (lock and generation) is not git-ignored; it is added on the next write",
        )
    });
    if writable {
        // Probe only: the doctor never creates `.akb/` or writes `lock.json` in what it checks.
        out.push(match akb_okf::fs::lock_holder(path) {
            Ok(None) => check(name("lock"), Status::Ok, "the bundle lock is free"),
            Ok(Some(who)) => check(
                name("lock"),
                Status::Warn,
                if who.is_empty() {
                    "the bundle lock is held by another writer".to_string()
                } else {
                    format!("the bundle lock is held; holder: {who}")
                },
            ),
            Err(e) => check(
                name("lock"),
                Status::Error,
                format!("cannot probe the lock: {e}"),
            ),
        });
    }
    let mut stale = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if e.file_type().is_ok_and(|t| t.is_dir()) && n != ".git" {
                stack.push(e.path());
            } else if n.ends_with(akb_okf::fs::TEMP_SUFFIX) {
                stale += 1;
            }
        }
    }
    if stale > 0 {
        out.push(check(
            name("temp files"),
            Status::Warn,
            format!("{stale} leftover *.okf-tmp file(s) from interrupted writes; safe to remove"),
        ));
    }
    if let Some(ty) = network_fs(path) {
        out.push(check(
            name("filesystem"),
            if writable { Status::Error } else { Status::Warn },
            format!("on a network filesystem ({ty}): advisory locks are unreliable; use the daemon as the only writer or move the layer to a local disk"),
        ));
    }
    out
}

/// Checks for scoped layers.
pub fn check_federation(f: &MemoryFederation) -> Vec<Check> {
    let mut out = vec![];
    out.push(match &f.config.session {
        Some(s) => check("session", Status::Ok, format!("session id {s}")),
        None => check(
            "session",
            Status::Warn,
            "no session id (AKB_SESSION or the harness's id via AKB_SESSION_ENV): there is no session layer, so writes default to the agent layer",
        ),
    });
    out.push(match &f.config.agent {
        Some(a) => check("agent", Status::Ok, format!("agent {a}")),
        None => check(
            "agent",
            Status::Warn,
            "no agent name (AKB_AGENT): there is no agent layer",
        ),
    });
    match f.default_scope() {
        Ok(s) => out.push(check("default scope", Status::Ok, s.to_string())),
        Err(e) => out.push(check("default scope", Status::Error, e.message)),
    }
    for l in &f.layers {
        out.extend(check_bundle(
            &format!("{} ({})", l.scope, l.namespace),
            &l.path,
            l.writable,
        ));
    }
    out
}

/// A report: `{ok, checks}`; `ok` is false when any check is an error.
pub fn report(checks: &[Check], extra: Value) -> Value {
    let ok = !checks.iter().any(|c| c.status == Status::Error);
    let mut v = json!({"ok": ok, "checks": checks});
    if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) {
        o.extend(e);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checking_a_bundle_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("index.md"),
            "---\nokf_version: \"0.3\"\n---\n",
        )
        .unwrap();
        let checks = check_bundle("kb", d.path(), true);
        let lock = checks.iter().find(|c| c.name == "kb: lock").unwrap();
        assert_eq!(lock.status, Status::Ok, "{}", lock.message);
        assert!(!d.path().join(".akb").exists());

        // A held lock is reported, and still nothing is written.
        let held = akb_okf::fs::BundleLock::acquire(
            d.path(),
            "memory remember",
            std::time::Duration::from_secs(1),
        )
        .unwrap();
        let before = std::fs::read_to_string(d.path().join(".akb/lock.json")).unwrap();
        let checks = check_bundle("kb", d.path(), true);
        let lock = checks.iter().find(|c| c.name == "kb: lock").unwrap();
        assert_eq!(lock.status, Status::Warn);
        assert!(lock.message.contains("memory remember"), "{}", lock.message);
        assert_eq!(
            std::fs::read_to_string(d.path().join(".akb/lock.json")).unwrap(),
            before
        );
        drop(held);
    }
}
