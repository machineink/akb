// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The AI-XF federation API under `/akb/v1/` (outside `/v2/`, so OCI clients never see it).
//!
//! | Route | |
//! |---|---|
//! | `GET /akb/v1/federation` | federation manifest (§9.5), YAML or JSON |
//! | `GET /akb/v1/bundles`, `/akb/v1/bundles/<namespace>` | held bundles, their referrers and validation report summary (one bundle: also `describe` counts and every concept, or JSON-LD when `Accept` prefers it) |
//! | `GET /akb/v1/bundles/<namespace>/graph` | the typed link graph: nodes and declared, inverse and body edges |
//! | `GET /akb/v1/bundles/<namespace>/ontology` | registered ontologies, type→class mappings, coverage, OWL class and SKOS concept trees |
//! | `GET /akb/v1/bundles/<namespace>/versions` | every tag of the held bundle's repository naming a bundle of the namespace, with its report summary |
//! | `GET /akb/v1/bundles/<namespace>/reports/<digest>` | the validation report stored as a referrer of that bundle manifest |
//! | `GET /akb/v1/resolve?from=&ref=[&path=]` | §9.2 resolution over held bundles |
//! | `GET /akb/v1/concepts/<namespace>/<id>` | one concept with bundle provenance (§9.8), backlinks and successor chain, or JSON-LD when `Accept` prefers it |
//! | `GET /akb/v1/search?q=[&namespace=][&limit=]` | BM25 across held bundles (§9.7) |
//! | `GET /akb/v1/schemas/{okf,aixf}[.jsonld\|.json\|.shacl.ttl]` | LinkML schemas and generated artifacts |
//! | `GET /akb/v1/token`, `POST /akb/v1/token` | token exchange for registry clients (Docker token flow; OAuth2 form flow) |

use std::collections::HashMap;
use std::sync::Arc;

use akb_aixf::identity;
use akb_aixf::links::{EdgeEnd, EdgeOrigin, TypedEdge};
use akb_okf::{Bundle, Concept, Instant, search};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use akb_oci::types::{
    ARTIFACT_TYPE_VALIDATION_REPORT, Descriptor, ImageManifest, annotations as ann,
};
use akb_rdf::project::ProjectOptions;

use crate::auth;
use crate::errors::ApiError;
use crate::federation::{Held, federation_ref, manifest_yaml};
use crate::state::AppState;

type ApiResult = Result<Response, ApiError>;

/// The host part of the public base URL, used in federation `ref`s.
pub fn public_host(state: &AppState, headers: &HeaderMap) -> String {
    let base = auth::base_url(state, headers);
    akb_oci::reference::split_scheme(&base).0.to_string()
}

/// `true` when the request's `Accept` prefers JSON to YAML for the federation manifest.
fn wants_json(headers: &HeaderMap) -> bool {
    crate::accept::prefers(
        headers,
        "application/json",
        &["application/yaml", "application/x-yaml", "text/yaml"],
    )
}

/// The JSON-LD media type.
const MEDIA_TYPE_JSONLD: &str = "application/ld+json";

/// `true` when the request's `Accept` prefers JSON-LD: an `application/ld+json` range with
/// `q > 0` whose `q` is above that of `application/json` (or equal, and listed first).
/// Wildcard ranges count for neither, so they keep the plain JSON default.
fn prefers_jsonld(headers: &HeaderMap) -> bool {
    crate::accept::prefers(headers, MEDIA_TYPE_JSONLD, &["application/json"])
}

/// A JSON-LD document response (`Content-Type: application/ld+json`).
fn jsonld_response(doc: Value) -> Response {
    let mut resp = axum::Json(doc).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(MEDIA_TYPE_JSONLD),
    );
    resp
}

/// Responses whose representation depends on `Accept` say so to caches.
fn vary_accept(mut resp: Response) -> Response {
    resp.headers_mut()
        .append(header::VARY, HeaderValue::from_static("accept"));
    resp
}

/// Under `--private`, the federation API serves every held bundle, so it needs pull access to
/// every repository holding one.
fn check_private(state: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    if !state.config.private {
        return Ok(());
    }
    let view = state.federation.view();
    let repos: std::collections::BTreeSet<&str> = view
        .held
        .values()
        .map(|h| h.record.repository.as_str())
        .collect();
    let scope = repos
        .iter()
        .map(|r| auth::scope_for(auth::Action::Pull, r))
        .collect::<Vec<_>>()
        .join(" ");
    let Some(p) = state.auth.principal(headers) else {
        return Err(auth::challenge(state, headers, Some(&scope)).into_response());
    };
    if repos
        .iter()
        .any(|r| !p.access().allows(auth::Action::Pull, r))
    {
        // The whole scope list, so an exchange for it yields a token that suffices.
        return Err(auth::insufficient(state, headers, &p, &scope).into_response());
    }
    Ok(())
}

macro_rules! guard {
    ($state:expr, $headers:expr) => {
        if let Err(r) = check_private(&$state, &$headers) {
            return Ok(r);
        }
    };
}

/// `GET /akb/v1/federation`.
pub async fn federation(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    guard!(state, headers);
    let m = state
        .federation
        .manifest_json(&public_host(&state, &headers));
    if wants_json(&headers) {
        return Ok(vary_accept(axum::Json(m).into_response()));
    }
    let mut resp = manifest_yaml(&m).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/yaml; charset=utf-8"),
    );
    Ok(vary_accept(resp))
}

/// `GET /akb/v1/bundles`.
pub async fn bundles(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    guard!(state, headers);
    let host = public_host(&state, &headers);
    let view = state.federation.view();
    let mut items: Vec<Value> = vec![];
    for h in view.held.values() {
        let mut v = h.summary(&host);
        add_referrers(&state, h, &mut v).await?;
        items.push(v);
    }
    Ok(axum::Json(json!({
        "federation": state.config.federation,
        "order": view.federation.federation_order(None),
        "bundles": items,
        "count": items.len(),
    }))
    .into_response())
}

fn held<'a>(view: &'a crate::federation::FedView, ns: &str) -> Result<&'a Held, ApiError> {
    view.held.get(ns).ok_or_else(|| {
        ApiError::not_found(format!("namespace `{ns}` is not held by this federation"))
            .hint("list held namespaces with GET /akb/v1/bundles")
    })
}

/// `GET /akb/v1/bundles/<namespace>`.
pub async fn bundle(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ns): Path<String>,
) -> ApiResult {
    guard!(state, headers);
    let host = public_host(&state, &headers);
    let view = state.federation.view();
    let h = held(&view, &ns)?;
    if prefers_jsonld(&headers) {
        let doc =
            akb_rdf::jsonld::bundle_jsonld(&h.bundle.okf, &ProjectOptions::at(Instant::now()))
                .map_err(|e| ApiError::internal(format!("JSON-LD of `{ns}`: {e}")))?;
        return Ok(vary_accept(jsonld_response(doc)));
    }
    let mut v = h.summary(&host);
    v["unmet"] = json!(h.level.unmet);
    v["validation"] = json!(h.report);
    add_referrers(&state, h, &mut v).await?;
    let d = akb_okf::authoring::describe(&h.bundle.okf);
    v["describe"] = json!({
        "by_type": d.types,
        "by_tag": d.tags,
        "by_status": d.status,
        "by_trust": d.trust,
    });
    v["concepts"] = json!(
        h.bundle
            .okf
            .concepts
            .iter()
            .map(|c| item(&ns, c))
            .collect::<Vec<_>>()
    );
    Ok(vary_accept(axum::Json(v).into_response()))
}

/// Every referrer of manifest `digest` in `repo`.
async fn referrers_of(
    state: &AppState,
    repo: &str,
    digest: &str,
) -> Result<Vec<Descriptor>, ApiError> {
    let subject = akb_oci::Digest::parse(digest).map_err(|e| ApiError::internal(e.to_string()))?;
    crate::registry::referrer_list(state, repo, &subject, None)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))
}

/// The validation report referrer among `referrers`: this server's own when there are several.
fn report_referrer(referrers: &[Descriptor]) -> Option<&Descriptor> {
    let reports: Vec<&Descriptor> = referrers
        .iter()
        .filter(|d| d.artifact_type.as_deref() == Some(ARTIFACT_TYPE_VALIDATION_REPORT))
        .collect();
    reports
        .iter()
        .find(|d| d.annotation(ann::REPORT_PRODUCER) == Some(crate::reports::PRODUCER))
        .or_else(|| reports.first())
        .copied()
}

/// A summary of a validation report referrer, from its annotations.
fn report_summary(d: &Descriptor) -> Value {
    let count = |k: &str| d.annotation(k).and_then(|n| n.parse::<u64>().ok());
    json!({
        "digest": d.digest,
        "producer": d.annotation(ann::REPORT_PRODUCER),
        "created": d.annotation(ann::CREATED),
        "errors": count(ann::REPORT_ERRORS),
        "warnings": count(ann::REPORT_WARNINGS),
        "aixf_level": d.annotation(ann::REPORT_AIXF_LEVEL),
    })
}

/// `referrers`: every referrer of the held bundle manifest (`{digest, artifactType,
/// annotations}`: reports, signatures, SBOMs, …); `report`: a summary of its validation
/// report referrer (this server's own when there are several), else `null`.
async fn add_referrers(state: &AppState, h: &Held, v: &mut Value) -> Result<(), ApiError> {
    let list = referrers_of(state, &h.record.repository, &h.record.manifest_digest).await?;
    v["referrers"] = json!(
        list.iter()
            .map(|d| json!({"digest": d.digest, "artifactType": d.artifact_type, "annotations": d.annotations}))
            .collect::<Vec<_>>()
    );
    v["report"] = json!(report_referrer(&list).map(report_summary));
    Ok(())
}

/// Identity fields of one concept (§9.8: `namespace`, `id`, `ref`).
fn item(ns: &str, c: &Concept) -> Value {
    let id = identity::identity(c);
    json!({
        "namespace": ns,
        "id": id,
        "ref": format!("{ns}/{id}"),
        "concept_id": c.id,
        "path": c.path,
        "type": c.type_name(),
        "title": c.display_title(),
        "description": c.frontmatter.description(),
        "status": c.frontmatter.effective_status(),
        "trust_tier": c.frontmatter.trust_tier(),
    })
}

/// The full concept with its bundle's provenance.
fn concept_json(host: &str, h: &Held, c: &Concept, now: Instant) -> Value {
    let ns = &h.record.namespace;
    let fm = &c.frontmatter;
    let mut v = item(ns, c);
    v["frontmatter"] = Value::Object(fm.raw.clone());
    v["frontmatter_text"] = json!(c.raw_front);
    v["trust"] = json!(fm.trust());
    v["freshness"] = json!(fm.freshness(now));
    v["current"] = json!(fm.is_current());
    v["body"] = json!(c.body);
    v["provenance"] = json!({
        "repository": h.record.repository,
        "tag": h.record.tag,
        "digest": h.record.manifest_digest,
        "layer_digest": h.record.layer_digest,
        "ref": federation_ref(host, &h.record),
    });
    v
}

/// The JSON-LD document of a held concept (with its body), typed with its ontology class.
fn concept_jsonld(h: &Held, c: &Concept) -> Result<Value, ApiError> {
    let mut opts = ProjectOptions::at(Instant::now());
    opts.include_body = true;
    let ontology_types: Vec<String> = h.ontology_classes.get(&c.id).cloned().into_iter().collect();
    let ns = &h.record.namespace;
    akb_rdf::jsonld::concept_jsonld(&h.bundle.okf, &c.id, &opts, &ontology_types)
        .map_err(|e| ApiError::internal(format!("JSON-LD of `{ns}/{}`: {e}", c.id)))?
        .ok_or_else(|| ApiError::internal(format!("`{ns}/{}` is not in the projection", c.id)))
}

/// `GET /akb/v1/concepts/<namespace>/<id>`: the `ai-xf://<namespace>/<id>` form.
pub async fn concept(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((ns, id)): Path<(String, String)>,
) -> ApiResult {
    guard!(state, headers);
    let host = public_host(&state, &headers);
    let view = state.federation.view();
    let h = held(&view, &ns)?;
    let hit = h.bundle.concept_by_ref(&id).ok_or_else(|| {
        ApiError::not_found(format!(
            "ai-xf://{ns}/{id}: no concept with that id or alias"
        ))
    })?;
    if prefers_jsonld(&headers) {
        return Ok(vary_accept(jsonld_response(concept_jsonld(
            h,
            hit.concept,
        )?)));
    }
    let mut v = concept_json(&host, h, hit.concept, Instant::now());
    let warnings: Vec<String> = if hit.alias_hit {
        let t = identity::identity(hit.concept);
        vec![format!(
            "`{ns}/{id}` matches only an alias of `{ns}/{t}`; link to `{ns}/{t}` (§6.6)"
        )]
    } else {
        vec![]
    };
    v["warnings"] = json!(warnings);
    let me = identity::identity(hit.concept);
    v["backlinks"] = json!(backlinks(&view, &ns, &me));
    v["successors"] = json!(successors(h, &me));
    Ok(vary_accept(axum::Json(v).into_response()))
}

/// Concepts of every held bundle that link to `<ns>/<id>` (declared and body edges, and
/// `superseded_by` fields): `{from, ref, rel, title}`, sorted by `ref`, then `rel`.
fn backlinks(view: &crate::federation::FedView, ns: &str, id: &str) -> Vec<Value> {
    let mut found: std::collections::BTreeSet<(String, String, String)> = Default::default();
    let Some(target) = view.held.get(ns) else {
        return vec![];
    };
    for (from_ns, h) in &view.held {
        for e in &h.graph.edges {
            if e.origin == EdgeOrigin::Inverse {
                continue;
            }
            let hits = match &e.to {
                EdgeEnd::Local { id: to } => from_ns == ns && to == id,
                EdgeEnd::Remote { namespace, id: to } => {
                    namespace == ns
                        && target
                            .bundle
                            .concept_by_ref(to)
                            .is_some_and(|c| identity::identity(c.concept) == id)
                }
                EdgeEnd::Unresolved { .. } => false,
            };
            if hits {
                found.insert((from_ns.clone(), e.from.clone(), e.rel.to_string()));
            }
        }
    }
    let b = &target.bundle;
    for c in b
        .okf
        .concepts
        .iter()
        .filter(|c| c.frontmatter.superseded_by().is_some())
    {
        let info = akb_aixf::lifecycle::successor(b, c);
        if info.field_target.as_ref().and_then(EdgeEnd::local_id) == Some(id) {
            found.insert((ns.to_string(), info.id, "superseded-by".to_string()));
        }
    }
    found
        .into_iter()
        .map(|(from_ns, from, rel)| {
            let title = view
                .held
                .get(&from_ns)
                .and_then(|h| h.bundle.concept_by_id(&from))
                .map(Concept::display_title);
            json!({"from": from, "ref": format!("{from_ns}/{from}"), "rel": rel, "title": title})
        })
        .collect()
}

/// The successor chain of a deprecated concept (§6.6), as refs, without the concept itself;
/// cut at a cycle, and ending with a qualified successor in another bundle.
fn successors(h: &Held, id: &str) -> Vec<String> {
    let ns = &h.record.namespace;
    let chain = akb_aixf::lifecycle::successor_chain(&h.bundle, id);
    let mut out: Vec<String> = chain
        .ids
        .iter()
        .skip(1)
        .map(|i| format!("{ns}/{i}"))
        .collect();
    if let Some(EdgeEnd::Remote { namespace, id }) = &chain.exit {
        out.push(format!("{namespace}/{id}"));
    }
    out
}

/// `GET /akb/v1/bundles/<namespace>/graph`: the typed link graph of a held bundle.
pub async fn bundle_graph(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ns): Path<String>,
) -> ApiResult {
    guard!(state, headers);
    let view = state.federation.view();
    let h = held(&view, &ns)?;
    let nodes: Vec<Value> = h
        .bundle
        .okf
        .concepts
        .iter()
        .map(|c| {
            let id = identity::identity(c);
            json!({
                "id": id,
                "ref": format!("{ns}/{id}"),
                "type": c.type_name(),
                "title": c.display_title(),
                "status": c.frontmatter.effective_status(),
                "trust_tier": c.frontmatter.trust_tier(),
            })
        })
        .collect();
    let edges: Vec<Value> = h.graph.edges.iter().map(edge_json).collect();
    Ok(axum::Json(json!({"namespace": ns, "nodes": nodes, "edges": edges})).into_response())
}

/// One typed edge: `to` is `{id}` in the bundle, `{namespace, id}` in another bundle, or
/// `{id, unresolved: true}` (the value as written) when it resolves nowhere.
fn edge_json(e: &TypedEdge) -> Value {
    let to = match &e.to {
        EdgeEnd::Local { id } => json!({"id": id}),
        EdgeEnd::Remote { namespace, id } => json!({"namespace": namespace, "id": id}),
        EdgeEnd::Unresolved { to } => json!({"id": to, "unresolved": true}),
    };
    let origin = match e.origin {
        EdgeOrigin::Declared => "declared",
        EdgeOrigin::Inverse => "inverse",
        EdgeOrigin::BodyLink => "body",
    };
    let mut v = json!({"from": e.from, "to": to, "rel": e.rel, "origin": origin});
    if let Some(t) = e.tier {
        v["tier"] = json!(t);
    }
    if let Some(s) = e.state {
        v["state"] = json!(s);
    }
    v
}

/// `GET /akb/v1/bundles/<namespace>/ontology`: the ontology view computed when the bundle
/// was loaded (see [`crate::ontology`]).
pub async fn bundle_ontology(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ns): Path<String>,
) -> ApiResult {
    guard!(state, headers);
    let view = state.federation.view();
    let h = held(&view, &ns)?;
    let mut v = json!({"namespace": ns});
    if let (Value::Object(out), Value::Object(o)) = (&mut v, h.ontology.as_ref()) {
        out.extend(o.iter().map(|(k, x)| (k.clone(), x.clone())));
    }
    Ok(axum::Json(v).into_response())
}

/// The AI-XF bundle manifest `digest` in `repo`, when it declares namespace `ns` (or no
/// namespace annotation).
async fn bundle_manifest(
    state: &AppState,
    repo: &str,
    ns: &str,
    digest: &akb_oci::Digest,
) -> Result<Option<ImageManifest>, ApiError> {
    let Some((_, bytes)) = state
        .storage
        .manifest_get(repo, digest)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
    else {
        return Ok(None);
    };
    Ok(serde_json::from_slice::<ImageManifest>(&bytes)
        .ok()
        .filter(|m| {
            m.is_aixf_bundle()
                && m.annotation(ann::AIXF_NAMESPACE)
                    .is_none_or(|declared| declared == ns)
        }))
}

/// What `/versions` reports about one bundle manifest.
struct VersionFacts {
    /// `org.opencontainers.image.created`.
    created: Option<String>,
    /// Summary of its validation report referrer.
    report: Option<Value>,
    /// Conformance level: the held bundle's, else its report's.
    level: Option<u64>,
}

/// `GET /akb/v1/bundles/<namespace>/versions`: every tag of the held bundle's repository
/// that names a bundle of the namespace, newest `org.opencontainers.image.created` first.
pub async fn bundle_versions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ns): Path<String>,
) -> ApiResult {
    guard!(state, headers);
    let view = state.federation.view();
    let h = held(&view, &ns)?;
    let repo = &h.record.repository;
    let storage = state.storage.as_ref();
    let io = |e: std::io::Error| ApiError::internal(e.to_string());
    let tags = storage.tags(repo).await.map_err(io)?.unwrap_or_default();
    // Per digest; `None` when it is not a bundle of the namespace.
    let mut by_digest: HashMap<String, Option<VersionFacts>> = HashMap::new();
    let mut versions: Vec<(Option<String>, String, Value)> = vec![];
    for tag in tags {
        let Some(d) = storage.tag_get(repo, &tag).await.map_err(io)? else {
            continue;
        };
        let digest = d.to_string();
        if !by_digest.contains_key(&digest) {
            let facts = match bundle_manifest(&state, repo, &ns, &d).await? {
                None => None,
                Some(m) => {
                    let referrers = referrers_of(&state, repo, &digest).await?;
                    let report = report_referrer(&referrers);
                    let level = if digest == h.record.manifest_digest {
                        h.level.level.map(u64::from)
                    } else {
                        report
                            .and_then(|r| r.annotation(ann::REPORT_AIXF_LEVEL))
                            .and_then(|l| l.parse().ok())
                    };
                    Some(VersionFacts {
                        created: m.annotation(ann::CREATED).map(str::to_string),
                        report: report.map(report_summary),
                        level,
                    })
                }
            };
            by_digest.insert(digest.clone(), facts);
        }
        let Some(Some(VersionFacts {
            created,
            report,
            level,
        })) = by_digest.get(&digest)
        else {
            continue;
        };
        let is_held = digest == h.record.manifest_digest;
        let v = json!({
            "tag": tag,
            "digest": digest,
            "created": created,
            "pushed_at": is_held.then(|| h.record.pushed_at.clone()),
            "held": is_held,
            "level": level,
            "report": report,
        });
        versions.push((created.clone(), tag, v));
    }
    versions.sort_by(|(ac, at, _), (bc, bt, _)| bc.cmp(ac).then_with(|| bt.cmp(at)));
    Ok(axum::Json(json!({
        "namespace": ns,
        "repository": repo,
        "versions": versions.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(),
    }))
    .into_response())
}

/// `GET /akb/v1/bundles/<namespace>/reports/<digest>`: the validation report stored as a
/// referrer of bundle manifest `digest` (this server's own when there are several).
pub async fn bundle_report(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((ns, digest)): Path<(String, String)>,
) -> ApiResult {
    guard!(state, headers);
    let view = state.federation.view();
    let h = held(&view, &ns)?;
    let repo = &h.record.repository;
    let d = akb_oci::Digest::parse(&digest)
        .map_err(|e| ApiError::bad_request(format!("`{digest}` is not a digest: {e}")))?;
    if bundle_manifest(&state, repo, &ns, &d).await?.is_none() {
        return Err(ApiError::not_found(format!(
            "`{digest}` is not a bundle manifest of `{ns}` in `{repo}`"
        ))
        .hint(format!("list them with GET /akb/v1/bundles/{ns}/versions")));
    }
    let referrers = referrers_of(&state, repo, &digest).await?;
    let no_report = || ApiError::not_found(format!("`{ns}@{digest}` has no validation report"));
    let referrer = report_referrer(&referrers).ok_or_else(no_report)?;
    let storage = state.storage.as_ref();
    let io = |e: std::io::Error| ApiError::internal(e.to_string());
    let (_, bytes) = storage
        .manifest_get(repo, &referrer.digest)
        .await
        .map_err(io)?
        .ok_or_else(no_report)?;
    let layer = serde_json::from_slice::<ImageManifest>(&bytes)
        .ok()
        .and_then(|m| {
            m.layers
                .into_iter()
                .find(|l| l.media_type == ARTIFACT_TYPE_VALIDATION_REPORT)
        })
        .ok_or_else(no_report)?;
    let report = storage
        .blob_bytes(&layer.digest)
        .await
        .map_err(io)?
        .ok_or_else(no_report)?;
    if serde_json::from_slice::<serde::de::IgnoredAny>(&report).is_err() {
        return Err(ApiError::internal(format!(
            "the validation report {} of `{ns}@{digest}` is not JSON",
            referrer.digest
        )));
    }
    Ok((
        [(header::CONTENT_TYPE, ARTIFACT_TYPE_VALIDATION_REPORT)],
        report,
    )
        .into_response())
}

/// `GET /akb/v1/resolve?from=<ns>&ref=<reference>[&path=<concept path>]`.
pub async fn resolve(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    guard!(state, headers);
    let from = q.get("from").ok_or_else(|| {
        ApiError::bad_request("the `from` query parameter (namespace) is required")
    })?;
    let to = q
        .get("ref")
        .ok_or_else(|| ApiError::bad_request("the `ref` query parameter is required"))?;
    let path = q.get("path").map(String::as_str).unwrap_or("");
    let host = public_host(&state, &headers);
    let view = state.federation.view();
    let fed = &view.federation;
    let r = fed.resolve(from, path, to);
    metrics::counter!("akb_federation_resolutions_total", "step" => format!("{:?}", r.step))
        .increment(1);
    let concept = r.target.as_ref().and_then(|(ns, _)| {
        let h = view.held.get(ns)?;
        let c = h
            .bundle
            .okf
            .get(r.target_path.as_deref()?.trim_end_matches(".md"))?;
        Some(concept_json(&host, h, c, Instant::now()))
    });
    Ok(axum::Json(json!({
        "from": from,
        "ref": to,
        "path": path,
        "order": fed.federation_order(Some(from)),
        "resolution": r,
        "interface": r.interface_json(),
        "explain": fed.explain(from, path, to),
        "concept": concept,
    }))
    .into_response())
}

/// One BM25 index over every held bundle (or one namespace): each document's id is
/// `namespace/<concept id>`, so the namespace is a field of the document, as §9.7 recommends.
fn merged(view: &crate::federation::FedView, only: Option<&str>) -> Bundle {
    let mut b = Bundle::default();
    for (ns, h) in &view.held {
        if only.is_some_and(|o| o != ns) {
            continue;
        }
        for c in &h.bundle.okf.concepts {
            let mut c = c.clone();
            c.id = format!("{ns}/{}", c.id);
            b.concepts.push(c);
        }
    }
    b
}

/// `GET /akb/v1/search?q=&namespace=&limit=`.
pub async fn search_all(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    guard!(state, headers);
    let query = q
        .get("q")
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ApiError::bad_request("the `q` query parameter is required"))?;
    let limit = match q.get("limit") {
        Some(l) => l
            .parse::<usize>()
            .map_err(|_| ApiError::bad_request(format!("limit={l:?} is not a number")))?,
        None => 20,
    };
    let only = q.get("namespace").map(String::as_str);
    let view = state.federation.view();
    if let Some(ns) = only {
        held(&view, ns)?;
    }
    let all = merged(&view, only);
    let hits = search::rank(
        &all,
        query,
        &search::Filters::default(),
        Instant::now(),
        limit,
    );
    let by_id: HashMap<&str, &Concept> = all.concepts.iter().map(|c| (c.id.as_str(), c)).collect();
    let results: Vec<Value> = hits
        .iter()
        .filter_map(|hit| {
            let c = by_id.get(hit.id.as_str())?;
            let (ns, cid) = hit.id.split_once('/')?;
            let mut orig = (*c).clone();
            orig.id = cid.to_string();
            let mut v = item(ns, &orig);
            v["score"] = json!(hit.score);
            Some(v)
        })
        .collect();
    Ok(axum::Json(json!({
        "query": query,
        "namespace": only,
        "results": results,
        "count": results.len(),
    }))
    .into_response())
}

/// `GET /akb/v1/schemas/<file>`: the embedded LinkML schemas `okf` and `aixf` as LinkML
/// YAML, and `<schema>.jsonld` (JSON-LD context), `<schema>.json` (JSON Schema) and
/// `<schema>.shacl.ttl` (SHACL shapes) generated from them.
pub async fn schema(Path(file): Path<String>) -> ApiResult {
    let unknown = || {
        ApiError::not_found(format!("no schema `{file}`")).hint(
            "schemas: okf, aixf, each also as .jsonld (JSON-LD context), .json (JSON Schema) and .shacl.ttl (SHACL)",
        )
    };
    let (name, artifact) = file.split_once('.').unwrap_or((file.as_str(), ""));
    let source = match name {
        "okf" => akb_linkml::okf_schema_source(),
        "aixf" => akb_linkml::aixf_schema_source(),
        _ => return Err(unknown()),
    };
    let view = || {
        akb_linkml::view_for(name)
            .map_err(|e| ApiError::internal(format!("LinkML schema `{name}`: {e}")))
    };
    let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap_or_default();
    let (content_type, body) = match artifact {
        "" => ("application/yaml; charset=utf-8", source.to_string()),
        "jsonld" => (
            MEDIA_TYPE_JSONLD,
            pretty(&akb_linkml::to_jsonld_context(&view()?)),
        ),
        "json" => (
            "application/schema+json",
            pretty(&akb_linkml::to_json_schema(&view()?, None)),
        ),
        "shacl.ttl" => (
            "text/turtle; charset=utf-8",
            akb_linkml::to_shacl_turtle(&view()?),
        ),
        _ => return Err(unknown()),
    };
    Ok(([(header::CONTENT_TYPE, content_type)], body).into_response())
}

/// `GET /akb/v1/token?service=…&scope=…` (`scope` may repeat).
pub async fn token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    auth::token_endpoint(&state, &headers, &query)
}

/// `POST /akb/v1/token` with an `application/x-www-form-urlencoded` body: the OAuth2 flow of
/// the Docker token spec (`grant_type=password` with `username`/`password`, where the
/// password is a configured secret, or Basic/Bearer credentials; space-separated `scope`).
pub async fn token_form(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::RawForm(body): axum::extract::RawForm,
) -> Response {
    let form: Vec<(String, String)> = url_form(&body);
    auth::token_form_endpoint(&state, &headers, &form)
}

/// Decode an `application/x-www-form-urlencoded` body.
fn url_form(body: &[u8]) -> Vec<(String, String)> {
    let decode = |s: &str| {
        percent_encoding::percent_decode_str(&s.replace('+', " "))
            .decode_utf8_lossy()
            .to_string()
    };
    String::from_utf8_lossy(body)
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect()
}

/// Request metrics of `/akb/v1/*`: `akb_api_requests_total` and
/// `akb_api_request_duration_seconds`, labelled with the route pattern, method and status.
pub async fn track(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let route = req
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map_or_else(|| "unknown".to_string(), |p| p.as_str().to_string());
    let method = req.method().to_string();
    let start = std::time::Instant::now();
    let resp = next.run(req).await;
    let status = resp.status().as_u16().to_string();
    metrics::counter!("akb_api_requests_total", "route" => route.clone(), "method" => method.clone(), "status" => status.clone()).increment(1);
    metrics::histogram!("akb_api_request_duration_seconds", "route" => route, "method" => method, "status" => status)
        .record(start.elapsed().as_secs_f64());
    resp
}

/// `GET /healthz`.
pub async fn healthz() -> &'static str {
    "ok\n"
}

/// `GET /readyz`.
pub async fn readyz(State(state): State<Arc<AppState>>) -> Response {
    if state.ready.load(std::sync::atomic::Ordering::SeqCst) {
        "ready\n".into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "starting\n").into_response()
    }
}

/// `GET /metrics` (Prometheus text format). With `--metrics-token`, the request needs
/// `Authorization: Bearer <token>` (`401` otherwise).
pub async fn metrics_text(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Some(token) = &state.config.metrics_token {
        let presented = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, t)| t.trim());
        if !presented.is_some_and(|t| token.matches(t)) {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer realm=\"metrics\"")],
                "unauthorized\n",
            )
                .into_response();
        }
    }
    let mut resp = state.metrics.render().into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; version=0.0.4"),
    );
    resp
}
