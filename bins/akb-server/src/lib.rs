// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! # akb-server
//!
//! An OCI Distribution Spec v1.1 registry for OKF/AI-XF knowledge bundles (and any other OCI
//! content), which also serves the AI-XF bundles it holds as a federation (AI-XF §9) under
//! `/akb/v1/`.
//!
//! - [`registry`]: `/v2/` (end-1 … end-13, referrers, `_catalog`), `Accept` negotiation, and
//!   the `--bundle-digest` policy (AI-XF bundle manifests are sha512 by default).
//! - [`federation`]: the index of held bundles and the push policy.
//! - [`reports`]: `--attach-reports`, validation reports attached to pushed bundles.
//! - [`accept`]: `Accept` negotiation with `q` values and range specificity.
//! - [`api`]: `/akb/v1/` federation, bundles (graph, ontology, versions, reports), resolve,
//!   concepts, search, schemas, token.
//! - [`ontology`]: the ontology view of a held bundle, computed when it is loaded.
//! - [`storage`]: filesystem, S3-compatible (R2) and in-memory backends.
//! - [`gc`]: garbage collection of unreferenced blobs.
//! - [`auth`]: tokens with per-repository scopes and the Docker token flow.
//! - [`telemetry`]: tracing, OTLP export, Prometheus metrics.
//!
//! Background tasks of [`serve`]: the federation index reload, the reaper of upload sessions
//! idle for longer than `--upload-ttl`, and (with `--gc-interval`) periodic garbage collection.

pub mod accept;
pub mod api;
pub mod auth;
pub mod config;
pub mod errors;
pub mod federation;
pub mod gc;
pub mod ontology;
pub mod registry;
pub mod reports;
pub mod state;
pub mod storage;
pub mod telemetry;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderName, Request, StatusCode};
use axum::routing::{any, get};
use tower::ServiceBuilder;
use tower_http::compression::CompressionLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

pub use config::{Cli, Command, Config, GcArgs};
use state::AppState;

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Build the shared state: storage, tokens, federation index and metrics.
pub async fn build_state(config: Config) -> anyhow::Result<Arc<AppState>> {
    let auth = auth::Authenticator::new(
        &config.tokens,
        config.tokens_file.as_deref(),
        config.tokens_json.as_deref(),
    )?;
    if config.private && !auth.enabled() {
        anyhow::bail!("--private needs at least one --token, --tokens-file or --tokens-json entry");
    }
    let opened = storage::open(&config.store).await?;
    let federation = federation::FederationIndex::new(&config, opened.index_dir);
    Ok(Arc::new(AppState {
        storage: opened.storage,
        auth,
        uploads: Default::default(),
        gc_lock: Default::default(),
        federation,
        metrics: telemetry::metrics_handle(),
        ready: AtomicBool::new(false),
        _index_tmp: opened.index_tmp,
        config,
    }))
}

/// One garbage collection inside a server: excludes concurrent pushes for its duration.
pub async fn collect_garbage(
    state: &AppState,
    grace: Duration,
    dry_run: bool,
) -> std::io::Result<gc::GcReport> {
    let _w = state.gc_lock.write().await;
    let opts = gc::GcOptions {
        grace,
        dry_run,
        index_dir: Some(state.federation.root().to_path_buf()),
        // The upload reaper task handles sessions (it skips those in flight).
        upload_ttl: None,
    };
    gc::collect_with(state.storage.as_ref(), &opts).await
}

/// `akb-server gc`: open the storage, collect once (blobs, links, the federation index of a
/// directory storage, idle upload sessions), return the report. Refuses `--memory` and a
/// storage directory that does not exist.
pub async fn run_gc(args: &GcArgs) -> anyhow::Result<gc::GcReport> {
    match args.store.spec().map_err(anyhow::Error::msg)? {
        config::StorageSpec::Memory => anyhow::bail!(
            "akb-server gc collects a persistent storage; --memory would always be empty (pass --storage <dir|s3://…|r2://…>)"
        ),
        config::StorageSpec::Dir(d) if !d.is_dir() => anyhow::bail!(
            "{}: no such storage directory (akb-server gc never creates one)",
            d.display()
        ),
        _ => {}
    }
    let opened = storage::open(&args.store).await?;
    let index_dir = opened.index_tmp.is_none().then(|| opened.index_dir.clone());
    let opts = gc::GcOptions {
        grace: args.grace,
        dry_run: args.dry_run,
        index_dir,
        upload_ttl: Some(args.upload_ttl),
    };
    Ok(gc::collect_with(opened.storage.as_ref(), &opts).await?)
}

/// The HTTP application.
pub fn router(state: Arc<AppState>) -> Router {
    let v2 = Router::new()
        .route("/v2", any(registry::handle))
        .route("/v2/", any(registry::handle))
        .route("/v2/{*rest}", any(registry::handle))
        .layer(DefaultBodyLimit::disable());
    let timeout = Duration::from_secs(state.config.api_timeout.max(1));
    let akb = Router::new()
        .route("/akb/v1/federation", get(api::federation))
        .route("/akb/v1/bundles", get(api::bundles))
        .route("/akb/v1/bundles/{namespace}", get(api::bundle))
        .route("/akb/v1/bundles/{namespace}/graph", get(api::bundle_graph))
        .route(
            "/akb/v1/bundles/{namespace}/ontology",
            get(api::bundle_ontology),
        )
        .route(
            "/akb/v1/bundles/{namespace}/versions",
            get(api::bundle_versions),
        )
        .route(
            "/akb/v1/bundles/{namespace}/reports/{digest}",
            get(api::bundle_report),
        )
        .route("/akb/v1/resolve", get(api::resolve))
        .route("/akb/v1/concepts/{namespace}/{*id}", get(api::concept))
        .route("/akb/v1/search", get(api::search_all))
        .route("/akb/v1/schemas/{file}", get(api::schema))
        .route("/akb/v1/token", get(api::token).post(api::token_form))
        .route_layer(axum::middleware::from_fn(api::track))
        .layer(
            ServiceBuilder::new()
                .layer(RequestBodyLimitLayer::new(1 << 20))
                .layer(TimeoutLayer::with_status_code(
                    StatusCode::REQUEST_TIMEOUT,
                    timeout,
                ))
                .layer(CompressionLayer::new()),
        );
    let ops = Router::new()
        .route("/healthz", get(api::healthz))
        .route("/readyz", get(api::readyz))
        .route("/metrics", get(api::metrics_text));
    Router::new()
        .merge(v2)
        .merge(akb)
        .merge(ops)
        .layer(
            ServiceBuilder::new()
                .layer(SetRequestIdLayer::new(REQUEST_ID, MakeRequestUuid))
                .layer(
                    TraceLayer::new_for_http().make_span_with(|req: &Request<_>| {
                        let id = req
                            .headers()
                            .get(REQUEST_ID)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        tracing::info_span!("http", method = %req.method(), uri = %req.uri(), request_id = %id)
                    }),
                )
                .layer(PropagateRequestIdLayer::new(REQUEST_ID)),
        )
        .with_state(state)
}

/// A server running in the background (tests, embedding). Dropping it stops the server.
pub struct RunningServer {
    /// The bound address.
    pub addr: SocketAddr,
    /// Shared state.
    pub state: Arc<AppState>,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl RunningServer {
    /// `http://<addr>`.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// `<addr>` as a registry host.
    pub fn registry(&self) -> String {
        self.addr.to_string()
    }

    /// Wait until the server stops (its shutdown future resolved).
    pub async fn wait(mut self) -> std::io::Result<()> {
        (&mut self.task).await.unwrap_or(Ok(()))
    }

    /// Stop gracefully and wait.
    pub async fn shutdown(mut self) -> std::io::Result<()> {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        (&mut self.task).await.unwrap_or(Ok(()))
    }
}

/// Bind `config.listen` and serve until `shutdown` resolves. Reloads the federation index
/// first in the background; `/readyz` turns ready when it is done.
pub async fn serve(
    config: Config,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> anyhow::Result<RunningServer> {
    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    let addr = listener.local_addr()?;
    // The bound address (with its real port) stands in for a missing or unusable Host.
    let mut config = config;
    config.listen = addr;
    let state = build_state(config).await?;
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    {
        let state = state.clone();
        tokio::spawn(async move {
            state.federation.reload(state.storage.as_ref()).await;
            state.ready.store(true, Ordering::SeqCst);
        });
    }
    {
        let handle = state.metrics.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(5));
            loop {
                tick.tick().await;
                handle.run_upkeep();
            }
        });
    }
    {
        // Upload sessions idle for longer than --upload-ttl are deleted. Background tasks
        // hold the state weakly, so they end with the server.
        let weak = Arc::downgrade(&state);
        let every = (state.config.upload_ttl / 2)
            .clamp(Duration::from_millis(100), Duration::from_secs(60));
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let Some(state) = weak.upgrade() else { break };
                match registry::reap_uploads(&state).await {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(sessions = n, "expired upload sessions deleted"),
                    Err(e) => tracing::warn!(error = %e, "upload session reaper"),
                }
            }
        });
    }
    if let Some(every) = state.config.gc_interval.filter(|d| !d.is_zero()) {
        let weak = Arc::downgrade(&state);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let Some(state) = weak.upgrade() else { break };
                match collect_garbage(&state, state.config.gc_grace, false).await {
                    Ok(r) => tracing::info!(
                        blobs_deleted = r.blobs_deleted,
                        bytes_freed = r.bytes_freed,
                        links_removed = r.links_removed,
                        blobs_kept = r.blobs_kept,
                        "garbage collection"
                    ),
                    Err(e) => tracing::warn!(error = %e, "garbage collection"),
                }
            }
        });
    }
    let app = router(state.clone());
    let task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                tokio::select! {
                    _ = shutdown => {}
                    _ = rx => {}
                }
            })
            .await
    });
    tracing::info!(%addr, "akb-server listening");
    Ok(RunningServer {
        addr,
        state,
        shutdown: Some(tx),
        task,
    })
}

/// Serve in the background with no external shutdown signal (tests).
pub async fn spawn(config: Config) -> anyhow::Result<RunningServer> {
    serve(config, std::future::pending()).await
}

/// Resolves on SIGINT or SIGTERM.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = term => {}
    }
    tracing::info!("shutting down");
}
