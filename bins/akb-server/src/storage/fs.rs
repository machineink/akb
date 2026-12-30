//! Filesystem storage.
//!
//! ```text
//! <root>/blobs/<algo>/<hh>/<hex>                       content-addressed blobs
//! <root>/repositories/<name>/_layers/<algo>/<hex>      blob links (empty files)
//! <root>/repositories/<name>/_manifests/<algo>/<hex>   manifest links (hold the media type)
//! <root>/repositories/<name>/_tags/<tag>               tag links (hold the digest)
//! <root>/repositories/<name>/_referrers/<algo>/<subject hex>/<algo>-<hex>
//! <root>/uploads/<id>/{repo,data}                      upload sessions
//! <root>/state/<key>                                   small state documents
//! ```
//!
//! Every write is a temp file plus rename; upload bytes are appended to `data` as they arrive.

use std::io;
use std::path::{Path, PathBuf};

use akb_oci::digest::{Algorithm, Digest};
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::StreamExt;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::{ByteStream, Storage, UploadWriter};

/// Filesystem storage rooted at a directory.
#[derive(Debug, Clone)]
pub struct FsStorage {
    root: PathBuf,
}

async fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.{}.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        uuid::Uuid::new_v4().simple()
    ));
    tokio::fs::write(&tmp, bytes).await?;
    tokio::fs::rename(&tmp, path).await.inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

async fn exists(p: &Path) -> bool {
    tokio::fs::try_exists(p).await.unwrap_or(false)
}

async fn remove(p: &Path) -> io::Result<bool> {
    match tokio::fs::remove_file(p).await {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

async fn read_opt(p: &Path) -> io::Result<Option<Vec<u8>>> {
    match tokio::fs::read(p).await {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

async fn list_dir(p: &Path) -> io::Result<Vec<String>> {
    let mut out = vec![];
    let mut rd = match tokio::fs::read_dir(p).await {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    };
    while let Some(e) = rd.next_entry().await? {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with('.') {
            out.push(name);
        }
    }
    out.sort();
    Ok(out)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

impl FsStorage {
    /// Open (creating) storage at `root`.
    pub async fn open(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref().to_path_buf();
        for d in ["blobs", "repositories", "uploads", "state"] {
            tokio::fs::create_dir_all(root.join(d)).await?;
        }
        Ok(FsStorage { root })
    }

    /// The root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn blob_path(&self, d: &Digest) -> PathBuf {
        self.root
            .join("blobs")
            .join(d.algorithm().as_str())
            .join(&d.hex()[..2])
            .join(d.hex())
    }

    fn repo(&self, repo: &str) -> PathBuf {
        let mut p = self.root.join("repositories");
        for seg in repo.split('/') {
            p.push(seg);
        }
        p
    }

    fn layer_link(&self, repo: &str, d: &Digest) -> PathBuf {
        self.repo(repo)
            .join("_layers")
            .join(d.algorithm().as_str())
            .join(d.hex())
    }

    fn manifest_link(&self, repo: &str, d: &Digest) -> PathBuf {
        self.repo(repo)
            .join("_manifests")
            .join(d.algorithm().as_str())
            .join(d.hex())
    }

    fn tag_link(&self, repo: &str, tag: &str) -> PathBuf {
        self.repo(repo).join("_tags").join(tag)
    }

    fn referrer_dir(&self, repo: &str, subject: &Digest) -> PathBuf {
        self.repo(repo)
            .join("_referrers")
            .join(subject.algorithm().as_str())
            .join(subject.hex())
    }

    fn upload_dir(&self, id: &str) -> io::Result<PathBuf> {
        if !valid_id(id) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "upload unknown"));
        }
        Ok(self.root.join("uploads").join(id))
    }

    async fn upload_data(&self, repo: &str, id: &str) -> io::Result<Option<PathBuf>> {
        let Ok(dir) = self.upload_dir(id) else {
            return Ok(None);
        };
        match read_opt(&dir.join("repo")).await? {
            Some(r) if r == repo.as_bytes() => Ok(Some(dir.join("data"))),
            _ => Ok(None),
        }
    }

    async fn require_upload(&self, repo: &str, id: &str) -> io::Result<PathBuf> {
        self.upload_data(repo, id)
            .await?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "upload unknown"))
    }
}

#[async_trait]
impl Storage for FsStorage {
    async fn blob_size(&self, d: &Digest) -> io::Result<Option<u64>> {
        match tokio::fs::metadata(self.blob_path(d)).await {
            Ok(m) => Ok(Some(m.len())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn blob_stream(
        &self,
        d: &Digest,
        range: Option<(u64, u64)>,
    ) -> io::Result<Option<ByteStream>> {
        let mut f = match tokio::fs::File::open(self.blob_path(d)).await {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        match range {
            Some((start, end)) => {
                f.seek(io::SeekFrom::Start(start)).await?;
                let r = f.take(end + 1 - start);
                Ok(Some(Box::pin(tokio_util::io::ReaderStream::new(r))))
            }
            None => Ok(Some(Box::pin(tokio_util::io::ReaderStream::new(f)))),
        }
    }

    async fn blob_bytes(&self, d: &Digest) -> io::Result<Option<Bytes>> {
        Ok(read_opt(&self.blob_path(d)).await?.map(Bytes::from))
    }

    async fn blob_put(&self, d: &Digest, bytes: Bytes) -> io::Result<()> {
        let p = self.blob_path(d);
        if exists(&p).await {
            return Ok(());
        }
        write_atomic(&p, &bytes).await
    }

    async fn link_blob(&self, repo: &str, d: &Digest) -> io::Result<()> {
        write_atomic(&self.layer_link(repo, d), b"").await
    }

    async fn unlink_blob(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        remove(&self.layer_link(repo, d)).await
    }

    async fn blob_linked(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        Ok(exists(&self.layer_link(repo, d)).await && exists(&self.blob_path(d)).await)
    }

    async fn upload_create(&self, repo: &str) -> io::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let dir = self.upload_dir(&id)?;
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(dir.join("data"), b"").await?;
        write_atomic(&dir.join("repo"), repo.as_bytes()).await?;
        Ok(id)
    }

    async fn upload_size(&self, repo: &str, id: &str) -> io::Result<Option<u64>> {
        match self.upload_data(repo, id).await? {
            Some(p) => Ok(Some(tokio::fs::metadata(p).await?.len())),
            None => Ok(None),
        }
    }

    async fn upload_writer(&self, repo: &str, id: &str) -> io::Result<UploadWriter> {
        let p = self.require_upload(repo, id).await?;
        let f = tokio::fs::OpenOptions::new().append(true).open(p).await?;
        Ok(Box::new(f))
    }

    async fn upload_truncate(&self, repo: &str, id: &str, len: u64) -> io::Result<()> {
        let p = self.require_upload(repo, id).await?;
        let f = tokio::fs::OpenOptions::new().write(true).open(p).await?;
        f.set_len(len).await
    }

    async fn upload_digest(&self, repo: &str, id: &str, algo: Algorithm) -> io::Result<Digest> {
        let p = self.require_upload(repo, id).await?;
        let f = tokio::fs::File::open(p).await?;
        let mut h = algo.hasher();
        let mut s = tokio_util::io::ReaderStream::new(f);
        while let Some(chunk) = s.next().await {
            h.update(&chunk?);
        }
        Ok(h.finish())
    }

    async fn upload_commit(&self, repo: &str, id: &str, d: &Digest) -> io::Result<()> {
        let data = self.require_upload(repo, id).await?;
        let dest = self.blob_path(d);
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        if !exists(&dest).await {
            tokio::fs::rename(&data, &dest).await?;
        }
        if let Ok(dir) = self.upload_dir(id) {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
        self.link_blob(repo, d).await
    }

    async fn upload_delete(&self, repo: &str, id: &str) -> io::Result<bool> {
        if self.upload_data(repo, id).await?.is_none() {
            return Ok(false);
        }
        tokio::fs::remove_dir_all(self.upload_dir(id)?).await?;
        Ok(true)
    }

    async fn manifest_put(
        &self,
        repo: &str,
        d: &Digest,
        media_type: &str,
        bytes: Bytes,
    ) -> io::Result<()> {
        self.blob_put(d, bytes).await?;
        write_atomic(&self.manifest_link(repo, d), media_type.as_bytes()).await
    }

    async fn manifest_get(&self, repo: &str, d: &Digest) -> io::Result<Option<(String, Bytes)>> {
        let Some(mt) = read_opt(&self.manifest_link(repo, d)).await? else {
            return Ok(None);
        };
        Ok(self
            .blob_bytes(d)
            .await?
            .map(|b| (String::from_utf8_lossy(&mt).to_string(), b)))
    }

    async fn manifest_delete(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        if !remove(&self.manifest_link(repo, d)).await? {
            return Ok(false);
        }
        let want = d.to_string();
        let tags_dir = self.repo(repo).join("_tags");
        for t in list_dir(&tags_dir).await? {
            let p = tags_dir.join(&t);
            if read_opt(&p).await?.is_some_and(|b| b == want.as_bytes()) {
                remove(&p).await?;
            }
        }
        Ok(true)
    }

    async fn tag_put(&self, repo: &str, tag: &str, d: &Digest) -> io::Result<()> {
        write_atomic(&self.tag_link(repo, tag), d.to_string().as_bytes()).await
    }

    async fn tag_get(&self, repo: &str, tag: &str) -> io::Result<Option<Digest>> {
        Ok(read_opt(&self.tag_link(repo, tag))
            .await?
            .and_then(|b| Digest::parse(&String::from_utf8_lossy(&b)).ok()))
    }

    async fn tag_delete(&self, repo: &str, tag: &str) -> io::Result<bool> {
        remove(&self.tag_link(repo, tag)).await
    }

    async fn tags(&self, repo: &str) -> io::Result<Option<Vec<String>>> {
        let dir = self.repo(repo);
        if !exists(&dir).await {
            return Ok(None);
        }
        let known = ["_tags", "_manifests", "_layers"];
        let mut any = false;
        for k in known {
            any |= exists(&dir.join(k)).await;
        }
        if !any {
            return Ok(None);
        }
        Ok(Some(list_dir(&dir.join("_tags")).await?))
    }

    async fn repositories(&self) -> io::Result<Vec<String>> {
        let mut out = vec![];
        let mut stack = vec![(self.root.join("repositories"), String::new())];
        while let Some((dir, name)) = stack.pop() {
            let entries = list_dir(&dir).await?;
            if entries.iter().any(|e| e.starts_with('_')) && !name.is_empty() {
                out.push(name.clone());
            }
            for e in entries.into_iter().filter(|e| !e.starts_with('_')) {
                let child = if name.is_empty() {
                    e.clone()
                } else {
                    format!("{name}/{e}")
                };
                stack.push((dir.join(&e), child));
            }
        }
        out.sort();
        Ok(out)
    }

    async fn referrer_add(
        &self,
        repo: &str,
        subject: &Digest,
        referrer: &Digest,
    ) -> io::Result<()> {
        let p = self.referrer_dir(repo, subject).join(format!(
            "{}-{}",
            referrer.algorithm().as_str(),
            referrer.hex()
        ));
        write_atomic(&p, b"").await
    }

    async fn referrer_remove(
        &self,
        repo: &str,
        subject: &Digest,
        referrer: &Digest,
    ) -> io::Result<()> {
        let p = self.referrer_dir(repo, subject).join(format!(
            "{}-{}",
            referrer.algorithm().as_str(),
            referrer.hex()
        ));
        remove(&p).await.map(|_| ())
    }

    async fn referrers(&self, repo: &str, subject: &Digest) -> io::Result<Vec<Digest>> {
        Ok(list_dir(&self.referrer_dir(repo, subject))
            .await?
            .into_iter()
            .filter_map(|n| {
                let (algo, hex) = n.split_once('-')?;
                Digest::parse(&format!("{algo}:{hex}")).ok()
            })
            .collect())
    }

    async fn state_get(&self, key: &str) -> io::Result<Option<Bytes>> {
        Ok(read_opt(&self.root.join("state").join(key))
            .await?
            .map(Bytes::from))
    }

    async fn state_put(&self, key: &str, bytes: Bytes) -> io::Result<()> {
        write_atomic(&self.root.join("state").join(key), &bytes).await
    }
}
