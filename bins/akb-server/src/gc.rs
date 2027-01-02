// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Garbage collection of unreferenced blobs (mark and sweep).
//!
//! **Mark:** every manifest linked into any repository is read; the manifest itself, its
//! `config`, `layers`, `blobs`, `subject` and index `manifests` (followed recursively) are
//! referenced. Referrers are manifests of their repository, so they are marked too. Untagged
//! manifests stay linked (pullable by digest) and keep their blobs; delete a manifest to free
//! them.
//!
//! **Sweep:** a blob link of repository *R* is removed when no manifest of *R* references the
//! blob and the link is older than the grace period; a blob is deleted when no manifest
//! references it, it is older than the grace period and no remaining link is younger. Blobs
//! uploaded but not yet referenced by a manifest are therefore safe for the grace period
//! (default 1 hour).
//!
//! **Federation index:** with an index directory (`<storage>/akb-index` for a directory
//! storage, the server's own otherwise), unpacked bundle entries `<algorithm>/<hex>/` whose
//! manifest no repository holds any more (deleted manifests, refused pushes) and leftover
//! spool and staging files are removed once older than the grace period.
//!
//! **Upload sessions** are reaped by the server (`--upload-ttl`); the standalone
//! `akb-server gc` also deletes sessions idle for longer than its `--upload-ttl`.
//!
//! **Concurrency:** inside a server (`serve --gc-interval`), the collection holds
//! [`AppState::gc_lock`](crate::state::AppState) for writing, and every request that makes a
//! blob reachable (manifest PUT, upload finalize, cross-repository mount) holds it for reading,
//! so a push never observes a half-swept repository. A standalone `akb-server gc` against a
//! storage that a server is using concurrently relies on the grace period alone: a push that
//! reuses an old unreferenced blob (skipping its upload because `HEAD` found it) can race the
//! sweep and fail with `MANIFEST_BLOB_UNKNOWN`; the client then uploads it again.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use akb_oci::digest::Digest;
use serde::Serialize;
use serde_json::Value;

use crate::storage::Storage;

/// What a collection found and did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct GcReport {
    /// Nothing was deleted.
    pub dry_run: bool,
    /// Grace period in seconds.
    pub grace_seconds: u64,
    /// Repositories scanned.
    pub repositories: usize,
    /// Manifests read.
    pub manifests_scanned: usize,
    /// Blobs in the blob store.
    pub blobs_scanned: usize,
    /// Blobs kept (referenced, or within the grace period).
    pub blobs_kept: usize,
    /// Blobs deleted (or that would be, on a dry run).
    pub blobs_deleted: usize,
    /// Bytes of the deleted blobs.
    pub bytes_freed: u64,
    /// Repository blob links removed (or that would be).
    pub links_removed: usize,
    /// Digests of the deleted blobs.
    pub deleted: Vec<String>,
    /// Unpacked federation index entries (and leftover spool or staging files) removed (or
    /// that would be).
    pub index_entries_removed: usize,
    /// Idle upload sessions deleted (or that would be).
    pub uploads_deleted: usize,
}

/// What a collection covers beyond blobs and links.
#[derive(Debug, Clone, Default)]
pub struct GcOptions {
    /// Unreferenced blobs, links and index entries younger than this are kept.
    pub grace: Duration,
    /// Report only.
    pub dry_run: bool,
    /// The federation index directory whose unpacked entries are swept too.
    pub index_dir: Option<PathBuf>,
    /// Delete upload sessions idle for longer than this.
    pub upload_ttl: Option<Duration>,
}

fn descriptor_digest(d: &Value) -> Option<Digest> {
    d.get("digest")
        .and_then(Value::as_str)
        .and_then(|s| Digest::parse(s).ok())
}

/// The digests a manifest refers to: `(blobs, manifests)`. Blobs (`config`, `layers`,
/// `blobs`, `subject`) are only marked; index `manifests` are read in turn. A `subject` is
/// marked but not followed, so a referrer keeps its subject manifest's bytes, not the layers
/// of a subject that was deleted.
fn references(v: &Value) -> (Vec<Digest>, Vec<Digest>) {
    let (mut blobs, mut manifests) = (vec![], vec![]);
    blobs.extend(v.get("config").and_then(descriptor_digest));
    blobs.extend(v.get("subject").and_then(descriptor_digest));
    for key in ["layers", "blobs"] {
        if let Some(items) = v.get(key).and_then(Value::as_array) {
            blobs.extend(items.iter().filter_map(descriptor_digest));
        }
    }
    if let Some(items) = v.get("manifests").and_then(Value::as_array) {
        manifests.extend(items.iter().filter_map(descriptor_digest));
    }
    (blobs, manifests)
}

/// Mark the manifest `d` and everything it references (index children recursively) into
/// `marked`.
async fn mark(
    storage: &dyn Storage,
    d: &Digest,
    marked: &mut HashSet<Digest>,
) -> std::io::Result<()> {
    let mut stack = vec![d.clone()];
    while let Some(d) = stack.pop() {
        if !marked.insert(d.clone()) {
            continue;
        }
        let Some(size) = storage.blob_size(&d).await? else {
            continue;
        };
        if size > crate::registry::MAX_MANIFEST_BYTES as u64 {
            continue;
        }
        let Some(bytes) = storage.blob_bytes(&d).await? else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let (blobs, manifests) = references(&v);
        marked.extend(blobs);
        stack.extend(manifests.into_iter().filter(|m| !marked.contains(m)));
    }
    Ok(())
}

/// Run one collection: delete blobs no manifest references that are older than `grace`, and
/// the repository links to them. With `dry_run`, only report.
pub async fn collect(
    storage: &dyn Storage,
    grace: Duration,
    dry_run: bool,
) -> std::io::Result<GcReport> {
    collect_with(
        storage,
        &GcOptions {
            grace,
            dry_run,
            ..Default::default()
        },
    )
    .await
}

/// `true` when the file or directory at `p` was last modified before `cutoff`.
fn older_than(p: &Path, cutoff: SystemTime) -> bool {
    std::fs::symlink_metadata(p)
        .and_then(|m| m.modified())
        .is_ok_and(|m| m <= cutoff)
}

/// Remove the unpacked entries of `index_dir` whose manifest digest is not in `manifests`,
/// and leftover `.<id>.layer` / `.<id>.partial` files, when older than `cutoff`.
fn sweep_index(
    index_dir: &Path,
    manifests: &HashSet<Digest>,
    cutoff: SystemTime,
    dry_run: bool,
) -> std::io::Result<usize> {
    let mut removed = 0;
    let Ok(top) = std::fs::read_dir(index_dir) else {
        return Ok(0);
    };
    let remove = |p: &Path| -> std::io::Result<()> {
        if dry_run {
            return Ok(());
        }
        if p.is_dir() {
            std::fs::remove_dir_all(p)
        } else {
            std::fs::remove_file(p)
        }
    };
    for e in top {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        let p = e.path();
        if name.starts_with('.') {
            if (name.ends_with(".layer") || name.ends_with(".partial")) && older_than(&p, cutoff) {
                remove(&p)?;
                removed += 1;
            }
            continue;
        }
        if !p.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&p)? {
            let entry = entry?;
            let hex = entry.file_name().to_string_lossy().to_string();
            let Ok(d) = Digest::parse(&format!("{name}:{hex}")) else {
                continue;
            };
            if manifests.contains(&d) || !older_than(&entry.path(), cutoff) {
                continue;
            }
            remove(&entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Run one collection with [`GcOptions`].
pub async fn collect_with(storage: &dyn Storage, opts: &GcOptions) -> std::io::Result<GcReport> {
    let (grace, dry_run) = (opts.grace, opts.dry_run);
    let cutoff = SystemTime::now()
        .checked_sub(grace)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut report = GcReport {
        dry_run,
        grace_seconds: grace.as_secs(),
        ..Default::default()
    };
    let repos = storage.repositories().await?;
    report.repositories = repos.len();
    let mut referenced: HashSet<Digest> = HashSet::new();
    let mut manifests: HashSet<Digest> = HashSet::new();
    let mut by_repo: BTreeMap<String, HashSet<Digest>> = BTreeMap::new();
    for repo in &repos {
        let mut marked = HashSet::new();
        for m in storage.manifests(repo).await? {
            report.manifests_scanned += 1;
            mark(storage, &m, &mut marked).await?;
            manifests.insert(m);
        }
        referenced.extend(marked.iter().cloned());
        by_repo.insert(repo.clone(), marked);
    }
    // Links: kept when referenced in their repository or young.
    let mut linked_young: HashSet<Digest> = HashSet::new();
    for (repo, marked) in &by_repo {
        for link in storage.blob_links(repo).await? {
            if marked.contains(&link.digest) || link.modified > cutoff {
                if link.modified > cutoff {
                    linked_young.insert(link.digest);
                }
                continue;
            }
            report.links_removed += 1;
            if !dry_run {
                storage.unlink_blob(repo, &link.digest).await?;
            }
        }
    }
    let blobs = storage.blobs().await?;
    report.blobs_scanned = blobs.len();
    for b in blobs {
        if referenced.contains(&b.digest) || b.modified > cutoff || linked_young.contains(&b.digest)
        {
            report.blobs_kept += 1;
            continue;
        }
        if dry_run || storage.blob_delete(&b.digest).await? {
            report.blobs_deleted += 1;
            report.bytes_freed += b.size;
            report.deleted.push(b.digest.to_string());
        }
    }
    report.deleted.sort();
    if let Some(dir) = &opts.index_dir {
        let (dir, manifests) = (dir.clone(), manifests);
        report.index_entries_removed =
            tokio::task::spawn_blocking(move || sweep_index(&dir, &manifests, cutoff, dry_run))
                .await
                .map_err(std::io::Error::other)??;
    }
    if let Some(ttl) = opts.upload_ttl {
        let now = SystemTime::now();
        for s in storage.upload_sessions().await? {
            if now.duration_since(s.updated).unwrap_or_default() <= ttl {
                continue;
            }
            if dry_run || storage.upload_delete(&s.repo, &s.id).await? {
                report.uploads_deleted += 1;
            }
        }
    }
    metrics::counter!("akb_gc_runs_total").increment(1);
    if !dry_run {
        metrics::counter!("akb_gc_blobs_deleted_total").increment(report.blobs_deleted as u64);
        metrics::counter!("akb_gc_bytes_freed_total").increment(report.bytes_freed);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{FsStorage, MemoryStorage};
    use bytes::Bytes;
    use serde_json::json;

    async fn blob(s: &dyn Storage, repo: &str, data: &[u8]) -> Digest {
        let id = s.upload_create(repo).await.unwrap();
        s.upload_append(
            repo,
            &id,
            crate::storage::tests::body(vec![Ok(Bytes::copy_from_slice(data))]),
        )
        .await
        .unwrap();
        let d = Digest::sha256(data);
        s.upload_commit(repo, &id, &d).await.unwrap();
        d
    }

    async fn manifest(s: &dyn Storage, repo: &str, v: Value, mt: &str) -> Digest {
        let b = serde_json::to_vec(&v).unwrap();
        let d = Digest::sha256(&b);
        s.manifest_put(repo, &d, mt, b.into()).await.unwrap();
        d
    }

    fn desc(d: &Digest) -> Value {
        json!({"mediaType": "application/octet-stream", "digest": d.to_string(), "size": 1})
    }

    async fn scenario(s: &dyn Storage) {
        let (a, b) = ("kb/a", "kb/b");
        let config = blob(s, a, b"{}").await;
        let layer = blob(s, a, b"layer").await;
        let orphan = blob(s, a, b"orphan").await;
        let child_layer = blob(s, b, b"child layer").await;
        let sig = blob(s, b, b"signature").await;
        let img = manifest(
            s,
            a,
            json!({"schemaVersion": 2, "mediaType": "application/vnd.oci.image.manifest.v1+json", "config": desc(&config), "layers": [desc(&layer)]}),
            "application/vnd.oci.image.manifest.v1+json",
        )
        .await;
        let child = manifest(
            s,
            b,
            json!({"schemaVersion": 2, "config": desc(&config), "layers": [desc(&child_layer)]}),
            "application/vnd.oci.image.manifest.v1+json",
        )
        .await;
        s.link_blob(b, &config).await.unwrap();
        let index = manifest(
            s,
            b,
            json!({"schemaVersion": 2, "mediaType": "application/vnd.oci.image.index.v1+json", "manifests": [desc(&child)]}),
            "application/vnd.oci.image.index.v1+json",
        )
        .await;
        let referrer = manifest(
            s,
            b,
            json!({"schemaVersion": 2, "config": desc(&config), "layers": [desc(&sig)], "subject": desc(&index)}),
            "application/vnd.oci.image.manifest.v1+json",
        )
        .await;
        // A blob linked into b but only referenced by a's manifests: the b link goes.
        s.link_blob(b, &layer).await.unwrap();

        // Within the grace period nothing goes.
        let r = collect(s, Duration::from_secs(3600), false).await.unwrap();
        assert_eq!((r.blobs_deleted, r.links_removed), (0, 0), "{r:?}");
        assert_eq!(r.blobs_scanned, 9);
        assert_eq!(r.manifests_scanned, 4);
        // A dry run reports without deleting.
        let dry = collect(s, Duration::ZERO, true).await.unwrap();
        assert_eq!(dry.deleted, vec![orphan.to_string()]);
        assert_eq!(dry.bytes_freed, 6);
        assert_eq!(dry.links_removed, 2);
        assert!(s.blob_size(&orphan).await.unwrap().is_some());
        // The real run.
        let r = collect(s, Duration::ZERO, false).await.unwrap();
        assert_eq!(r.deleted, vec![orphan.to_string()]);
        assert_eq!((r.blobs_kept, r.links_removed), (8, 2));
        assert_eq!(s.blob_size(&orphan).await.unwrap(), None);
        assert!(!s.blob_linked(a, &orphan).await.unwrap());
        assert!(!s.blob_linked(b, &layer).await.unwrap());
        assert!(s.blob_linked(a, &layer).await.unwrap());
        for d in [
            &config,
            &layer,
            &child_layer,
            &sig,
            &img,
            &child,
            &index,
            &referrer,
        ] {
            assert!(s.blob_size(d).await.unwrap().is_some(), "{d}");
        }
        // Deleting the referrer and the index frees their blobs on the next run.
        s.manifest_delete(b, &referrer).await.unwrap();
        s.manifest_delete(b, &index).await.unwrap();
        s.manifest_delete(b, &child).await.unwrap();
        let r = collect(s, Duration::ZERO, false).await.unwrap();
        let mut want = vec![
            sig.to_string(),
            child_layer.to_string(),
            index.to_string(),
            child.to_string(),
            referrer.to_string(),
        ];
        want.sort();
        assert_eq!(r.deleted, want);
        // config stays: kb/a's image still references it.
        assert!(s.blob_size(&config).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn gc_on_memory() {
        scenario(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn gc_on_fs() {
        let t = tempfile::tempdir().unwrap();
        scenario(&FsStorage::open(t.path()).await.unwrap()).await;
    }

    #[tokio::test]
    async fn gc_on_s3() {
        let Some(s) = crate::storage::s3::tests::test_storage("gc").await else {
            return;
        };
        scenario(&s).await;
    }
}
