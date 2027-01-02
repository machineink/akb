// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The OCI Distribution Spec v1.1 API under `/v2/` (end-1 … end-13, `_catalog`).
//!
//! Repository names may be nested (`kb/payments`), so routing is done here: the path is split
//! at the last `/blobs/uploads/`, `/manifests/`, `/blobs/`, `/referrers/` or `/tags/list`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use akb_oci::digest::{Algorithm, Digest};
use akb_oci::reference::{is_valid_repository, is_valid_tag};
use akb_oci::types::{
    Descriptor, ImageIndex, ImageManifest, MEDIA_TYPE_DOCKER_MANIFEST,
    MEDIA_TYPE_DOCKER_MANIFEST_LIST, MEDIA_TYPE_IMAGE_INDEX, MEDIA_TYPE_IMAGE_MANIFEST,
};
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures_util::StreamExt;
use serde_json::{Value, json};

use crate::auth::{self, Action, Principal};
use crate::config::BundleDigest;
use crate::errors::{Code, RegistryError};
use crate::state::AppState;
use crate::storage::ByteStream;

/// Largest accepted manifest (the spec's recommended minimum is 4 MiB).
pub const MAX_MANIFEST_BYTES: usize = 4 << 20;

/// `Docker-Distribution-API-Version` value.
pub const API_VERSION: &str = "registry/2.0";

type Result<T> = std::result::Result<T, RegistryError>;

/// A parsed `/v2/` route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// `/v2/`
    Base,
    /// `/v2/_catalog`
    Catalog,
    /// `/v2/<name>/tags/list`
    Tags(String),
    /// `/v2/<name>/manifests/<reference>`
    Manifest(String, String),
    /// `/v2/<name>/blobs/<digest>`
    Blob(String, String),
    /// `/v2/<name>/blobs/uploads/`
    UploadStart(String),
    /// `/v2/<name>/blobs/uploads/<id>`
    Upload(String, String),
    /// `/v2/<name>/referrers/<digest>`
    Referrers(String, String),
}

impl Route {
    /// Parse the path after `/v2/`.
    pub fn parse(rest: &str) -> Option<Route> {
        if rest.is_empty() {
            return Some(Route::Base);
        }
        if rest == "_catalog" {
            return Some(Route::Catalog);
        }
        if let Some(name) = rest.strip_suffix("/tags/list") {
            return Some(Route::Tags(name.to_string()));
        }
        if let Some(i) = rest.rfind("/blobs/uploads/") {
            let tail = &rest[i + "/blobs/uploads/".len()..];
            let name = rest[..i].to_string();
            if tail.is_empty() {
                return Some(Route::UploadStart(name));
            }
            if !tail.contains('/') {
                return Some(Route::Upload(name, tail.to_string()));
            }
        }
        if let Some(name) = rest.strip_suffix("/blobs/uploads") {
            return Some(Route::UploadStart(name.to_string()));
        }
        for (marker, kind) in [("/manifests/", 0), ("/blobs/", 1), ("/referrers/", 2)] {
            if let Some(i) = rest.rfind(marker) {
                let tail = &rest[i + marker.len()..];
                if tail.is_empty() || tail.contains('/') {
                    continue;
                }
                let (name, tail) = (rest[..i].to_string(), tail.to_string());
                return Some(match kind {
                    0 => Route::Manifest(name, tail),
                    1 => Route::Blob(name, tail),
                    _ => Route::Referrers(name, tail),
                });
            }
        }
        None
    }

    fn name(&self) -> Option<&str> {
        match self {
            Route::Base | Route::Catalog => None,
            Route::Tags(n)
            | Route::Manifest(n, _)
            | Route::Blob(n, _)
            | Route::UploadStart(n)
            | Route::Upload(n, _)
            | Route::Referrers(n, _) => Some(n),
        }
    }

    /// Metric label.
    pub fn label(&self) -> &'static str {
        match self {
            Route::Base => "v2",
            Route::Catalog => "catalog",
            Route::Tags(_) => "tags",
            Route::Manifest(..) => "manifest",
            Route::Blob(..) => "blob",
            Route::UploadStart(_) | Route::Upload(..) => "upload",
            Route::Referrers(..) => "referrers",
        }
    }
}

fn hv(s: &str) -> HeaderValue {
    HeaderValue::from_str(s).unwrap_or_else(|_| HeaderValue::from_static(""))
}

fn not_found(code: Code, msg: impl Into<String>) -> RegistryError {
    RegistryError::new(StatusCode::NOT_FOUND, code, msg)
}

fn bad(code: Code, msg: impl Into<String>) -> RegistryError {
    RegistryError::new(StatusCode::BAD_REQUEST, code, msg)
}

fn parse_digest(s: &str) -> Result<Digest> {
    Digest::parse(s).map_err(|e| bad(Code::DigestInvalid, e.to_string()))
}

/// Entry point for every `/v2/` request.
pub async fn handle(
    State(state): State<Arc<AppState>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let raw = uri.path().strip_prefix("/v2").unwrap_or("");
    let rest = percent_encoding::percent_decode_str(raw.trim_start_matches('/'))
        .decode_utf8_lossy()
        .to_string();
    let pairs: Vec<(String, String)> = Query::try_from_uri(&uri)
        .map(|Query(q)| q)
        .unwrap_or_default();
    let mut query: HashMap<String, String> = HashMap::new();
    let mut tags: Vec<String> = vec![];
    for (k, v) in pairs {
        if k == "tag" {
            tags.push(v.clone());
        }
        query.entry(k).or_insert(v);
    }
    let start = std::time::Instant::now();
    let route = Route::parse(&rest);
    let label = route.as_ref().map_or("unknown", Route::label);
    let resp = match route {
        None => {
            // No repository is involved, so not NAME_UNKNOWN: the spec has no code for an
            // unknown endpoint, and UNSUPPORTED says what happened.
            not_found(Code::Unsupported, format!("no such endpoint: /v2/{rest}")).into_response()
        }
        Some(route) => {
            match dispatch(&state, &method, route, &query, &tags, &headers, body).await {
                Ok(r) => r,
                Err(e) => e.into_response(),
            }
        }
    };
    let mut resp = resp;
    resp.headers_mut().insert(
        "docker-distribution-api-version",
        HeaderValue::from_static(API_VERSION),
    );
    // Behind a proxy (--trust-forwarded-headers), Locations name the public URL.
    if auth::uses_forwarded_base(&state)
        && let Some(path) = resp
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .filter(|l| l.starts_with('/'))
    {
        let absolute = format!("{}{path}", auth::base_url(&state, &headers));
        resp.headers_mut().insert(header::LOCATION, hv(&absolute));
    }
    let status = resp.status().as_u16().to_string();
    metrics::counter!("akb_http_requests_total", "route" => label, "method" => method.to_string(), "status" => status.clone()).increment(1);
    metrics::histogram!("akb_http_request_duration_seconds", "route" => label, "method" => method.to_string(), "status" => status)
        .record(start.elapsed().as_secs_f64());
    resp
}

fn is_write(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

async fn dispatch(
    state: &Arc<AppState>,
    method: &Method,
    route: Route,
    q: &HashMap<String, String>,
    tag_params: &[String],
    headers: &HeaderMap,
    body: Body,
) -> Result<Response> {
    let write = is_write(method);
    if write && state.config.read_only {
        return Err(RegistryError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            Code::Unsupported,
            "this registry is read-only",
        ));
    }
    let needs_auth = (write && state.auth_enabled()) || state.config.private;
    let mut principal: Option<Principal> = None;
    if needs_auth {
        principal = match route.name() {
            Some(name) => {
                let action = if write { Action::Push } else { Action::Pull };
                auth::require(state, headers, action, name)?
            }
            None => {
                // `/v2/` and `_catalog`: any valid credential (the catalog is then filtered).
                let p = state.auth.principal(headers);
                if p.is_none() {
                    let scope = (route == Route::Catalog).then_some("registry:catalog:*");
                    return Err(auth::challenge(state, headers, scope));
                }
                p
            }
        };
    }
    if let Some(name) = route.name()
        && !is_valid_repository(name)
    {
        return Err(bad(
            Code::NameInvalid,
            format!("invalid repository name {name:?}"),
        ));
    }
    let unsupported = || {
        Err(RegistryError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            Code::Unsupported,
            format!("{method} is not supported here"),
        ))
    };
    match route {
        Route::Base => match *method {
            Method::GET | Method::HEAD => {
                Ok((StatusCode::OK, axum::Json(json!({}))).into_response())
            }
            _ => unsupported(),
        },
        Route::Catalog => match *method {
            Method::GET => catalog(state, principal.as_ref(), q).await,
            _ => unsupported(),
        },
        Route::Tags(name) => match *method {
            Method::GET => tags_list(state, &name, q).await,
            _ => unsupported(),
        },
        Route::Manifest(name, reference) => match *method {
            Method::GET => manifest_get(state, &name, &reference, headers, false).await,
            Method::HEAD => manifest_get(state, &name, &reference, headers, true).await,
            Method::PUT => {
                let push = ManifestPush {
                    principal: principal.as_ref(),
                    tag_params,
                    headers,
                };
                manifest_put(state, &name, &reference, push, body).await
            }
            Method::DELETE => manifest_delete(state, &name, &reference).await,
            _ => unsupported(),
        },
        Route::Blob(name, digest) => match *method {
            Method::GET => blob_get(state, &name, &digest, headers, false).await,
            Method::HEAD => blob_get(state, &name, &digest, headers, true).await,
            Method::DELETE => blob_delete(state, &name, &digest).await,
            _ => unsupported(),
        },
        Route::UploadStart(name) => match *method {
            Method::POST => upload_start(state, principal.as_ref(), &name, q, headers, body).await,
            _ => unsupported(),
        },
        Route::Upload(name, id) => match *method {
            Method::GET => upload_status(state, &name, &id).await,
            Method::PATCH => upload_patch(state, &name, &id, headers, body).await,
            Method::PUT => upload_put(state, &name, &id, q, headers, body).await,
            Method::DELETE => upload_cancel(state, &name, &id).await,
            _ => unsupported(),
        },
        Route::Referrers(name, digest) => match *method {
            Method::GET => referrers(state, &name, &digest, q).await,
            _ => unsupported(),
        },
    }
}

/// `n` and `last` pagination over a sorted list; returns the page and the `Link` to the next.
fn paginate(
    items: Vec<String>,
    q: &HashMap<String, String>,
    path: &str,
) -> Result<(Vec<String>, Option<String>)> {
    let last = q.get("last").cloned();
    let mut items: Vec<String> = match &last {
        Some(l) => items.into_iter().filter(|t| t > l).collect(),
        None => items,
    };
    let Some(n) = q.get("n") else {
        return Ok((items, None));
    };
    let n: usize = n.parse().map_err(|_| {
        bad(
            Code::Unsupported,
            format!("n={n:?} is not a non-negative integer"),
        )
    })?;
    if items.len() > n {
        items.truncate(n);
        let link = items.last().map(|l| {
            let enc = percent_encoding::utf8_percent_encode(l, percent_encoding::NON_ALPHANUMERIC);
            format!("<{path}?n={n}&last={enc}>; rel=\"next\"")
        });
        return Ok((items, link));
    }
    Ok((items, None))
}

async fn catalog(
    state: &AppState,
    principal: Option<&Principal>,
    q: &HashMap<String, String>,
) -> Result<Response> {
    let mut repos = state.storage.repositories().await?;
    if state.config.private
        && let Some(p) = principal
    {
        repos.retain(|r| p.access().lists(r));
    }
    let (page, link) = paginate(repos, q, "/v2/_catalog")?;
    let mut resp = axum::Json(json!({"repositories": page})).into_response();
    if let Some(l) = link {
        resp.headers_mut().insert(header::LINK, hv(&l));
    }
    Ok(resp)
}

async fn tags_list(state: &AppState, name: &str, q: &HashMap<String, String>) -> Result<Response> {
    let Some(tags) = state.storage.tags(name).await? else {
        return Err(not_found(
            Code::NameUnknown,
            format!("repository {name} is not known"),
        ));
    };
    let (page, link) = paginate(tags, q, &format!("/v2/{name}/tags/list"))?;
    let mut resp = axum::Json(json!({"name": name, "tags": page})).into_response();
    if let Some(l) = link {
        resp.headers_mut().insert(header::LINK, hv(&l));
    }
    Ok(resp)
}

/// Resolve a manifest reference (tag or digest) to a digest.
async fn resolve_reference(state: &AppState, name: &str, reference: &str) -> Result<Digest> {
    if reference.contains(':') {
        return parse_digest(reference);
    }
    if !is_valid_tag(reference) {
        return Err(not_found(
            Code::ManifestUnknown,
            format!("invalid tag {reference:?}"),
        ));
    }
    state
        .storage
        .tag_get(name, reference)
        .await?
        .ok_or_else(|| {
            not_found(
                Code::ManifestUnknown,
                format!("manifest {name}:{reference} is not known"),
            )
        })
}

/// `true` when the request's `Accept` headers admit `media_type`: no `Accept` (or no media
/// range in it), or a non-zero quality from the most specific matching range
/// ([`crate::accept::admits`]).
pub fn accepts(headers: &HeaderMap, media_type: &str) -> bool {
    crate::accept::admits(headers, media_type)
}

/// `GET`/`HEAD` a manifest. The stored bytes are served as they were pushed; this registry
/// never converts between manifest formats, so when the client's `Accept` excludes the stored
/// media type the answer is `404 MANIFEST_UNKNOWN` (the distribution-spec defines no `406`
/// error code, and the reference registry answers the same way), and a request without
/// `Accept` gets the stored bytes.
async fn manifest_get(
    state: &AppState,
    name: &str,
    reference: &str,
    headers: &HeaderMap,
    head: bool,
) -> Result<Response> {
    let d = resolve_reference(state, name, reference).await?;
    let (media_type, bytes) = state.storage.manifest_get(name, &d).await?.ok_or_else(|| {
        not_found(
            Code::ManifestUnknown,
            format!("manifest {name}@{d} is not known"),
        )
    })?;
    if !accepts(headers, &media_type) {
        return Err(not_found(
            Code::ManifestUnknown,
            format!("manifest {name}@{d} is {media_type}, which the Accept header does not admit"),
        )
        .detail(json!({"mediaType": media_type})));
    }
    metrics::counter!("akb_manifest_pulls_total").increment(u64::from(!head));
    let mut resp = if head {
        Response::new(Body::empty())
    } else {
        metrics::counter!("akb_blob_bytes_out_total").increment(bytes.len() as u64);
        Response::new(Body::from(bytes.clone()))
    };
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, hv(&media_type));
    h.insert(header::CONTENT_LENGTH, hv(&bytes.len().to_string()));
    h.insert("docker-content-digest", hv(&d.to_string()));
    Ok(resp)
}

/// Read a request body into memory, refusing more than `limit` bytes.
async fn read_limited(body: Body, limit: usize) -> Result<Bytes> {
    let mut out = Vec::new();
    let mut s = body.into_data_stream();
    while let Some(chunk) = s.next().await {
        let chunk = chunk.map_err(|e| bad(Code::ManifestInvalid, format!("read body: {e}")))?;
        if out.len() + chunk.len() > limit {
            return Err(RegistryError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                Code::SizeInvalid,
                format!("manifest exceeds {limit} bytes"),
            ));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out.into())
}

fn content_type(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
}

/// `--bundle-digest sha512`: an AI-XF bundle manifest and its bundle layer are addressed with
/// sha512.
fn check_bundle_digest(state: &AppState, digest: &Digest, m: &ImageManifest) -> Result<()> {
    if state.config.bundle_digest != BundleDigest::Sha512 {
        return Ok(());
    }
    let layer = m.bundle_layer().map(|l| &l.digest);
    let weak: Vec<String> = std::iter::once(("manifest", Some(digest)))
        .chain(std::iter::once(("bundle layer", layer)))
        .filter_map(|(what, d)| {
            let d = d?;
            (d.algorithm() != Algorithm::Sha512).then(|| format!("{what} {d}"))
        })
        .collect();
    if weak.is_empty() {
        return Ok(());
    }
    Err(bad(
        Code::ManifestInvalid,
        format!(
            "this registry requires sha512 digests for AI-XF bundles (--bundle-digest sha512), got {}; `akb push` uses sha512 by default",
            weak.join(" and ")
        ),
    )
    .detail(json!({
        "policy": "bundle-digest sha512",
        "manifest_digest": digest.to_string(),
        "layer_digest": layer.map(ToString::to_string),
    })))
}

/// `true` for layer descriptors that registries need not hold (non-distributable layers).
fn is_foreign(d: &Descriptor) -> bool {
    d.media_type.contains("nondistributable") || d.media_type.contains(".foreign.")
}

/// Who pushes a manifest, and how.
struct ManifestPush<'a> {
    /// The authenticated pusher (`None` without tokens).
    principal: Option<&'a Principal>,
    /// `?tag=` parameters.
    tag_params: &'a [String],
    /// Request headers.
    headers: &'a HeaderMap,
}

/// A refused AI-XF bundle push must not leave a repository behind: when `name` holds no
/// manifest, the blob links this manifest would have used are removed again.
async fn unlink_refused(state: &AppState, name: &str, m: &ImageManifest) -> Result<()> {
    if !state.storage.manifests(name).await?.is_empty() {
        return Ok(());
    }
    for d in std::iter::once(&m.config).chain(m.layers.iter()) {
        state.storage.unlink_blob(name, &d.digest).await?;
    }
    Ok(())
}

async fn manifest_put(
    state: &Arc<AppState>,
    name: &str,
    reference: &str,
    push: ManifestPush<'_>,
    body: Body,
) -> Result<Response> {
    let ManifestPush {
        principal,
        tag_params,
        headers,
    } = push;
    let bytes = read_limited(body, MAX_MANIFEST_BYTES).await?;
    // Garbage collection must not sweep the blobs checked below before the manifest is
    // stored.
    let _gc = state.gc_lock.read().await;
    if let Some(t) = tag_params.iter().find(|t| !is_valid_tag(t)) {
        return Err(bad(
            Code::ManifestInvalid,
            format!("invalid tag parameter {t:?}"),
        ));
    }
    let by_digest = reference.contains(':');
    let mut digest = if by_digest {
        let want = parse_digest(reference)?;
        let got = Digest::of(want.algorithm(), &bytes);
        if got != want {
            return Err(bad(
                Code::DigestInvalid,
                format!("manifest hashes to {got}, not {want}"),
            ));
        }
        want
    } else {
        if !is_valid_tag(reference) {
            return Err(bad(
                Code::ManifestInvalid,
                format!("invalid tag {reference:?}"),
            ));
        }
        Digest::sha256(&bytes)
    };
    let json: Value = serde_json::from_slice(&bytes)
        .map_err(|e| bad(Code::ManifestInvalid, format!("manifest is not JSON: {e}")))?;
    let declared = json.get("mediaType").and_then(Value::as_str);
    let media_type = match (content_type(headers), declared) {
        (Some(ct), Some(d)) if ct != d => {
            return Err(bad(
                Code::ManifestInvalid,
                format!("Content-Type {ct} does not match the manifest's mediaType {d}"),
            ));
        }
        (Some(ct), _) => ct,
        (None, Some(d)) => d.to_string(),
        (None, None) => {
            return Err(bad(
                Code::ManifestInvalid,
                "no Content-Type and no mediaType in the manifest",
            ));
        }
    };
    if json.get("schemaVersion").and_then(Value::as_u64) != Some(2) {
        return Err(bad(Code::ManifestInvalid, "schemaVersion must be 2"));
    }
    let subject: Option<Digest>;
    let mut aixf: Option<ImageManifest> = None;
    match media_type.as_str() {
        MEDIA_TYPE_IMAGE_MANIFEST | MEDIA_TYPE_DOCKER_MANIFEST => {
            let m: ImageManifest = serde_json::from_value(json)
                .map_err(|e| bad(Code::ManifestInvalid, format!("image manifest: {e}")))?;
            let mut missing = vec![];
            for d in std::iter::once(&m.config).chain(m.layers.iter()) {
                if !is_foreign(d) && !state.storage.blob_linked(name, &d.digest).await? {
                    missing.push(d.digest.to_string());
                }
            }
            if !missing.is_empty() {
                return Err(bad(
                    Code::ManifestBlobUnknown,
                    format!("blobs not in {name}: {}", missing.join(", ")),
                )
                .detail(json!({"missing": missing})));
            }
            subject = m.subject.as_ref().map(|s| s.digest.clone());
            if m.is_aixf_bundle() {
                if !by_digest && let Some(layer) = m.bundle_layer() {
                    // A bundle pushed by tag is addressed with its layer's algorithm, so a
                    // sha512 bundle keeps its sha512 digest (as `oras copy` expects).
                    digest = Digest::of(layer.digest.algorithm(), &bytes);
                }
                if let Err(e) = check_bundle_digest(state, &digest, &m) {
                    unlink_refused(state, name, &m).await?;
                    return Err(e);
                }
                aixf = Some(m);
            }
        }
        MEDIA_TYPE_IMAGE_INDEX | MEDIA_TYPE_DOCKER_MANIFEST_LIST => {
            let ix: ImageIndex = serde_json::from_value(json)
                .map_err(|e| bad(Code::ManifestInvalid, format!("image index: {e}")))?;
            let mut missing = vec![];
            for d in &ix.manifests {
                if state.storage.manifest_get(name, &d.digest).await?.is_none() {
                    missing.push(d.digest.to_string());
                }
            }
            if !missing.is_empty() {
                return Err(bad(
                    Code::ManifestBlobUnknown,
                    format!("manifests not in {name}: {}", missing.join(", ")),
                )
                .detail(json!({"missing": missing})));
            }
            subject = ix.subject.as_ref().map(|s| s.digest.clone());
        }
        other => {
            return Err(bad(
                Code::ManifestInvalid,
                format!("unsupported manifest media type {other}"),
            ));
        }
    }
    // The tags this push sets: the reference when it is a tag, plus `?tag=` parameters
    // (OCI-Tag); the bundle index records the first.
    let mut new_tags: Vec<&str> = vec![];
    if !by_digest {
        new_tags.push(reference);
    }
    for t in tag_params {
        if !new_tags.contains(&t.as_str()) {
            new_tags.push(t);
        }
    }
    let auth = &state.auth;
    let may_push = move |repo: &str| {
        !auth.enabled() || principal.is_some_and(|p| auth.credential_allows(p, Action::Push, repo))
    };
    let candidate = match &aixf {
        Some(m) => {
            let admitted = state
                .federation
                .admit(
                    state.storage.as_ref(),
                    name,
                    &new_tags,
                    &digest,
                    m,
                    &may_push,
                )
                .await;
            match admitted {
                Ok(c) => Some(c),
                Err(r) => {
                    unlink_refused(state, name, m).await?;
                    return Err(bad(Code::ManifestInvalid, r.message).detail(r.detail));
                }
            }
        }
        None => None,
    };
    state
        .storage
        .manifest_put(name, &digest, &media_type, bytes.clone())
        .await?;
    if let Some(s) = &subject {
        state.storage.referrer_add(name, s, &digest).await?;
    }
    for t in &new_tags {
        state.storage.tag_put(name, t, &digest).await?;
        state
            .federation
            .tag_moved(state.storage.as_ref(), name, t, &digest)
            .await;
    }
    // A concurrent push may have taken the namespace since admission: then this bundle is
    // stored in its repository but not held (commit logs why).
    if let Some(c) = candidate {
        let _ = state
            .federation
            .commit(state.storage.as_ref(), c, &may_push)
            .await;
    }
    if aixf.is_some() && state.config.attach_reports {
        let subject = Descriptor::new(media_type.clone(), digest.clone(), bytes.len() as u64);
        match crate::reports::attach_report(state, name, &subject).await {
            Ok(Some(d)) => {
                tracing::info!(repository = %name, subject = %digest, report = %d, "validation report attached")
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(repository = %name, subject = %digest, error = %e, "validation report not attached")
            }
        }
    }
    metrics::counter!("akb_manifest_pushes_total").increment(1);
    metrics::counter!("akb_blob_bytes_in_total").increment(bytes.len() as u64);
    let mut resp = StatusCode::CREATED.into_response();
    let h = resp.headers_mut();
    h.insert(
        header::LOCATION,
        hv(&format!("/v2/{name}/manifests/{digest}")),
    );
    h.insert("docker-content-digest", hv(&digest.to_string()));
    if let Some(s) = subject.filter(|_| !state.config.disable_referrers_api) {
        h.insert("oci-subject", hv(&s.to_string()));
    }
    if by_digest && !tag_params.is_empty() {
        h.insert("oci-tag", hv(&new_tags.join(", ")));
    }
    Ok(resp)
}

async fn manifest_delete(state: &Arc<AppState>, name: &str, reference: &str) -> Result<Response> {
    if !reference.contains(':') {
        if !state.storage.tag_delete(name, reference).await? {
            return Err(not_found(
                Code::ManifestUnknown,
                format!("tag {name}:{reference} is not known"),
            ));
        }
        state
            .federation
            .forget_tag(state.storage.as_ref(), name, reference)
            .await;
        return Ok(StatusCode::ACCEPTED.into_response());
    }
    let d = parse_digest(reference)?;
    let Some((_, bytes)) = state.storage.manifest_get(name, &d).await? else {
        return Err(not_found(
            Code::ManifestUnknown,
            format!("manifest {name}@{d} is not known"),
        ));
    };
    if let Some(s) = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| {
            v.get("subject")?
                .get("digest")?
                .as_str()
                .map(str::to_string)
        })
        .and_then(|s| Digest::parse(&s).ok())
    {
        state.storage.referrer_remove(name, &s, &d).await?;
    }
    state.storage.manifest_delete(name, &d).await?;
    let dropped = state
        .federation
        .forget_manifest(state.storage.as_ref(), name, &d)
        .await;
    // Garbage collection must not sweep the unpacked entry of the fallback half-way.
    let _gc = state.gc_lock.read().await;
    for ns in dropped {
        state
            .federation
            .fall_back(state.storage.as_ref(), name, &ns)
            .await;
    }
    Ok(StatusCode::ACCEPTED.into_response())
}

/// Parse `Range: bytes=a-b`, `bytes=a-` or `bytes=-n` against a blob of `size` bytes.
/// `Ok(None)` when there is no usable header; `Err(())` when the range is unsatisfiable.
#[allow(clippy::result_unit_err)]
pub fn parse_range(h: Option<&str>, size: u64) -> std::result::Result<Option<(u64, u64)>, ()> {
    let Some(spec) = h.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return Ok(None);
    };
    if spec.contains(',') {
        return Ok(None);
    }
    let (a, b) = spec.split_once('-').ok_or(())?;
    let (a, b) = (a.trim(), b.trim());
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().map_err(|_| ())?;
        if n == 0 || size == 0 {
            return Err(());
        }
        (size.saturating_sub(n), size - 1)
    } else {
        let start: u64 = a.parse().map_err(|_| ())?;
        let end: u64 = if b.is_empty() {
            size.saturating_sub(1)
        } else {
            b.parse().map_err(|_| ())?
        };
        (start, end.min(size.saturating_sub(1)))
    };
    if start >= size || end < start {
        return Err(());
    }
    Ok(Some((start, end)))
}

async fn blob_get(
    state: &AppState,
    name: &str,
    digest: &str,
    headers: &HeaderMap,
    head: bool,
) -> Result<Response> {
    let d = parse_digest(digest)?;
    if !state.storage.blob_linked(name, &d).await? {
        return Err(not_found(
            Code::BlobUnknown,
            format!("blob {d} is not in {name}"),
        ));
    }
    let size = state
        .storage
        .blob_size(&d)
        .await?
        .ok_or_else(|| not_found(Code::BlobUnknown, format!("blob {d} is missing")))?;
    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let range = match parse_range(range_header, size) {
        Ok(r) => r,
        Err(()) => {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{size}"))],
            )
                .into_response());
        }
    };
    let (status, len) = match range {
        Some((s, e)) => (StatusCode::PARTIAL_CONTENT, e - s + 1),
        None => (StatusCode::OK, size),
    };
    let body = if head {
        Body::empty()
    } else {
        let stream = state
            .storage
            .blob_stream(&d, range)
            .await?
            .ok_or_else(|| not_found(Code::BlobUnknown, format!("blob {d} is missing")))?;
        metrics::counter!("akb_blob_bytes_out_total").increment(len);
        metrics::counter!("akb_blob_pulls_total").increment(1);
        Body::from_stream(stream)
    };
    let mut resp = Response::new(body);
    *resp.status_mut() = status;
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(header::CONTENT_LENGTH, hv(&len.to_string()));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert("docker-content-digest", hv(&d.to_string()));
    if let Some((s, e)) = range {
        h.insert(header::CONTENT_RANGE, hv(&format!("bytes {s}-{e}/{size}")));
    }
    Ok(resp)
}

async fn blob_delete(state: &AppState, name: &str, digest: &str) -> Result<Response> {
    let d = parse_digest(digest)?;
    if !state.storage.unlink_blob(name, &d).await? {
        return Err(not_found(
            Code::BlobUnknown,
            format!("blob {d} is not in {name}"),
        ));
    }
    Ok(StatusCode::ACCEPTED.into_response())
}

fn upload_location(name: &str, id: &str) -> String {
    format!("/v2/{name}/blobs/uploads/{id}")
}

fn upload_range(size: u64) -> String {
    format!("0-{}", size.saturating_sub(1))
}

fn upload_accepted(status: StatusCode, name: &str, id: &str, size: u64) -> Response {
    let mut resp = status.into_response();
    let h = resp.headers_mut();
    h.insert(header::LOCATION, hv(&upload_location(name, id)));
    h.insert(header::RANGE, hv(&upload_range(size)));
    h.insert("docker-upload-uuid", hv(id));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
    resp
}

fn blob_created(name: &str, d: &Digest) -> Response {
    let mut resp = StatusCode::CREATED.into_response();
    let h = resp.headers_mut();
    h.insert(header::LOCATION, hv(&format!("/v2/{name}/blobs/{d}")));
    h.insert("docker-content-digest", hv(&d.to_string()));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
    resp
}

async fn new_session(state: &AppState, name: &str, algorithm: Algorithm) -> Result<String> {
    let id = state.storage.upload_create(name).await?;
    *state.upload_progress(&id).lock().await = crate::state::UploadProgress {
        hasher: Some(algorithm.hasher()),
    };
    Ok(id)
}

/// `true` when the principal may read `repo` (anything when the registry is not private).
fn may_read(state: &AppState, principal: Option<&Principal>, repo: &str) -> bool {
    !state.config.private || principal.is_some_and(|p| p.access().allows(Action::Pull, repo))
}

async fn upload_start(
    state: &Arc<AppState>,
    principal: Option<&Principal>,
    name: &str,
    q: &HashMap<String, String>,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response> {
    if let Some(m) = q.get("mount") {
        let d = parse_digest(m)?;
        let _gc = state.gc_lock.read().await;
        // A mount the principal could not read from falls back to an upload session.
        let source_has = match q.get("from") {
            Some(from) if is_valid_repository(from) && may_read(state, principal, from) => {
                state.storage.blob_linked(from, &d).await?
            }
            Some(_) => false,
            None => {
                let anywhere = !state.config.private
                    || principal.is_some_and(|p| p.access().pulls_everything());
                anywhere && state.storage.blob_size(&d).await?.is_some()
            }
        };
        if source_has && state.storage.blob_size(&d).await?.is_some() {
            state.storage.link_blob(name, &d).await?;
            metrics::counter!("akb_blob_mounts_total").increment(1);
            return Ok(blob_created(name, &d));
        }
    }
    // end-4c: `digest-algorithm` picks the running hash (a monolithic POST's digest does too).
    let mut algorithm = match q.get("digest-algorithm") {
        Some(a) => Algorithm::parse(a).ok_or_else(|| {
            bad(
                Code::DigestInvalid,
                format!("unsupported digest-algorithm {a:?} (sha256 or sha512)"),
            )
        })?,
        None => Algorithm::Sha256,
    };
    if let Some(d) = q.get("digest").and_then(|d| Digest::parse(d).ok()) {
        algorithm = d.algorithm();
    }
    let id = new_session(state, name, algorithm).await?;
    if let Some(dg) = q.get("digest") {
        let d = match parse_digest(dg) {
            Ok(d) => d,
            Err(e) => {
                state.storage.upload_delete(name, &id).await?;
                state.upload_done(&id);
                return Err(e);
            }
        };
        let res = append(state, name, &id, headers, body, None).await;
        if let Err(e) = res {
            state.storage.upload_delete(name, &id).await?;
            state.upload_done(&id);
            return Err(e);
        }
        return finalize(state, name, &id, &d).await;
    }
    Ok(upload_accepted(StatusCode::ACCEPTED, name, &id, 0))
}

fn upload_unknown(name: &str, id: &str) -> RegistryError {
    not_found(
        Code::BlobUploadUnknown,
        format!("upload {id} is not known in {name}"),
    )
}

/// The session's size; `404 BLOB_UPLOAD_UNKNOWN` when it does not exist or has been idle for
/// longer than `--upload-ttl` (it is then deleted).
async fn session_size(state: &AppState, name: &str, id: &str) -> Result<u64> {
    let status = state
        .storage
        .upload_status(name, id)
        .await?
        .ok_or_else(|| upload_unknown(name, id))?;
    let idle = SystemTime::now()
        .duration_since(status.updated)
        .unwrap_or_default();
    if idle > state.config.upload_ttl {
        state.storage.upload_delete(name, id).await?;
        state.upload_done(id);
        metrics::counter!("akb_upload_sessions_expired_total").increment(1);
        return Err(upload_unknown(name, id));
    }
    Ok(status.size)
}

/// Delete upload sessions idle for longer than `--upload-ttl`; returns how many.
pub async fn reap_uploads(state: &AppState) -> std::io::Result<usize> {
    let now = SystemTime::now();
    let mut reaped = 0;
    for s in state.storage.upload_sessions().await? {
        let idle = now.duration_since(s.updated).unwrap_or_default();
        if idle <= state.config.upload_ttl {
            continue;
        }
        // Skip sessions with a request in flight.
        let progress = state.upload_progress(&s.id);
        let Ok(_busy) = progress.try_lock() else {
            continue;
        };
        if state.storage.upload_delete(&s.repo, &s.id).await? {
            reaped += 1;
        }
        state.upload_done(&s.id);
    }
    metrics::counter!("akb_upload_sessions_expired_total").increment(reaped as u64);
    Ok(reaped)
}

async fn upload_status(state: &AppState, name: &str, id: &str) -> Result<Response> {
    let size = session_size(state, name, id).await?;
    Ok(upload_accepted(StatusCode::NO_CONTENT, name, id, size))
}

/// Parse `Content-Range: <start>-<end>` (also accepting a `bytes ` prefix and `/total`).
fn content_range(headers: &HeaderMap) -> Option<std::result::Result<(u64, u64), ()>> {
    let v = headers.get(header::CONTENT_RANGE)?.to_str().ok()?.trim();
    let v = v.strip_prefix("bytes ").unwrap_or(v);
    let v = v.split('/').next().unwrap_or(v);
    let parse = || -> Option<(u64, u64)> {
        let (a, b) = v.split_once('-')?;
        let (a, b): (u64, u64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        (b >= a).then_some((a, b))
    };
    Some(parse().ok_or(()))
}

/// What the metered request body saw: the running hash, the byte count, and the reason it
/// stopped early (a client error rather than a storage one).
struct Meter {
    hasher: Option<akb_oci::digest::Hasher>,
    written: u64,
    failure: Option<RegistryError>,
}

/// The request body as a [`ByteStream`] that hashes, counts, and fails (recording why in the
/// meter) when it exceeds `limit` bytes or does not have exactly `expected` bytes.
fn metered(
    body: Body,
    meter: Arc<Mutex<Meter>>,
    limit: u64,
    max: u64,
    expected: Option<u64>,
) -> ByteStream {
    let fail = move |m: &Arc<Mutex<Meter>>, e: RegistryError| {
        let msg = e.message().to_string();
        if let Ok(mut g) = m.lock() {
            g.failure = Some(e);
        }
        std::io::Error::other(msg)
    };
    Box::pin(futures_util::stream::unfold(
        Some(body.into_data_stream()),
        move |inner| {
            let m = meter.clone();
            async move {
                let mut inner = inner?;
                let next = inner.next().await;
                let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
                match next {
                    Some(Ok(chunk)) => {
                        let len = chunk.len() as u64;
                        if g.written + len > limit {
                            drop(g);
                            let e = RegistryError::new(
                                StatusCode::PAYLOAD_TOO_LARGE,
                                Code::SizeInvalid,
                                format!("blob exceeds the {max}-byte limit"),
                            );
                            return Some((Err(fail(&m, e)), None));
                        }
                        if let Some(exp) = expected
                            && g.written + len > exp
                        {
                            drop(g);
                            let e = bad(
                                Code::SizeInvalid,
                                format!("more than the {exp} bytes of Content-Range were sent"),
                            );
                            return Some((Err(fail(&m, e)), None));
                        }
                        if let Some(h) = g.hasher.as_mut() {
                            h.update(&chunk);
                        }
                        g.written += len;
                        Some((Ok(chunk), Some(inner)))
                    }
                    Some(Err(e)) => {
                        drop(g);
                        let e = bad(Code::BlobUploadInvalid, format!("read body: {e}"));
                        Some((Err(fail(&m, e)), None))
                    }
                    None => match expected {
                        Some(exp) if g.written != exp => {
                            let written = g.written;
                            drop(g);
                            let e = bad(
                                Code::SizeInvalid,
                                format!("Content-Range covers {exp} bytes but {written} were sent"),
                            );
                            Some((Err(fail(&m, e)), None))
                        }
                        _ => None,
                    },
                }
            }
        },
    ))
}

/// Stream a request body onto the end of an upload session, enforcing `Content-Range`
/// ordering (`416` when the chunk does not start at the current offset) and the size limit.
/// The storage appends all or nothing, so on any failure the session is unchanged.
async fn append(
    state: &AppState,
    name: &str,
    id: &str,
    headers: &HeaderMap,
    body: Body,
    range: Option<(u64, u64)>,
) -> Result<u64> {
    let progress = state.upload_progress(id);
    let mut progress = progress.lock().await;
    let start = session_size(state, name, id).await?;
    if let Some((a, _)) = range
        && a != start
    {
        return Err(RegistryError::new(
            StatusCode::RANGE_NOT_SATISFIABLE,
            Code::BlobUploadInvalid,
            format!("chunk starts at {a} but the upload has {start} bytes"),
        )
        .header(header::LOCATION, &upload_location(name, id))
        .header(header::RANGE, &upload_range(start))
        .header(header::HeaderName::from_static("docker-upload-uuid"), id));
    }
    let declared_len = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if let (Some((a, b)), Some(len)) = (range, declared_len)
        && b - a + 1 != len
    {
        return Err(bad(
            Code::BlobUploadInvalid,
            format!("Content-Range {a}-{b} does not match Content-Length {len}"),
        ));
    }
    let max = state.config.max_blob_size;
    let meter = Arc::new(Mutex::new(Meter {
        hasher: progress.hasher.clone(),
        written: 0,
        failure: None,
    }));
    let stream = metered(
        body,
        meter.clone(),
        max.saturating_sub(start),
        max,
        range.map(|(a, b)| b - a + 1),
    );
    let res = state.storage.upload_append(name, id, stream).await;
    let mut m = meter.lock().unwrap_or_else(|e| e.into_inner());
    match res {
        Ok(size) => {
            progress.hasher = m.hasher.take();
            metrics::counter!("akb_blob_bytes_in_total").increment(m.written);
            Ok(size)
        }
        Err(e) => Err(m.failure.take().unwrap_or_else(|| e.into())),
    }
}

async fn upload_patch(
    state: &AppState,
    name: &str,
    id: &str,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response> {
    let range = match content_range(headers) {
        Some(Ok(r)) => Some(r),
        Some(Err(())) => {
            return Err(RegistryError::new(
                StatusCode::RANGE_NOT_SATISFIABLE,
                Code::BlobUploadInvalid,
                "malformed Content-Range",
            ));
        }
        None => None,
    };
    let size = append(state, name, id, headers, body, range).await?;
    Ok(upload_accepted(StatusCode::ACCEPTED, name, id, size))
}

async fn upload_put(
    state: &AppState,
    name: &str,
    id: &str,
    q: &HashMap<String, String>,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response> {
    session_size(state, name, id).await?;
    let range = match content_range(headers) {
        Some(Ok(r)) => Some(r),
        Some(Err(())) => {
            return Err(RegistryError::new(
                StatusCode::RANGE_NOT_SATISFIABLE,
                Code::BlobUploadInvalid,
                "malformed Content-Range",
            ));
        }
        None => None,
    };
    let d = q
        .get("digest")
        .ok_or_else(|| {
            bad(
                Code::DigestInvalid,
                "the digest query parameter is required",
            )
        })
        .and_then(|s| parse_digest(s))?;
    append(state, name, id, headers, body, range).await?;
    finalize(state, name, id, &d).await
}

/// Verify the session's digest and move it into the blob store.
async fn finalize(state: &AppState, name: &str, id: &str, want: &Digest) -> Result<Response> {
    let progress = state.upload_progress(id);
    let progress = progress.lock().await;
    let size = session_size(state, name, id).await?;
    let actual = match &progress.hasher {
        Some(h) if h.algorithm() == want.algorithm() => h.clone().finish(),
        _ => {
            state
                .storage
                .upload_digest(name, id, want.algorithm())
                .await?
        }
    };
    if actual != *want {
        state.storage.upload_delete(name, id).await?;
        drop(progress);
        state.upload_done(id);
        return Err(bad(
            Code::DigestInvalid,
            format!("uploaded content hashes to {actual}, not {want}"),
        ));
    }
    if size > state.config.max_blob_size {
        return Err(RegistryError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            Code::SizeInvalid,
            "blob too large",
        ));
    }
    {
        let _gc = state.gc_lock.read().await;
        state.storage.upload_commit(name, id, want).await?;
    }
    drop(progress);
    state.upload_done(id);
    metrics::counter!("akb_blob_pushes_total").increment(1);
    Ok(blob_created(name, want))
}

async fn upload_cancel(state: &AppState, name: &str, id: &str) -> Result<Response> {
    let progress = state.upload_progress(id);
    let progress = progress.lock().await;
    if !state.storage.upload_delete(name, id).await? {
        drop(progress);
        state.upload_done(id);
        return Err(upload_unknown(name, id));
    }
    drop(progress);
    state.upload_done(id);
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// The referrers of `subject` in `repo` as referrers-list descriptors (`artifactType`, else
/// the config media type; the manifest's annotations), optionally of one artifact type.
pub async fn referrer_list(
    state: &AppState,
    repo: &str,
    subject: &Digest,
    artifact_type: Option<&str>,
) -> std::io::Result<Vec<Descriptor>> {
    let mut out = vec![];
    for d in state.storage.referrers(repo, subject).await? {
        let Some((media_type, bytes)) = state.storage.manifest_get(repo, &d).await? else {
            continue;
        };
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let found_type = v
            .get("artifactType")
            .and_then(Value::as_str)
            .or_else(|| v.get("config")?.get("mediaType")?.as_str())
            .map(str::to_string);
        if let Some(f) = artifact_type
            && found_type.as_deref() != Some(f)
        {
            continue;
        }
        let mut desc = Descriptor::new(media_type, d.clone(), bytes.len() as u64);
        desc.artifact_type = found_type;
        desc.annotations = v
            .get("annotations")
            .and_then(|a| serde_json::from_value(a.clone()).ok());
        out.push(desc);
    }
    Ok(out)
}

async fn referrers(
    state: &AppState,
    name: &str,
    digest: &str,
    q: &HashMap<String, String>,
) -> Result<Response> {
    if state.config.disable_referrers_api {
        return Err(not_found(
            Code::Unsupported,
            "the referrers API is disabled (--disable-referrers-api); use the referrers tag schema",
        ));
    }
    let subject = parse_digest(digest)?;
    let filter = q.get("artifactType").filter(|t| !t.is_empty());
    let out = referrer_list(state, name, &subject, filter.map(String::as_str)).await?;
    let body = serde_json::to_vec(&ImageIndex::of(out)).map_err(RegistryError::internal)?;
    let mut resp = Response::new(Body::from(body));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(MEDIA_TYPE_IMAGE_INDEX),
    );
    if filter.is_some() {
        resp.headers_mut().insert(
            "oci-filters-applied",
            HeaderValue::from_static("artifactType"),
        );
    }
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        assert_eq!(Route::parse(""), Some(Route::Base));
        assert_eq!(
            Route::parse("kb/payments/manifests/v1"),
            Some(Route::Manifest("kb/payments".into(), "v1".into()))
        );
        assert_eq!(
            Route::parse("a/blobs/blobs/uploads/"),
            Some(Route::UploadStart("a/blobs".into()))
        );
        assert_eq!(
            Route::parse("a/blobs/uploads/abc-1"),
            Some(Route::Upload("a".into(), "abc-1".into()))
        );
        assert_eq!(
            Route::parse("a/b/tags/list"),
            Some(Route::Tags("a/b".into()))
        );
        assert_eq!(
            Route::parse("a/referrers/sha256:00"),
            Some(Route::Referrers("a".into(), "sha256:00".into()))
        );
        assert_eq!(
            Route::parse("a/manifests/blobs"),
            Some(Route::Manifest("a".into(), "blobs".into()))
        );
        assert_eq!(Route::parse("a/unknown"), None);
    }

    #[test]
    fn ranges() {
        assert_eq!(
            parse_range(Some("bytes=500-1499"), 2048),
            Ok(Some((500, 1499)))
        );
        assert_eq!(parse_range(Some("bytes=500-"), 2048), Ok(Some((500, 2047))));
        assert_eq!(
            parse_range(Some("bytes=-500"), 2048),
            Ok(Some((1548, 2047)))
        );
        assert_eq!(
            parse_range(Some("bytes=2000-5000"), 2048),
            Ok(Some((2000, 2047)))
        );
        assert_eq!(parse_range(Some("bytes=500-0"), 2048), Err(()));
        assert_eq!(parse_range(Some("bytes=5000-10000"), 2048), Err(()));
        assert_eq!(parse_range(None, 2048), Ok(None));
    }

    #[test]
    fn pagination() {
        let tags: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        let q = HashMap::from([("n".to_string(), "2".to_string())]);
        let (p, link) = paginate(tags.clone(), &q, "/v2/x/tags/list").unwrap();
        assert_eq!(p, vec!["a", "b"]);
        assert_eq!(link.unwrap(), "</v2/x/tags/list?n=2&last=b>; rel=\"next\"");
        let q = HashMap::from([
            ("n".to_string(), "2".to_string()),
            ("last".to_string(), "b".to_string()),
        ]);
        let (p, link) = paginate(tags, &q, "/v2/x/tags/list").unwrap();
        assert_eq!((p, link), (vec!["c".to_string(), "d".to_string()], None));
    }
}
