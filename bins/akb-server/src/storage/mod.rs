// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Registry storage: content-addressed blobs, per-repository links (layers, manifests, tags,
//! referrers), upload sessions, and small state documents for the AI-XF index.
//!
//! Three backends: [`FsStorage`] (blobs under `blobs/<algo>/<hh>/<hex>`, atomic temp+rename
//! writes, uploads streamed to disk), [`S3Storage`] (the same layout as objects in an
//! S3-compatible bucket such as Cloudflare R2; uploads streamed into multipart parts) and
//! [`MemoryStorage`] (tests).
//!
//! Every link (layer, manifest, tag, referrer) is its own object or file, so concurrent writers
//! never read-modify-write a shared index: a tag write is one atomic put and the last writer
//! wins, which is the OCI semantics of pushing a tag.

mod fs;
mod memory;
pub(crate) mod s3;

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::time::SystemTime;

use akb_oci::digest::{Algorithm, Digest};
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::Stream;

use crate::config::{StorageArgs, StorageSpec};

pub use fs::FsStorage;
pub use memory::MemoryStorage;
pub use s3::{S3Options, S3Storage};

/// A stream of blob bytes.
pub type ByteStream = Pin<Box<dyn Stream<Item = io::Result<Bytes>> + Send>>;

/// A stored blob, as listed for garbage collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobInfo {
    /// Digest.
    pub digest: Digest,
    /// Size in bytes.
    pub size: u64,
    /// When the blob was written.
    pub modified: SystemTime,
}

/// A blob linked into a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobLink {
    /// Digest.
    pub digest: Digest,
    /// When the link was (last) written: by an upload, a mount or a re-link.
    pub modified: SystemTime,
}

/// The state of one upload session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadStatus {
    /// Bytes received so far.
    pub size: u64,
    /// When the session was created or last appended to.
    pub updated: SystemTime,
}

/// An upload session, as listed for expiry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadSession {
    /// Repository.
    pub repo: String,
    /// Session id.
    pub id: String,
    /// When the session was created or last appended to.
    pub updated: SystemTime,
}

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
    /// Delete a blob from the blob store (garbage collection); `false` when it was missing.
    async fn blob_delete(&self, d: &Digest) -> io::Result<bool>;
    /// Every stored blob.
    async fn blobs(&self) -> io::Result<Vec<BlobInfo>>;

    /// Link a blob into a repository.
    async fn link_blob(&self, repo: &str, d: &Digest) -> io::Result<()>;
    /// Unlink a blob from a repository; `false` when it was not linked.
    async fn unlink_blob(&self, repo: &str, d: &Digest) -> io::Result<bool>;
    /// `true` when the blob is linked into the repository.
    async fn blob_linked(&self, repo: &str, d: &Digest) -> io::Result<bool>;
    /// Every blob link of a repository.
    async fn blob_links(&self, repo: &str) -> io::Result<Vec<BlobLink>>;

    /// Start an upload session for a repository; returns its id.
    async fn upload_create(&self, repo: &str) -> io::Result<String>;
    /// Size and last activity; `None` when the session does not exist for this repository.
    async fn upload_status(&self, repo: &str, id: &str) -> io::Result<Option<UploadStatus>>;
    /// Append a request body to the session, all or nothing: when `body` (or the backend)
    /// fails part-way, the bytes of this call are discarded and the session keeps its previous
    /// size. Returns the new size.
    async fn upload_append(&self, repo: &str, id: &str, body: ByteStream) -> io::Result<u64>;
    /// Digest of the session's bytes, recomputed by streaming them.
    async fn upload_digest(&self, repo: &str, id: &str, algo: Algorithm) -> io::Result<Digest>;
    /// Move the session's bytes into the blob store as `d` and link it into the repository.
    async fn upload_commit(&self, repo: &str, id: &str, d: &Digest) -> io::Result<()>;
    /// Remove a session; `false` when unknown.
    async fn upload_delete(&self, repo: &str, id: &str) -> io::Result<bool>;
    /// Every upload session.
    async fn upload_sessions(&self) -> io::Result<Vec<UploadSession>>;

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
    /// Digests of every manifest linked into the repository.
    async fn manifests(&self, repo: &str) -> io::Result<Vec<Digest>>;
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

/// An opened storage and where the federation index unpacks bundles: `<dir>/akb-index` for a
/// directory, else a temporary directory kept alive with the storage.
pub struct OpenedStorage {
    /// The backend.
    pub storage: Arc<dyn Storage>,
    /// Federation index directory.
    pub index_dir: std::path::PathBuf,
    /// Keeps a temporary index directory alive.
    pub index_tmp: Option<tempfile::TempDir>,
}

/// Open the storage selected by `--storage` / `--memory`.
pub async fn open(args: &StorageArgs) -> anyhow::Result<OpenedStorage> {
    let temp_index = || -> anyhow::Result<(std::path::PathBuf, Option<tempfile::TempDir>)> {
        let tmp = tempfile::Builder::new().prefix("akb-server-").tempdir()?;
        Ok((tmp.path().join("akb-index"), Some(tmp)))
    };
    let (storage, (index_dir, index_tmp)): (Arc<dyn Storage>, _) =
        match args.spec().map_err(anyhow::Error::msg)? {
            StorageSpec::Dir(dir) => {
                let fs = FsStorage::open(&dir).await?;
                (Arc::new(fs), (dir.join("akb-index"), None))
            }
            StorageSpec::Memory => (Arc::new(MemoryStorage::default()), temp_index()?),
            StorageSpec::S3(loc) => {
                let opts = S3Options::from_args(&loc, &args.s3)?;
                (Arc::new(S3Storage::open(opts).await?), temp_index()?)
            }
        };
    std::fs::create_dir_all(&index_dir)?;
    Ok(OpenedStorage {
        storage,
        index_dir,
        index_tmp,
    })
}

/// The storage test-suite, run against every backend (`S3` when `AKB_TEST_S3_ENDPOINT` is
/// set).
#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use futures_util::StreamExt;

    use super::*;

    pub(crate) fn body(chunks: Vec<io::Result<Bytes>>) -> ByteStream {
        Box::pin(futures_util::stream::iter(chunks))
    }

    async fn read_all(mut st: ByteStream) -> Vec<u8> {
        let mut got = vec![];
        while let Some(c) = st.next().await {
            got.extend_from_slice(&c.unwrap());
        }
        got
    }

    /// Exercise every operation.
    pub(crate) async fn exercise(s: &dyn Storage) {
        let repo = "kb/payments";
        let before = SystemTime::now() - Duration::from_secs(5);
        let id = s.upload_create(repo).await.unwrap();
        let st = s.upload_status(repo, &id).await.unwrap().unwrap();
        assert_eq!(st.size, 0);
        assert!(st.updated >= before);
        assert_eq!(s.upload_status("other", &id).await.unwrap(), None);
        assert_eq!(s.upload_status(repo, "nope").await.unwrap(), None);
        let n = s
            .upload_append(
                repo,
                &id,
                body(vec![Ok(Bytes::from_static(b"hello ")), Ok("wor".into())]),
            )
            .await
            .unwrap();
        assert_eq!(n, 9);
        // A failing body leaves the session as it was.
        let err = s
            .upload_append(
                repo,
                &id,
                body(vec![
                    Ok("XX".into()),
                    Err(io::Error::other("client went away")),
                ]),
            )
            .await;
        assert!(err.is_err());
        assert_eq!(s.upload_status(repo, &id).await.unwrap().unwrap().size, 9);
        assert_eq!(
            s.upload_append(repo, &id, body(vec![Ok("ld".into())]))
                .await
                .unwrap(),
            11
        );
        let sessions = s.upload_sessions().await.unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!((sessions[0].repo.as_str(), &sessions[0].id), (repo, &id));
        let d = Digest::sha256(b"hello world");
        assert_eq!(
            s.upload_digest(repo, &id, Algorithm::Sha256).await.unwrap(),
            d
        );
        s.upload_commit(repo, &id, &d).await.unwrap();
        assert_eq!(s.upload_status(repo, &id).await.unwrap(), None);
        assert!(s.upload_sessions().await.unwrap().is_empty());
        assert!(s.blob_linked(repo, &d).await.unwrap());
        assert_eq!(s.blob_size(&d).await.unwrap(), Some(11));
        let got = read_all(s.blob_stream(&d, Some((6, 10))).await.unwrap().unwrap()).await;
        assert_eq!(got, b"world");
        let got = read_all(s.blob_stream(&d, None).await.unwrap().unwrap()).await;
        assert_eq!(got, b"hello world");
        let links = s.blob_links(repo).await.unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].digest, d);
        // Cancelled sessions disappear.
        let gone = s.upload_create(repo).await.unwrap();
        assert!(s.upload_delete(repo, &gone).await.unwrap());
        assert!(!s.upload_delete(repo, &gone).await.unwrap());
        // An empty upload commits an empty blob.
        let empty = s.upload_create(repo).await.unwrap();
        let ed = Digest::sha256(b"");
        assert_eq!(
            s.upload_digest(repo, &empty, Algorithm::Sha256)
                .await
                .unwrap(),
            ed
        );
        s.upload_commit(repo, &empty, &ed).await.unwrap();
        assert_eq!(s.blob_size(&ed).await.unwrap(), Some(0));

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
        assert_eq!(s.manifests(repo).await.unwrap(), vec![md.clone()]);
        assert_eq!(
            s.manifest_get(repo, &md).await.unwrap(),
            Some((
                "application/vnd.oci.image.manifest.v1+json".to_string(),
                m.clone()
            ))
        );
        s.tag_put(repo, "v1", &md).await.unwrap();
        s.tag_put(repo, "a", &md).await.unwrap();
        assert_eq!(s.tag_get(repo, "a").await.unwrap(), Some(md.clone()));
        assert_eq!(
            s.tags(repo).await.unwrap().unwrap(),
            vec!["a".to_string(), "v1".to_string()]
        );
        assert_eq!(s.tags("kb").await.unwrap(), None);
        assert_eq!(s.tags("kb/payments/x").await.unwrap(), None);
        s.link_blob("kb/payments/nested", &d).await.unwrap();
        assert_eq!(
            s.repositories().await.unwrap(),
            vec![repo.to_string(), "kb/payments/nested".to_string()]
        );
        s.referrer_add(repo, &d, &md).await.unwrap();
        assert_eq!(s.referrers(repo, &d).await.unwrap(), vec![md.clone()]);
        s.referrer_remove(repo, &d, &md).await.unwrap();
        assert!(s.referrers(repo, &d).await.unwrap().is_empty());
        assert!(s.tag_delete(repo, "a").await.unwrap());
        assert!(!s.tag_delete(repo, "a").await.unwrap());
        assert!(s.manifest_delete(repo, &md).await.unwrap());
        assert!(!s.manifest_delete(repo, &md).await.unwrap());
        assert_eq!(s.tags(repo).await.unwrap().unwrap(), Vec::<String>::new());
        assert!(s.manifest_get(repo, &md).await.unwrap().is_none());
        assert!(s.unlink_blob(repo, &d).await.unwrap());
        assert!(!s.blob_linked(repo, &d).await.unwrap());

        let mut blobs = s.blobs().await.unwrap();
        blobs.sort_by_key(|b| b.digest.to_string());
        let mut want = vec![
            (d.clone(), 11),
            (md.clone(), m.len() as u64),
            (ed.clone(), 0),
        ];
        want.sort_by_key(|w| w.0.to_string());
        assert_eq!(
            blobs
                .iter()
                .map(|b| (b.digest.clone(), b.size))
                .collect::<Vec<_>>(),
            want
        );
        assert!(blobs.iter().all(|b| b.modified >= before));
        assert!(s.blob_delete(&ed).await.unwrap());
        assert!(!s.blob_delete(&ed).await.unwrap());
        assert_eq!(s.blob_size(&ed).await.unwrap(), None);
        assert!(s.blob_stream(&ed, None).await.unwrap().is_none());

        s.state_put("k", Bytes::from_static(b"v")).await.unwrap();
        assert_eq!(
            s.state_get("k").await.unwrap(),
            Some(Bytes::from_static(b"v"))
        );
        assert_eq!(s.state_get("nope").await.unwrap(), None);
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

    #[tokio::test]
    async fn s3_backend() {
        let Some(s) = s3::tests::test_storage("storage-suite").await else {
            return;
        };
        exercise(&s).await;
    }
}
