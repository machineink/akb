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
#![warn(missing_docs)]

pub mod bundle;
pub mod client;
pub mod digest;
pub mod error;
pub mod manifest;
pub mod pack;
pub mod reference;
pub mod types;

pub use bundle::{PullOptions, PullResult, PushOptions, PushResult, pull_bundle, push_bundle};
pub use client::{ClientOptions, Credentials, RegistryClient};
pub use digest::{Algorithm, Digest};
pub use error::OciError;
pub use manifest::{BuiltManifest, build_manifest};
pub use pack::{Packed, UnpackReport, pack_bundle, pack_bundle_with, unpack_bundle};
pub use reference::{ConceptRef, RefConfig, Reference};
