// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Push and pull whole bundles, and the local pull cache that lets a federation manifest's
//! `source: oci` entries resolve offline (AI-XF §9.5, Appendix C).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bytes::Bytes;
use serde::Serialize;

use crate::client::{ClientOptions, RegistryClient};
use crate::digest::{Algorithm, Digest};
use crate::error::OciError;
use crate::manifest::build_manifest;
use crate::pack::{
    UnpackLimits, UnpackOptions, UnpackReport, is_packed_path, list_bundle, pack_bundle_with,
    unpack_bundle,
};
use crate::reference::Reference;
use crate::types::{
    EMPTY_JSON, ImageIndex, ImageManifest, MEDIA_TYPE_DOCKER_MANIFEST_LIST, MEDIA_TYPE_IMAGE_INDEX,
    MEDIA_TYPE_IMAGE_MANIFEST, annotations as ann,
};

pub use akb_aixf::federation::{OCI_CACHE_BUNDLE_DIR, OCI_CACHE_DIR, OCI_CACHE_MANIFEST};

/// Options for [`push_bundle`].
#[derive(Debug, Clone)]
pub struct PushOptions {
    /// Client options.
    pub client: ClientOptions,
    /// Digest algorithm of the layer and the manifest (default sha512; a reference pinned to a
    /// digest uses that digest's algorithm). The config stays the sha256 empty descriptor.
    pub digest_algorithm: Algorithm,
    /// Extra manifest annotations (they win over the derived ones).
    pub annotations: BTreeMap<String, String>,
    /// Source commit (`org.opencontainers.image.revision`).
    pub revision: Option<String>,
    /// Source URL (`org.opencontainers.image.source`).
    pub source: Option<String>,
    /// Repository to try a cross-repository blob mount from.
    pub mount_from: Option<String>,
}

impl Default for PushOptions {
    fn default() -> Self {
        PushOptions {
            client: ClientOptions::default(),
            digest_algorithm: Algorithm::Sha512,
            annotations: BTreeMap::new(),
            revision: None,
            source: None,
            mount_from: None,
        }
    }
}

/// What [`push_bundle`] pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushResult {
    /// The reference pushed to, pinned to the manifest digest.
    pub reference: String,
    /// Manifest digest (the federation `digest`, §9.5).
    pub manifest_digest: Digest,
    /// Layer digest.
    pub layer_digest: Digest,
    /// Layer size in bytes.
    pub size: u64,
    /// Manifest annotations.
    pub annotations: BTreeMap<String, String>,
    /// Files in the layer.
    pub files: usize,
    /// Symbolic links left out of the layer.
    pub skipped_symlinks: Vec<String>,
    /// Hidden paths (dotfiles, `.akb/`, …) left out of the layer; `.git` is not listed.
    pub skipped_hidden: Vec<String>,
    /// `false` when the layer was already in the registry.
    pub layer_uploaded: bool,
}

/// Pack `dir` deterministically, upload the empty config and the layer, and push the manifest.
/// A sha256 manifest is pushed by tag (or by digest when the reference names only a digest,
/// which must then match); another algorithm is pushed by digest with the tag as an OCI-Tag
/// parameter, so the tag names the sha512 digest.
pub async fn push_bundle(
    dir: impl AsRef<Path>,
    reference: &Reference,
    opts: &PushOptions,
) -> Result<PushResult, OciError> {
    let dir = dir.as_ref();
    let algorithm = reference
        .digest
        .as_ref()
        .map_or(opts.digest_algorithm, Digest::algorithm);
    let packed = pack_bundle_with(dir, algorithm)?;
    let mut extra = opts.annotations.clone();
    if let Some(r) = &opts.revision {
        extra.insert(ann::REVISION.into(), r.clone());
    }
    if let Some(s) = &opts.source {
        extra.insert(ann::SOURCE.into(), s.clone());
    }
    let built = build_manifest(dir, &packed, &extra)?;
    if let Some(want) = &reference.digest
        && *want != built.digest
    {
        return Err(OciError::Refused(format!(
            "reference pins {want} but the bundle's manifest is {}",
            built.digest
        )));
    }
    let client = RegistryClient::new(opts.client.clone())?;
    let mount = opts.mount_from.as_deref();
    client
        .push_blob(
            reference,
            &built.manifest.config.digest,
            Bytes::from_static(EMPTY_JSON),
            mount,
        )
        .await?;
    let layer_uploaded = client
        .push_blob(
            reference,
            &packed.layer_digest,
            Bytes::from(packed.layer_bytes.clone()),
            mount,
        )
        .await?;
    let bytes = Bytes::from(built.bytes.clone());
    let digest = match (&reference.tag, algorithm) {
        (Some(tag), Algorithm::Sha256) => {
            client
                .push_manifest(reference, tag, MEDIA_TYPE_IMAGE_MANIFEST, bytes)
                .await?
        }
        (Some(tag), _) => {
            client
                .push_manifest_tagged(
                    reference,
                    &built.digest,
                    &[tag.as_str()],
                    MEDIA_TYPE_IMAGE_MANIFEST,
                    bytes,
                )
                .await?
        }
        (None, _) => {
            client
                .push_manifest(
                    reference,
                    &built.digest.to_string(),
                    MEDIA_TYPE_IMAGE_MANIFEST,
                    bytes,
                )
                .await?
        }
    };
    Ok(PushResult {
        reference: reference.with_digest(digest.clone()).to_string(),
        manifest_digest: digest,
        layer_digest: packed.layer_digest,
        size: packed.size,
        annotations: built.manifest.annotations.unwrap_or_default(),
        files: packed.entries.len(),
        skipped_symlinks: packed.skipped_symlinks,
        skipped_hidden: packed.skipped_hidden,
        layer_uploaded,
    })
}

/// Options for [`pull_bundle`].
#[derive(Debug, Clone, Default)]
pub struct PullOptions {
    /// Client options.
    pub client: ClientOptions,
    /// Make an existing destination mirror the artifact: files with the same path are
    /// replaced, and files, directories and symbolic links the layer does not hold are removed
    /// (symbolic links are removed, never followed). Paths a layer can never hold (a component
    /// starting with `.`, such as `.git/` or the `.akb/` cache; `.okf/` excepted) are kept.
    pub force: bool,
    /// Unpack limits.
    pub limits: UnpackLimits,
}

/// What [`pull_bundle`] pulled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PullResult {
    /// The reference pulled, pinned to the manifest digest.
    pub reference: String,
    /// Manifest digest.
    pub manifest_digest: Digest,
    /// Layer digest.
    pub layer_digest: Digest,
    /// Layer size in bytes.
    pub size: u64,
    /// Files written.
    pub files: usize,
    /// Manifest annotations.
    pub annotations: BTreeMap<String, String>,
    /// Destination directory.
    pub dest: String,
    /// Paths removed from the destination by [`PullOptions::force`] (directories end in `/`).
    pub removed: Vec<String>,
}

/// A bundle manifest fetched and verified, with its layer.
#[derive(Debug, Clone)]
pub struct FetchedBundle {
    /// Manifest bytes, exactly as served.
    pub manifest_bytes: Bytes,
    /// Manifest digest.
    pub manifest_digest: Digest,
    /// Parsed manifest.
    pub manifest: ImageManifest,
    /// Layer bytes, verified against the layer descriptor.
    pub layer: Bytes,
}

impl FetchedBundle {
    /// The bundle layer's digest.
    pub fn layer_digest(&self) -> Digest {
        self.manifest
            .bundle_layer()
            .map(|l| l.digest.clone())
            .unwrap_or_else(|| Digest::sha256(&self.layer))
    }

    /// Unpack options for this layer: layers made by `oras push <dir>` carry the directory
    /// name, which is stripped.
    pub fn unpack_options(&self, limits: UnpackLimits) -> UnpackOptions {
        let strip_prefix = self
            .manifest
            .bundle_layer()
            .and_then(|l| l.oras_directory().map(str::to_string));
        UnpackOptions {
            limits,
            strip_prefix,
        }
    }
}

/// Fetch a bundle's manifest (an index is followed to its first AI-XF manifest, else its first
/// manifest) and layer, verifying every digest. When the reference carries a digest, the
/// manifest (or index) digest must equal it.
pub async fn fetch_bundle(
    client: &RegistryClient,
    reference: &Reference,
) -> Result<FetchedBundle, OciError> {
    let mut pulled = client.pull_manifest(reference, &reference.target()).await?;
    if let Some(want) = &reference.digest {
        want.verify(&pulled.bytes)?;
    }
    if pulled.media_type == MEDIA_TYPE_IMAGE_INDEX
        || pulled.media_type == MEDIA_TYPE_DOCKER_MANIFEST_LIST
    {
        let index: ImageIndex = serde_json::from_slice(&pulled.bytes)
            .map_err(|e| OciError::Invalid(format!("image index: {e}")))?;
        let pick = index
            .manifests
            .iter()
            .find(|m| m.artifact_type.as_deref() == Some(crate::types::ARTIFACT_TYPE_AIXF_BUNDLE))
            .or_else(|| index.manifests.first())
            .ok_or_else(|| OciError::Invalid("image index lists no manifests".into()))?;
        pulled = client
            .pull_manifest(reference, &pick.digest.to_string())
            .await?;
    }
    let manifest: ImageManifest = serde_json::from_slice(&pulled.bytes)
        .map_err(|e| OciError::Invalid(format!("manifest {}: {e}", pulled.digest)))?;
    let layer_desc = manifest
        .bundle_layer()
        .ok_or_else(|| {
            OciError::Invalid(format!(
                "manifest {} has no AI-XF bundle layer ({})",
                pulled.digest,
                crate::types::MEDIA_TYPE_AIXF_LAYER
            ))
        })?
        .clone();
    let layer = client
        .pull_blob(reference, &layer_desc.digest, Some(layer_desc.size))
        .await?;
    Ok(FetchedBundle {
        manifest_bytes: pulled.bytes,
        manifest_digest: pulled.digest,
        manifest,
        layer,
    })
}

fn is_empty_dir(p: &Path) -> bool {
    std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_none())
}

/// Remove from `root` everything the layer listing does not hold, without following symbolic
/// links. Paths that a layer can never hold ([`is_packed_path`] is false) are kept.
fn prune_to(root: &Path, layer: &UnpackReport) -> Result<Vec<String>, OciError> {
    let files: BTreeSet<&str> = layer.files.iter().map(String::as_str).collect();
    let mut dirs: BTreeSet<String> = layer.directories.iter().cloned().collect();
    for f in &layer.files {
        let mut p = f.as_str();
        while let Some((parent, _)) = p.rsplit_once('/') {
            dirs.insert(parent.to_string());
            p = parent;
        }
    }
    let mut removed = vec![];
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        let dir = if rel.is_empty() {
            root.to_path_buf()
        } else {
            root.join(&rel)
        };
        let entries = std::fs::read_dir(&dir).map_err(|e| OciError::io(dir.display(), e))?;
        for e in entries {
            let e = e.map_err(|e| OciError::io(dir.display(), e))?;
            let name = e.file_name().to_string_lossy().to_string();
            let child = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if !is_packed_path(&child) {
                continue;
            }
            let path = e.path();
            // `DirEntry::file_type` does not follow symbolic links.
            let ft = e.file_type().map_err(|e| OciError::io(path.display(), e))?;
            if ft.is_dir() {
                if dirs.contains(&child) {
                    stack.push(child);
                } else {
                    // `remove_dir_all` removes symbolic links inside without following them.
                    std::fs::remove_dir_all(&path).map_err(|e| OciError::io(path.display(), e))?;
                    removed.push(format!("{child}/"));
                }
            } else if !(ft.is_file() && files.contains(child.as_str())) {
                std::fs::remove_file(&path).map_err(|e| OciError::io(path.display(), e))?;
                removed.push(child);
            }
        }
    }
    removed.sort();
    Ok(removed)
}

/// Pull a bundle into `dest`. A non-empty `dest` is refused unless [`PullOptions::force`],
/// which makes it mirror the artifact (see there); `--force` refuses a `dest` that is a
/// symbolic link or not a directory.
pub async fn pull_bundle(
    reference: &Reference,
    dest: impl AsRef<Path>,
    opts: &PullOptions,
) -> Result<PullResult, OciError> {
    let dest = dest.as_ref();
    let existing = std::fs::symlink_metadata(dest).ok();
    if let Some(m) = &existing
        && opts.force
        && !m.file_type().is_dir()
    {
        return Err(OciError::Refused(format!(
            "{} is {}, not a directory; --force only mirrors into a real directory",
            dest.display(),
            if m.file_type().is_symlink() {
                "a symbolic link"
            } else {
                "a file"
            }
        )));
    }
    if existing.is_some() && !opts.force && !is_empty_dir(dest) {
        return Err(OciError::Refused(format!(
            "{} exists and is not empty; pass --force to make it mirror the artifact",
            dest.display()
        )));
    }
    let client = RegistryClient::new(opts.client.clone())?;
    let fetched = fetch_bundle(&client, reference).await?;
    let layer_digest = fetched.layer_digest();
    let unpack_opts = fetched.unpack_options(opts.limits);
    layer_digest.verify(&fetched.layer)?;
    let removed = if opts.force && existing.is_some() {
        let listing = list_bundle(&fetched.layer, &unpack_opts)?;
        prune_to(dest, &listing)?
    } else {
        vec![]
    };
    let report = unpack_bundle(&fetched.layer, &layer_digest, dest, &unpack_opts)?;
    Ok(PullResult {
        reference: reference
            .with_digest(fetched.manifest_digest.clone())
            .to_string(),
        manifest_digest: fetched.manifest_digest.clone(),
        layer_digest,
        size: fetched.layer.len() as u64,
        files: report.files.len(),
        annotations: fetched.manifest.annotations.clone().unwrap_or_default(),
        dest: dest.display().to_string(),
        removed,
    })
}

/// `<root>/.akb/oci/<algorithm>/<hex>/`: one cached artifact.
pub fn cache_entry(root: impl AsRef<Path>, digest: &Digest) -> PathBuf {
    root.as_ref()
        .join(OCI_CACHE_DIR)
        .join(digest.algorithm().as_str())
        .join(digest.hex())
}

/// A bundle held in the pull cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CachedBundle {
    /// The reference pulled, pinned to the manifest digest.
    pub reference: String,
    /// Manifest digest.
    pub manifest_digest: Digest,
    /// Layer digest.
    pub layer_digest: Digest,
    /// Layer size.
    pub size: u64,
    /// Files unpacked.
    pub files: usize,
    /// The cache entry (`.akb/oci/<algo>/<hex>/`).
    pub entry: String,
    /// The unpacked bundle (`<entry>/bundle/`).
    pub bundle_dir: String,
    /// `true` when the entry was already cached and verified, so nothing was fetched.
    pub cached: bool,
}

/// `Ok(bundle dir)` when `<root>/.akb/oci/<algo>/<hex>/manifest.json` exists and hashes to
/// `digest`, and the unpacked bundle is next to it.
pub fn verify_cache_entry(root: impl AsRef<Path>, digest: &Digest) -> Result<PathBuf, String> {
    let entry = cache_entry(root, digest);
    let bytes = std::fs::read(entry.join(OCI_CACHE_MANIFEST))
        .map_err(|e| format!("{}: {e}", entry.join(OCI_CACHE_MANIFEST).display()))?;
    digest.verify(&bytes).map_err(|e| e.to_string())?;
    let dir = entry.join(OCI_CACHE_BUNDLE_DIR);
    if dir.is_dir() {
        Ok(dir)
    } else {
        Err(format!("{} is missing", dir.display()))
    }
}

/// Pull the bundle `reference@digest` into the cache under `root`, unless a verified entry
/// already exists. The pull is by digest, so a moved tag cannot change what is held.
pub async fn pull_to_cache(
    reference: &Reference,
    digest: &Digest,
    root: impl AsRef<Path>,
    opts: &PullOptions,
) -> Result<CachedBundle, OciError> {
    let root = root.as_ref();
    let pinned = reference.with_digest(digest.clone());
    let entry = cache_entry(root, digest);
    if let Ok(dir) = verify_cache_entry(root, digest) {
        let bytes = std::fs::read(entry.join(OCI_CACHE_MANIFEST))
            .map_err(|e| OciError::io(entry.display(), e))?;
        let m: ImageManifest = serde_json::from_slice(&bytes)
            .map_err(|e| OciError::Invalid(format!("cached manifest: {e}")))?;
        let layer = m
            .bundle_layer()
            .ok_or_else(|| OciError::Invalid("cached manifest has no bundle layer".into()))?;
        return Ok(CachedBundle {
            reference: pinned.to_string(),
            manifest_digest: digest.clone(),
            layer_digest: layer.digest.clone(),
            size: layer.size,
            files: count_files(&dir),
            entry: entry.display().to_string(),
            bundle_dir: dir.display().to_string(),
            cached: true,
        });
    }
    let client = RegistryClient::new(opts.client.clone())?;
    let fetched = fetch_bundle(&client, &pinned).await?;
    let layer_digest = fetched.layer_digest();
    // Unpack into a fresh staging directory, then move it into place.
    let parent = entry
        .parent()
        .ok_or_else(|| OciError::Invalid("cache entry has no parent".into()))?;
    std::fs::create_dir_all(parent).map_err(|e| OciError::io(parent.display(), e))?;
    let staging = parent.join(format!(".{}.partial", digest.hex()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| OciError::io(staging.display(), e))?;
    let report = unpack_bundle(
        &fetched.layer,
        &layer_digest,
        staging.join(OCI_CACHE_BUNDLE_DIR),
        &fetched.unpack_options(opts.limits),
    )?;
    std::fs::write(staging.join(OCI_CACHE_MANIFEST), &fetched.manifest_bytes)
        .map_err(|e| OciError::io(staging.display(), e))?;
    let _ = std::fs::remove_dir_all(&entry);
    std::fs::rename(&staging, &entry).map_err(|e| OciError::io(entry.display(), e))?;
    Ok(CachedBundle {
        reference: pinned.to_string(),
        manifest_digest: digest.clone(),
        layer_digest,
        size: fetched.layer.len() as u64,
        files: report.files.len(),
        entry: entry.display().to_string(),
        bundle_dir: entry.join(OCI_CACHE_BUNDLE_DIR).display().to_string(),
        cached: false,
    })
}

fn count_files(dir: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.filter_map(Result::ok)
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => count_files(&e.path()),
            Ok(t) if t.is_file() => 1,
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::pack_bundle;

    fn write(root: &Path, rel: &str, s: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn prune_mirrors_the_layer_without_following_links() {
        let src = tempfile::tempdir().unwrap();
        write(src.path(), "index.md", "# root\n");
        write(src.path(), "concepts/a.md", "A\n");
        write(src.path(), "keep/b.md", "B\n");
        std::fs::create_dir_all(src.path().join("empty")).unwrap();
        let packed = pack_bundle(src.path()).unwrap();
        let listing = list_bundle(&packed.layer_bytes, &UnpackOptions::default()).unwrap();
        assert_eq!(listing.files, packed.entries);

        let dest = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "precious.md", "do not touch\n");
        write(dest.path(), "index.md", "# old root\n");
        write(dest.path(), "stale.md", "stale\n");
        write(dest.path(), "concepts/a.md", "old A\n");
        write(dest.path(), "concepts/old.md", "old\n");
        write(dest.path(), "gone/deep/x.md", "x\n");
        write(dest.path(), ".git/HEAD", "ref\n");
        // A directory where the layer has a file, and a file where it has a directory.
        std::fs::create_dir_all(dest.path().join("keep/b.md")).unwrap();
        write(dest.path(), "empty", "not a dir\n");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path(), dest.path().join("link")).unwrap();
            std::os::unix::fs::symlink(outside.path(), dest.path().join("concepts/link")).unwrap();
        }
        let removed = prune_to(dest.path(), &listing).unwrap();
        let mut want = vec![
            "concepts/old.md",
            "empty",
            "gone/",
            "keep/b.md/",
            "stale.md",
        ];
        if cfg!(unix) {
            want.extend(["concepts/link", "link"]);
        }
        want.sort();
        assert_eq!(removed, want);
        unpack_bundle(
            &packed.layer_bytes,
            &packed.layer_digest,
            dest.path(),
            &UnpackOptions::default(),
        )
        .unwrap();
        assert_eq!(
            pack_bundle(dest.path()).unwrap().layer_digest,
            packed.layer_digest
        );
        assert!(dest.path().join(".git/HEAD").is_file());
        assert!(dest.path().join("empty").is_dir());
        assert_eq!(
            std::fs::read_to_string(outside.path().join("precious.md")).unwrap(),
            "do not touch\n"
        );
    }
}
