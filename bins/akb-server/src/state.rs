// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Shared server state.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use akb_oci::digest::Hasher;
use metrics_exporter_prometheus::PrometheusHandle;

use crate::auth::Authenticator;
use crate::config::Config;
use crate::federation::FederationIndex;
use crate::storage::Storage;

/// Running hash of an upload session, so a chunked upload is hashed as it streams.
#[derive(Debug, Default)]
pub struct UploadProgress {
    /// Hash of the bytes received so far, with the session's algorithm (sha256, or the POST's
    /// `digest-algorithm`); `None` after a restart (recomputed on finalize).
    pub hasher: Option<Hasher>,
}

/// State shared by every handler.
pub struct AppState {
    /// Configuration.
    pub config: Config,
    /// Storage backend.
    pub storage: Arc<dyn Storage>,
    /// Configured tokens and issued-token verification.
    pub auth: Authenticator,
    /// Running hashes of upload sessions, each behind its own lock (one writer per session).
    pub uploads: Mutex<HashMap<String, Arc<tokio::sync::Mutex<UploadProgress>>>>,
    /// Garbage collection holds this for writing; requests that make a blob reachable
    /// (manifest PUT, upload finalize, mount) hold it for reading.
    pub gc_lock: tokio::sync::RwLock<()>,
    /// The AI-XF federation index of held bundles.
    pub federation: FederationIndex,
    /// Prometheus renderer.
    pub metrics: PrometheusHandle,
    /// Set once startup (index reload) finished.
    pub ready: AtomicBool,
    /// Keeps the index directory of in-memory and S3 servers alive.
    pub _index_tmp: Option<tempfile::TempDir>,
}

impl AppState {
    /// The session's progress cell (created on first use).
    pub fn upload_progress(&self, id: &str) -> Arc<tokio::sync::Mutex<UploadProgress>> {
        let mut m = self.uploads.lock().unwrap_or_else(|e| e.into_inner());
        m.entry(id.to_string()).or_default().clone()
    }

    /// Forget a finished or cancelled session.
    pub fn upload_done(&self, id: &str) {
        self.uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
    }

    /// `true` when a token is configured (writes then need one).
    pub fn auth_enabled(&self) -> bool {
        self.auth.enabled()
    }
}
