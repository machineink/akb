// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! An async OCI Distribution client (v1.1): ping, blobs (monolithic, chunked, cross-repository
//! mount), manifests, tags, referrers and deletes, with anonymous, Basic and Bearer-token
//! authentication driven by `WWW-Authenticate` challenges.

use std::collections::HashMap;
use std::sync::Mutex;

use bytes::Bytes;
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, RequestBuilder, Response, StatusCode};

use crate::digest::{Algorithm, Digest};
use crate::error::{OciError, RegistryErrorEntry};
use crate::reference::{Reference, is_loopback_host};
use crate::types::{
    ImageIndex, MEDIA_TYPE_DOCKER_MANIFEST, MEDIA_TYPE_DOCKER_MANIFEST_LIST,
    MEDIA_TYPE_IMAGE_INDEX, MEDIA_TYPE_IMAGE_MANIFEST,
};

/// The `Accept` header for manifest pulls: OCI manifest and index, then Docker schema 2.
pub const MANIFEST_ACCEPT: &str = "application/vnd.oci.image.manifest.v1+json, application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.v2+json;q=0.9, application/vnd.docker.distribution.manifest.list.v2+json;q=0.9";

/// Blobs at least this large are uploaded in chunks (PATCH) by default.
pub const DEFAULT_CHUNK_SIZE: usize = 8 << 20;

/// Registry credentials.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Credentials {
    /// No credentials (anonymous pulls; anonymous token exchange).
    #[default]
    Anonymous,
    /// Username and password: sent as Basic, or used for a Bearer token exchange.
    Basic {
        /// Username.
        username: String,
        /// Password or personal access token.
        password: String,
    },
    /// A token: sent as `Bearer`, and as the Basic password of a token exchange when the
    /// registry challenges for one.
    Token(String),
}

impl Credentials {
    /// `AKB_REGISTRY_TOKEN`, else `AKB_REGISTRY_USERNAME` + `AKB_REGISTRY_PASSWORD`, else
    /// anonymous.
    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        if let Some(t) = get("AKB_REGISTRY_TOKEN") {
            return Credentials::Token(t);
        }
        match (get("AKB_REGISTRY_USERNAME"), get("AKB_REGISTRY_PASSWORD")) {
            (Some(username), Some(password)) => Credentials::Basic { username, password },
            _ => Credentials::Anonymous,
        }
    }

    fn basic_pair(&self) -> Option<(String, String)> {
        match self {
            Credentials::Anonymous => None,
            Credentials::Basic { username, password } => Some((username.clone(), password.clone())),
            Credentials::Token(t) => Some((
                std::env::var("AKB_REGISTRY_USERNAME").unwrap_or_else(|_| "akb".into()),
                t.clone(),
            )),
        }
    }
}

/// Client options.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    /// Use plain HTTP for every registry (loopback registries use it regardless).
    pub insecure: bool,
    /// Credentials.
    pub credentials: Credentials,
    /// Blobs at least this large are uploaded with chunked PATCH requests of this size.
    pub chunk_size: usize,
}

impl Default for ClientOptions {
    fn default() -> Self {
        ClientOptions {
            insecure: false,
            credentials: Credentials::Anonymous,
            chunk_size: DEFAULT_CHUNK_SIZE,
        }
    }
}

impl ClientOptions {
    /// Credentials from the environment ([`Credentials::from_env`]).
    pub fn from_env(insecure: bool) -> Self {
        ClientOptions {
            insecure,
            credentials: Credentials::from_env(),
            ..Default::default()
        }
    }
}

/// A parsed `WWW-Authenticate` challenge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    /// `basic` or `bearer` (lowercase).
    pub scheme: String,
    /// Parameters (`realm`, `service`, `scope`, …).
    pub params: HashMap<String, String>,
}

/// Parse `Bearer realm="…",service="…",scope="repository:x:pull,push"`.
pub fn parse_challenge(h: &str) -> Option<Challenge> {
    let h = h.trim();
    let (scheme, rest) = h.split_once(' ').unwrap_or((h, ""));
    let mut params = HashMap::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let key: String = chars.by_ref().take_while(|c| *c != '=').collect();
        if key.is_empty() {
            break;
        }
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(n) = chars.next() {
                            value.push(n);
                        }
                    }
                    '"' => break,
                    c => value.push(c),
                }
            }
        } else {
            while let Some(c) = chars.peek() {
                if *c == ',' {
                    break;
                }
                value.push(*c);
                chars.next();
            }
        }
        params.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
    }
    (!scheme.is_empty()).then(|| Challenge {
        scheme: scheme.to_ascii_lowercase(),
        params,
    })
}

/// A pulled manifest: exact bytes, media type and digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulledManifest {
    /// Bytes as served.
    pub bytes: Bytes,
    /// `Content-Type` (else the `mediaType` field).
    pub media_type: String,
    /// Digest of the bytes.
    pub digest: Digest,
}

/// An OCI Distribution client. Authorization headers are cached per registry and refreshed on
/// a `401` challenge.
#[derive(Debug)]
pub struct RegistryClient {
    http: reqwest::Client,
    opts: ClientOptions,
    auth: Mutex<HashMap<String, HeaderValue>>,
}

fn http_err(context: &str) -> impl FnOnce(reqwest::Error) -> OciError + '_ {
    move |source| OciError::Http {
        context: context.to_string(),
        source,
    }
}

async fn registry_err(context: &str, resp: Response) -> OciError {
    let status = resp.status().as_u16();
    let body = resp.bytes().await.unwrap_or_default();
    let errors = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("errors").cloned())
        .and_then(|e| serde_json::from_value::<Vec<RegistryErrorEntry>>(e).ok())
        .unwrap_or_default();
    OciError::Registry {
        context: context.to_string(),
        status,
        errors,
    }
}

fn header_str(h: &HeaderMap, name: impl header::AsHeaderName) -> Option<String> {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn with_query(url: &str, key: &str, value: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    let enc = percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC);
    format!("{url}{sep}{key}={enc}")
}

impl RegistryClient {
    /// A client with these options.
    pub fn new(opts: ClientOptions) -> Result<Self, OciError> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("akb-oci/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(http_err("build HTTP client"))?;
        Ok(RegistryClient {
            http,
            opts,
            auth: Mutex::new(HashMap::new()),
        })
    }

    /// The options.
    pub fn options(&self) -> &ClientOptions {
        &self.opts
    }

    /// `http://` or `https://` base URL of a registry.
    pub fn base_url(&self, registry: &str) -> String {
        let scheme = if self.opts.insecure || is_loopback_host(registry) {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{registry}")
    }

    fn absolute(&self, registry: &str, location: &str) -> String {
        if location.starts_with("http://") || location.starts_with("https://") {
            location.to_string()
        } else if location.starts_with('/') {
            format!("{}{location}", self.base_url(registry))
        } else {
            format!("{}/{location}", self.base_url(registry))
        }
    }

    fn cached_auth(&self, registry: &str) -> Option<HeaderValue> {
        let cached = self.auth.lock().ok()?.get(registry).cloned();
        cached.or_else(|| match &self.opts.credentials {
            Credentials::Token(t) => HeaderValue::from_str(&format!("Bearer {t}")).ok(),
            _ => None,
        })
    }

    /// Send a request built by `build`, answering one `401` challenge (Basic, or a Bearer token
    /// exchange at the challenge's realm) and retrying.
    async fn send(
        &self,
        registry: &str,
        context: &str,
        build: impl Fn(&reqwest::Client) -> RequestBuilder,
    ) -> Result<Response, OciError> {
        let mut req = build(&self.http);
        if let Some(a) = self.cached_auth(registry) {
            req = req.header(header::AUTHORIZATION, a);
        }
        let resp = req.send().await.map_err(http_err(context))?;
        if resp.status() != StatusCode::UNAUTHORIZED {
            return Ok(resp);
        }
        let challenge = header_str(resp.headers(), header::WWW_AUTHENTICATE).unwrap_or_default();
        let auth = self.answer(context, &challenge).await?;
        if let Ok(mut m) = self.auth.lock() {
            m.insert(registry.to_string(), auth.clone());
        }
        let resp = build(&self.http)
            .header(header::AUTHORIZATION, auth)
            .send()
            .await
            .map_err(http_err(context))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(OciError::Unauthorized {
                context: context.to_string(),
                detail: "credentials refused".into(),
            });
        }
        Ok(resp)
    }

    async fn answer(&self, context: &str, challenge: &str) -> Result<HeaderValue, OciError> {
        let unauthorized = |detail: String| OciError::Unauthorized {
            context: context.to_string(),
            detail,
        };
        let c = parse_challenge(challenge)
            .ok_or_else(|| unauthorized("no WWW-Authenticate challenge".into()))?;
        let creds = self.opts.credentials.basic_pair();
        let value = match c.scheme.as_str() {
            "basic" => {
                let (u, p) = creds.ok_or_else(|| unauthorized(challenge.to_string()))?;
                format!("Basic {}", base64_encode(format!("{u}:{p}").as_bytes()))
            }
            "bearer" => {
                let realm = c
                    .params
                    .get("realm")
                    .ok_or_else(|| unauthorized(format!("no realm in {challenge:?}")))?;
                let mut url = realm.clone();
                for k in ["service", "scope"] {
                    if let Some(v) = c.params.get(k) {
                        url = with_query(&url, k, v);
                    }
                }
                let mut req = self.http.get(&url);
                if let Some((u, p)) = &creds {
                    req = req.basic_auth(u, Some(p));
                }
                let resp = req.send().await.map_err(http_err(context))?;
                if !resp.status().is_success() {
                    return Err(unauthorized(format!(
                        "token endpoint {realm} returned {}",
                        resp.status()
                    )));
                }
                let v: serde_json::Value = resp.json().await.map_err(http_err(context))?;
                let token = v
                    .get("token")
                    .or_else(|| v.get("access_token"))
                    .and_then(|t| t.as_str())
                    .ok_or_else(|| unauthorized(format!("token endpoint {realm}: no token")))?;
                format!("Bearer {token}")
            }
            other => return Err(unauthorized(format!("unsupported auth scheme {other}"))),
        };
        HeaderValue::from_str(&value).map_err(|_| unauthorized("invalid token".into()))
    }

    fn url(&self, r: &Reference, tail: &str) -> String {
        format!("{}/v2/{}/{tail}", self.base_url(&r.registry), r.repository)
    }

    /// `GET /v2/` (end-1): `Ok` when the registry speaks the Distribution API.
    pub async fn ping(&self, registry: &str) -> Result<(), OciError> {
        let url = format!("{}/v2/", self.base_url(registry));
        let resp = self.send(registry, "ping", |c| c.get(&url)).await?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(registry_err("ping", resp).await)
        }
    }

    /// `HEAD /v2/<name>/blobs/<digest>` (end-2): the size when the blob exists.
    pub async fn blob_exists(&self, r: &Reference, d: &Digest) -> Result<Option<u64>, OciError> {
        let url = self.url(r, &format!("blobs/{d}"));
        let resp = self
            .send(&r.registry, "check blob", |c| c.head(&url))
            .await?;
        match resp.status() {
            s if s.is_success() => Ok(Some(
                header_str(resp.headers(), header::CONTENT_LENGTH)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
            )),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(registry_err("check blob", resp).await),
        }
    }

    /// Upload a blob unless it exists: a cross-repository mount from `mount_from` when given,
    /// else `POST` then a monolithic `PUT` (end-4b), or chunked `PATCH`es (end-5) for blobs of
    /// at least [`ClientOptions::chunk_size`]. Returns `true` when bytes were uploaded.
    pub async fn push_blob(
        &self,
        r: &Reference,
        d: &Digest,
        bytes: Bytes,
        mount_from: Option<&str>,
    ) -> Result<bool, OciError> {
        if self.blob_exists(r, d).await?.is_some() {
            return Ok(false);
        }
        let mut url = self.url(r, "blobs/uploads/");
        if d.algorithm() != Algorithm::Sha256 {
            // end-4c: tell the registry which algorithm to hash the upload with.
            url = with_query(&url, "digest-algorithm", d.algorithm().as_str());
        }
        if let Some(from) = mount_from {
            url = with_query(&with_query(&url, "mount", &d.to_string()), "from", from);
        }
        let ctx = "start blob upload";
        let resp = self
            .send(&r.registry, ctx, |c| {
                c.post(&url).header(header::CONTENT_LENGTH, "0")
            })
            .await?;
        match resp.status() {
            StatusCode::CREATED if mount_from.is_some() => return Ok(false),
            StatusCode::ACCEPTED => {}
            _ => return Err(registry_err(ctx, resp).await),
        }
        let mut location = self.location(r, &resp, ctx)?;
        let chunk = self.opts.chunk_size.max(1);
        if bytes.len() >= chunk && bytes.len() > 1 {
            let mut offset = 0usize;
            while offset < bytes.len() {
                let end = (offset + chunk).min(bytes.len());
                let part = bytes.slice(offset..end);
                let ctx = "upload blob chunk";
                let loc = location.clone();
                let range = format!("{offset}-{}", end - 1);
                let resp = self
                    .send(&r.registry, ctx, |c| {
                        c.patch(&loc)
                            .header(header::CONTENT_TYPE, "application/octet-stream")
                            .header(header::CONTENT_RANGE, &range)
                            .header(header::CONTENT_LENGTH, part.len())
                            .body(part.clone())
                    })
                    .await?;
                if resp.status() != StatusCode::ACCEPTED {
                    return Err(registry_err(ctx, resp).await);
                }
                location = self.location(r, &resp, ctx)?;
                offset = end;
            }
            let put = with_query(&location, "digest", &d.to_string());
            let ctx = "finish chunked upload";
            let resp = self
                .send(&r.registry, ctx, |c| {
                    c.put(&put).header(header::CONTENT_LENGTH, "0")
                })
                .await?;
            if resp.status() != StatusCode::CREATED {
                return Err(registry_err(ctx, resp).await);
            }
        } else {
            let put = with_query(&location, "digest", &d.to_string());
            let ctx = "upload blob";
            let resp = self
                .send(&r.registry, ctx, |c| {
                    c.put(&put)
                        .header(header::CONTENT_TYPE, "application/octet-stream")
                        .header(header::CONTENT_LENGTH, bytes.len())
                        .body(bytes.clone())
                })
                .await?;
            if resp.status() != StatusCode::CREATED {
                return Err(registry_err(ctx, resp).await);
            }
        }
        Ok(true)
    }

    fn location(&self, r: &Reference, resp: &Response, ctx: &str) -> Result<String, OciError> {
        header_str(resp.headers(), header::LOCATION)
            .map(|l| self.absolute(&r.registry, &l))
            .ok_or_else(|| OciError::Invalid(format!("{ctx}: no Location header")))
    }

    /// `PUT /v2/<name>/manifests/<tag|digest>` (end-7). Returns the digest of `bytes` (with
    /// the algorithm of a digest `target`, else sha256), after checking the registry's
    /// `Docker-Content-Digest` when it uses the same algorithm.
    pub async fn push_manifest(
        &self,
        r: &Reference,
        target: &str,
        media_type: &str,
        bytes: Bytes,
    ) -> Result<Digest, OciError> {
        let algorithm = Digest::parse(target)
            .map(|d| d.algorithm())
            .unwrap_or(Algorithm::Sha256);
        let digest = Digest::of(algorithm, &bytes);
        let url = self.url(r, &format!("manifests/{target}"));
        let resp = self.put_manifest(r, &url, media_type, &bytes).await?;
        check_content_digest(&resp, &digest)?;
        Ok(digest)
    }

    async fn put_manifest(
        &self,
        r: &Reference,
        url: &str,
        media_type: &str,
        bytes: &Bytes,
    ) -> Result<Response, OciError> {
        let ctx = "push manifest";
        let resp = self
            .send(&r.registry, ctx, |c| {
                c.put(url)
                    .header(header::CONTENT_TYPE, media_type)
                    .body(bytes.clone())
            })
            .await?;
        if resp.status() != StatusCode::CREATED {
            return Err(registry_err(ctx, resp).await);
        }
        Ok(resp)
    }

    /// Push a manifest by its digest and tag it: `PUT /v2/<name>/manifests/<digest>?tag=<t>`
    /// (end-7b, OCI-Tag), so the tag names this digest whatever the algorithm. A tag the
    /// registry does not confirm in `OCI-Tag` is pushed by tag as well (registries without the
    /// tag parameter then address it with their own digest algorithm).
    pub async fn push_manifest_tagged(
        &self,
        r: &Reference,
        digest: &Digest,
        tags: &[&str],
        media_type: &str,
        bytes: Bytes,
    ) -> Result<Digest, OciError> {
        digest.verify(&bytes)?;
        let mut url = self.url(r, &format!("manifests/{digest}"));
        for t in tags {
            url = with_query(&url, "tag", t);
        }
        let resp = self.put_manifest(r, &url, media_type, &bytes).await?;
        check_content_digest(&resp, digest)?;
        let confirmed: Vec<String> = resp
            .headers()
            .get_all("oci-tag")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(|t| t.trim().to_string())
            .collect();
        for t in tags.iter().filter(|t| !confirmed.iter().any(|c| c == *t)) {
            let url = self.url(r, &format!("manifests/{t}"));
            self.put_manifest(r, &url, media_type, &bytes).await?;
        }
        Ok(digest.clone())
    }

    /// `GET /v2/<name>/manifests/<tag|digest>` (end-3) with OCI and Docker `Accept` types. A
    /// digest target is verified against the bytes.
    pub async fn pull_manifest(
        &self,
        r: &Reference,
        target: &str,
    ) -> Result<PulledManifest, OciError> {
        let url = self.url(r, &format!("manifests/{target}"));
        let ctx = "pull manifest";
        let resp = self
            .send(&r.registry, ctx, |c| {
                c.get(&url).header(header::ACCEPT, MANIFEST_ACCEPT)
            })
            .await?;
        if !resp.status().is_success() {
            return Err(registry_err(ctx, resp).await);
        }
        let content_type = header_str(resp.headers(), header::CONTENT_TYPE);
        let served = header_str(resp.headers(), "docker-content-digest")
            .and_then(|h| Digest::parse(h.trim()).ok());
        let bytes = resp.bytes().await.map_err(http_err(ctx))?;
        let digest = match Digest::parse(target) {
            Ok(want) => {
                want.verify(&bytes)?;
                want
            }
            // By tag: the registry's digest (any algorithm) when it matches the bytes.
            Err(_) => served
                .filter(|d| d.matches(&bytes))
                .unwrap_or_else(|| Digest::sha256(&bytes)),
        };
        let media_type = content_type
            .map(|c| c.split(';').next().unwrap_or("").trim().to_string())
            .filter(|c| {
                matches!(
                    c.as_str(),
                    MEDIA_TYPE_IMAGE_MANIFEST
                        | MEDIA_TYPE_IMAGE_INDEX
                        | MEDIA_TYPE_DOCKER_MANIFEST
                        | MEDIA_TYPE_DOCKER_MANIFEST_LIST
                )
            })
            .or_else(|| {
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .ok()
                    .and_then(|v| v.get("mediaType")?.as_str().map(str::to_string))
            })
            .unwrap_or_else(|| MEDIA_TYPE_IMAGE_MANIFEST.to_string());
        Ok(PulledManifest {
            bytes,
            media_type,
            digest,
        })
    }

    /// `GET /v2/<name>/blobs/<digest>` (end-2), verified against the digest and, when given,
    /// the expected size.
    pub async fn pull_blob(
        &self,
        r: &Reference,
        d: &Digest,
        size: Option<u64>,
    ) -> Result<Bytes, OciError> {
        let url = self.url(r, &format!("blobs/{d}"));
        let ctx = "pull blob";
        let resp = self.send(&r.registry, ctx, |c| c.get(&url)).await?;
        if !resp.status().is_success() {
            return Err(registry_err(ctx, resp).await);
        }
        let bytes = resp.bytes().await.map_err(http_err(ctx))?;
        if let Some(s) = size
            && bytes.len() as u64 != s
        {
            return Err(OciError::Invalid(format!(
                "blob {d}: expected {s} bytes, got {}",
                bytes.len()
            )));
        }
        d.verify(&bytes)?;
        Ok(bytes)
    }

    /// `GET /v2/<name>/tags/list` (end-8a/8b), following `Link` pagination.
    pub async fn list_tags(&self, r: &Reference) -> Result<Vec<String>, OciError> {
        let mut url = self.url(r, "tags/list");
        let mut tags = vec![];
        loop {
            let ctx = "list tags";
            let u = url.clone();
            let resp = self.send(&r.registry, ctx, |c| c.get(&u)).await?;
            if !resp.status().is_success() {
                return Err(registry_err(ctx, resp).await);
            }
            let next = header_str(resp.headers(), header::LINK).and_then(|l| {
                let start = l.find('<')? + 1;
                let end = l[start..].find('>')? + start;
                Some(self.absolute(&r.registry, &l[start..end]))
            });
            let v: serde_json::Value = resp.json().await.map_err(http_err(ctx))?;
            tags.extend(
                v.get("tags")
                    .and_then(|t| t.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|t| t.as_str().map(str::to_string)),
            );
            match next {
                Some(n) if n != url => url = n,
                _ => return Ok(tags),
            }
        }
    }

    /// `GET /v2/<name>/referrers/<digest>` (end-12a/12b), optionally filtered by artifact type.
    pub async fn referrers(
        &self,
        r: &Reference,
        subject: &Digest,
        artifact_type: Option<&str>,
    ) -> Result<ImageIndex, OciError> {
        let mut url = self.url(r, &format!("referrers/{subject}"));
        if let Some(t) = artifact_type {
            url = with_query(&url, "artifactType", t);
        }
        let ctx = "list referrers";
        let resp = self
            .send(&r.registry, ctx, |c| {
                c.get(&url).header(header::ACCEPT, MEDIA_TYPE_IMAGE_INDEX)
            })
            .await?;
        if !resp.status().is_success() {
            return Err(registry_err(ctx, resp).await);
        }
        let bytes = resp.bytes().await.map_err(http_err(ctx))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| OciError::Invalid(format!("referrers response: {e}")))
    }

    /// `GET /v2/<name>/referrers/<digest>` (end-12a/12b) for a client that falls back to the
    /// referrers tag schema: `None` when the registry answers `404` (no referrers API). The
    /// flag is `true` when the registry applied the `artifactType` filter
    /// (`OCI-Filters-Applied`).
    pub async fn referrers_api(
        &self,
        r: &Reference,
        subject: &Digest,
        artifact_type: Option<&str>,
    ) -> Result<Option<(ImageIndex, bool)>, OciError> {
        let mut url = self.url(r, &format!("referrers/{subject}"));
        if let Some(t) = artifact_type {
            url = with_query(&url, "artifactType", t);
        }
        let ctx = "list referrers";
        let resp = self
            .send(&r.registry, ctx, |c| {
                c.get(&url).header(header::ACCEPT, MEDIA_TYPE_IMAGE_INDEX)
            })
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(registry_err(ctx, resp).await);
        }
        let applied = resp
            .headers()
            .get_all("oci-filters-applied")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|f| f.trim() == "artifactType");
        let bytes = resp.bytes().await.map_err(http_err(ctx))?;
        let index = serde_json::from_slice(&bytes)
            .map_err(|e| OciError::Invalid(format!("referrers response: {e}")))?;
        Ok(Some((index, applied && artifact_type.is_some())))
    }

    /// Push a manifest that has a `subject` by its digest (end-7). Returns the registry's
    /// `OCI-Subject` header: the subject digest when the registry processed the subject (it
    /// has the referrers API), `None` otherwise (the client must then maintain the referrers
    /// tag schema).
    pub async fn push_manifest_with_subject(
        &self,
        r: &Reference,
        digest: &Digest,
        media_type: &str,
        bytes: Bytes,
    ) -> Result<Option<Digest>, OciError> {
        digest.verify(&bytes)?;
        let url = self.url(r, &format!("manifests/{digest}"));
        let resp = self.put_manifest(r, &url, media_type, &bytes).await?;
        check_content_digest(&resp, digest)?;
        Ok(header_str(resp.headers(), "oci-subject").and_then(|s| Digest::parse(s.trim()).ok()))
    }

    /// `GET /v2/<name>/manifests/<tag|digest>` that answers `None` for `404`.
    pub async fn pull_manifest_if_exists(
        &self,
        r: &Reference,
        target: &str,
    ) -> Result<Option<PulledManifest>, OciError> {
        match self.pull_manifest(r, target).await {
            Ok(m) => Ok(Some(m)),
            Err(OciError::Registry { status: 404, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `DELETE /v2/<name>/manifests/<tag|digest>` (end-9).
    pub async fn delete_manifest(&self, r: &Reference, target: &str) -> Result<(), OciError> {
        let url = self.url(r, &format!("manifests/{target}"));
        self.delete(r, &url, "delete manifest").await
    }

    /// `DELETE /v2/<name>/blobs/<digest>` (end-10).
    pub async fn delete_blob(&self, r: &Reference, d: &Digest) -> Result<(), OciError> {
        let url = self.url(r, &format!("blobs/{d}"));
        self.delete(r, &url, "delete blob").await
    }

    async fn delete(&self, r: &Reference, url: &str, ctx: &str) -> Result<(), OciError> {
        let resp = self
            .send(&r.registry, ctx, |c| c.request(Method::DELETE, url))
            .await?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(registry_err(ctx, resp).await)
        }
    }

    /// `GET <url>` returning the status and body: for the akb-server `/akb/v1/` API.
    pub async fn get_raw(
        &self,
        url: &str,
        accept: &str,
    ) -> Result<(StatusCode, HeaderMap, Bytes), OciError> {
        let host = url
            .split_once("://")
            .map(|(_, r)| r.split('/').next().unwrap_or(""))
            .unwrap_or("")
            .to_string();
        let resp = self
            .send(&host, "GET", |c| c.get(url).header(header::ACCEPT, accept))
            .await?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.bytes().await.map_err(http_err("GET"))?;
        Ok((status, headers, bytes))
    }
}

/// Refuse a `Docker-Content-Digest` of the same algorithm that differs from `digest`.
fn check_content_digest(resp: &Response, digest: &Digest) -> Result<(), OciError> {
    if let Some(h) = header_str(resp.headers(), "docker-content-digest")
        && let Ok(server) = Digest::parse(h.trim())
        && server.algorithm() == digest.algorithm()
        && server != *digest
    {
        return Err(OciError::Invalid(format!(
            "registry stored manifest {server}, expected {digest}"
        )));
    }
    Ok(())
}

fn base64_encode(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_parse() {
        let c = parse_challenge(
            r#"Bearer realm="https://ghcr.io/token",service="ghcr.io",scope="repository:org/kb:pull,push""#,
        )
        .unwrap();
        assert_eq!(c.scheme, "bearer");
        assert_eq!(c.params["realm"], "https://ghcr.io/token");
        assert_eq!(c.params["scope"], "repository:org/kb:pull,push");
        let c = parse_challenge(r#"Basic realm="Registry Realm""#).unwrap();
        assert_eq!(
            (c.scheme.as_str(), c.params["realm"].as_str()),
            ("basic", "Registry Realm")
        );
    }

    #[test]
    fn base64_matches_rfc4648() {
        for (i, o) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("user:pass", "dXNlcjpwYXNz"),
        ] {
            assert_eq!(base64_encode(i.as_bytes()), o);
        }
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(
            with_query("http://h/v2/x/blobs/uploads/?a=1", "from", "kb/a"),
            "http://h/v2/x/blobs/uploads/?a=1&from=kb%2Fa"
        );
    }
}
