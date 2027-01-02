// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! OCI Image Spec v1.1 types used by bundle artifacts: descriptors, image manifests, image
//! indexes, and the media types of AI-XF Appendix C.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::digest::Digest;

/// OCI image manifest.
pub const MEDIA_TYPE_IMAGE_MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
/// OCI image index.
pub const MEDIA_TYPE_IMAGE_INDEX: &str = "application/vnd.oci.image.index.v1+json";
/// The OCI empty descriptor's media type (OCI 1.1 artifact guidance).
pub const MEDIA_TYPE_EMPTY: &str = "application/vnd.oci.empty.v1+json";
/// Docker schema 2 manifest (accepted by the registry, never produced).
pub const MEDIA_TYPE_DOCKER_MANIFEST: &str = "application/vnd.docker.distribution.manifest.v2+json";
/// Docker schema 2 manifest list (accepted by the registry, never produced).
pub const MEDIA_TYPE_DOCKER_MANIFEST_LIST: &str =
    "application/vnd.docker.distribution.manifest.list.v2+json";
/// `artifactType` of an AI-XF bundle (Appendix C).
pub const ARTIFACT_TYPE_AIXF_BUNDLE: &str = "application/vnd.ai-xf.bundle.v1";
/// Media type of the single bundle layer: a deterministic tar+gzip (Appendix C).
pub const MEDIA_TYPE_AIXF_LAYER: &str = "application/vnd.ai-xf.bundle.layer.v1+tar+gzip";
/// The empty JSON object `{}` that the empty descriptor points at.
pub const EMPTY_JSON: &[u8] = b"{}";
/// `artifactType` of an akb validation report referrer, and the media type of its single
/// layer (the report JSON).
pub const ARTIFACT_TYPE_VALIDATION_REPORT: &str = "application/vnd.akb.validation-report.v1+json";
/// Default media type of a file attached with `akb attach` (as `oras attach` uses).
pub const MEDIA_TYPE_ATTACHED_FILE: &str = "application/vnd.oci.image.layer.v1.tar";

/// Pre-defined annotation keys (OCI Image Spec "Annotations").
pub mod annotations {
    /// Human-readable title.
    pub const TITLE: &str = "org.opencontainers.image.title";
    /// RFC 3339 creation time; pinned to the bundle manifest's `generated`.
    pub const CREATED: &str = "org.opencontainers.image.created";
    /// Version of the packaged software (the bundle's `x-akb-version`).
    pub const VERSION: &str = "org.opencontainers.image.version";
    /// Source control revision.
    pub const REVISION: &str = "org.opencontainers.image.revision";
    /// URL of the source.
    pub const SOURCE: &str = "org.opencontainers.image.source";
    /// Bundle `name` (manifest.ai-xf.yaml).
    pub const AIXF_NAME: &str = "vnd.ai-xf.bundle.name";
    /// Bundle `namespace` (manifest.ai-xf.yaml, §9.1).
    pub const AIXF_NAMESPACE: &str = "vnd.ai-xf.bundle.namespace";
    /// AI-XF spec version the bundle targets (manifest `ai-xf`).
    pub const AIXF_VERSION: &str = "vnd.ai-xf.version";
    /// OKF version of the bundle (root index.md `okf_version`).
    pub const OKF_VERSION: &str = "vnd.okf.version";
    /// oras: unpack this tar+gzip layer into a directory named by the title.
    pub const ORAS_UNPACK: &str = "io.deis.oras.content.unpack";
    /// oras (1.3+): the same, under the `land.oras` prefix.
    pub const ORAS_UNPACK_LAND: &str = "land.oras.content.unpack";
    /// Validation report referrers: who produced the report (`akb`, `akb-server`).
    pub const REPORT_PRODUCER: &str = "vnd.akb.report.producer";
    /// Validation report referrers: total error findings.
    pub const REPORT_ERRORS: &str = "vnd.akb.report.errors";
    /// Validation report referrers: total warning findings.
    pub const REPORT_WARNINGS: &str = "vnd.akb.report.warnings";
    /// Validation report referrers: AI-XF conformance level (`none` when not even level 0).
    pub const REPORT_AIXF_LEVEL: &str = "vnd.akb.report.aixf-level";
}

/// Target platform of an index entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Platform {
    /// CPU architecture.
    pub architecture: String,
    /// Operating system.
    pub os: String,
    /// OS version.
    #[serde(rename = "os.version", skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    /// OS features.
    #[serde(rename = "os.features", skip_serializing_if = "Option::is_none")]
    pub os_features: Option<Vec<String>>,
    /// CPU variant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

/// A content descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Descriptor {
    /// Media type of the referenced content.
    pub media_type: String,
    /// Digest of the referenced content.
    pub digest: Digest,
    /// Size in bytes.
    pub size: u64,
    /// Alternate download locations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urls: Option<Vec<String>>,
    /// Annotations (sorted, so serialisation is stable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<BTreeMap<String, String>>,
    /// Embedded content (base64).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Platform (index entries).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<Platform>,
    /// Artifact type of the referenced manifest (index and referrers entries).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_type: Option<String>,
}

impl Descriptor {
    /// A descriptor with no optional fields.
    pub fn new(media_type: impl Into<String>, digest: Digest, size: u64) -> Self {
        Descriptor {
            media_type: media_type.into(),
            digest,
            size,
            urls: None,
            annotations: None,
            data: None,
            platform: None,
            artifact_type: None,
        }
    }

    /// The OCI empty descriptor: `application/vnd.oci.empty.v1+json`, the digest of `{}`, size 2.
    pub fn empty() -> Self {
        Descriptor::new(MEDIA_TYPE_EMPTY, Digest::sha256(EMPTY_JSON), 2)
    }

    /// An annotation value.
    pub fn annotation(&self, key: &str) -> Option<&str> {
        self.annotations.as_ref()?.get(key).map(String::as_str)
    }

    /// For a layer `oras push <dir>` made: the directory name every entry is under (its title,
    /// when the layer is marked for unpacking).
    pub fn oras_directory(&self) -> Option<&str> {
        let unpack = [annotations::ORAS_UNPACK, annotations::ORAS_UNPACK_LAND]
            .iter()
            .any(|k| self.annotation(k) == Some("true"));
        if unpack {
            self.annotation(annotations::TITLE)
        } else {
            None
        }
    }
}

/// An OCI image manifest (also used for artifacts, OCI 1.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageManifest {
    /// Always 2.
    pub schema_version: u32,
    /// `application/vnd.oci.image.manifest.v1+json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// The artifact's type (OCI 1.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_type: Option<String>,
    /// Config blob.
    pub config: Descriptor,
    /// Layers, in order.
    #[serde(default)]
    pub layers: Vec<Descriptor>,
    /// The manifest this one refers to (referrers API).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Descriptor>,
    /// Annotations (sorted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<BTreeMap<String, String>>,
}

impl ImageManifest {
    /// The artifact type a referrers list records for this manifest: `artifactType`, else the
    /// config media type (distribution-spec, "Listing Referrers").
    pub fn referrer_artifact_type(&self) -> &str {
        self.artifact_type
            .as_deref()
            .filter(|t| !t.is_empty())
            .unwrap_or(&self.config.media_type)
    }

    /// `true` when this manifest is an AI-XF bundle: the artifact type, the config media type,
    /// or a layer media type says so.
    pub fn is_aixf_bundle(&self) -> bool {
        self.artifact_type.as_deref() == Some(ARTIFACT_TYPE_AIXF_BUNDLE)
            || self.config.media_type == ARTIFACT_TYPE_AIXF_BUNDLE
            || self
                .layers
                .iter()
                .any(|l| l.media_type == MEDIA_TYPE_AIXF_LAYER)
    }

    /// The bundle layer: the first AI-XF layer, else the only layer.
    pub fn bundle_layer(&self) -> Option<&Descriptor> {
        self.layers
            .iter()
            .find(|l| l.media_type == MEDIA_TYPE_AIXF_LAYER)
            .or_else(|| (self.layers.len() == 1).then(|| &self.layers[0]))
    }

    /// An annotation value.
    pub fn annotation(&self, key: &str) -> Option<&str> {
        self.annotations.as_ref()?.get(key).map(String::as_str)
    }
}

/// An OCI image index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageIndex {
    /// Always 2.
    pub schema_version: u32,
    /// `application/vnd.oci.image.index.v1+json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// The artifact's type (OCI 1.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_type: Option<String>,
    /// Manifests in the index.
    #[serde(default)]
    pub manifests: Vec<Descriptor>,
    /// The manifest this one refers to (referrers API).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Descriptor>,
    /// Annotations (sorted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<BTreeMap<String, String>>,
}

impl ImageIndex {
    /// An index of `manifests` (referrers responses).
    pub fn of(manifests: Vec<Descriptor>) -> Self {
        ImageIndex {
            schema_version: 2,
            media_type: Some(MEDIA_TYPE_IMAGE_INDEX.to_string()),
            artifact_type: None,
            manifests,
            subject: None,
            annotations: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_descriptor_matches_the_spec() {
        let d = Descriptor::empty();
        assert_eq!(
            serde_json::to_string(&d).unwrap(),
            r#"{"mediaType":"application/vnd.oci.empty.v1+json","digest":"sha256:44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a","size":2}"#
        );
    }
}
