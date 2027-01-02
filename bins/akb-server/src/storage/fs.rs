// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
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
//! Every write is a temp file plus rename; upload bytes are appended to `data` as they arrive
//! (and cut back when a request fails part-way).

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use akb_oci::digest::{Algorithm, Digest};
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::StreamExt;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use super::{BlobInfo, BlobLink, ByteStream, Storage, UploadSession, UploadStatus};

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
    if let Err(e) = tokio::fs::write(&tmp, bytes).await {
        // An unlink may have pruned the (empty) directory in between; create it again.
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e);
        }
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&tmp, bytes).await?;
    }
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

async fn modified(p: &Path) -> io::Result<Option<(u64, SystemTime)>> {
    match tokio::fs::metadata(p).await {
        Ok(m) => Ok(Some((m.len(), m.modified()?))),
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

/// `<dir>/<algo>/<hex>` entries as digests.
async fn list_digests(dir: &Path) -> io::Result<Vec<(Digest, PathBuf)>> {
    let mut out = vec![];
    for algo in list_dir(dir).await? {
        for hex in list_dir(&dir.join(&algo)).await? {
            if let Ok(d) = Digest::parse(&format!("{algo}:{hex}")) {
                out.push((d, dir.join(&algo).join(&hex)));
            }
        }
    }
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
        Ok(modified(&self.blob_path(d)).await?.map(|(len, _)| len))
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

    async fn blob_delete(&self, d: &Digest) -> io::Result<bool> {
        remove(&self.blob_path(d)).await
    }

    async fn blobs(&self) -> io::Result<Vec<BlobInfo>> {
        let root = self.root.join("blobs");
        let mut out = vec![];
        for algo in list_dir(&root).await? {
            for hh in list_dir(&root.join(&algo)).await? {
                for hex in list_dir(&root.join(&algo).join(&hh)).await? {
                    let Ok(digest) = Digest::parse(&format!("{algo}:{hex}")) else {
                        continue;
                    };
                    let p = root.join(&algo).join(&hh).join(&hex);
                    if let Some((size, modified)) = modified(&p).await? {
                        out.push(BlobInfo {
                            digest,
                            size,
                            modified,
                        });
                    }
                }
            }
        }
        Ok(out)
    }

    async fn link_blob(&self, repo: &str, d: &Digest) -> io::Result<()> {
        write_atomic(&self.layer_link(repo, d), b"").await
    }

    async fn unlink_blob(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        let link = self.layer_link(repo, d);
        let removed = remove(&link).await?;
        // Prune directories left empty (`_layers/<algo>`, `_layers`, the repository and its
        // parents), so a repository with nothing left in it leaves `_catalog`.
        let top = self.root.join("repositories");
        let mut dir = link.parent().map(Path::to_path_buf);
        while let Some(d) = dir.filter(|d| d.starts_with(&top) && *d != top) {
            if tokio::fs::remove_dir(&d).await.is_err() {
                break;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
        Ok(removed)
    }

    async fn blob_linked(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        Ok(exists(&self.layer_link(repo, d)).await && exists(&self.blob_path(d)).await)
    }

    async fn blob_links(&self, repo: &str) -> io::Result<Vec<BlobLink>> {
        let mut out = vec![];
        for (digest, p) in list_digests(&self.repo(repo).join("_layers")).await? {
            if let Some((_, modified)) = modified(&p).await? {
                out.push(BlobLink { digest, modified });
            }
        }
        Ok(out)
    }

    async fn upload_create(&self, repo: &str) -> io::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let dir = self.upload_dir(&id)?;
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(dir.join("data"), b"").await?;
        write_atomic(&dir.join("repo"), repo.as_bytes()).await?;
        Ok(id)
    }

    async fn upload_status(&self, repo: &str, id: &str) -> io::Result<Option<UploadStatus>> {
        let Some(p) = self.upload_data(repo, id).await? else {
            return Ok(None);
        };
        Ok(modified(&p)
            .await?
            .map(|(size, updated)| UploadStatus { size, updated }))
    }

    async fn upload_append(&self, repo: &str, id: &str, mut body: ByteStream) -> io::Result<u64> {
        let p = self.require_upload(repo, id).await?;
        let mut f = tokio::fs::OpenOptions::new().append(true).open(&p).await?;
        let start = f.metadata().await?.len();
        let mut written = 0u64;
        let res: io::Result<()> = async {
            while let Some(chunk) = body.next().await {
                let chunk = chunk?;
                f.write_all(&chunk).await?;
                written += chunk.len() as u64;
            }
            f.flush().await
        }
        .await;
        if let Err(e) = res {
            drop(f);
            let f = tokio::fs::OpenOptions::new().write(true).open(&p).await?;
            f.set_len(start).await?;
            return Err(e);
        }
        // Touch the session even when the body was empty: it is still in use.
        f.into_std().await.set_modified(SystemTime::now())?;
        Ok(start + written)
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

    async fn upload_sessions(&self) -> io::Result<Vec<UploadSession>> {
        let mut out = vec![];
        for id in list_dir(&self.root.join("uploads")).await? {
            let Ok(dir) = self.upload_dir(&id) else {
                continue;
            };
            let Some(repo) = read_opt(&dir.join("repo")).await? else {
                continue;
            };
            let Some((_, updated)) = modified(&dir.join("data")).await? else {
                continue;
            };
            out.push(UploadSession {
                repo: String::from_utf8_lossy(&repo).to_string(),
                id,
                updated,
            });
        }
        Ok(out)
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

    async fn manifests(&self, repo: &str) -> io::Result<Vec<Digest>> {
        Ok(list_digests(&self.repo(repo).join("_manifests"))
            .await?
            .into_iter()
            .map(|(d, _)| d)
            .collect())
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
