//! Shared server state.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use akb_oci::digest::Hasher;
use metrics_exporter_prometheus::PrometheusHandle;

use crate::config::Config;
use crate::federation::FederationIndex;
use crate::storage::Storage;

/// Running hash of an upload session, so a chunked upload is hashed as it streams.
#[derive(Debug, Default)]
pub struct UploadProgress {
    /// sha256 of the bytes received so far; `None` after a restart (recomputed on finalize).
    pub sha256: Option<Hasher>,
}

/// State shared by every handler.
pub struct AppState {
    /// Configuration.
    pub config: Config,
    /// Storage backend.
    pub storage: Arc<dyn Storage>,
    /// Running hashes of upload sessions, each behind its own lock (one writer per session).
    pub uploads: Mutex<HashMap<String, Arc<tokio::sync::Mutex<UploadProgress>>>>,
    /// The AI-XF federation index of held bundles.
    pub federation: FederationIndex,
    /// Prometheus renderer.
    pub metrics: PrometheusHandle,
    /// Set once startup (index reload) finished.
    pub ready: AtomicBool,
    /// Keeps the index directory of in-memory servers alive.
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

    /// `true` when a push token is configured.
    pub fn auth_enabled(&self) -> bool {
        !self.config.tokens.is_empty()
    }

    /// `true` when `token` is a configured push token.
    pub fn token_ok(&self, token: &str) -> bool {
        self.config
            .tokens
            .iter()
            .any(|t| !t.is_empty() && t == token)
    }
}
