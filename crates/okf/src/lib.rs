// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! # akb-okf
//!
//! A WASM-safe implementation of the [Open Knowledge Format](https://github.com/open-knowledge-format/open-knowledge-format)
//! v0.3, with compatibility for v0.2 and v0.1 bundles.
//!
//! - [`yaml`]: YAML 1.2 core-schema reader with duplicate-key detection.
//! - [`bundle`]: concept discovery (§3.2), reserved files, assets, link resolution (§6).
//! - [`model`]: tolerant typed accessors (§4, §5, §10, §11.2), trust tiers, freshness.
//! - [`validate`] / [`rules`]: stable rule IDs with spec-version-aware severities.
//! - [`graph`], [`search`], [`index`], [`authoring`], [`sarif`].
//!
//! Nothing here touches the filesystem or the clock unless the `fs` feature is enabled
//! (filesystem) and you call [`time::Instant::now`] (native targets only).
//!
//! ```
//! use akb_okf::{bundle::{Bundle, InputFile}, validate, time::Instant};
//! let b = Bundle::from_files("demo", [
//!     InputFile::text("index.md", "---\nokf_version: \"0.3\"\n---\n"),
//!     InputFile::text("tables/orders.md", "---\ntype: Table\ntitle: Orders\n---\n# Schema\n"),
//! ]);
//! let report = validate::validate(&b, validate::Options::at(Instant::from_secs(0)));
//! assert!(report.is_valid());
//! ```
#![warn(missing_docs)]

pub mod authoring;
pub mod bundle;
pub mod edit;
pub mod envelope;
#[cfg(feature = "fs")]
pub mod fs;
pub mod graph;
pub mod index;
pub mod markdown;
pub mod model;
pub mod paths;
pub mod rules;
pub mod sarif;
pub mod search;
pub mod time;
pub mod validate;
pub mod yaml;

pub use bundle::{Bundle, Concept, InputFile, SpecVersion};
pub use envelope::OkfError;
pub use model::{Frontmatter, TrustTier};
pub use time::Instant;
