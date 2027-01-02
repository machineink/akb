// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Referrers (OCI Distribution Spec v1.1 "Listing Referrers", Image Spec `subject`): attach an
//! artifact to a manifest and discover the artifacts attached to one.
//!
//! [`RegistryClient::attach`] pushes an artifact manifest whose `subject` names the target
//! manifest, with the subject's digest algorithm (sha512 for akb bundles). When the registry
//! does not confirm the subject (`OCI-Subject`), it has no referrers API, and the client
//! maintains the **referrers tag schema** itself: an image index tagged `<alg>-<hex>` (the
//! encoded part truncated to 64 characters) listing the subject's referrers.
//!
//! [`RegistryClient::discover`] asks the referrers API and falls back to the same tag when
//! the API answers `404`.

use std::collections::BTreeMap;

use bytes::Bytes;
use serde::Serialize;

use crate::client::RegistryClient;
use crate::digest::Digest;
use crate::error::OciError;
use crate::reference::Reference;
use crate::types::{
    Descriptor, EMPTY_JSON, ImageIndex, ImageManifest, MEDIA_TYPE_DOCKER_MANIFEST_LIST,
    MEDIA_TYPE_IMAGE_INDEX, MEDIA_TYPE_IMAGE_MANIFEST, annotations as ann,
};

/// The referrers tag of a subject digest (distribution-spec "Referrers Tag Schema"): the
/// algorithm truncated to 32 characters, `-`, the encoded part truncated to 64 characters.
pub fn referrers_tag(subject: &Digest) -> String {
    let alg: String = subject.algorithm().as_str().chars().take(32).collect();
    let enc: String = subject.hex().chars().take(64).collect();
    format!("{alg}-{enc}")
}

/// One file of an attached artifact: a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactFile {
    /// File name, recorded as the layer's `org.opencontainers.image.title`.
    pub name: String,
    /// Layer media type.
    pub media_type: String,
    /// Content.
    pub bytes: Bytes,
}

/// What [`RegistryClient::attach`] pushes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttachRequest {
    /// The artifact's `artifactType`.
    pub artifact_type: String,
    /// Layers, in order (none: the empty descriptor is the single layer).
    pub files: Vec<ArtifactFile>,
    /// Manifest annotations.
    pub annotations: BTreeMap<String, String>,
}

/// How referrers were listed or recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReferrersSource {
    /// The registry's referrers API (`GET /v2/<name>/referrers/<digest>`).
    ReferrersApi,
    /// The referrers tag schema (`<alg>-<hex>` tag holding an image index).
    ReferrersTag,
}

/// What [`RegistryClient::attach`] pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Attached {
    /// The subject manifest.
    pub subject: Descriptor,
    /// The referrer manifest, pinned by digest.
    pub reference: String,
    /// The referrers-list entry of the pushed manifest (`artifactType` and annotations).
    pub descriptor: Descriptor,
    /// How the registry records the referrer.
    pub source: ReferrersSource,
    /// The referrers tag updated by the client (tag schema only).
    pub referrers_tag: Option<String>,
}

/// What [`RegistryClient::discover`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Discovered {
    /// The subject, pinned by digest.
    pub reference: String,
    /// Subject manifest digest.
    pub subject: Digest,
    /// Where the list came from.
    pub source: ReferrersSource,
    /// The referrers (filtered by artifact type when one was asked for).
    pub referrers: Vec<Descriptor>,
}

/// A referrer manifest and its layers, every digest verified.
#[derive(Debug, Clone)]
pub struct FetchedArtifact {
    /// Manifest digest.
    pub digest: Digest,
    /// The manifest.
    pub manifest: ImageManifest,
    /// Each layer with its content.
    pub layers: Vec<(Descriptor, Bytes)>,
}

/// The referrers-list entry of a manifest (distribution-spec "Pushing Manifests with Subject"):
/// its media type, digest and size, `artifactType` (else the config media type) and every
/// manifest annotation.
pub fn referrer_descriptor(manifest: &ImageManifest, digest: Digest, size: u64) -> Descriptor {
    let media_type = manifest
        .media_type
        .clone()
        .unwrap_or_else(|| MEDIA_TYPE_IMAGE_MANIFEST.to_string());
    let mut d = Descriptor::new(media_type, digest, size);
    d.artifact_type = Some(manifest.referrer_artifact_type().to_string());
    d.annotations = manifest.annotations.clone().filter(|a| !a.is_empty());
    d
}

/// Add `entry` to a referrers tag index (an empty index when `None`). Returns `None` when the
/// index already lists the digest (no duplicate entries).
pub fn add_to_referrers_index(index: Option<ImageIndex>, entry: Descriptor) -> Option<ImageIndex> {
    let mut index = index.unwrap_or_else(|| ImageIndex::of(vec![]));
    if index.manifests.iter().any(|m| m.digest == entry.digest) {
        return None;
    }
    index.manifests.push(entry);
    Some(index)
}

/// Keep the entries of `artifact_type` (all when `None`).
fn filter_type(mut list: Vec<Descriptor>, artifact_type: Option<&str>) -> Vec<Descriptor> {
    if let Some(t) = artifact_type {
        list.retain(|d| d.artifact_type.as_deref() == Some(t));
    }
    list
}

/// An artifact manifest ready to push, with the blobs it needs besides the empty config.
#[derive(Debug, Clone)]
pub struct BuiltArtifact {
    /// The manifest.
    pub manifest: ImageManifest,
    /// Its exact bytes.
    pub bytes: Bytes,
    /// Their digest, with the subject's algorithm.
    pub digest: Digest,
    /// Each file layer with its content (the empty config `{}` is not listed).
    pub blobs: Vec<(Descriptor, Bytes)>,
}

/// Build the artifact manifest of `request` referring to `subject`: the empty config, one
/// layer per file (titled with its name, hashed with the subject's digest algorithm) or the
/// empty descriptor when there are none, `subject`, and the annotations. The manifest digest
/// uses the subject's algorithm too.
pub fn build_artifact(
    subject: &Descriptor,
    request: &AttachRequest,
) -> Result<BuiltArtifact, OciError> {
    if request.artifact_type.is_empty() {
        return Err(OciError::Refused(
            "an attached artifact needs an artifact type".into(),
        ));
    }
    let algorithm = subject.digest.algorithm();
    let mut blobs = vec![];
    for f in &request.files {
        let mut l = Descriptor::new(
            f.media_type.clone(),
            Digest::of(algorithm, &f.bytes),
            f.bytes.len() as u64,
        );
        l.annotations = Some(BTreeMap::from([(ann::TITLE.to_string(), f.name.clone())]));
        blobs.push((l, f.bytes.clone()));
    }
    let mut layers: Vec<Descriptor> = blobs.iter().map(|(l, _)| l.clone()).collect();
    if layers.is_empty() {
        layers.push(Descriptor::empty());
    }
    let manifest = ImageManifest {
        schema_version: 2,
        media_type: Some(MEDIA_TYPE_IMAGE_MANIFEST.to_string()),
        artifact_type: Some(request.artifact_type.clone()),
        config: Descriptor::empty(),
        layers,
        subject: Some(Descriptor::new(
            subject.media_type.clone(),
            subject.digest.clone(),
            subject.size,
        )),
        annotations: (!request.annotations.is_empty()).then(|| request.annotations.clone()),
    };
    let bytes = serde_json::to_vec(&manifest)
        .map_err(|e| OciError::Invalid(format!("serialise artifact manifest: {e}")))?;
    Ok(BuiltArtifact {
        digest: Digest::of(algorithm, &bytes),
        bytes: Bytes::from(bytes),
        manifest,
        blobs,
    })
}

impl RegistryClient {
    /// The subject manifest's descriptor (media type, digest, size), pulled and verified.
    pub async fn resolve_subject(&self, subject: &Reference) -> Result<Descriptor, OciError> {
        let pulled = self.pull_manifest(subject, &subject.target()).await?;
        Ok(Descriptor::new(
            pulled.media_type,
            pulled.digest,
            pulled.bytes.len() as u64,
        ))
    }

    /// Attach an artifact to `subject`: upload the empty config and the files (hashed with the
    /// subject's digest algorithm), push the artifact manifest by digest with `subject` set,
    /// and, when the registry does not answer `OCI-Subject`, add it to the referrers tag index.
    pub async fn attach(
        &self,
        subject: &Reference,
        request: &AttachRequest,
    ) -> Result<Attached, OciError> {
        let subject_desc = self.resolve_subject(subject).await?;
        let pinned = subject.with_digest(subject_desc.digest.clone());
        let built = build_artifact(&subject_desc, request)?;
        self.push_blob(
            &pinned,
            &Digest::sha256(EMPTY_JSON),
            Bytes::from_static(EMPTY_JSON),
            None,
        )
        .await?;
        for (l, bytes) in &built.blobs {
            self.push_blob(&pinned, &l.digest, bytes.clone(), None)
                .await?;
        }
        let BuiltArtifact {
            manifest,
            bytes,
            digest,
            ..
        } = built;
        let entry = referrer_descriptor(&manifest, digest.clone(), bytes.len() as u64);
        let confirmed = self
            .push_manifest_with_subject(&pinned, &digest, MEDIA_TYPE_IMAGE_MANIFEST, bytes)
            .await?;
        let (source, referrers_tag) = if confirmed.as_ref() == Some(&subject_desc.digest) {
            (ReferrersSource::ReferrersApi, None)
        } else {
            let tag = self
                .update_referrers_tag(&pinned, &subject_desc.digest, entry.clone())
                .await?;
            (ReferrersSource::ReferrersTag, Some(tag))
        };
        Ok(Attached {
            subject: subject_desc,
            reference: Reference {
                tag: None,
                ..pinned.with_digest(digest)
            }
            .to_string(),
            descriptor: entry,
            source,
            referrers_tag,
        })
    }

    /// The referrers tag index of `subject` (`None` when the tag does not exist). A tag that
    /// holds something other than an image index is an error.
    async fn referrers_tag_index(
        &self,
        r: &Reference,
        subject: &Digest,
    ) -> Result<Option<ImageIndex>, OciError> {
        let tag = referrers_tag(subject);
        let Some(pulled) = self.pull_manifest_if_exists(r, &tag).await? else {
            return Ok(None);
        };
        if pulled.media_type != MEDIA_TYPE_IMAGE_INDEX
            && pulled.media_type != MEDIA_TYPE_DOCKER_MANIFEST_LIST
        {
            return Err(OciError::Invalid(format!(
                "referrers tag {tag} holds {}, not an image index",
                pulled.media_type
            )));
        }
        serde_json::from_slice(&pulled.bytes)
            .map(Some)
            .map_err(|e| OciError::Invalid(format!("referrers tag {tag}: {e}")))
    }

    /// Add `entry` to the referrers tag index of `subject` and push it (distribution-spec
    /// "Pushing Manifests with Subject" for registries without the referrers API).
    async fn update_referrers_tag(
        &self,
        r: &Reference,
        subject: &Digest,
        entry: Descriptor,
    ) -> Result<String, OciError> {
        let tag = referrers_tag(subject);
        let current = self.referrers_tag_index(r, subject).await?;
        if let Some(index) = add_to_referrers_index(current, entry) {
            let bytes = serde_json::to_vec(&index)
                .map_err(|e| OciError::Invalid(format!("serialise referrers index: {e}")))?;
            self.push_manifest(r, &tag, MEDIA_TYPE_IMAGE_INDEX, Bytes::from(bytes))
                .await?;
        }
        Ok(tag)
    }

    /// The referrers of `subject`, optionally of one artifact type: the referrers API, or the
    /// referrers tag schema when the API answers `404` (no tag: no referrers).
    pub async fn discover(
        &self,
        subject: &Reference,
        artifact_type: Option<&str>,
    ) -> Result<Discovered, OciError> {
        let digest = match &subject.digest {
            Some(d) => d.clone(),
            None => self.resolve_subject(subject).await?.digest,
        };
        let pinned = subject.with_digest(digest.clone());
        let (source, referrers) = match self.referrers_api(&pinned, &digest, artifact_type).await? {
            Some((index, applied)) => {
                let list = if applied {
                    index.manifests
                } else {
                    filter_type(index.manifests, artifact_type)
                };
                (ReferrersSource::ReferrersApi, list)
            }
            None => {
                // A tag that is not a valid image index means no referrers (spec).
                let list = match self.referrers_tag_index(&pinned, &digest).await {
                    Ok(Some(index)) => index.manifests,
                    Ok(None) | Err(OciError::Invalid(_)) => vec![],
                    Err(e) => return Err(e),
                };
                (
                    ReferrersSource::ReferrersTag,
                    filter_type(list, artifact_type),
                )
            }
        };
        Ok(Discovered {
            reference: pinned.to_string(),
            subject: digest,
            source,
            referrers,
        })
    }

    /// Fetch a referrer manifest by digest and its layers, verifying every digest.
    pub async fn fetch_artifact(
        &self,
        r: &Reference,
        digest: &Digest,
    ) -> Result<FetchedArtifact, OciError> {
        let pulled = self.pull_manifest(r, &digest.to_string()).await?;
        let manifest: ImageManifest = serde_json::from_slice(&pulled.bytes)
            .map_err(|e| OciError::Invalid(format!("artifact manifest {digest}: {e}")))?;
        let mut layers = vec![];
        for l in &manifest.layers {
            let bytes = self.pull_blob(r, &l.digest, Some(l.size)).await?;
            layers.push((l.clone(), bytes));
        }
        Ok(FetchedArtifact {
            digest: pulled.digest,
            manifest,
            layers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn referrers_tags_truncate_per_spec() {
        let a256 = Digest::parse(&format!("sha256:{}", "a".repeat(64))).unwrap();
        assert_eq!(referrers_tag(&a256), format!("sha256-{}", "a".repeat(64)));
        let a512 = Digest::parse(&format!("sha512:{}", "b".repeat(128))).unwrap();
        assert_eq!(referrers_tag(&a512), format!("sha512-{}", "b".repeat(64)));
        assert!(crate::reference::is_valid_tag(&referrers_tag(&a512)));
    }

    #[test]
    fn referrer_entries_copy_type_and_annotations_without_duplicates() {
        let mut m = ImageManifest {
            schema_version: 2,
            media_type: Some(MEDIA_TYPE_IMAGE_MANIFEST.into()),
            artifact_type: None,
            config: Descriptor::new("application/vnd.example.config", Digest::sha256(b"c"), 1),
            layers: vec![],
            subject: None,
            annotations: Some(BTreeMap::from([("k".to_string(), "v".to_string())])),
        };
        let d = Digest::sha256(b"m");
        let e = referrer_descriptor(&m, d.clone(), 10);
        assert_eq!(
            e.artifact_type.as_deref(),
            Some("application/vnd.example.config")
        );
        assert_eq!(e.annotation("k"), Some("v"));
        m.artifact_type = Some("application/vnd.example.sig".into());
        let e = referrer_descriptor(&m, d.clone(), 10);
        assert_eq!(
            e.artifact_type.as_deref(),
            Some("application/vnd.example.sig")
        );
        let ix = add_to_referrers_index(None, e.clone()).unwrap();
        assert_eq!(ix.manifests.len(), 1);
        assert_eq!(ix.media_type.as_deref(), Some(MEDIA_TYPE_IMAGE_INDEX));
        assert!(add_to_referrers_index(Some(ix), e).is_none());
    }
}
