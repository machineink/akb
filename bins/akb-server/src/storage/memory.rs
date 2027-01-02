// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! In-memory storage, for tests and throwaway registries.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use akb_oci::digest::{Algorithm, Digest};
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::StreamExt;

use super::{BlobInfo, BlobLink, ByteStream, Storage, UploadSession, UploadStatus};

#[derive(Debug, Default)]
struct Repo {
    layers: BTreeMap<Digest, SystemTime>,
    manifests: HashMap<Digest, String>,
    tags: BTreeMap<String, Digest>,
    referrers: HashMap<Digest, BTreeSet<Digest>>,
}

#[derive(Debug)]
struct Upload {
    repo: String,
    data: Vec<u8>,
    updated: SystemTime,
}

#[derive(Debug, Default)]
struct State {
    blobs: HashMap<Digest, (Bytes, SystemTime)>,
    repos: BTreeMap<String, Repo>,
    uploads: HashMap<String, Upload>,
    docs: HashMap<String, Bytes>,
}

/// Everything in process memory.
#[derive(Debug, Default)]
pub struct MemoryStorage {
    state: Mutex<State>,
}

fn poisoned() -> io::Error {
    io::Error::other("storage lock poisoned")
}

fn unknown_upload() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "upload unknown")
}

impl MemoryStorage {
    fn lock(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| poisoned())
    }
}

#[async_trait]
impl Storage for MemoryStorage {
    async fn blob_size(&self, d: &Digest) -> io::Result<Option<u64>> {
        Ok(self.lock()?.blobs.get(d).map(|(b, _)| b.len() as u64))
    }

    async fn blob_stream(
        &self,
        d: &Digest,
        range: Option<(u64, u64)>,
    ) -> io::Result<Option<ByteStream>> {
        let Some((b, _)) = self.lock()?.blobs.get(d).cloned() else {
            return Ok(None);
        };
        let b = match range {
            Some((s, e)) => b.slice(s as usize..(e as usize + 1).min(b.len())),
            None => b,
        };
        Ok(Some(Box::pin(futures_util::stream::once(
            async move { Ok(b) },
        ))))
    }

    async fn blob_bytes(&self, d: &Digest) -> io::Result<Option<Bytes>> {
        Ok(self.lock()?.blobs.get(d).map(|(b, _)| b.clone()))
    }

    async fn blob_put(&self, d: &Digest, bytes: Bytes) -> io::Result<()> {
        self.lock()?
            .blobs
            .entry(d.clone())
            .or_insert_with(|| (bytes, SystemTime::now()));
        Ok(())
    }

    async fn blob_delete(&self, d: &Digest) -> io::Result<bool> {
        Ok(self.lock()?.blobs.remove(d).is_some())
    }

    async fn blobs(&self) -> io::Result<Vec<BlobInfo>> {
        Ok(self
            .lock()?
            .blobs
            .iter()
            .map(|(d, (b, t))| BlobInfo {
                digest: d.clone(),
                size: b.len() as u64,
                modified: *t,
            })
            .collect())
    }

    async fn link_blob(&self, repo: &str, d: &Digest) -> io::Result<()> {
        self.lock()?
            .repos
            .entry(repo.to_string())
            .or_default()
            .layers
            .insert(d.clone(), SystemTime::now());
        Ok(())
    }

    async fn unlink_blob(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        let mut s = self.lock()?;
        let Some(r) = s.repos.get_mut(repo) else {
            return Ok(false);
        };
        let removed = r.layers.remove(d).is_some();
        // A repository with nothing left in it is gone, as on the other backends.
        if r.layers.is_empty()
            && r.manifests.is_empty()
            && r.tags.is_empty()
            && r.referrers.values().all(BTreeSet::is_empty)
        {
            s.repos.remove(repo);
        }
        Ok(removed)
    }

    async fn blob_linked(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        let s = self.lock()?;
        Ok(s.blobs.contains_key(d) && s.repos.get(repo).is_some_and(|r| r.layers.contains_key(d)))
    }

    async fn blob_links(&self, repo: &str) -> io::Result<Vec<BlobLink>> {
        Ok(self
            .lock()?
            .repos
            .get(repo)
            .map(|r| {
                r.layers
                    .iter()
                    .map(|(d, t)| BlobLink {
                        digest: d.clone(),
                        modified: *t,
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn upload_create(&self, repo: &str) -> io::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.lock()?.uploads.insert(
            id.clone(),
            Upload {
                repo: repo.to_string(),
                data: vec![],
                updated: SystemTime::now(),
            },
        );
        Ok(id)
    }

    async fn upload_status(&self, repo: &str, id: &str) -> io::Result<Option<UploadStatus>> {
        Ok(self
            .lock()?
            .uploads
            .get(id)
            .filter(|u| u.repo == repo)
            .map(|u| UploadStatus {
                size: u.data.len() as u64,
                updated: u.updated,
            }))
    }

    async fn upload_append(&self, repo: &str, id: &str, mut body: ByteStream) -> io::Result<u64> {
        if self.upload_status(repo, id).await?.is_none() {
            return Err(unknown_upload());
        }
        let mut buf = vec![];
        while let Some(chunk) = body.next().await {
            buf.extend_from_slice(&chunk?);
        }
        let mut s = self.lock()?;
        let u = s
            .uploads
            .get_mut(id)
            .filter(|u| u.repo == repo)
            .ok_or_else(unknown_upload)?;
        u.data.extend_from_slice(&buf);
        u.updated = SystemTime::now();
        Ok(u.data.len() as u64)
    }

    async fn upload_digest(&self, repo: &str, id: &str, algo: Algorithm) -> io::Result<Digest> {
        let s = self.lock()?;
        let u = s
            .uploads
            .get(id)
            .filter(|u| u.repo == repo)
            .ok_or_else(unknown_upload)?;
        Ok(Digest::of(algo, &u.data))
    }

    async fn upload_commit(&self, repo: &str, id: &str, d: &Digest) -> io::Result<()> {
        let mut s = self.lock()?;
        if !s.uploads.get(id).is_some_and(|u| u.repo == repo) {
            return Err(unknown_upload());
        }
        let u = s.uploads.remove(id).ok_or_else(unknown_upload)?;
        let now = SystemTime::now();
        s.blobs
            .entry(d.clone())
            .or_insert_with(|| (Bytes::from(u.data), now));
        s.repos
            .entry(repo.to_string())
            .or_default()
            .layers
            .insert(d.clone(), now);
        Ok(())
    }

    async fn upload_delete(&self, repo: &str, id: &str) -> io::Result<bool> {
        let mut s = self.lock()?;
        if s.uploads.get(id).is_some_and(|u| u.repo == repo) {
            s.uploads.remove(id);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    async fn upload_sessions(&self) -> io::Result<Vec<UploadSession>> {
        Ok(self
            .lock()?
            .uploads
            .iter()
            .map(|(id, u)| UploadSession {
                repo: u.repo.clone(),
                id: id.clone(),
                updated: u.updated,
            })
            .collect())
    }

    async fn manifest_put(
        &self,
        repo: &str,
        d: &Digest,
        media_type: &str,
        bytes: Bytes,
    ) -> io::Result<()> {
        let mut s = self.lock()?;
        s.blobs
            .entry(d.clone())
            .or_insert_with(|| (bytes, SystemTime::now()));
        s.repos
            .entry(repo.to_string())
            .or_default()
            .manifests
            .insert(d.clone(), media_type.to_string());
        Ok(())
    }

    async fn manifest_get(&self, repo: &str, d: &Digest) -> io::Result<Option<(String, Bytes)>> {
        let s = self.lock()?;
        let Some(mt) = s.repos.get(repo).and_then(|r| r.manifests.get(d)) else {
            return Ok(None);
        };
        Ok(s.blobs.get(d).map(|(b, _)| (mt.clone(), b.clone())))
    }

    async fn manifest_delete(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        let mut s = self.lock()?;
        let Some(r) = s.repos.get_mut(repo) else {
            return Ok(false);
        };
        if r.manifests.remove(d).is_none() {
            return Ok(false);
        }
        r.tags.retain(|_, t| t != d);
        Ok(true)
    }

    async fn manifests(&self, repo: &str) -> io::Result<Vec<Digest>> {
        Ok(self
            .lock()?
            .repos
            .get(repo)
            .map(|r| r.manifests.keys().cloned().collect())
            .unwrap_or_default())
    }

    async fn tag_put(&self, repo: &str, tag: &str, d: &Digest) -> io::Result<()> {
        self.lock()?
            .repos
            .entry(repo.to_string())
            .or_default()
            .tags
            .insert(tag.to_string(), d.clone());
        Ok(())
    }

    async fn tag_get(&self, repo: &str, tag: &str) -> io::Result<Option<Digest>> {
        Ok(self
            .lock()?
            .repos
            .get(repo)
            .and_then(|r| r.tags.get(tag).cloned()))
    }

    async fn tag_delete(&self, repo: &str, tag: &str) -> io::Result<bool> {
        Ok(self
            .lock()?
            .repos
            .get_mut(repo)
            .is_some_and(|r| r.tags.remove(tag).is_some()))
    }

    async fn tags(&self, repo: &str) -> io::Result<Option<Vec<String>>> {
        Ok(self
            .lock()?
            .repos
            .get(repo)
            .map(|r| r.tags.keys().cloned().collect()))
    }

    async fn repositories(&self) -> io::Result<Vec<String>> {
        Ok(self.lock()?.repos.keys().cloned().collect())
    }

    async fn referrer_add(
        &self,
        repo: &str,
        subject: &Digest,
        referrer: &Digest,
    ) -> io::Result<()> {
        self.lock()?
            .repos
            .entry(repo.to_string())
            .or_default()
            .referrers
            .entry(subject.clone())
            .or_default()
            .insert(referrer.clone());
        Ok(())
    }

    async fn referrer_remove(
        &self,
        repo: &str,
        subject: &Digest,
        referrer: &Digest,
    ) -> io::Result<()> {
        if let Some(set) = self
            .lock()?
            .repos
            .get_mut(repo)
            .and_then(|r| r.referrers.get_mut(subject))
        {
            set.remove(referrer);
        }
        Ok(())
    }

    async fn referrers(&self, repo: &str, subject: &Digest) -> io::Result<Vec<Digest>> {
        Ok(self
            .lock()?
            .repos
            .get(repo)
            .and_then(|r| r.referrers.get(subject))
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default())
    }

    async fn state_get(&self, key: &str) -> io::Result<Option<Bytes>> {
        Ok(self.lock()?.docs.get(key).cloned())
    }

    async fn state_put(&self, key: &str, bytes: Bytes) -> io::Result<()> {
        self.lock()?.docs.insert(key.to_string(), bytes);
        Ok(())
    }
}
