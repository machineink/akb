//! Registry storage: content-addressed blobs, per-repository links (layers, manifests, tags,
//! referrers), upload sessions, and small state documents for the AI-XF index.
//!
//! Two backends: [`FsStorage`] (blobs under `blobs/<algo>/<hh>/<hex>`, atomic temp+rename
//! writes, uploads streamed to disk) and [`MemoryStorage`] (tests).

mod fs;
mod memory;

use std::io;
use std::pin::Pin;

use akb_oci::digest::{Algorithm, Digest};
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::Stream;
use tokio::io::AsyncWrite;

pub use fs::FsStorage;
pub use memory::MemoryStorage;

/// A stream of blob bytes.
pub type ByteStream = Pin<Box<dyn Stream<Item = io::Result<Bytes>> + Send>>;

/// An append-only writer into an upload session.
pub type UploadWriter = Box<dyn AsyncWrite + Send + Unpin>;

/// Storage backend.
#[async_trait]
pub trait Storage: Send + Sync + 'static {
    /// Size of a stored blob.
    async fn blob_size(&self, d: &Digest) -> io::Result<Option<u64>>;
    /// Stream a blob, or the inclusive byte range `(start, end)` of it.
    async fn blob_stream(
        &self,
        d: &Digest,
        range: Option<(u64, u64)>,
    ) -> io::Result<Option<ByteStream>>;
    /// A whole blob in memory (manifests, bundle layers being indexed).
    async fn blob_bytes(&self, d: &Digest) -> io::Result<Option<Bytes>>;
    /// Store a small blob whose digest the caller has verified.
    async fn blob_put(&self, d: &Digest, bytes: Bytes) -> io::Result<()>;

    /// Link a blob into a repository.
    async fn link_blob(&self, repo: &str, d: &Digest) -> io::Result<()>;
    /// Unlink a blob from a repository; `false` when it was not linked.
    async fn unlink_blob(&self, repo: &str, d: &Digest) -> io::Result<bool>;
    /// `true` when the blob is linked into the repository.
    async fn blob_linked(&self, repo: &str, d: &Digest) -> io::Result<bool>;

    /// Start an upload session for a repository; returns its id.
    async fn upload_create(&self, repo: &str) -> io::Result<String>;
    /// Bytes received so far; `None` when the session does not exist for this repository.
    async fn upload_size(&self, repo: &str, id: &str) -> io::Result<Option<u64>>;
    /// An appending writer.
    async fn upload_writer(&self, repo: &str, id: &str) -> io::Result<UploadWriter>;
    /// Cut the session back to `len` bytes (after a failed append).
    async fn upload_truncate(&self, repo: &str, id: &str, len: u64) -> io::Result<()>;
    /// Digest of the session's bytes, recomputed by streaming them.
    async fn upload_digest(&self, repo: &str, id: &str, algo: Algorithm) -> io::Result<Digest>;
    /// Move the session's bytes into the blob store as `d` and link it into the repository.
    async fn upload_commit(&self, repo: &str, id: &str, d: &Digest) -> io::Result<()>;
    /// Remove a session; `false` when unknown.
    async fn upload_delete(&self, repo: &str, id: &str) -> io::Result<bool>;

    /// Store a manifest (blob + repository link with its media type).
    async fn manifest_put(
        &self,
        repo: &str,
        d: &Digest,
        media_type: &str,
        bytes: Bytes,
    ) -> io::Result<()>;
    /// A manifest linked into the repository: `(media type, bytes)`.
    async fn manifest_get(&self, repo: &str, d: &Digest) -> io::Result<Option<(String, Bytes)>>;
    /// Unlink a manifest and every tag pointing at it; `false` when unknown.
    async fn manifest_delete(&self, repo: &str, d: &Digest) -> io::Result<bool>;
    /// Point a tag at a manifest.
    async fn tag_put(&self, repo: &str, tag: &str, d: &Digest) -> io::Result<()>;
    /// The manifest a tag points at.
    async fn tag_get(&self, repo: &str, tag: &str) -> io::Result<Option<Digest>>;
    /// Remove a tag; `false` when unknown.
    async fn tag_delete(&self, repo: &str, tag: &str) -> io::Result<bool>;
    /// Tags in lexical order; `None` when the repository is unknown.
    async fn tags(&self, repo: &str) -> io::Result<Option<Vec<String>>>;
    /// Every repository, in lexical order.
    async fn repositories(&self) -> io::Result<Vec<String>>;

    /// Record that manifest `referrer` has `subject` as its subject.
    async fn referrer_add(&self, repo: &str, subject: &Digest, referrer: &Digest)
    -> io::Result<()>;
    /// Forget a referrer.
    async fn referrer_remove(
        &self,
        repo: &str,
        subject: &Digest,
        referrer: &Digest,
    ) -> io::Result<()>;
    /// Manifests referring to `subject`, in digest order.
    async fn referrers(&self, repo: &str, subject: &Digest) -> io::Result<Vec<Digest>>;

    /// A small state document.
    async fn state_get(&self, key: &str) -> io::Result<Option<Bytes>>;
    /// Store a small state document atomically.
    async fn state_put(&self, key: &str, bytes: Bytes) -> io::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    async fn exercise(s: &dyn Storage) {
        let repo = "kb/payments";
        let id = s.upload_create(repo).await.unwrap();
        assert_eq!(s.upload_size(repo, &id).await.unwrap(), Some(0));
        assert_eq!(s.upload_size("other", &id).await.unwrap(), None);
        let mut w = s.upload_writer(repo, &id).await.unwrap();
        w.write_all(b"hello ").await.unwrap();
        w.write_all(b"world").await.unwrap();
        w.shutdown().await.unwrap();
        drop(w);
        assert_eq!(s.upload_size(repo, &id).await.unwrap(), Some(11));
        let d = Digest::sha256(b"hello world");
        assert_eq!(
            s.upload_digest(repo, &id, Algorithm::Sha256).await.unwrap(),
            d
        );
        s.upload_commit(repo, &id, &d).await.unwrap();
        assert_eq!(s.upload_size(repo, &id).await.unwrap(), None);
        assert!(s.blob_linked(repo, &d).await.unwrap());
        assert_eq!(s.blob_size(&d).await.unwrap(), Some(11));
        let mut st = s.blob_stream(&d, Some((6, 10))).await.unwrap().unwrap();
        let mut got = vec![];
        use futures_util::StreamExt;
        while let Some(c) = st.next().await {
            got.extend_from_slice(&c.unwrap());
        }
        assert_eq!(got, b"world");
        let m = Bytes::from_static(b"{\"schemaVersion\":2}");
        let md = Digest::sha256(&m);
        s.manifest_put(
            repo,
            &md,
            "application/vnd.oci.image.manifest.v1+json",
            m.clone(),
        )
        .await
        .unwrap();
        s.tag_put(repo, "v1", &md).await.unwrap();
        s.tag_put(repo, "a", &md).await.unwrap();
        assert_eq!(
            s.tags(repo).await.unwrap().unwrap(),
            vec!["a".to_string(), "v1".to_string()]
        );
        assert_eq!(s.repositories().await.unwrap(), vec![repo.to_string()]);
        s.referrer_add(repo, &d, &md).await.unwrap();
        assert_eq!(s.referrers(repo, &d).await.unwrap(), vec![md.clone()]);
        assert!(s.manifest_delete(repo, &md).await.unwrap());
        assert_eq!(s.tags(repo).await.unwrap().unwrap(), Vec::<String>::new());
        assert!(s.manifest_get(repo, &md).await.unwrap().is_none());
        assert!(s.unlink_blob(repo, &d).await.unwrap());
        assert!(!s.blob_linked(repo, &d).await.unwrap());
        s.state_put("k", Bytes::from_static(b"v")).await.unwrap();
        assert_eq!(
            s.state_get("k").await.unwrap(),
            Some(Bytes::from_static(b"v"))
        );
    }

    #[tokio::test]
    async fn memory_backend() {
        exercise(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn fs_backend() {
        let t = tempfile::tempdir().unwrap();
        exercise(&FsStorage::open(t.path()).await.unwrap()).await;
    }
}
