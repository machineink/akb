//! The AI-XF federation index: every AI-XF bundle pushed to the registry is verified,
//! unpacked, loaded as an [`AixfBundle`], checked against the push policy and, when it declares
//! a namespace, held by the server's [`Federation`] (§9).
//!
//! **Held version:** the newest *push* per namespace is held, not the highest version:
//! re-pushing an old tag makes it the held version again. Deleting the held manifest falls
//! back to the remaining tagged bundle of that namespace in the same repository (the one
//! tagged `latest`, else the newest `org.opencontainers.image.created`).
//!
//! **Ownership:** once a namespace is held from repository *R*, a push of it to another
//! repository is refused unless the pusher may also push to *R* or to the namespace's own
//! repository (`<prefix>/<namespace>`), so under `--namespace-policy any` a token scoped to
//! `team/*` cannot take over a namespace held elsewhere. The check runs at admission and again,
//! under the write lock, when the bundle is held, so two concurrent first pushes of a namespace
//! cannot both win.
//!
//! **Layers** are streamed from storage into a spool file (hashed as they arrive, capped by
//! `--max-bundle-size`) and unpacked from it, so memory use does not grow with the layer.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use akb_aixf::conformance::{LevelReport, conformance_level};
use akb_aixf::federation::Federation;
use akb_aixf::identity::AixfBundle;
use akb_aixf::manifest::Vocabularies;
use akb_oci::digest::Digest;
use akb_oci::pack::{UnpackLimits, UnpackOptions, unpack_bundle_reader};
use akb_oci::types::{Descriptor, ImageManifest, annotations as ann};
use akb_okf::Instant;
use akb_okf::rules::Severity;
use akb_okf::validate::{self, Report};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::config::{Config, NamespacePolicy};
use crate::storage::Storage;

/// Storage key of the persisted index.
const STATE_KEY: &str = "federation.json";

/// What the index remembers about a held bundle (persisted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldRecord {
    /// Namespace (§9.1).
    pub namespace: String,
    /// Repository the bundle was pushed to.
    pub repository: String,
    /// The tag of the newest push, if it was pushed by tag and the tag still points at it.
    pub tag: Option<String>,
    /// Every tag known to point at the held manifest.
    pub tags: BTreeSet<String>,
    /// Manifest digest of the `latest` tag, when one was pushed for this namespace.
    pub latest: Option<String>,
    /// Manifest digest.
    pub manifest_digest: String,
    /// Bundle layer digest.
    pub layer_digest: String,
    /// Layer size.
    pub size: u64,
    /// Server time of the push (RFC 3339).
    pub pushed_at: String,
}

/// A held bundle.
#[derive(Debug, Clone)]
pub struct Held {
    /// Persisted facts.
    pub record: HeldRecord,
    /// The loaded bundle.
    pub bundle: AixfBundle,
    /// Conformance level (§11).
    pub level: LevelReport,
    /// OKF + AI-XF findings.
    pub report: Report,
    /// Ontology class IRI per concept ID: the `x-okf-class` override or the type mapping of
    /// the bundle's `.okf/ontology.yaml`, when the layer has one.
    pub ontology_classes: BTreeMap<String, String>,
}

impl Held {
    /// Summary for `/akb/v1/bundles`.
    pub fn summary(&self, host: &str) -> Value {
        let r = &self.record;
        let m = self.bundle.manifest.as_ref();
        json!({
            "namespace": r.namespace,
            "name": m.and_then(|m| m.name.clone()),
            "description": m.and_then(|m| m.description.clone()).or_else(|| self.bundle.okf.metadata.description.clone()),
            "repository": r.repository,
            "tag": r.tag,
            "tags": r.tags,
            "latest": r.latest,
            "ref": federation_ref(host, r),
            "digest": r.manifest_digest,
            "layer_digest": r.layer_digest,
            "size": r.size,
            "pushed_at": r.pushed_at,
            "level": self.level.level,
            "counts": {"concepts": self.bundle.okf.concepts.len()},
            "findings": {"errors": self.report.errors, "warnings": self.report.warnings},
        })
    }
}

/// `host/repository:tag`, or `host/repository@digest` without a tag.
pub fn federation_ref(host: &str, r: &HeldRecord) -> String {
    match &r.tag {
        Some(t) => format!("{host}/{}:{t}", r.repository),
        None => format!("{host}/{}@{}", r.repository, r.manifest_digest),
    }
}

/// An immutable snapshot of the held bundles and their federation.
#[derive(Debug, Default)]
pub struct FedView {
    /// Held bundles by namespace.
    pub held: BTreeMap<String, Held>,
    /// The federation over them.
    pub federation: Federation,
}

/// A verified bundle waiting for its manifest to be stored.
#[derive(Debug)]
pub struct Candidate {
    /// The bundle, when it will be held (it declares a namespace).
    pub held: Option<Held>,
}

/// Why a push was refused by policy.
#[derive(Debug, Clone)]
pub struct Rejection {
    /// One-line reason.
    pub message: String,
    /// Detail: reasons, level, unmet requirements and error findings.
    pub detail: Value,
}

/// Push policy.
#[derive(Debug, Clone)]
struct Policy {
    prefix: String,
    namespace: NamespacePolicy,
    require_level: Option<u8>,
    reject_invalid: bool,
    max_bundle_size: u64,
}

/// The index.
pub struct FederationIndex {
    root: PathBuf,
    policy: Policy,
    precedence: Vec<String>,
    name: String,
    vocabularies: Option<Vocabularies>,
    view: RwLock<Arc<FedView>>,
    write: tokio::sync::Mutex<()>,
}

fn unpack_limits() -> UnpackLimits {
    UnpackLimits {
        max_total_bytes: 512 << 20,
        max_entries: 50_000,
    }
}

/// `<root>/<algorithm>/<hex>/`: where a bundle manifest's layer is unpacked (in `bundle/`).
pub fn unpacked_entry(root: &Path, manifest_digest: &Digest) -> PathBuf {
    root.join(manifest_digest.algorithm().as_str())
        .join(manifest_digest.hex())
}

/// A bundle loaded from its unpacked layer.
struct LoadedBundle {
    bundle: AixfBundle,
    level: LevelReport,
    report: Report,
    ontology_classes: BTreeMap<String, String>,
}

/// The ontology class IRI of every concept of the bundle unpacked at `dir` whose
/// `x-okf-class` override or type is mapped by its `.okf/ontology.yaml` (empty without one).
fn ontology_classes(dir: &Path, bundle: &AixfBundle) -> BTreeMap<String, String> {
    if !dir.join(".okf/ontology.yaml").is_file() {
        return BTreeMap::new();
    }
    match akb_ontology::OntologyManager::open(dir) {
        Ok(mgr) => bundle
            .okf
            .concepts
            .iter()
            .filter_map(|c| Some((c.id.clone(), mgr.class_iri_for_concept(c)?)))
            .collect(),
        Err(e) => {
            tracing::warn!(error = %e, "unreadable ontology registry; serving JSON-LD without ontology types");
            BTreeMap::new()
        }
    }
}

/// Make sure the bundle layer of `manifest_digest` is unpacked in
/// `<root>/<algorithm>/<hex>/bundle`: the blob is streamed into a spool file in `root` while it
/// is hashed and counted against `max_size`, verified, then unpacked from the file. Returns
/// `true` when this call created the directory.
async fn ensure_unpacked(
    root: &Path,
    storage: &dyn Storage,
    manifest_digest: &Digest,
    layer_desc: &Descriptor,
    max_size: u64,
) -> Result<bool, String> {
    let entry = unpacked_entry(root, manifest_digest);
    if entry.join("bundle").is_dir() {
        return Ok(false);
    }
    let d = &layer_desc.digest;
    let too_big = |size: u64| {
        format!(
            "bundle layer {d} has {size} bytes; this registry admits bundle layers of at most {max_size} bytes (--max-bundle-size)"
        )
    };
    if layer_desc.size > max_size {
        return Err(too_big(layer_desc.size));
    }
    let missing = || format!("bundle layer {d} is not in the registry");
    let size = storage
        .blob_size(d)
        .await
        .map_err(|e| format!("read bundle layer: {e}"))?
        .ok_or_else(missing)?;
    if size > max_size {
        return Err(too_big(size));
    }
    let mut stream = storage
        .blob_stream(d, None)
        .await
        .map_err(|e| format!("read bundle layer: {e}"))?
        .ok_or_else(missing)?;
    tokio::fs::create_dir_all(root)
        .await
        .map_err(|e| format!("index directory: {e}"))?;
    let id = uuid::Uuid::new_v4().simple();
    let spool = root.join(format!(".{id}.layer"));
    let staging = root.join(format!(".{id}.partial"));
    let res: Result<(), String> = async {
        let mut f = tokio::fs::File::create(&spool)
            .await
            .map_err(|e| format!("spool bundle layer: {e}"))?;
        let mut hasher = d.algorithm().hasher();
        let mut read = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("read bundle layer: {e}"))?;
            read += chunk.len() as u64;
            if read > max_size {
                return Err(too_big(read));
            }
            hasher.update(&chunk);
            f.write_all(&chunk)
                .await
                .map_err(|e| format!("spool bundle layer: {e}"))?;
        }
        f.flush()
            .await
            .map_err(|e| format!("spool bundle layer: {e}"))?;
        drop(f);
        let actual = hasher.finish();
        if actual != *d {
            return Err(format!(
                "bundle layer: digest mismatch: expected {d}, content hashes to {actual}"
            ));
        }
        let opts = UnpackOptions {
            limits: unpack_limits(),
            strip_prefix: layer_desc.oras_directory().map(str::to_string),
        };
        let (from, to) = (spool.clone(), staging.join("bundle"));
        tokio::task::spawn_blocking(move || {
            let file = std::fs::File::open(&from).map_err(|e| format!("spooled layer: {e}"))?;
            unpack_bundle_reader(std::io::BufReader::new(file), to, &opts)
                .map(|_| ())
                .map_err(|e| format!("bundle layer: {e}"))
        })
        .await
        .map_err(|e| format!("unpack task: {e}"))?
    }
    .await;
    let _ = tokio::fs::remove_file(&spool).await;
    if let Err(e) = res {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(e);
    }
    std::fs::create_dir_all(entry.parent().unwrap_or(root)).map_err(|e| e.to_string())?;
    if std::fs::rename(&staging, &entry).is_err() {
        // Another push of the same manifest won the race.
        let _ = std::fs::remove_dir_all(&staging);
        return Ok(false);
    }
    Ok(true)
}

/// Load the bundle unpacked at `dir`; compute its level, findings and ontology classes.
fn load_dir(dir: &Path) -> Result<LoadedBundle, String> {
    let bundle = AixfBundle::load(dir).map_err(|e| format!("load bundle: {e}"))?;
    let level = conformance_level(&bundle);
    let opts = validate::Options::at(Instant::now());
    let mut report = validate::validate(&bundle.okf, opts);
    report.extend(akb_aixf::validate::validate(&bundle, opts));
    report.sort();
    let ontology_classes = ontology_classes(dir, &bundle);
    Ok(LoadedBundle {
        bundle,
        level,
        report,
        ontology_classes,
    })
}

/// The digests tagged in `repo` that name AI-XF bundle manifests declaring `namespace` (by
/// annotation, when present), best first: tagged `latest`, then the newest
/// `org.opencontainers.image.created`, then the greatest tag. Each comes with its tags.
async fn tagged_bundles(
    storage: &dyn Storage,
    repo: &str,
    namespace: &str,
) -> Vec<(Digest, ImageManifest, Vec<String>)> {
    let mut by_digest: BTreeMap<Digest, Vec<String>> = BTreeMap::new();
    for t in storage.tags(repo).await.ok().flatten().unwrap_or_default() {
        if let Ok(Some(d)) = storage.tag_get(repo, &t).await {
            by_digest.entry(d).or_default().push(t);
        }
    }
    let mut out = vec![];
    for (d, mut tags) in by_digest {
        let Ok(Some((_, bytes))) = storage.manifest_get(repo, &d).await else {
            continue;
        };
        let Ok(m) = serde_json::from_slice::<ImageManifest>(&bytes) else {
            continue;
        };
        if !m.is_aixf_bundle()
            || m.annotation(ann::AIXF_NAMESPACE)
                .is_some_and(|ns| ns != namespace)
        {
            continue;
        }
        tags.sort_by(|a, b| b.cmp(a));
        out.push((d, m, tags));
    }
    out.sort_by(|(_, am, at), (_, bm, bt)| {
        let latest = |t: &Vec<String>| t.iter().any(|t| t == "latest");
        latest(bt)
            .cmp(&latest(at))
            .then_with(|| {
                bm.annotation(ann::CREATED)
                    .cmp(&am.annotation(ann::CREATED))
            })
            .then_with(|| bt.first().cmp(&at.first()))
    });
    out
}

fn rebuild(held: BTreeMap<String, Held>, precedence: &[String]) -> FedView {
    metrics::gauge!("akb_bundles_held").set(held.len() as f64);
    let bundles = held.values().map(|h| h.bundle.clone()).collect();
    FedView {
        federation: Federation::new(bundles, precedence.to_vec()),
        held,
    }
}

impl FederationIndex {
    /// An empty index unpacking into `root`.
    pub fn new(config: &Config, root: PathBuf) -> Self {
        let vocabularies =
            (config.vocab_types.is_some() || config.vocab_rels.is_some()).then(|| Vocabularies {
                types: config.vocab_types.clone(),
                rels: config.vocab_rels.clone(),
            });
        FederationIndex {
            root,
            policy: Policy {
                prefix: config.repo_prefix.trim_matches('/').to_string(),
                namespace: config.namespace_policy,
                require_level: config.require_level,
                reject_invalid: config.reject_invalid,
                max_bundle_size: config.max_bundle_size,
            },
            precedence: config.precedence.clone(),
            name: config.federation.clone(),
            vocabularies,
            view: RwLock::new(Arc::new(FedView::default())),
            write: tokio::sync::Mutex::new(()),
        }
    }

    /// The directory an admitted bundle manifest was unpacked into.
    pub fn bundle_dir(&self, manifest_digest: &Digest) -> PathBuf {
        unpacked_entry(&self.root, manifest_digest).join("bundle")
    }

    /// The directory bundles are unpacked into (`<algorithm>/<hex>/bundle` entries).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Remove the unpacked entry of a manifest that no held bundle uses (a refused push).
    fn discard_unheld(&self, manifest_digest: &Digest) {
        let d = manifest_digest.to_string();
        if self
            .view()
            .held
            .values()
            .any(|h| h.record.manifest_digest == d)
        {
            return;
        }
        let _ = std::fs::remove_dir_all(unpacked_entry(&self.root, manifest_digest));
    }

    /// The current snapshot.
    pub fn view(&self) -> Arc<FedView> {
        self.view.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn swap(&self, v: FedView) {
        *self.view.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(v);
    }

    /// The repository a namespace is expected at.
    pub fn repository_for(&self, namespace: &str) -> String {
        if self.policy.prefix.is_empty() {
            namespace.to_string()
        } else {
            format!("{}/{namespace}", self.policy.prefix)
        }
    }

    /// Verify, unpack and check a pushed AI-XF bundle against the push policy. `may_push`
    /// tells whether the pusher may push to a repository (namespace ownership). A refused
    /// bundle's freshly unpacked directory is removed again.
    pub async fn admit(
        &self,
        storage: &dyn Storage,
        repo: &str,
        tags: &[&str],
        manifest_digest: &Digest,
        manifest: &ImageManifest,
        may_push: &(dyn Fn(&str) -> bool + Send + Sync),
    ) -> Result<Candidate, Rejection> {
        let reject = |message: String, detail: Value| Rejection { message, detail };
        let layer_desc = manifest.bundle_layer().ok_or_else(|| {
            reject(
                "the AI-XF bundle manifest has no bundle layer".into(),
                Value::Null,
            )
        })?;
        let fresh = ensure_unpacked(
            &self.root,
            storage,
            manifest_digest,
            layer_desc,
            self.policy.max_bundle_size,
        )
        .await
        .map_err(|e| reject(e, Value::Null))?;
        let dir = self.bundle_dir(manifest_digest);
        let loaded = tokio::task::spawn_blocking(move || load_dir(&dir))
            .await
            .map_err(|e| format!("index task: {e}"))
            .and_then(|r| r);
        let LoadedBundle {
            bundle,
            level,
            report,
            ontology_classes,
        } = match loaded {
            Ok(l) => l,
            Err(e) => {
                if fresh {
                    self.discard_unheld(manifest_digest);
                }
                return Err(reject(e, Value::Null));
            }
        };

        let declared = bundle.manifest.as_ref().and_then(|m| m.namespace.clone());
        let mut reasons: Vec<String> = vec![];
        match (self.policy.namespace, &declared) {
            (NamespacePolicy::Match, Some(ns)) => {
                let want = self.repository_for(ns);
                if repo != want {
                    reasons.push(format!(
                        "the bundle declares namespace `{ns}` but was pushed to `{repo}`; push it to `{want}` (namespace policy `match`)"
                    ));
                }
            }
            (NamespacePolicy::Match, None) => reasons.push(
                "the bundle's manifest.ai-xf.yaml declares no namespace; only --namespace-policy any accepts it"
                    .into(),
            ),
            (NamespacePolicy::Any, _) => {}
        }
        if let Some(ns) = &declared
            && let Some(reason) = self.ownership_refusal(&self.view().held, ns, repo, may_push)
        {
            reasons.push(reason);
        }
        if let Some(ns) = &declared
            && !akb_aixf::manifest::is_valid_namespace(ns)
        {
            reasons.push(format!(
                "namespace `{ns}` is not lowercase kebab-case (§9.1)"
            ));
        }
        if let Some(min) = self.policy.require_level
            && !level.meets(min)
        {
            reasons.push(format!(
                "the bundle reaches conformance level {} but this registry requires {min}",
                level.level.map_or("none".to_string(), |l| l.to_string())
            ));
        }
        if self.policy.reject_invalid && report.errors > 0 {
            reasons.push(format!(
                "the bundle has {} OKF/AI-XF validation error(s)",
                report.errors
            ));
        }
        if !reasons.is_empty() {
            metrics::counter!("akb_bundle_rejections_total").increment(1);
            if fresh {
                self.discard_unheld(manifest_digest);
            }
            let errors: Vec<&validate::Finding> = report
                .findings
                .iter()
                .filter(|f| f.severity == Severity::Error)
                .collect();
            return Err(reject(
                reasons.join("; "),
                json!({
                    "reasons": reasons,
                    "namespace": declared,
                    "level": level.level,
                    "unmet": level.unmet,
                    "errors": errors,
                }),
            ));
        }
        let held = declared.map(|ns| Held {
            record: HeldRecord {
                namespace: ns,
                repository: repo.to_string(),
                tag: tags.first().map(|t| t.to_string()),
                tags: tags.iter().map(|t| t.to_string()).collect(),
                latest: None,
                manifest_digest: manifest_digest.to_string(),
                layer_digest: layer_desc.digest.to_string(),
                size: layer_desc.size,
                pushed_at: Instant::now().to_rfc3339(),
            },
            bundle,
            level,
            report,
            ontology_classes,
        });
        Ok(Candidate { held })
    }

    /// Why a push of namespace `ns` to `repo` may not take it over, given the held bundles:
    /// it is held from another repository and the pusher may push to neither that repository
    /// nor the namespace's home repository.
    fn ownership_refusal(
        &self,
        held: &BTreeMap<String, Held>,
        ns: &str,
        repo: &str,
        may_push: &(dyn Fn(&str) -> bool + Send + Sync),
    ) -> Option<String> {
        let owner = &held.get(ns)?.record.repository;
        let home = self.repository_for(ns);
        (owner != repo && !may_push(owner) && !may_push(&home)).then(|| format!(
            "namespace `{ns}` is held from `{owner}`; only a pusher with push access to `{owner}` or `{home}` may federate it from `{repo}`"
        ))
    }

    /// The tags of `repo` that point at `digest` (`None` when the tags cannot be read).
    async fn tags_at(storage: &dyn Storage, repo: &str, digest: &str) -> Option<BTreeSet<String>> {
        let d = Digest::parse(digest).ok()?;
        let mut out = BTreeSet::new();
        for t in storage.tags(repo).await.ok()?.unwrap_or_default() {
            if storage.tag_get(repo, &t).await.ok()? == Some(d.clone()) {
                out.insert(t);
            }
        }
        Some(out)
    }

    /// Hold an admitted bundle: it becomes its namespace's held version. Its `tags` are every
    /// tag of the repository that points at it.
    ///
    /// Ownership is checked again under the write lock with the same `may_push` as
    /// [`FederationIndex::admit`]: another push of the namespace may have been held since. A
    /// bundle that would now take over a namespace held elsewhere is not held (its manifest
    /// stays in its repository); the refusal is returned.
    pub async fn commit(
        &self,
        storage: &dyn Storage,
        candidate: Candidate,
        may_push: &(dyn Fn(&str) -> bool + Send + Sync),
    ) -> Result<(), Rejection> {
        let Some(mut held) = candidate.held else {
            return Ok(());
        };
        let stored_tags = Self::tags_at(
            storage,
            &held.record.repository,
            &held.record.manifest_digest,
        )
        .await;
        let _w = self.write.lock().await;
        let view = self.view();
        let ns = held.record.namespace.clone();
        if let Some(reason) =
            self.ownership_refusal(&view.held, &ns, &held.record.repository, may_push)
        {
            metrics::counter!("akb_bundle_rejections_total").increment(1);
            tracing::warn!(namespace = %ns, repository = %held.record.repository, digest = %held.record.manifest_digest, "{reason}");
            return Err(Rejection {
                message: reason.clone(),
                detail: json!({"reasons": [reason], "namespace": ns}),
            });
        }
        let mut map = view.held.clone();
        if let Some(t) = stored_tags {
            held.record.tags.extend(t);
        }
        if let Some(prev) = map.get(&ns) {
            held.record.latest = prev.record.latest.clone();
            if prev.record.manifest_digest == held.record.manifest_digest {
                held.record.tags.extend(prev.record.tags.iter().cloned());
                if held.record.tag.is_none() {
                    held.record.tag = prev.record.tag.clone();
                }
            }
        }
        if held.record.tags.contains("latest") {
            held.record.latest = Some(held.record.manifest_digest.clone());
        }
        metrics::counter!("akb_bundles_held_updates_total").increment(1);
        tracing::info!(namespace = %ns, digest = %held.record.manifest_digest, level = ?held.level.level, "bundle held");
        map.insert(ns, held);
        let records: Vec<HeldRecord> = map.values().map(|h| h.record.clone()).collect();
        self.swap(rebuild(map, &self.precedence));
        self.persist_records(storage, &records).await;
        Ok(())
    }

    /// A tag was deleted: it no longer names the held version.
    pub async fn forget_tag(&self, storage: &dyn Storage, repo: &str, tag: &str) {
        self.update(storage, |map| {
            for h in map.values_mut().filter(|h| h.record.repository == repo) {
                h.record.tags.remove(tag);
                if h.record.tag.as_deref() == Some(tag) {
                    h.record.tag = h.record.tags.iter().next_back().cloned();
                }
                if tag == "latest" {
                    h.record.latest = None;
                }
            }
            false
        })
        .await;
    }

    /// A manifest was deleted: a namespace held at it is no longer held; returns those
    /// namespaces (see [`FederationIndex::fall_back`]).
    pub async fn forget_manifest(
        &self,
        storage: &dyn Storage,
        repo: &str,
        digest: &Digest,
    ) -> Vec<String> {
        let d = digest.to_string();
        let mut dropped = vec![];
        self.update(storage, |map| {
            map.retain(|ns, h| {
                let gone = h.record.repository == repo && h.record.manifest_digest == d;
                if gone {
                    dropped.push(ns.clone());
                }
                !gone
            });
            !dropped.is_empty()
        })
        .await;
        dropped
    }

    /// After the held manifest of `namespace` in `repo` was deleted, hold the best remaining
    /// bundle of that namespace tagged in `repo` (tagged `latest`, else the newest
    /// `org.opencontainers.image.created`), checked against the push policy again. Returns
    /// its manifest digest, or `None` when no tagged bundle is left.
    pub async fn fall_back(
        &self,
        storage: &dyn Storage,
        repo: &str,
        namespace: &str,
    ) -> Option<Digest> {
        if self.view().held.contains_key(namespace) {
            return None;
        }
        for (d, m, tags) in tagged_bundles(storage, repo, namespace).await {
            let tag_refs: Vec<&str> = tags.iter().map(String::as_str).collect();
            let Ok(c) = self
                .admit(storage, repo, &tag_refs, &d, &m, &|_| true)
                .await
            else {
                continue;
            };
            if c.held
                .as_ref()
                .is_none_or(|h| h.record.namespace != namespace)
            {
                continue;
            }
            if self.commit(storage, c, &|_| true).await.is_err() {
                continue;
            }
            tracing::info!(namespace, repository = repo, digest = %d, "held manifest deleted; fell back to a remaining tagged bundle");
            return Some(d);
        }
        None
    }

    /// A tag was moved to `digest` by a push of a non-bundle manifest or another bundle.
    pub async fn tag_moved(&self, storage: &dyn Storage, repo: &str, tag: &str, digest: &Digest) {
        let d = digest.to_string();
        self.update(storage, |map| {
            for h in map.values_mut().filter(|h| h.record.repository == repo) {
                if h.record.manifest_digest != d && h.record.tags.remove(tag) {
                    if h.record.tag.as_deref() == Some(tag) {
                        h.record.tag = h.record.tags.iter().next_back().cloned();
                    }
                    if tag == "latest" {
                        h.record.latest = None;
                    }
                }
            }
            false
        })
        .await;
    }

    async fn update(
        &self,
        storage: &dyn Storage,
        f: impl FnOnce(&mut BTreeMap<String, Held>) -> bool,
    ) {
        let _w = self.write.lock().await;
        let mut map = self.view().held.clone();
        let before: Vec<HeldRecord> = map.values().map(|h| h.record.clone()).collect();
        f(&mut map);
        let after: Vec<HeldRecord> = map.values().map(|h| h.record.clone()).collect();
        if before != after {
            self.swap(rebuild(map, &self.precedence));
            self.persist_records(storage, &after).await;
        }
    }

    async fn persist_records(&self, storage: &dyn Storage, records: &[HeldRecord]) {
        let bytes = serde_json::to_vec_pretty(records).unwrap_or_default();
        if let Err(e) = storage.state_put(STATE_KEY, bytes.into()).await {
            tracing::error!(error = %e, "persist federation index");
        }
    }

    /// Rebuild the index from the persisted records (filesystem storage restarts).
    pub async fn reload(&self, storage: &dyn Storage) {
        let Ok(Some(bytes)) = storage.state_get(STATE_KEY).await else {
            return;
        };
        let Ok(records) = serde_json::from_slice::<Vec<HeldRecord>>(&bytes) else {
            tracing::warn!("unreadable federation index state; starting empty");
            return;
        };
        let mut map = BTreeMap::new();
        for r in records {
            let Ok(d) = Digest::parse(&r.manifest_digest) else {
                continue;
            };
            let Ok(Some((_, mbytes))) = storage.manifest_get(&r.repository, &d).await else {
                continue;
            };
            let Ok(m) = serde_json::from_slice::<ImageManifest>(&mbytes) else {
                continue;
            };
            let Some(layer_desc) = m.bundle_layer() else {
                continue;
            };
            if let Err(e) = ensure_unpacked(
                &self.root,
                storage,
                &d,
                layer_desc,
                self.policy.max_bundle_size,
            )
            .await
            {
                tracing::warn!(namespace = %r.namespace, error = %e, "cannot reload bundle");
                continue;
            }
            let dir = self.bundle_dir(&d);
            let loaded = tokio::task::spawn_blocking(move || load_dir(&dir)).await;
            match loaded {
                Ok(Ok(loaded)) => {
                    map.insert(
                        r.namespace.clone(),
                        Held {
                            record: r,
                            bundle: loaded.bundle,
                            level: loaded.level,
                            report: loaded.report,
                            ontology_classes: loaded.ontology_classes,
                        },
                    );
                }
                Ok(Err(e)) => {
                    tracing::warn!(namespace = %r.namespace, error = %e, "cannot reload bundle")
                }
                Err(e) => tracing::warn!(error = %e, "reload task"),
            }
        }
        tracing::info!(bundles = map.len(), "federation index reloaded");
        // Pushes that landed while reloading are newer than the persisted records.
        let _w = self.write.lock().await;
        let mut current = self.view().held.clone();
        for (ns, h) in map {
            current.entry(ns).or_insert(h);
        }
        self.swap(rebuild(current, &self.precedence));
    }

    /// The federation manifest (§9.5) as JSON: `ai-xf`, `federation`, `vocabularies`,
    /// `precedence`, and one `source: oci` entry per held namespace.
    pub fn manifest_json(&self, host: &str) -> Value {
        let view = self.view();
        let mut m = serde_json::Map::new();
        m.insert("ai-xf".into(), json!("0.6"));
        m.insert("federation".into(), json!(self.name));
        if let Some(v) = &self.vocabularies {
            m.insert("vocabularies".into(), json!(v));
        }
        // Names the federation does not hold are ignored by consumers (§9.5); leave them out
        // so the published manifest carries no issues.
        let precedence: Vec<&String> = self
            .precedence
            .iter()
            .filter(|p| view.held.contains_key(p.as_str()))
            .collect();
        if !precedence.is_empty() {
            m.insert("precedence".into(), json!(precedence));
        }
        let bundles: Vec<Value> = view
            .held
            .values()
            .map(|h| {
                json!({
                    "namespace": h.record.namespace,
                    "source": "oci",
                    "ref": federation_ref(host, &h.record),
                    "digest": h.record.manifest_digest,
                })
            })
            .collect();
        m.insert("bundles".into(), json!(bundles));
        Value::Object(m)
    }
}

/// Render the federation manifest as YAML: every scalar is a double-quoted string (so a ref
/// or digest is never read as a number), lists of scalars use flow style.
pub fn manifest_yaml(v: &Value) -> String {
    fn scalar(v: &Value) -> String {
        match v {
            Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
            other => other.to_string(),
        }
    }
    let mut out = String::new();
    let Value::Object(m) = v else {
        return out;
    };
    for (k, val) in m {
        match val {
            Value::Object(o) => {
                out.push_str(&format!("{k}:\n"));
                for (k2, v2) in o {
                    out.push_str(&format!("  {k2}: {}\n", scalar(v2)));
                }
            }
            Value::Array(items) if items.iter().all(|i| !i.is_object()) => {
                let s: Vec<String> = items.iter().map(scalar).collect();
                out.push_str(&format!("{k}: [{}]\n", s.join(", ")));
            }
            Value::Array(items) => {
                if items.is_empty() {
                    out.push_str(&format!("{k}: []\n"));
                    continue;
                }
                out.push_str(&format!("{k}:\n"));
                for item in items {
                    let Value::Object(o) = item else { continue };
                    let mut first = true;
                    for (k2, v2) in o {
                        let lead = if first { "  - " } else { "    " };
                        first = false;
                        out.push_str(&format!("{lead}{k2}: {}\n", scalar(v2)));
                    }
                }
            }
            other => out.push_str(&format!("{k}: {}\n", scalar(other))),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two first pushes of one namespace from different repositories, both admitted before
    /// either is held: the second may not take the namespace over when it is committed.
    #[tokio::test]
    async fn commit_checks_namespace_ownership_again() {
        use crate::storage::MemoryStorage;
        use clap::Parser;
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/aixf-federation/data-eng");
        let packed = akb_oci::pack::pack_bundle(&dir).unwrap();
        let built = akb_oci::manifest::build_manifest(&dir, &packed, &BTreeMap::new()).unwrap();
        let storage = MemoryStorage::default();
        storage
            .blob_put(&packed.layer_digest, packed.layer_bytes.clone().into())
            .await
            .unwrap();
        let config =
            Config::try_parse_from(["akb-server", "--memory", "--namespace-policy", "any"])
                .unwrap();
        let root = tempfile::tempdir().unwrap();
        let index = FederationIndex::new(&config, root.path().to_path_buf());
        let admin = |_: &str| true;
        let team = |r: &str| r.starts_with("team/");
        let owner = index
            .admit(
                &storage,
                "kb/data-eng",
                &["1"],
                &built.digest,
                &built.manifest,
                &admin,
            )
            .await
            .unwrap();
        let racer = index
            .admit(
                &storage,
                "team/evil",
                &["1"],
                &built.digest,
                &built.manifest,
                &team,
            )
            .await
            .unwrap();
        index.commit(&storage, owner, &admin).await.unwrap();
        let e = index.commit(&storage, racer, &team).await.unwrap_err();
        assert!(
            e.message.contains("is held from `kb/data-eng`"),
            "{}",
            e.message
        );
        assert_eq!(
            index.view().held["data-eng"].record.repository,
            "kb/data-eng"
        );
    }

    #[test]
    fn yaml_parses_back_as_a_federation_manifest() {
        let v = json!({
            "ai-xf": "0.6",
            "federation": "akb",
            "vocabularies": {"types": "https://x/types.json"},
            "precedence": ["b", "a"],
            "bundles": [
                {"namespace": "a", "source": "oci", "ref": "127.0.0.1:5000/kb/a:1408535", "digest": "sha256:00"},
                {"namespace": "b", "source": "oci", "ref": "127.0.0.1:5000/kb/b@sha256:01", "digest": "sha256:01"},
            ],
        });
        let y = manifest_yaml(&v);
        let m = akb_aixf::manifest::FederationManifest::parse(&y).unwrap();
        assert!(m.issues.is_empty(), "{:?}\n{y}", m.issues);
        assert_eq!(m.precedence, vec!["b", "a"]);
        assert_eq!(
            m.bundles[0].ref_.as_deref(),
            Some("127.0.0.1:5000/kb/a:1408535")
        );
        assert_eq!(m.bundles[0].source, akb_aixf::manifest::BundleSource::Oci);
        assert_eq!(
            m.vocabularies.unwrap().types.as_deref(),
            Some("https://x/types.json")
        );
    }
}
