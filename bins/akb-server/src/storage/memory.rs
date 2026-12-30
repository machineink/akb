//! In-memory storage, for tests and throwaway registries.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};

use akb_oci::digest::{Algorithm, Digest};
use async_trait::async_trait;
use bytes::Bytes;
use tokio::io::AsyncWrite;

use super::{ByteStream, Storage, UploadWriter};

#[derive(Debug, Default)]
struct Repo {
    layers: BTreeSet<Digest>,
    manifests: HashMap<Digest, String>,
    tags: BTreeMap<String, Digest>,
    referrers: HashMap<Digest, BTreeSet<Digest>>,
}

#[derive(Debug, Default)]
struct Upload {
    repo: String,
    data: Arc<Mutex<Vec<u8>>>,
}

#[derive(Debug, Default)]
struct State {
    blobs: HashMap<Digest, Bytes>,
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

impl MemoryStorage {
    fn lock(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| poisoned())
    }
}

struct MemWriter(Arc<Mutex<Vec<u8>>>);

impl AsyncWrite for MemWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.0.lock() {
            Ok(mut v) => {
                v.extend_from_slice(buf);
                Poll::Ready(Ok(buf.len()))
            }
            Err(_) => Poll::Ready(Err(poisoned())),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[async_trait]
impl Storage for MemoryStorage {
    async fn blob_size(&self, d: &Digest) -> io::Result<Option<u64>> {
        Ok(self.lock()?.blobs.get(d).map(|b| b.len() as u64))
    }

    async fn blob_stream(
        &self,
        d: &Digest,
        range: Option<(u64, u64)>,
    ) -> io::Result<Option<ByteStream>> {
        let Some(b) = self.lock()?.blobs.get(d).cloned() else {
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
        Ok(self.lock()?.blobs.get(d).cloned())
    }

    async fn blob_put(&self, d: &Digest, bytes: Bytes) -> io::Result<()> {
        self.lock()?.blobs.insert(d.clone(), bytes);
        Ok(())
    }

    async fn link_blob(&self, repo: &str, d: &Digest) -> io::Result<()> {
        self.lock()?
            .repos
            .entry(repo.to_string())
            .or_default()
            .layers
            .insert(d.clone());
        Ok(())
    }

    async fn unlink_blob(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        Ok(self
            .lock()?
            .repos
            .get_mut(repo)
            .is_some_and(|r| r.layers.remove(d)))
    }

    async fn blob_linked(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        let s = self.lock()?;
        Ok(s.blobs.contains_key(d) && s.repos.get(repo).is_some_and(|r| r.layers.contains(d)))
    }

    async fn upload_create(&self, repo: &str) -> io::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.lock()?.uploads.insert(
            id.clone(),
            Upload {
                repo: repo.to_string(),
                data: Arc::default(),
            },
        );
        Ok(id)
    }

    async fn upload_size(&self, repo: &str, id: &str) -> io::Result<Option<u64>> {
        let s = self.lock()?;
        match s.uploads.get(id).filter(|u| u.repo == repo) {
            Some(u) => Ok(Some(u.data.lock().map_err(|_| poisoned())?.len() as u64)),
            None => Ok(None),
        }
    }

    async fn upload_writer(&self, repo: &str, id: &str) -> io::Result<UploadWriter> {
        let s = self.lock()?;
        let u = s
            .uploads
            .get(id)
            .filter(|u| u.repo == repo)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "upload unknown"))?;
        Ok(Box::new(MemWriter(u.data.clone())))
    }

    async fn upload_truncate(&self, repo: &str, id: &str, len: u64) -> io::Result<()> {
        let s = self.lock()?;
        if let Some(u) = s.uploads.get(id).filter(|u| u.repo == repo) {
            u.data
                .lock()
                .map_err(|_| poisoned())?
                .truncate(len as usize);
        }
        Ok(())
    }

    async fn upload_digest(&self, repo: &str, id: &str, algo: Algorithm) -> io::Result<Digest> {
        let s = self.lock()?;
        let u = s
            .uploads
            .get(id)
            .filter(|u| u.repo == repo)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "upload unknown"))?;
        let data = u.data.lock().map_err(|_| poisoned())?;
        Ok(Digest::of(algo, &data))
    }

    async fn upload_commit(&self, repo: &str, id: &str, d: &Digest) -> io::Result<()> {
        let mut s = self.lock()?;
        let u = s
            .uploads
            .remove(id)
            .filter(|u| u.repo == repo)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "upload unknown"))?;
        let data = std::mem::take(&mut *u.data.lock().map_err(|_| poisoned())?);
        s.blobs.insert(d.clone(), Bytes::from(data));
        s.repos
            .entry(repo.to_string())
            .or_default()
            .layers
            .insert(d.clone());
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

    async fn manifest_put(
        &self,
        repo: &str,
        d: &Digest,
        media_type: &str,
        bytes: Bytes,
    ) -> io::Result<()> {
        let mut s = self.lock()?;
        s.blobs.insert(d.clone(), bytes);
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
        Ok(s.blobs.get(d).map(|b| (mt.clone(), b.clone())))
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
