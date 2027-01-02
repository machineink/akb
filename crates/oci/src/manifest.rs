// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The OCI manifest of a bundle artifact and its Appendix C annotations.

use std::collections::BTreeMap;
use std::path::Path;

use akb_aixf::identity::AixfBundle;
use akb_okf::model::scalar_str;

use crate::digest::Digest;
use crate::pack::Packed;
use crate::types::{
    ARTIFACT_TYPE_AIXF_BUNDLE, Descriptor, ImageManifest, MEDIA_TYPE_AIXF_LAYER,
    MEDIA_TYPE_IMAGE_MANIFEST, annotations as ann,
};

/// Root `index.md` key holding the bundle's own release version.
pub const BUNDLE_VERSION_KEY: &str = "x-akb-version";

/// A built manifest: the exact bytes to push, their digest, and the parsed form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltManifest {
    /// Canonical JSON bytes (fixed key order, sorted annotations, no whitespace).
    pub bytes: Vec<u8>,
    /// Digest of [`bytes`](Self::bytes), with the algorithm of the layer digest.
    pub digest: Digest,
    /// The manifest.
    pub manifest: ImageManifest,
}

/// Why a manifest could not be built.
#[derive(Debug, thiserror::Error)]
pub enum ManifestBuildError {
    /// The bundle could not be loaded.
    #[error(transparent)]
    Load(#[from] akb_aixf::AixfError),
    /// Serialisation failed.
    #[error("serialise manifest: {0}")]
    Json(#[from] serde_json::Error),
}

/// The Appendix C annotations of the bundle at `bundle_dir`:
///
/// - `org.opencontainers.image.title`: the manifest `name` (else the index `title`, else the
///   directory name);
/// - `org.opencontainers.image.created`: the manifest's `generated`, never the wall clock
///   (omitted when the bundle declares none), so re-pushing identical content is a no-op;
/// - `org.opencontainers.image.version`: the root index's `x-akb-version`;
/// - `vnd.ai-xf.bundle.name`, `vnd.ai-xf.bundle.namespace`, `vnd.ai-xf.version`,
///   `vnd.okf.version`.
pub fn bundle_annotations(bundle: &AixfBundle, dir: &Path) -> BTreeMap<String, String> {
    let mut a = BTreeMap::new();
    let meta = &bundle.okf.metadata;
    let m = bundle.manifest.as_ref();
    let title = m
        .and_then(|m| m.name.clone())
        .or_else(|| meta.title.clone())
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()));
    let mut put = |k: &str, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            a.insert(k.to_string(), v);
        }
    };
    put(ann::TITLE, title);
    put(ann::CREATED, m.and_then(|m| m.generated.clone()));
    put(
        ann::VERSION,
        meta.raw
            .get(BUNDLE_VERSION_KEY)
            .and_then(scalar_str)
            .or_else(|| m.and_then(|m| m.raw.get(BUNDLE_VERSION_KEY).and_then(scalar_str))),
    );
    put(ann::AIXF_NAME, m.and_then(|m| m.name.clone()));
    put(ann::AIXF_NAMESPACE, m.and_then(|m| m.namespace.clone()));
    put(ann::AIXF_VERSION, m.and_then(|m| m.ai_xf.clone()));
    put(ann::OKF_VERSION, meta.okf_version.clone());
    a
}

/// Build the artifact manifest for a packed bundle: `artifactType`
/// `application/vnd.ai-xf.bundle.v1`, the empty config descriptor, one layer
/// `application/vnd.ai-xf.bundle.layer.v1+tar+gzip`, and the Appendix C annotations merged
/// with `extra` (which wins, so `revision` and `source` can be added). The layer descriptor
/// carries a `<title>.tar.gz` title so `oras pull` saves it under a name. The manifest digest
/// uses the layer digest's algorithm (sha512 for `akb push` by default); the config stays the
/// OCI empty descriptor (sha256).
pub fn build_manifest(
    bundle_dir: impl AsRef<Path>,
    packed: &Packed,
    extra: &BTreeMap<String, String>,
) -> Result<BuiltManifest, ManifestBuildError> {
    let dir = bundle_dir.as_ref();
    let bundle = AixfBundle::load(dir)?;
    let mut annotations = bundle_annotations(&bundle, dir);
    for (k, v) in extra {
        annotations.insert(k.clone(), v.clone());
    }
    let mut layer = Descriptor::new(
        MEDIA_TYPE_AIXF_LAYER,
        packed.layer_digest.clone(),
        packed.size,
    );
    let file = annotations
        .get(ann::AIXF_NAMESPACE)
        .or_else(|| annotations.get(ann::TITLE))
        .map(|t| format!("{}.tar.gz", t.replace(['/', '\\'], "-")))
        .unwrap_or_else(|| "bundle.tar.gz".to_string());
    layer.annotations = Some(BTreeMap::from([(ann::TITLE.to_string(), file)]));
    let manifest = ImageManifest {
        schema_version: 2,
        media_type: Some(MEDIA_TYPE_IMAGE_MANIFEST.to_string()),
        artifact_type: Some(ARTIFACT_TYPE_AIXF_BUNDLE.to_string()),
        config: Descriptor::empty(),
        layers: vec![layer],
        subject: None,
        annotations: (!annotations.is_empty()).then_some(annotations),
    };
    let bytes = serde_json::to_vec(&manifest)?;
    Ok(BuiltManifest {
        digest: Digest::of(packed.layer_digest.algorithm(), &bytes),
        bytes,
        manifest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::pack_bundle;

    fn testdata(p: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata")
            .join(p)
    }

    #[test]
    fn annotations_are_pinned_to_generated() {
        let dir = testdata("aixf-federation/data-eng");
        let packed = pack_bundle(&dir).unwrap();
        let extra = BTreeMap::from([(ann::REVISION.to_string(), "abc123".to_string())]);
        let m1 = build_manifest(&dir, &packed, &extra).unwrap();
        let a = m1.manifest.annotations.clone().unwrap();
        assert_eq!(a[ann::CREATED], "2026-09-26T09:00:00Z");
        assert_eq!(a[ann::TITLE], "data-eng");
        assert_eq!(a[ann::AIXF_NAMESPACE], "data-eng");
        assert_eq!(a[ann::AIXF_VERSION], "0.3");
        assert_eq!(a[ann::REVISION], "abc123");
        assert!(
            !a.contains_key(ann::OKF_VERSION),
            "the fixture index declares no okf_version"
        );
        assert_eq!(m1.manifest.config, Descriptor::empty());
        assert_eq!(
            m1.manifest.artifact_type.as_deref(),
            Some(ARTIFACT_TYPE_AIXF_BUNDLE)
        );
        // Re-building identical content yields identical bytes, whatever the clock says.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let m2 = build_manifest(&dir, &pack_bundle(&dir).unwrap(), &extra).unwrap();
        assert_eq!(m1.bytes, m2.bytes);
        assert_eq!(m1.digest, m2.digest);
        let parsed: ImageManifest = serde_json::from_slice(&m1.bytes).unwrap();
        assert_eq!(parsed, m1.manifest);
        // A sha512 layer gives a sha512 manifest digest over the same layout.
        let p512 = crate::pack::pack_bundle_with(&dir, crate::digest::Algorithm::Sha512).unwrap();
        assert_eq!(p512.layer_bytes, packed.layer_bytes);
        let m512 = build_manifest(&dir, &p512, &extra).unwrap();
        assert_eq!(m512.digest.algorithm(), crate::digest::Algorithm::Sha512);
        assert!(m512.digest.matches(&m512.bytes));
        assert_eq!(m512.manifest.layers[0].digest, p512.layer_digest);
        assert_eq!(m512.manifest.config, Descriptor::empty());
    }

    #[test]
    fn bundle_version_comes_from_the_root_index() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("my-kb");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("index.md"),
            "---\nokf_version: \"0.3\"\ntitle: Mine\nx-akb-version: \"1.2.3\"\n---\n",
        )
        .unwrap();
        let b = AixfBundle::load(&dir).unwrap();
        let a = bundle_annotations(&b, &dir);
        assert_eq!(a[ann::VERSION], "1.2.3");
        assert_eq!(a[ann::TITLE], "Mine");
        assert_eq!(a[ann::OKF_VERSION], "0.3");
        assert!(!a.contains_key(ann::CREATED) && !a.contains_key(ann::AIXF_NAMESPACE));
    }
}
