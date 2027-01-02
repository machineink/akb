// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Errors of the registry client and the bundle push/pull flows.

use serde::Deserialize;

/// One entry of a registry error body (`{"errors": [{code, message, detail}]}`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct RegistryErrorEntry {
    /// Spec error code, e.g. `MANIFEST_INVALID`.
    pub code: String,
    /// Message.
    #[serde(default)]
    pub message: String,
    /// Detail, as sent.
    #[serde(default)]
    pub detail: serde_json::Value,
}

/// Errors talking to a registry or packaging a bundle.
#[derive(Debug, thiserror::Error)]
pub enum OciError {
    /// The HTTP transport failed.
    #[error("{context}: {source}")]
    Http {
        /// What was being done.
        context: String,
        /// Cause.
        #[source]
        source: reqwest::Error,
    },
    /// The registry answered with an unexpected status.
    #[error("{context}: registry returned {status}{}", fmt_errors(.errors))]
    Registry {
        /// What was being done.
        context: String,
        /// HTTP status.
        status: u16,
        /// Parsed error entries, when the body had them.
        errors: Vec<RegistryErrorEntry>,
    },
    /// The registry demanded credentials that were missing or refused.
    #[error(
        "{context}: unauthorized ({detail}); set AKB_REGISTRY_TOKEN or AKB_REGISTRY_USERNAME/AKB_REGISTRY_PASSWORD"
    )]
    Unauthorized {
        /// What was being done.
        context: String,
        /// The challenge or reason.
        detail: String,
    },
    /// Content did not match its digest.
    #[error(transparent)]
    Digest(#[from] crate::digest::DigestMismatch),
    /// A malformed digest.
    #[error(transparent)]
    DigestForm(#[from] crate::digest::DigestError),
    /// A malformed reference.
    #[error(transparent)]
    Reference(#[from] crate::reference::ReferenceError),
    /// Packing or unpacking failed.
    #[error(transparent)]
    Pack(#[from] crate::pack::PackError),
    /// Building the manifest failed.
    #[error(transparent)]
    Manifest(#[from] crate::manifest::ManifestBuildError),
    /// Building a validation report failed.
    #[error(transparent)]
    Report(#[from] crate::report::ReportError),
    /// The fetched manifest is not usable.
    #[error("{0}")]
    Invalid(String),
    /// Refused by local policy (non-empty destination, …).
    #[error("{0}")]
    Refused(String),
    /// Local filesystem failure.
    #[error("{path}: {source}")]
    Io {
        /// Path.
        path: String,
        /// Cause.
        #[source]
        source: std::io::Error,
    },
}

fn fmt_errors(errors: &[RegistryErrorEntry]) -> String {
    if errors.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = errors
        .iter()
        .map(|e| {
            if e.detail.is_null() {
                format!("{}: {}", e.code, e.message)
            } else {
                format!("{}: {} ({})", e.code, e.message, e.detail)
            }
        })
        .collect();
    format!(" [{}]", parts.join("; "))
}

impl OciError {
    pub(crate) fn io(path: impl std::fmt::Display, source: std::io::Error) -> Self {
        OciError::Io {
            path: path.to_string(),
            source,
        }
    }
}
