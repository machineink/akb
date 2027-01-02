// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! # akb-aixf
//!
//! [AI-XF](https://github.com/DavidROliverBA/ai-xf-format) v0.6.2, the AI eXchange Format: a
//! strict superset of OKF v0.3 that adds stable identity, typed relationships, contradiction
//! lifecycle, media identity, federation and a canonical form. Everything is built on
//! [`akb_okf`]; nothing here touches the filesystem or the clock unless the `fs` feature is
//! enabled, so the crate compiles for `wasm32-unknown-unknown` with `--no-default-features`.
//!
//! - [`manifest`]: `manifest.ai-xf.yaml` and `federation.ai-xf.yaml` (§9.5, §10.3).
//! - [`identity`]: [`AixfBundle`], ids, aliases and duplicate ids (§5.2, §6.6).
//! - [`links`]: the rel vocabulary, typed links, `to` classification, edge trust, typed graph (§6).
//! - [`contradictions`]: `contradicts` edges and their effective state (§6.5).
//! - [`lifecycle`]: tombstones, successors and redirects (§6.6).
//! - [`federation`]: several bundles and the exact §9.2 resolution order.
//! - [`canonical`]: Appendix D canonical form and content hash.
//! - [`log`]: the `log.md` vocabulary and read-then-add appends (§10.2).
//! - [`conformance`] / [`validate`]: the §11 ladder and `aixf/...` findings.
//! - [`stats`]: curation health, as the reference validator's `--stats`.
//!
//! ```
//! use akb_aixf::{AixfBundle, conformance};
//! use akb_okf::bundle::{Bundle, InputFile};
//! let okf = Bundle::from_files("demo", [
//!     InputFile::text("a.md", "---\ntype: Note\nid: a\nstatus: stable\n---\nSee [b](b.md).\n"),
//!     InputFile::text("b.md", "---\ntype: Note\nid: b\nstatus: stable\nlinks:\n  - rel: relates-to\n    to: a\n---\nSee [a](a.md).\n"),
//! ]);
//! let b = AixfBundle::new(okf, Some("ai-xf: \"0.6\"\nname: demo\n"));
//! assert_eq!(conformance::conformance_level(&b).level, Some(2));
//! ```
#![warn(missing_docs)]

pub mod canonical;
pub mod conformance;
pub mod contradictions;
pub mod federation;
pub mod identity;
pub mod lifecycle;
pub mod links;
pub mod log;
pub mod manifest;
pub mod stats;
pub mod validate;

pub use federation::{FedResolution, Federation};
pub use identity::AixfBundle;
pub use links::{Rel, TypedLink};
pub use manifest::{BundleManifest, FederationManifest};

/// The AI-XF specification version this crate implements.
pub const AIXF_VERSION: &str = "0.6.2";

/// File name of a bundle manifest (§10.3).
pub const MANIFEST_FILE: &str = "manifest.ai-xf.yaml";

/// Earlier spellings of the bundle manifest, read with a warning (§13, v0.4.2).
pub const LEGACY_MANIFEST_FILES: [&str; 2] = ["manifest.ai-x.yaml", "manifest.aix.yaml"];

/// File name of a federation manifest (§9.5).
pub const FEDERATION_FILE: &str = "federation.ai-xf.yaml";

/// Errors raised while loading AI-XF data.
#[derive(Debug, thiserror::Error)]
pub enum AixfError {
    /// A manifest did not parse.
    #[error("{path}: {source}")]
    Manifest {
        /// File the manifest came from.
        path: String,
        /// Cause.
        #[source]
        source: manifest::ManifestError,
    },
    /// The OKF loader failed.
    #[cfg(feature = "fs")]
    #[error(transparent)]
    Load(#[from] akb_okf::fs::LoadError),
    /// A file could not be read.
    #[cfg(feature = "fs")]
    #[error("read {path}: {source}")]
    Io {
        /// Path.
        path: String,
        /// Cause.
        #[source]
        source: std::io::Error,
    },
}
