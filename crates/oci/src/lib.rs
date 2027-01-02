// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! # akb-oci
//!
//! OKF/AI-XF knowledge bundles as OCI artifacts (AI-XF Appendix C, OCI Distribution Spec
//! v1.1, OCI Image Spec v1.1 artifact guidance).
//!
//! - [`digest`]: `sha256:` / `sha512:` digests and streaming hashers.
//! - [`types`]: descriptors, image manifests and indexes, and the AI-XF media types.
//! - [`pack`]: deterministic tar+gzip packing of a bundle directory; safe unpacking.
//! - [`manifest`]: the artifact manifest with Appendix C annotations, `created` pinned to the
//!   bundle's `generated`.
//! - [`reference`]: `[registry/]repository[:tag][@digest]` and `ai-xf://<namespace>[:tag]`.
//! - [`client`]: an async registry client with Basic and Bearer-token authentication.
//! - [`bundle`]: `push_bundle`, `pull_bundle`, and the federation pull cache
//!   (`.akb/oci/<algo>/<hex>/`).
//! - [`referrers`]: `attach` and `discover`, with the referrers API or, for registries
//!   without it, the referrers tag schema (`<alg>-<hex>` index tags).
//! - [`report`]: validation reports (OKF, AI-XF, LinkML, SHACL findings and the conformance
//!   level) attached to a bundle manifest as `application/vnd.akb.validation-report.v1+json`.
#![warn(missing_docs)]

pub mod bundle;
pub mod client;
pub mod digest;
pub mod error;
pub mod manifest;
pub mod pack;
pub mod reference;
pub mod referrers;
pub mod report;
pub mod types;

pub use bundle::{PullOptions, PullResult, PushOptions, PushResult, pull_bundle, push_bundle};
pub use client::{ClientOptions, Credentials, RegistryClient};
pub use digest::{Algorithm, Digest};
pub use error::OciError;
pub use manifest::{BuiltManifest, build_manifest};
pub use pack::{Packed, UnpackReport, pack_bundle, pack_bundle_with, unpack_bundle};
pub use reference::{ConceptRef, RefConfig, Reference};
pub use referrers::{
    ArtifactFile, AttachRequest, Attached, BuiltArtifact, Discovered, ReferrersSource,
    build_artifact, referrers_tag,
};
pub use report::{ReportTool, ReportVerdict, ValidationReport, build_report};
