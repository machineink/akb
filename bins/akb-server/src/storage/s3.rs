// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! S3-compatible object storage (AWS S3, Cloudflare R2, emulators), via `object_store`.
//!
//! The layout is the filesystem layout as object keys under an optional prefix:
//!
//! ```text
//! <prefix>/blobs/<algo>/<hh>/<hex>
//! <prefix>/repositories/<name>/_layers/<algo>/<hex>             (empty)
//! <prefix>/repositories/<name>/_manifests/<algo>/<hex>          (the media type)
//! <prefix>/repositories/<name>/_tags/<tag>                      (the digest)
//! <prefix>/repositories/<name>/_referrers/<algo>/<subject hex>/<algo>-<hex>
//! <prefix>/uploads/<id>/info.json                               (session state)
//! <prefix>/uploads/<id>/tail-<n>                                (bytes after the last full part)
//! <prefix>/uploads/<id>/data                                    (multipart target)
//! <prefix>/state/<key>
//! ```
//!
//! Only R2's S3 subset is used: PutObject, GetObject (with Range), HeadObject, DeleteObject(s),
//! ListObjectsV2, CopyObject and multipart uploads. Upload sessions stream into one multipart
//! upload whose parts all have exactly `part_size` bytes (R2 requires equal parts but the
//! last): bytes past the last full part wait in a `tail-<n>` object until enough arrive. A
//! request that fails part-way leaves `info.json` as it was (parts it uploaded are not
//! referenced and get overwritten or aborted). Finalizing completes the multipart upload (the
//! tail is the last part), verifies the digest and copies the object to its content address
//! (CopyObject: blobs up to 5 GiB).
//!
//! Concurrency: every link is one object, so concurrent writers never read-modify-write an
//! index (a tag put is atomic and the last writer wins). Upload sessions and the federation
//! state document assume one writer at a time: the registry serializes requests per upload
//! session in process, and one server instance should own a storage prefix for writes.

use std::io;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use akb_oci::digest::{Algorithm, Digest};
use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use futures_util::{StreamExt, TryStreamExt};
use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::multipart::{MultipartStore, PartId};
use object_store::path::Path;
use object_store::{GetOptions, GetRange, ObjectMeta, ObjectStore, ObjectStoreExt, PutPayload};
use serde::{Deserialize, Serialize};

use super::{BlobInfo, BlobLink, ByteStream, Storage, UploadSession, UploadStatus};
use crate::config::{S3Args, S3Location};

/// Connection options of an [`S3Storage`].
#[derive(Clone)]
pub struct S3Options {
    /// Bucket.
    pub bucket: String,
    /// Key prefix (no leading or trailing `/`).
    pub prefix: String,
    /// Endpoint URL; `None` for AWS.
    pub endpoint: Option<String>,
    /// Region.
    pub region: String,
    /// Access key id.
    pub access_key_id: Option<String>,
    /// Secret access key.
    pub secret_access_key: Option<String>,
    /// Allow `http://` endpoints.
    pub allow_http: bool,
    /// Path-style requests.
    pub path_style: bool,
    /// Multipart part size.
    pub part_size: u64,
}

impl std::fmt::Debug for S3Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Options")
            .field("bucket", &self.bucket)
            .field("prefix", &self.prefix)
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("access_key_id", &self.access_key_id.as_ref().map(|_| "…"))
            .field("allow_http", &self.allow_http)
            .field("path_style", &self.path_style)
            .field("part_size", &self.part_size)
            .finish()
    }
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

impl S3Options {
    /// Options from `--storage s3://…|r2://…` and the `--s3-*` flags. `r2://` without an
    /// endpoint uses `https://<account>.r2.cloudflarestorage.com`; credentials fall back to
    /// `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY`.
    pub fn from_args(loc: &S3Location, a: &S3Args) -> anyhow::Result<Self> {
        // Empty values (unset secrets passed through an environment) count as absent.
        let given = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
        let endpoint = match (given(&a.s3_endpoint), loc.r2, given(&a.r2_account_id)) {
            (Some(e), _, _) => Some(e.trim_end_matches('/').to_string()),
            (None, true, Some(account)) => {
                Some(format!("https://{account}.r2.cloudflarestorage.com"))
            }
            (None, true, None) => anyhow::bail!(
                "r2:// storage needs the account id (AKB_SERVER_R2_ACCOUNT_ID or --r2-account-id) or --s3-endpoint"
            ),
            (None, false, _) => None,
        };
        let region = if a.s3_region == "auto" && endpoint.is_none() {
            // AWS itself has no `auto` region.
            env("AWS_REGION")
                .or_else(|| env("AWS_DEFAULT_REGION"))
                .unwrap_or_else(|| "us-east-1".into())
        } else {
            a.s3_region.clone()
        };
        Ok(S3Options {
            bucket: loc.bucket.clone(),
            prefix: loc.prefix.clone(),
            path_style: a.s3_path_style.unwrap_or(endpoint.is_some()),
            endpoint,
            region,
            access_key_id: given(&a.s3_access_key_id).or_else(|| env("AWS_ACCESS_KEY_ID")),
            secret_access_key: given(&a.s3_secret_access_key)
                .or_else(|| env("AWS_SECRET_ACCESS_KEY")),
            allow_http: a.s3_allow_http,
            part_size: a.s3_part_size,
        })
    }
}

/// Storage in an S3-compatible bucket.
#[derive(Debug, Clone)]
pub struct S3Storage {
    store: Arc<AmazonS3>,
    prefix: String,
    part_size: u64,
}

/// Persisted state of an upload session.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct UploadInfo {
    repo: String,
    /// Bytes received.
    size: u64,
    /// Last activity, milliseconds since the Unix epoch.
    updated_ms: u64,
    /// Part size of this session (fixed at creation).
    part_size: u64,
    /// The multipart upload of `data`, once a first full part arrived.
    multipart: Option<String>,
    /// ETags of the full parts, in order.
    parts: Vec<String>,
    /// Object (within the session) holding the bytes after the last full part.
    tail: Option<String>,
    /// Bumped on every append, to name a fresh tail object.
    seq: u64,
    /// Object (within the session) holding every byte, once finalizing started.
    sealed: Option<String>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn from_ms(ms: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(ms)
}

fn unknown_upload() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "upload unknown")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn is_not_found(e: &object_store::Error) -> bool {
    matches!(e, object_store::Error::NotFound { .. })
}

fn blob_rel(d: &Digest) -> String {
    format!(
        "blobs/{}/{}/{}",
        d.algorithm().as_str(),
        &d.hex()[..2],
        d.hex()
    )
}

fn repo_rel(repo: &str, kind: &str) -> String {
    format!("repositories/{repo}/{kind}")
}

fn digest_rel(d: &Digest) -> String {
    format!("{}/{}", d.algorithm().as_str(), d.hex())
}

impl S3Storage {
    /// Connect and check that the bucket can be listed.
    pub async fn open(opts: S3Options) -> anyhow::Result<Self> {
        let mut b = AmazonS3Builder::new()
            .with_bucket_name(&opts.bucket)
            .with_region(&opts.region)
            .with_allow_http(opts.allow_http)
            .with_virtual_hosted_style_request(!opts.path_style)
            // R2 does not implement object tagging.
            .with_disable_tagging(true);
        if let Some(e) = &opts.endpoint {
            b = b.with_endpoint(e);
        }
        if let Some(k) = &opts.access_key_id {
            b = b.with_access_key_id(k);
        }
        if let Some(s) = &opts.secret_access_key {
            b = b.with_secret_access_key(s);
        }
        let store = Arc::new(b.build()?);
        let s = S3Storage {
            store,
            prefix: opts.prefix.trim_matches('/').to_string(),
            part_size: opts.part_size.max(5 << 20),
        };
        s.store
            .list_with_delimiter(Some(&s.key("state")))
            .await
            .map_err(|e| anyhow::anyhow!("s3://{}/{}: {e}", opts.bucket, s.prefix))?;
        Ok(s)
    }

    /// Use another part size (tests; at least 5 MiB).
    pub fn with_part_size(mut self, part_size: u64) -> Self {
        self.part_size = part_size.max(5 << 20);
        self
    }

    fn key(&self, rel: &str) -> Path {
        if self.prefix.is_empty() {
            Path::from(rel)
        } else {
            Path::from(format!("{}/{rel}", self.prefix))
        }
    }

    /// The key relative to the prefix.
    fn rel<'a>(&self, p: &'a Path) -> &'a str {
        let s = p.as_ref();
        if self.prefix.is_empty() {
            s
        } else {
            s.strip_prefix(self.prefix.as_str())
                .and_then(|r| r.strip_prefix('/'))
                .unwrap_or(s)
        }
    }

    async fn get_opt(&self, rel: &str) -> io::Result<Option<Bytes>> {
        match self.store.get(&self.key(rel)).await {
            Ok(r) => Ok(Some(r.bytes().await?)),
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn head_opt(&self, rel: &str) -> io::Result<Option<ObjectMeta>> {
        match self.store.head(&self.key(rel)).await {
            Ok(m) => Ok(Some(m)),
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn put(&self, rel: &str, bytes: Bytes) -> io::Result<()> {
        self.store
            .put(&self.key(rel), PutPayload::from(bytes))
            .await?;
        Ok(())
    }

    async fn delete_existing(&self, rel: &str) -> io::Result<bool> {
        if self.head_opt(rel).await?.is_none() {
            return Ok(false);
        }
        match self.store.delete(&self.key(rel)).await {
            Ok(()) => Ok(true),
            Err(e) if is_not_found(&e) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Every object under `rel` (recursive): `(key relative to the prefix, metadata)`.
    async fn list(&self, rel: &str) -> io::Result<Vec<(String, ObjectMeta)>> {
        let metas: Vec<ObjectMeta> = self.store.list(Some(&self.key(rel))).try_collect().await?;
        Ok(metas
            .into_iter()
            .map(|m| (self.rel(&m.location).to_string(), m))
            .collect())
    }

    /// Delete every object under `rel`.
    async fn delete_tree(&self, rel: &str) -> io::Result<()> {
        let keys: Vec<object_store::Result<Path>> = self
            .list(rel)
            .await?
            .into_iter()
            .map(|(_, m)| Ok(m.location))
            .collect();
        let mut st = self
            .store
            .delete_stream(futures_util::stream::iter(keys).boxed());
        while let Some(r) = st.next().await {
            match r {
                Ok(_) => {}
                Err(e) if is_not_found(&e) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// `<dir>/<algo>/<hex>` keys under `rel` as digests, with their metadata.
    async fn list_digests(&self, rel: &str) -> io::Result<Vec<(Digest, ObjectMeta)>> {
        let base = format!("{rel}/");
        Ok(self
            .list(rel)
            .await?
            .into_iter()
            .filter_map(|(k, m)| {
                let (algo, hex) = k.strip_prefix(&base)?.split_once('/')?;
                Some((Digest::parse(&format!("{algo}:{hex}")).ok()?, m))
            })
            .collect())
    }

    fn upload_rel(id: &str, name: &str) -> String {
        format!("uploads/{id}/{name}")
    }

    async fn load_upload(&self, repo: &str, id: &str) -> io::Result<Option<UploadInfo>> {
        if !valid_id(id) {
            return Ok(None);
        }
        let Some(b) = self.get_opt(&Self::upload_rel(id, "info.json")).await? else {
            return Ok(None);
        };
        let info: UploadInfo = serde_json::from_slice(&b).map_err(io::Error::other)?;
        Ok((info.repo == repo).then_some(info))
    }

    async fn save_upload(&self, id: &str, info: &UploadInfo) -> io::Result<()> {
        let b = serde_json::to_vec(info).map_err(io::Error::other)?;
        self.put(&Self::upload_rel(id, "info.json"), b.into()).await
    }

    /// Assemble the session's bytes into one object (completing the multipart upload, the
    /// tail being its last part) and return that object's name within the session. Further
    /// appends are refused.
    async fn seal(&self, id: &str, info: &mut UploadInfo) -> io::Result<String> {
        if let Some(s) = &info.sealed {
            return Ok(s.clone());
        }
        let data = self.key(&Self::upload_rel(id, "data"));
        let sealed = match (&info.multipart, info.parts.is_empty()) {
            (Some(mp), false) => {
                let mut parts: Vec<PartId> = info
                    .parts
                    .iter()
                    .map(|e| PartId {
                        content_id: e.clone(),
                    })
                    .collect();
                if let Some(t) = &info.tail {
                    let bytes = self
                        .get_opt(&Self::upload_rel(id, t))
                        .await?
                        .ok_or_else(|| io::Error::other("upload tail object is missing"))?;
                    parts.push(
                        self.store
                            .put_part(&data, mp, parts.len(), bytes.into())
                            .await?,
                    );
                }
                self.store.complete_multipart(&data, mp, parts).await?;
                "data".to_string()
            }
            (mp, _) => {
                if let Some(mp) = mp {
                    let _ = self.store.abort_multipart(&data, mp).await;
                }
                match &info.tail {
                    Some(t) => t.clone(),
                    None => {
                        self.put(&Self::upload_rel(id, "data"), Bytes::new())
                            .await?;
                        "data".to_string()
                    }
                }
            }
        };
        info.multipart = None;
        info.sealed = Some(sealed.clone());
        self.save_upload(id, info).await?;
        Ok(sealed)
    }
}

#[async_trait]
impl Storage for S3Storage {
    async fn blob_size(&self, d: &Digest) -> io::Result<Option<u64>> {
        Ok(self.head_opt(&blob_rel(d)).await?.map(|m| m.size))
    }

    async fn blob_stream(
        &self,
        d: &Digest,
        range: Option<(u64, u64)>,
    ) -> io::Result<Option<ByteStream>> {
        let opts = GetOptions::new().with_range(range.map(|(s, e)| GetRange::Bounded(s..e + 1)));
        match self.store.get_opts(&self.key(&blob_rel(d)), opts).await {
            Ok(r) => Ok(Some(Box::pin(r.into_stream().map_err(io::Error::from)))),
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn blob_bytes(&self, d: &Digest) -> io::Result<Option<Bytes>> {
        self.get_opt(&blob_rel(d)).await
    }

    async fn blob_put(&self, d: &Digest, bytes: Bytes) -> io::Result<()> {
        if self.head_opt(&blob_rel(d)).await?.is_some() {
            return Ok(());
        }
        self.put(&blob_rel(d), bytes).await
    }

    async fn blob_delete(&self, d: &Digest) -> io::Result<bool> {
        self.delete_existing(&blob_rel(d)).await
    }

    async fn blobs(&self) -> io::Result<Vec<BlobInfo>> {
        Ok(self
            .list("blobs")
            .await?
            .into_iter()
            .filter_map(|(k, m)| {
                let mut it = k.strip_prefix("blobs/")?.split('/');
                let (algo, _hh, hex) = (it.next()?, it.next()?, it.next()?);
                Some(BlobInfo {
                    digest: Digest::parse(&format!("{algo}:{hex}")).ok()?,
                    size: m.size,
                    modified: m.last_modified.into(),
                })
            })
            .collect())
    }

    async fn link_blob(&self, repo: &str, d: &Digest) -> io::Result<()> {
        self.put(
            &format!("{}/{}", repo_rel(repo, "_layers"), digest_rel(d)),
            Bytes::new(),
        )
        .await
    }

    async fn unlink_blob(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        self.delete_existing(&format!("{}/{}", repo_rel(repo, "_layers"), digest_rel(d)))
            .await
    }

    async fn blob_linked(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        let link = format!("{}/{}", repo_rel(repo, "_layers"), digest_rel(d));
        Ok(self.head_opt(&link).await?.is_some() && self.head_opt(&blob_rel(d)).await?.is_some())
    }

    async fn blob_links(&self, repo: &str) -> io::Result<Vec<BlobLink>> {
        Ok(self
            .list_digests(&repo_rel(repo, "_layers"))
            .await?
            .into_iter()
            .map(|(digest, m)| BlobLink {
                digest,
                modified: m.last_modified.into(),
            })
            .collect())
    }

    async fn upload_create(&self, repo: &str) -> io::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let info = UploadInfo {
            repo: repo.to_string(),
            size: 0,
            updated_ms: now_ms(),
            part_size: self.part_size,
            multipart: None,
            parts: vec![],
            tail: None,
            seq: 0,
            sealed: None,
        };
        self.save_upload(&id, &info).await?;
        Ok(id)
    }

    async fn upload_status(&self, repo: &str, id: &str) -> io::Result<Option<UploadStatus>> {
        Ok(self.load_upload(repo, id).await?.map(|i| UploadStatus {
            size: i.size,
            updated: from_ms(i.updated_ms),
        }))
    }

    async fn upload_append(&self, repo: &str, id: &str, mut body: ByteStream) -> io::Result<u64> {
        let mut info = self
            .load_upload(repo, id)
            .await?
            .ok_or_else(unknown_upload)?;
        if info.sealed.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the upload is being finalized",
            ));
        }
        let orig = info.clone();
        let part_size = info.part_size as usize;
        let data = self.key(&Self::upload_rel(id, "data"));
        let mut buf = BytesMut::new();
        if let Some(t) = &info.tail {
            let tail = self
                .get_opt(&Self::upload_rel(id, t))
                .await?
                .ok_or_else(|| io::Error::other("upload tail object is missing"))?;
            buf.extend_from_slice(&tail);
        }
        let mut new_parts: Vec<String> = vec![];
        let mut added = 0u64;
        let streamed: io::Result<()> = async {
            while let Some(chunk) = body.next().await {
                let chunk = chunk?;
                added += chunk.len() as u64;
                buf.extend_from_slice(&chunk);
                while buf.len() >= part_size {
                    let mp = match &info.multipart {
                        Some(m) => m.clone(),
                        None => {
                            let m = self.store.create_multipart(&data).await?;
                            info.multipart = Some(m.clone());
                            m
                        }
                    };
                    let part = buf.split_to(part_size).freeze();
                    let idx = orig.parts.len() + new_parts.len();
                    let pid = self.store.put_part(&data, &mp, idx, part.into()).await?;
                    new_parts.push(pid.content_id);
                }
            }
            Ok(())
        }
        .await;
        if let Err(e) = streamed {
            if info.multipart != orig.multipart {
                // Remember the multipart upload this call created, so it is aborted later.
                let mut keep = orig;
                keep.multipart = info.multipart;
                let _ = self.save_upload(id, &keep).await;
            }
            return Err(e);
        }
        info.seq += 1;
        let old_tail = info.tail.take();
        if !buf.is_empty() {
            let name = format!("tail-{}", info.seq);
            self.put(&Self::upload_rel(id, &name), buf.freeze()).await?;
            info.tail = Some(name);
        }
        info.parts.extend(new_parts);
        info.size += added;
        info.updated_ms = now_ms();
        self.save_upload(id, &info).await?;
        if let Some(t) = old_tail
            && info.tail.as_ref() != Some(&t)
        {
            let _ = self
                .store
                .delete(&self.key(&Self::upload_rel(id, &t)))
                .await;
        }
        Ok(info.size)
    }

    async fn upload_digest(&self, repo: &str, id: &str, algo: Algorithm) -> io::Result<Digest> {
        let mut info = self
            .load_upload(repo, id)
            .await?
            .ok_or_else(unknown_upload)?;
        let sealed = self.seal(id, &mut info).await?;
        let mut st = self
            .store
            .get(&self.key(&Self::upload_rel(id, &sealed)))
            .await?
            .into_stream();
        let mut h = algo.hasher();
        while let Some(chunk) = st.next().await {
            h.update(&chunk?);
        }
        Ok(h.finish())
    }

    async fn upload_commit(&self, repo: &str, id: &str, d: &Digest) -> io::Result<()> {
        let mut info = self
            .load_upload(repo, id)
            .await?
            .ok_or_else(unknown_upload)?;
        let sealed = self.seal(id, &mut info).await?;
        if self.head_opt(&blob_rel(d)).await?.is_none() {
            self.store
                .copy(
                    &self.key(&Self::upload_rel(id, &sealed)),
                    &self.key(&blob_rel(d)),
                )
                .await?;
        }
        self.link_blob(repo, d).await?;
        self.delete_tree(&format!("uploads/{id}")).await
    }

    async fn upload_delete(&self, repo: &str, id: &str) -> io::Result<bool> {
        let Some(info) = self.load_upload(repo, id).await? else {
            return Ok(false);
        };
        if let Some(mp) = &info.multipart {
            let data = self.key(&Self::upload_rel(id, "data"));
            let _ = self.store.abort_multipart(&data, mp).await;
        }
        self.delete_tree(&format!("uploads/{id}")).await?;
        Ok(true)
    }

    async fn upload_sessions(&self) -> io::Result<Vec<UploadSession>> {
        let mut out = vec![];
        for (k, _) in self.list("uploads").await? {
            let Some(id) = k
                .strip_prefix("uploads/")
                .and_then(|r| r.strip_suffix("/info.json"))
            else {
                continue;
            };
            let Some(b) = self.get_opt(&k).await? else {
                continue;
            };
            let Ok(info) = serde_json::from_slice::<UploadInfo>(&b) else {
                continue;
            };
            out.push(UploadSession {
                repo: info.repo,
                id: id.to_string(),
                updated: from_ms(info.updated_ms),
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
        self.put(
            &format!("{}/{}", repo_rel(repo, "_manifests"), digest_rel(d)),
            Bytes::copy_from_slice(media_type.as_bytes()),
        )
        .await
    }

    async fn manifest_get(&self, repo: &str, d: &Digest) -> io::Result<Option<(String, Bytes)>> {
        let link = format!("{}/{}", repo_rel(repo, "_manifests"), digest_rel(d));
        let Some(mt) = self.get_opt(&link).await? else {
            return Ok(None);
        };
        Ok(self
            .blob_bytes(d)
            .await?
            .map(|b| (String::from_utf8_lossy(&mt).to_string(), b)))
    }

    async fn manifest_delete(&self, repo: &str, d: &Digest) -> io::Result<bool> {
        let link = format!("{}/{}", repo_rel(repo, "_manifests"), digest_rel(d));
        if !self.delete_existing(&link).await? {
            return Ok(false);
        }
        let want = d.to_string();
        for (k, _) in self.list(&repo_rel(repo, "_tags")).await? {
            if self
                .get_opt(&k)
                .await?
                .is_some_and(|b| b == want.as_bytes())
            {
                self.delete_existing(&k).await?;
            }
        }
        Ok(true)
    }

    async fn manifests(&self, repo: &str) -> io::Result<Vec<Digest>> {
        Ok(self
            .list_digests(&repo_rel(repo, "_manifests"))
            .await?
            .into_iter()
            .map(|(d, _)| d)
            .collect())
    }

    async fn tag_put(&self, repo: &str, tag: &str, d: &Digest) -> io::Result<()> {
        self.put(
            &format!("{}/{tag}", repo_rel(repo, "_tags")),
            Bytes::from(d.to_string()),
        )
        .await
    }

    async fn tag_get(&self, repo: &str, tag: &str) -> io::Result<Option<Digest>> {
        Ok(self
            .get_opt(&format!("{}/{tag}", repo_rel(repo, "_tags")))
            .await?
            .and_then(|b| Digest::parse(&String::from_utf8_lossy(&b)).ok()))
    }

    async fn tag_delete(&self, repo: &str, tag: &str) -> io::Result<bool> {
        self.delete_existing(&format!("{}/{tag}", repo_rel(repo, "_tags")))
            .await
    }

    async fn tags(&self, repo: &str) -> io::Result<Option<Vec<String>>> {
        let listing = self
            .store
            .list_with_delimiter(Some(&self.key(&format!("repositories/{repo}"))))
            .await?;
        let known = listing
            .common_prefixes
            .iter()
            .any(|p| p.filename().is_some_and(|f| f.starts_with('_')));
        if !known {
            return Ok(None);
        }
        let base = format!("{}/", repo_rel(repo, "_tags"));
        let mut tags: Vec<String> = self
            .list(&repo_rel(repo, "_tags"))
            .await?
            .into_iter()
            .filter_map(|(k, _)| k.strip_prefix(&base).map(str::to_string))
            .collect();
        tags.sort();
        Ok(Some(tags))
    }

    async fn repositories(&self) -> io::Result<Vec<String>> {
        let mut out = std::collections::BTreeSet::new();
        for (k, _) in self.list("repositories").await? {
            let segs: Vec<&str> = k.split('/').skip(1).collect();
            if let Some(i) = segs.iter().position(|s| s.starts_with('_'))
                && i > 0
            {
                out.insert(segs[..i].join("/"));
            }
        }
        Ok(out.into_iter().collect())
    }

    async fn referrer_add(
        &self,
        repo: &str,
        subject: &Digest,
        referrer: &Digest,
    ) -> io::Result<()> {
        self.put(
            &format!(
                "{}/{}/{}-{}",
                repo_rel(repo, "_referrers"),
                digest_rel(subject),
                referrer.algorithm().as_str(),
                referrer.hex()
            ),
            Bytes::new(),
        )
        .await
    }

    async fn referrer_remove(
        &self,
        repo: &str,
        subject: &Digest,
        referrer: &Digest,
    ) -> io::Result<()> {
        self.delete_existing(&format!(
            "{}/{}/{}-{}",
            repo_rel(repo, "_referrers"),
            digest_rel(subject),
            referrer.algorithm().as_str(),
            referrer.hex()
        ))
        .await
        .map(|_| ())
    }

    async fn referrers(&self, repo: &str, subject: &Digest) -> io::Result<Vec<Digest>> {
        let dir = format!("{}/{}", repo_rel(repo, "_referrers"), digest_rel(subject));
        let base = format!("{dir}/");
        let mut out: Vec<Digest> = self
            .list(&dir)
            .await?
            .into_iter()
            .filter_map(|(k, _)| {
                let (algo, hex) = k.strip_prefix(&base)?.split_once('-')?;
                Digest::parse(&format!("{algo}:{hex}")).ok()
            })
            .collect();
        out.sort_by_key(|d| d.to_string());
        Ok(out)
    }

    async fn state_get(&self, key: &str) -> io::Result<Option<Bytes>> {
        self.get_opt(&format!("state/{key}")).await
    }

    async fn state_put(&self, key: &str, bytes: Bytes) -> io::Result<()> {
        self.put(&format!("state/{key}"), bytes).await
    }
}

/// Helpers for tests against an S3 endpoint (`AKB_TEST_S3_ENDPOINT`, e.g. the moto emulator
/// of `scripts/s3-emulator.sh`); every test gets a fresh prefix.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::storage::tests::body;

    /// A storage under a fresh prefix of `AKB_TEST_S3_BUCKET` (default `akb-test`, created
    /// when missing), or `None` (test skipped) when `AKB_TEST_S3_ENDPOINT` is not set.
    pub(crate) async fn test_storage(name: &str) -> Option<S3Storage> {
        let Some(endpoint) = env("AKB_TEST_S3_ENDPOINT") else {
            eprintln!("skipping the S3 storage test {name}: AKB_TEST_S3_ENDPOINT is not set");
            return None;
        };
        let bucket = env("AKB_TEST_S3_BUCKET").unwrap_or_else(|| "akb-test".into());
        // Emulators accept an unsigned bucket creation; real buckets already exist.
        let _ = reqwest::Client::new()
            .put(format!("{}/{bucket}", endpoint.trim_end_matches('/')))
            .send()
            .await;
        let opts = S3Options {
            bucket,
            prefix: format!("t-{}/{name}", uuid::Uuid::new_v4().simple()),
            region: env("AKB_TEST_S3_REGION").unwrap_or_else(|| "auto".into()),
            access_key_id: Some(
                env("AKB_SERVER_S3_ACCESS_KEY_ID").unwrap_or_else(|| "test".into()),
            ),
            secret_access_key: Some(
                env("AKB_SERVER_S3_SECRET_ACCESS_KEY").unwrap_or_else(|| "test".into()),
            ),
            allow_http: endpoint.starts_with("http://"),
            path_style: true,
            endpoint: Some(endpoint),
            part_size: 5 << 20,
        };
        Some(S3Storage::open(opts).await.expect("open S3 test storage"))
    }

    #[test]
    fn options_from_flags() {
        use clap::{CommandFactory, FromArgMatches};
        // Flags only: `AKB_SERVER_*` variables exported in the test environment (e.g. by
        // scripts/s3-emulator.sh) must not leak into the parsed options.
        let opts = |args: &[&str]| {
            let mut argv = vec!["akb-server"];
            argv.extend(args);
            let matches = crate::Config::command()
                .mut_args(|a| a.env(None::<&str>))
                .try_get_matches_from(argv)
                .unwrap();
            let c = crate::Config::from_arg_matches(&matches).unwrap();
            let crate::config::StorageSpec::S3(loc) = c.store.spec().unwrap() else {
                panic!("not S3");
            };
            S3Options::from_args(&loc, &c.store.s3)
        };
        let r2 = opts(&["--storage", "r2://kb/prod", "--r2-account-id", "abc123"]).unwrap();
        assert_eq!(
            r2.endpoint.as_deref(),
            Some("https://abc123.r2.cloudflarestorage.com")
        );
        assert_eq!((r2.bucket.as_str(), r2.prefix.as_str()), ("kb", "prod"));
        assert!(r2.path_style);
        assert_eq!(r2.region, "auto");
        assert!(opts(&["--storage", "r2://kb"]).is_err());
        let custom = opts(&[
            "--storage",
            "s3://b",
            "--s3-endpoint",
            "http://127.0.0.1:9000/",
            "--s3-path-style=false",
        ])
        .unwrap();
        assert_eq!(custom.endpoint.as_deref(), Some("http://127.0.0.1:9000"));
        assert!(!custom.path_style);
        let debug = format!(
            "{:?}",
            opts(&[
                "--storage",
                "s3://b",
                "--s3-endpoint",
                "http://e",
                "--s3-secret-access-key",
                "very-secret"
            ])
            .unwrap()
        );
        assert!(!debug.contains("very-secret"), "{debug}");
    }

    fn pattern(len: usize, seed: u8) -> Vec<u8> {
        (0..len)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    }

    #[tokio::test]
    async fn multipart_uploads_use_equal_parts_and_roll_back() {
        let Some(s) = test_storage("multipart").await else {
            return;
        };
        let part = 5usize << 20;
        let repo = "kb/big";
        let id = s.upload_create(repo).await.unwrap();
        // Odd chunk sizes: 3 MiB, then 4 MiB (crosses the first part), then a failing body
        // that crosses the second part boundary before failing.
        let a = pattern(3 << 20, 1);
        let b = pattern(4 << 20, 2);
        assert_eq!(
            s.upload_append(repo, &id, body(vec![Ok(a.clone().into())]))
                .await
                .unwrap(),
            a.len() as u64
        );
        let n = s
            .upload_append(
                repo,
                &id,
                body(vec![
                    Ok(b[..1 << 20].to_vec().into()),
                    Ok(b[1 << 20..].to_vec().into()),
                ]),
            )
            .await
            .unwrap();
        assert_eq!(n, (7 << 20) as u64);
        let info = s.load_upload(repo, &id).await.unwrap().unwrap();
        assert_eq!(info.parts.len(), 1);
        assert!(info.multipart.is_some());
        let failing = s
            .upload_append(
                repo,
                &id,
                body(vec![
                    Ok(pattern(6 << 20, 9).into()),
                    Err(io::Error::other("client went away")),
                ]),
            )
            .await;
        assert!(failing.is_err());
        let after = s.load_upload(repo, &id).await.unwrap().unwrap();
        assert_eq!((after.size, after.parts.len()), (info.size, 1));
        // The rest: 4 MiB more, so 11 MiB = two full parts and a 1 MiB tail.
        let c = pattern(4 << 20, 3);
        s.upload_append(repo, &id, body(vec![Ok(c.clone().into())]))
            .await
            .unwrap();
        let info = s.load_upload(repo, &id).await.unwrap().unwrap();
        assert_eq!(info.parts.len(), 2);
        assert_eq!(info.size, (11 << 20) as u64);
        let mut all = a;
        all.extend(&b);
        all.extend(&c);
        let d = Digest::sha256(&all);
        assert_eq!(
            s.upload_digest(repo, &id, Algorithm::Sha256).await.unwrap(),
            d
        );
        // Sealed: no more appends.
        assert!(
            s.upload_append(repo, &id, body(vec![Ok("x".into())]))
                .await
                .is_err()
        );
        s.upload_commit(repo, &id, &d).await.unwrap();
        assert_eq!(s.blob_size(&d).await.unwrap(), Some(all.len() as u64));
        assert!(s.upload_sessions().await.unwrap().is_empty());
        assert!(s.list("uploads").await.unwrap().is_empty());
        let mut got = vec![];
        let mut st = s
            .blob_stream(&d, Some((part as u64 - 3, part as u64 + 2)))
            .await
            .unwrap()
            .unwrap();
        while let Some(c) = st.next().await {
            got.extend_from_slice(&c.unwrap());
        }
        assert_eq!(got, all[part - 3..part + 3]);
        // A cancelled session with a multipart upload in flight leaves nothing behind.
        let id = s.upload_create(repo).await.unwrap();
        s.upload_append(repo, &id, body(vec![Ok(pattern(part + 1, 4).into())]))
            .await
            .unwrap();
        assert!(s.upload_delete(repo, &id).await.unwrap());
        assert!(s.list("uploads").await.unwrap().is_empty());
    }
}
