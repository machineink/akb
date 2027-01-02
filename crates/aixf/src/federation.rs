// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Federation (§9): several bundles held together, and the one resolution order of §9.2.
//!
//! A qualified reference resolves in the named bundle only (id, then alias with a warning);
//! qualifying with the containing bundle's own namespace is an error. An id reference resolves
//! at the first matching step: (1) own id, (2) own alias, (3) id in the other held bundles in
//! federation order, (4) alias there, (5) broken. Steps 2–4 always warn; steps 3 and 4 name
//! every namespace where a match was found. Federation order is `precedence` (held, not own,
//! first occurrence) followed by every other held namespace in UTF-8 byte order.

use akb_okf::bundle::TargetKind;
use akb_okf::paths::{self, Resolved};
use akb_okf::rules::Severity;
use serde::Serialize;
use serde_json::{Value, json};

use crate::identity::{self, AixfBundle};
use crate::links::{ToKind, classify_to};
use crate::manifest::{BundleSource, FederationManifest, ManifestIssue, Vocabularies};

/// How the `to` value was classified (§6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefKind {
    /// `namespace/id` or `ai-xf://…`.
    Qualified,
    /// A bundle path.
    Path,
    /// An id.
    Id,
}

/// How a target was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Via {
    /// By `id`.
    Id,
    /// By `aliases`.
    Alias,
    /// By path.
    Path,
}

/// The resolution step that decided (§9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResolutionStep {
    /// Step 1: an `id` in the containing bundle.
    OwnId,
    /// Step 2: an alias in the containing bundle (warning).
    OwnAlias,
    /// Step 3: an `id` in another held bundle (warning naming every candidate).
    OtherId,
    /// Step 4: an alias in another held bundle (warning naming every candidate).
    OtherAlias,
    /// Step 5: an id reference that matched nothing (tolerated, warning).
    Broken,
    /// A path that resolved in the containing bundle.
    OwnPath,
    /// A path that resolves to nothing (or outside the bundle).
    PathBroken,
    /// A qualified reference found by `id` in the named bundle.
    Qualified,
    /// A qualified reference found by alias in the named bundle (warning).
    QualifiedAlias,
    /// A qualified reference not found in a held bundle, or malformed (warning).
    QualifiedBroken,
    /// A qualified reference to a namespace that is not held (tolerated, warning).
    QualifiedUnheld,
    /// A reference qualified with the containing bundle's own namespace (error).
    SelfQualified,
    /// The containing namespace is not held by the federation (error).
    SourceNotHeld,
}

impl ResolutionStep {
    /// The §9.2 step number for unqualified id references (1–5); `None` otherwise.
    pub fn number(self) -> Option<u8> {
        match self {
            ResolutionStep::OwnId => Some(1),
            ResolutionStep::OwnAlias => Some(2),
            ResolutionStep::OtherId => Some(3),
            ResolutionStep::OtherAlias => Some(4),
            ResolutionStep::Broken => Some(5),
            _ => None,
        }
    }

    /// `true` for a resolution across a bundle boundary from an unqualified reference (steps 3, 4).
    pub fn is_cross_bundle_unqualified(self) -> bool {
        matches!(self, ResolutionStep::OtherId | ResolutionStep::OtherAlias)
    }
}

/// The result of resolving one `to` value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FedResolution {
    /// The value as written.
    pub to: String,
    /// Classification.
    pub kind: RefKind,
    /// The deciding step.
    pub step: ResolutionStep,
    /// `(namespace, concept identity)` of the target. The namespace is `""` when the containing
    /// bundle declares none.
    pub target: Option<(String, String)>,
    /// Bundle-relative path of the target concept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    /// How the target was found.
    pub via: Option<Via>,
    /// Steps 3 and 4: every namespace with a match, in federation order.
    pub candidates: Vec<String>,
    /// Written in the explicit `ai-xf://` form.
    pub explicit: bool,
    /// Warnings the rule calls for.
    pub warnings: Vec<String>,
    /// The error the rule calls for (self-qualified references).
    pub error: Option<String>,
}

impl FedResolution {
    fn new(to: &str, kind: RefKind) -> Self {
        FedResolution {
            to: to.to_string(),
            kind,
            step: ResolutionStep::Broken,
            target: None,
            target_path: None,
            via: None,
            candidates: vec![],
            explicit: false,
            warnings: vec![],
            error: None,
        }
    }

    /// `namespace/id` of the target (just `id` when the namespace is unknown).
    pub fn target_ref(&self) -> Option<String> {
        self.target.as_ref().map(|(ns, id)| {
            if ns.is_empty() {
                id.clone()
            } else {
                format!("{ns}/{id}")
            }
        })
    }

    /// The E15 resolver interface object: `{kind, target, via, warning, error, candidates}`.
    pub fn interface_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "target": self.target_ref(),
            "via": self.via,
            "warning": !self.warnings.is_empty(),
            "error": self.error.is_some(),
            "candidates": self.candidates,
        })
    }
}

/// Resolve a `to` value in one bundle, with no other bundles held (§9.2 steps 1, 2 and 5;
/// qualified references to other namespaces are tolerated as not held).
pub fn resolve_in_bundle(b: &AixfBundle, from_path: &str, to: &str) -> FedResolution {
    resolve_core(b, None, from_path, to, &mut Vec::new())
}

fn hit(r: &mut FedResolution, ns: &str, c: &akb_okf::Concept, step: ResolutionStep, via: Via) {
    r.step = step;
    r.target = Some((ns.to_string(), identity::identity(c)));
    r.target_path = Some(c.path.clone());
    r.via = Some(via);
}

/// Resolve a path `to` per OKF v0.3 §6 / AI-XF §6.1: `/` from the root, otherwise from the
/// concept's directory, with the root fallback for bundles declaring okf_version ≤ 0.2 or none.
/// No extension is added.
pub fn resolve_path(b: &AixfBundle, from_path: &str, to: &str) -> TargetKind {
    let Resolved::InBundle { path, rooted, .. } = paths::resolve(from_path, to) else {
        return TargetKind::Missing;
    };
    let k = b.okf.classify(&path);
    if k != TargetKind::Missing || rooted || !b.okf.legacy_fallbacks() {
        return k;
    }
    match paths::resolve_from_root(to) {
        Resolved::InBundle { path, .. } => b.okf.classify(&path),
        _ => TargetKind::Missing,
    }
}

fn resolve_core(
    own: &AixfBundle,
    others: Option<&[(&str, &AixfBundle)]>,
    from_path: &str,
    to: &str,
    trace: &mut Vec<String>,
) -> FedResolution {
    let own_ns = own.namespace.clone().unwrap_or_default();
    let classified = classify_to(to);
    let kind = match classified {
        ToKind::Qualified { .. } | ToKind::MalformedQualified { .. } => RefKind::Qualified,
        ToKind::Path(_) => RefKind::Path,
        ToKind::Id(_) => RefKind::Id,
    };
    let mut r = FedResolution::new(to, kind);
    trace.push(format!(
        "classified as {}",
        match kind {
            RefKind::Qualified => "a qualified reference",
            RefKind::Path => "a path",
            RefKind::Id => "an id",
        }
    ));
    match classified {
        ToKind::MalformedQualified { .. } => {
            r.explicit = true;
            r.step = ResolutionStep::QualifiedBroken;
            r.warnings.push(format!("`{to}` is an explicit ai-xf:// reference but not `namespace/id`; tolerated as a broken link (§9.2, §11.1)"));
            trace.push("malformed: no namespace/id after ai-xf://".into());
        }
        ToKind::Qualified {
            namespace,
            id,
            explicit,
            legacy_scheme,
        } => {
            r.explicit = explicit;
            if legacy_scheme {
                r.warnings
                    .push(format!("`{to}` uses an earlier spelling of ai-xf://"));
            }
            if !own_ns.is_empty() && namespace == own_ns {
                r.step = ResolutionStep::SelfQualified;
                r.error = Some(format!(
                    "`{to}` is qualified with the containing bundle's own namespace; producers MUST NOT qualify same-bundle references (§9.2)"
                ));
                trace.push(format!(
                    "namespace {namespace} is the containing bundle's own: error"
                ));
                return r;
            }
            let target = others.and_then(|o| o.iter().find(|(ns, _)| *ns == namespace));
            let Some((_, tb)) = target else {
                r.step = ResolutionStep::QualifiedUnheld;
                r.warnings.push(format!("`{to}`: namespace `{namespace}` is not held; tolerated as a broken link (§9.2, §11.1)"));
                trace.push(format!("namespace {namespace} is not held"));
                return r;
            };
            if let Some(c) = tb.concept_by_id(&id) {
                hit(&mut r, &namespace, c, ResolutionStep::Qualified, Via::Id);
                trace.push(format!("found by id in {namespace}"));
            } else if let Some(c) = tb.concept_by_alias(&id) {
                hit(
                    &mut r,
                    &namespace,
                    c,
                    ResolutionStep::QualifiedAlias,
                    Via::Alias,
                );
                let t = r.target_ref().unwrap_or_default();
                r.warnings.push(format!(
                    "`{to}` matches only an alias of `{t}`; link to `{t}` (§6.6)"
                ));
                trace.push(format!("no id `{id}` in {namespace}; found by alias"));
            } else {
                r.step = ResolutionStep::QualifiedBroken;
                r.warnings.push(format!("`{to}` does not resolve in bundle `{namespace}` by id or alias; tolerated (§11.1)"));
                trace.push(format!("no id or alias `{id}` in {namespace}"));
            }
        }
        ToKind::Path(p) => match resolve_path(own, from_path, &p) {
            TargetKind::Concept { id } => {
                if let Some(c) = own.concept_by_path_id(&id) {
                    hit(&mut r, &own_ns, c, ResolutionStep::OwnPath, Via::Path);
                }
                trace.push(format!("path resolves to concept {id}.md"));
            }
            TargetKind::Missing => {
                r.step = ResolutionStep::PathBroken;
                r.warnings.push(format!(
                    "path `{to}` does not resolve to a file in the bundle; tolerated (§11.1)"
                ));
                trace.push("path resolves to nothing in the bundle".into());
            }
            other => {
                r.step = ResolutionStep::OwnPath;
                r.warnings.push(format!(
                    "path `{to}` resolves to a file that is not a concept"
                ));
                trace.push(format!("path resolves to a non-concept ({other:?})"));
            }
        },
        ToKind::Id(id) => {
            if let Some(c) = own.concept_by_id(&id) {
                hit(&mut r, &own_ns, c, ResolutionStep::OwnId, Via::Id);
                trace.push(format!("step 1: id `{id}` found in the containing bundle"));
                return r;
            }
            trace.push(format!("step 1: no id `{id}` in the containing bundle"));
            if let Some(c) = own.concept_by_alias(&id) {
                hit(&mut r, &own_ns, c, ResolutionStep::OwnAlias, Via::Alias);
                let t = identity::identity(c);
                r.warnings.push(format!(
                    "`{to}` resolves only as an alias of `{t}`; link to `{t}` (§6.6)"
                ));
                trace.push(format!("step 2: alias of `{t}` in the containing bundle"));
                return r;
            }
            trace.push("step 2: no alias in the containing bundle".into());
            if let Some(others) = others {
                let order: Vec<&str> = others.iter().map(|(ns, _)| *ns).collect();
                trace.push(format!("federation order: [{}]", order.join(", ")));
                for (step, via) in [
                    (ResolutionStep::OtherId, Via::Id),
                    (ResolutionStep::OtherAlias, Via::Alias),
                ] {
                    let found: Vec<(&str, &akb_okf::Concept)> = others
                        .iter()
                        .filter_map(|(ns, ob)| {
                            if via == Via::Id {
                                ob.concept_by_id(&id)
                            } else {
                                ob.concept_by_alias(&id)
                            }
                            .map(|c| (*ns, c))
                        })
                        .collect();
                    let n = if via == Via::Id { 3 } else { 4 };
                    if let Some(&(ns, c)) = found.first() {
                        hit(&mut r, ns, c, step, via);
                        r.candidates = found.iter().map(|(ns, _)| ns.to_string()).collect();
                        let t = r.target_ref().unwrap_or_default();
                        let what = if via == Via::Id { "an id" } else { "an alias" };
                        r.warnings.push(format!(
                            "`{to}` is unqualified and matches {what} in other bundle(s) [{}] (federation order); resolved to `{t}`; qualify the reference (§9.2)",
                            r.candidates.join(", ")
                        ));
                        trace.push(format!(
                            "step {n}: found by {} in [{}]; chose {ns}",
                            if via == Via::Id { "id" } else { "alias" },
                            r.candidates.join(", ")
                        ));
                        return r;
                    }
                    trace.push(format!(
                        "step {n}: no {} `{id}` in other bundles",
                        if via == Via::Id { "id" } else { "alias" }
                    ));
                }
            }
            r.step = ResolutionStep::Broken;
            r.warnings.push(format!(
                "`{to}` does not resolve by id, path or alias; tolerated as a broken link (§11.1)"
            ));
            trace.push("step 5: broken link (tolerated)".into());
        }
    }
    r
}

/// The pull cache next to a federation manifest: `<manifest dir>/.akb/oci/<algo>/<hex>/`
/// holds one OCI artifact (`akb federation pull`).
pub const OCI_CACHE_DIR: &str = ".akb/oci";
/// The exact manifest bytes of a cached artifact, inside its cache entry.
pub const OCI_CACHE_MANIFEST: &str = "manifest.json";
/// The unpacked bundle of a cached artifact, inside its cache entry.
pub const OCI_CACHE_BUNDLE_DIR: &str = "bundle";

/// The unpacked bundle of the cached OCI artifact with manifest digest `digest`, after checking
/// that the cached `manifest.json` hashes to it (feature `fs`).
#[cfg(feature = "fs")]
fn oci_cached_bundle(dir: &std::path::Path, digest: &str) -> Result<std::path::PathBuf, String> {
    use sha2::Digest as _;
    let Some((algo, hex)) = digest.split_once(':') else {
        return Err(format!("digest `{digest}` is not <algorithm>:<hex>"));
    };
    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("digest `{digest}` is not <algorithm>:<hex>"));
    }
    let entry = dir.join(OCI_CACHE_DIR).join(algo).join(hex);
    let manifest = entry.join(OCI_CACHE_MANIFEST);
    let bytes = std::fs::read(&manifest).map_err(|_| {
        format!(
            "OCI artifact {digest} is not in the pull cache ({}); run `akb federation pull`",
            entry.display()
        )
    })?;
    let actual: String = match algo {
        "sha256" => sha2::Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        "sha512" => sha2::Sha512::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        other => return Err(format!("digest algorithm `{other}` is not supported")),
    };
    if actual != hex.to_ascii_lowercase() {
        return Err(format!(
            "cached {} hashes to {algo}:{actual}, not {digest}",
            manifest.display()
        ));
    }
    let root = entry.join(OCI_CACHE_BUNDLE_DIR);
    if root.is_dir() {
        Ok(root)
    } else {
        Err(format!("{} is missing", root.display()))
    }
}

/// A `bundles[]` entry the federation does not hold locally.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotHeld {
    /// Namespace.
    pub namespace: String,
    /// Source kind.
    pub source: BundleSource,
    /// Why it is not held.
    pub reason: String,
}

/// Several bundles held together (§9).
#[derive(Debug, Clone, Default)]
pub struct Federation {
    /// Held bundles; each is addressed by its [`AixfBundle::namespace`].
    pub bundles: Vec<AixfBundle>,
    /// Declared resolution order (§9.5 `precedence`).
    pub precedence: Vec<String>,
    /// The federation manifest, when one was used.
    pub manifest: Option<FederationManifest>,
    /// Entries not held locally (git and OCI sources without a local `path`, unreadable roots).
    pub not_held: Vec<NotHeld>,
    /// Problems: the manifest's own issues plus loading problems.
    pub issues: Vec<ManifestIssue>,
}

impl Federation {
    /// Hold `bundles` with a declared `precedence`. Bundles without a namespace, or repeating
    /// one, are kept but unreachable, and reported in [`issues`](Self::issues).
    pub fn new(bundles: Vec<AixfBundle>, precedence: Vec<String>) -> Self {
        let mut f = Federation {
            bundles,
            precedence,
            ..Default::default()
        };
        f.check_namespaces();
        f
    }

    fn check_namespaces(&mut self) {
        let mut seen: Vec<&str> = vec![];
        let mut issues = vec![];
        for b in &self.bundles {
            match b.namespace.as_deref() {
                None => issues.push(ManifestIssue {
                    severity: Severity::Warning,
                    message: format!(
                        "bundle {} declares no namespace and cannot be addressed (§9.1)",
                        b.okf.root
                    ),
                }),
                Some(ns) if seen.contains(&ns) => issues.push(ManifestIssue {
                    severity: Severity::Error,
                    message: format!(
                        "namespace `{ns}` is held twice; the first bundle wins (§9.1)"
                    ),
                }),
                Some(ns) => seen.push(ns),
            }
        }
        self.issues.extend(issues);
    }

    /// Hold the bundles a federation manifest names, from bundles already loaded (WASM-friendly).
    /// Each entry is paired with the loaded bundle of the same namespace; entries without one
    /// are [`not_held`](Self::not_held).
    pub fn from_manifest(manifest: FederationManifest, loaded: Vec<AixfBundle>) -> Self {
        let mut f = Federation {
            precedence: manifest.precedence.clone(),
            issues: manifest.issues.clone(),
            ..Default::default()
        };
        let mut loaded: Vec<Option<AixfBundle>> = loaded.into_iter().map(Some).collect();
        for e in &manifest.bundles {
            let slot = loaded.iter_mut().find(|b| {
                b.as_ref()
                    .is_some_and(|b| b.namespace.as_deref() == Some(e.namespace.as_str()))
            });
            match slot.and_then(Option::take) {
                Some(b) => f.bundles.push(b),
                None => f.not_held.push(NotHeld {
                    namespace: e.namespace.clone(),
                    source: e.source.clone(),
                    reason: "no loaded bundle declares this namespace".into(),
                }),
            }
        }
        for b in loaded.into_iter().flatten() {
            f.issues.push(ManifestIssue {
                severity: Severity::Warning,
                message: format!(
                    "bundle {} ({}) is not listed in the federation manifest",
                    b.okf.root,
                    b.namespace.as_deref().unwrap_or("no namespace")
                ),
            });
            f.bundles.push(b);
        }
        f.manifest = Some(manifest);
        f.check_namespaces();
        f
    }

    /// Load a `federation.ai-xf.yaml` (feature `fs`). `path` sources (and any entry with a local
    /// `path`) resolve relative to the manifest. An OCI source with a `digest` is held when the
    /// pull cache next to the manifest has it (`.akb/oci/<algo>/<hex>/`, its `manifest.json`
    /// hashing to the digest); git sources and uncached OCI sources are reported as not held,
    /// since fetching is out of scope here. A held bundle's own namespace MUST equal
    /// the entry's (§9.5); a mismatch is an issue and the entry's namespace is used.
    #[cfg(feature = "fs")]
    pub fn load(manifest_path: impl AsRef<std::path::Path>) -> Result<Self, crate::AixfError> {
        let mp = manifest_path.as_ref();
        let text = std::fs::read_to_string(mp).map_err(|source| crate::AixfError::Io {
            path: mp.display().to_string(),
            source,
        })?;
        let manifest =
            FederationManifest::parse(&text).map_err(|source| crate::AixfError::Manifest {
                path: mp.display().to_string(),
                source,
            })?;
        let dir = mp
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let mut f = Federation {
            precedence: manifest.precedence.clone(),
            issues: manifest.issues.clone(),
            ..Default::default()
        };
        for e in &manifest.bundles {
            let not_held = |reason: String| NotHeld {
                namespace: e.namespace.clone(),
                source: e.source.clone(),
                reason,
            };
            if e.path.is_none()
                && e.source == BundleSource::Oci
                && let Some(digest) = &e.digest
            {
                match oci_cached_bundle(&dir, digest) {
                    Ok(root) => match AixfBundle::load(&root) {
                        Ok(mut b) => {
                            if b.namespace.as_deref() != Some(e.namespace.as_str()) {
                                f.issues.push(ManifestIssue {
                                    severity: Severity::Error,
                                    message: format!("bundles[{}] ({}): the pulled bundle's manifest declares namespace `{}`; they MUST be equal (§9.5)", e.index, e.namespace, b.namespace.as_deref().unwrap_or("")),
                                });
                                b.namespace = Some(e.namespace.clone());
                            }
                            f.bundles.push(b);
                        }
                        Err(err) => f.not_held.push(not_held(err.to_string())),
                    },
                    Err(reason) => f.not_held.push(not_held(reason)),
                }
                continue;
            }
            let Some(rel) = &e.path else {
                let reason = match e.source {
                    BundleSource::Git => {
                        "git source: fetching is out of scope; add `path` pointing at a local checkout"
                    }
                    BundleSource::Oci => {
                        "OCI reference without a digest; add `digest` and run `akb federation pull`, or add `path` pointing at an unpacked copy"
                    }
                    _ => "no local `path`",
                };
                f.not_held.push(not_held(reason.into()));
                continue;
            };
            let root = dir.join(rel);
            match AixfBundle::load(&root) {
                Err(err) => {
                    f.issues.push(ManifestIssue {
                        severity: Severity::Error,
                        message: format!(
                            "bundles[{}] ({}): cannot load {}: {err}",
                            e.index,
                            e.namespace,
                            root.display()
                        ),
                    });
                    f.not_held.push(not_held(err.to_string()));
                }
                Ok(b) if b.manifest_file.is_none() => {
                    f.issues.push(ManifestIssue {
                        severity: Severity::Error,
                        message: format!(
                            "bundles[{}] ({}): {} has no {}",
                            e.index,
                            e.namespace,
                            root.display(),
                            crate::MANIFEST_FILE
                        ),
                    });
                    f.not_held
                        .push(not_held(format!("no {}", crate::MANIFEST_FILE)));
                }
                Ok(mut b) => {
                    if b.namespace.as_deref() != Some(e.namespace.as_str()) {
                        f.issues.push(ManifestIssue {
                            severity: Severity::Error,
                            message: format!("bundles[{}] ({}): the bundle manifest declares namespace `{}`; they MUST be equal (§9.5)", e.index, e.namespace, b.namespace.as_deref().unwrap_or("")),
                        });
                        b.namespace = Some(e.namespace.clone());
                    }
                    f.bundles.push(b);
                }
            }
        }
        f.manifest = Some(manifest);
        f.check_namespaces();
        Ok(f)
    }

    /// Discover bundles by scanning `root` for `manifest.ai-xf.yaml` (feature `fs`; §9.5 allows
    /// consumers to discover bundle roots this way). Nested bundles are separate bundles.
    /// Directories starting with `.` and symbolic links are not followed.
    #[cfg(feature = "fs")]
    pub fn discover(root: impl AsRef<std::path::Path>) -> Result<Self, crate::AixfError> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            if dir.join(crate::MANIFEST_FILE).is_file()
                || crate::LEGACY_MANIFEST_FILES
                    .iter()
                    .any(|n| dir.join(n).is_file())
            {
                out.push(dir.to_path_buf());
            }
            let Ok(rd) = std::fs::read_dir(dir) else {
                return;
            };
            let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    walk(&e.path(), out);
                }
            }
        }
        let mut roots = vec![];
        walk(root.as_ref(), &mut roots);
        let mut bundles = vec![];
        for r in roots {
            bundles.push(AixfBundle::load(&r)?);
        }
        Ok(Federation::new(bundles, vec![]))
    }

    /// Held bundle by namespace (the first, when held twice).
    pub fn bundle(&self, namespace: &str) -> Option<&AixfBundle> {
        self.bundles
            .iter()
            .find(|b| b.namespace.as_deref() == Some(namespace))
    }

    /// Held namespaces, in holding order, without repeats.
    pub fn namespaces(&self) -> Vec<&str> {
        let mut out: Vec<&str> = vec![];
        for ns in self.bundles.iter().filter_map(|b| b.namespace.as_deref()) {
            if !out.contains(&ns) {
                out.push(ns);
            }
        }
        out
    }

    /// Federation-wide vocabularies from the manifest.
    pub fn vocabularies(&self) -> Option<&Vocabularies> {
        self.manifest.as_ref().and_then(|m| m.vocabularies.as_ref())
    }

    /// The other held namespaces in resolution order for a reference from `own` (§9.2):
    /// `precedence` first (held, not own, first occurrence), then the rest in UTF-8 byte order.
    pub fn federation_order(&self, own: Option<&str>) -> Vec<&str> {
        let held: Vec<&str> = self
            .namespaces()
            .into_iter()
            .filter(|ns| Some(*ns) != own)
            .collect();
        let mut out: Vec<&str> = vec![];
        for p in &self.precedence {
            if let Some(ns) = held.iter().find(|h| **h == p.as_str())
                && !out.contains(ns)
            {
                out.push(ns);
            }
        }
        let mut rest: Vec<&str> = held.into_iter().filter(|ns| !out.contains(ns)).collect();
        rest.sort_unstable();
        out.extend(rest);
        out
    }

    /// Resolve `to`, written in the concept at bundle-relative `from_concept_path` of bundle
    /// `from_namespace`, exactly in the §9.2 order.
    pub fn resolve(
        &self,
        from_namespace: &str,
        from_concept_path: &str,
        to: &str,
    ) -> FedResolution {
        self.resolve_traced(from_namespace, from_concept_path, to).0
    }

    fn resolve_traced(
        &self,
        from_namespace: &str,
        from_concept_path: &str,
        to: &str,
    ) -> (FedResolution, Vec<String>) {
        let mut trace = vec![];
        let Some(own) = self.bundle(from_namespace) else {
            let kind = match classify_to(to) {
                ToKind::Path(_) => RefKind::Path,
                ToKind::Id(_) => RefKind::Id,
                _ => RefKind::Qualified,
            };
            let mut r = FedResolution::new(to, kind);
            r.step = ResolutionStep::SourceNotHeld;
            r.error = Some(format!(
                "namespace `{from_namespace}` is not held by this federation"
            ));
            trace.push(r.error.clone().unwrap_or_default());
            return (r, trace);
        };
        let others: Vec<(&str, &AixfBundle)> = self
            .federation_order(Some(from_namespace))
            .into_iter()
            .filter_map(|ns| self.bundle(ns).map(|b| (ns, b)))
            .collect();
        let r = resolve_core(own, Some(&others), from_concept_path, to, &mut trace);
        (r, trace)
    }

    /// A human-readable trace of [`resolve`](Self::resolve), step by step.
    pub fn explain(&self, from_namespace: &str, from_concept_path: &str, to: &str) -> String {
        let (r, trace) = self.resolve_traced(from_namespace, from_concept_path, to);
        let mut out = format!("resolve `{to}` from {from_namespace}:{from_concept_path}\n");
        for t in trace {
            out.push_str("  - ");
            out.push_str(&t);
            out.push('\n');
        }
        let step = r
            .step
            .number()
            .map(|n| format!("step {n}, "))
            .unwrap_or_default();
        let via = r
            .via
            .map(|v| {
                format!(
                    " via {}",
                    serde_json::to_value(v)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_default()
                )
            })
            .unwrap_or_default();
        match r.target_ref() {
            Some(t) => out.push_str(&format!("result: {t} ({step}{:?}{via})\n", r.step)),
            None => out.push_str(&format!("result: no target ({step}{:?})\n", r.step)),
        }
        for w in &r.warnings {
            out.push_str(&format!("warning: {w}\n"));
        }
        if let Some(e) = &r.error {
            out.push_str(&format!("error: {e}\n"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akb_okf::bundle::InputFile;

    fn bundle(ns: &str, concepts: &[(&str, &str)]) -> AixfBundle {
        let mut files = vec![InputFile::text(
            "manifest.ai-xf.yaml",
            format!("ai-xf: \"0.6\"\nname: {ns}\nnamespace: {ns}\n"),
        )];
        for (path, extra) in concepts {
            let id = path.trim_end_matches(".md").rsplit('/').next().unwrap();
            files.push(InputFile::text(
                *path,
                format!("---\ntype: Concept\nid: {id}\n{extra}---\n"),
            ));
        }
        AixfBundle::from_files(ns, files)
    }

    #[test]
    fn order_and_steps() {
        let f = Federation::new(
            vec![
                bundle(
                    "alpha",
                    &[
                        ("concepts/glossary.md", ""),
                        ("concepts/renamed.md", "aliases: [old-name]\n"),
                    ],
                ),
                bundle("teama", &[("concepts/handbook.md", "")]),
                bundle(
                    "team-b",
                    &[("concepts/handbook.md", ""), ("concepts/old-name.md", "")],
                ),
            ],
            vec![],
        );
        assert_eq!(f.federation_order(Some("alpha")), vec!["team-b", "teama"]);
        let r = f.resolve("alpha", "concepts/glossary.md", "handbook");
        assert_eq!(
            (r.step, r.target_ref().as_deref(), r.candidates.clone()),
            (
                ResolutionStep::OtherId,
                Some("team-b/handbook"),
                vec!["team-b".to_string(), "teama".to_string()]
            )
        );
        assert!(r.warnings[0].contains("[team-b, teama]"));
        let r = f.resolve("alpha", "concepts/glossary.md", "old-name");
        assert_eq!(
            (r.step, r.target_ref().as_deref()),
            (ResolutionStep::OwnAlias, Some("alpha/renamed"))
        );
        let r = f.resolve("alpha", "concepts/glossary.md", "alpha/glossary");
        assert_eq!(r.step, ResolutionStep::SelfQualified);
        assert!(r.warnings.is_empty() && r.error.is_some());
        let r = f.resolve("alpha", "concepts/glossary.md", "glossary");
        assert_eq!((r.step.number(), r.warnings.len()), (Some(1), 0));
        assert!(
            f.explain("alpha", "concepts/glossary.md", "handbook")
                .contains("step 3")
        );
        let with_precedence = Federation {
            precedence: vec!["teama".into(), "teama".into(), "zzz".into()],
            ..f
        };
        assert_eq!(
            with_precedence.federation_order(Some("alpha")),
            vec!["teama", "team-b"]
        );
    }
}
