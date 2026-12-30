//! # akb-server
//!
//! An OCI Distribution Spec v1.1 registry for OKF/AI-XF knowledge bundles (and any other OCI
//! content), which also serves the AI-XF bundles it holds as a federation (AI-XF §9) under
//! `/akb/v1/`.
//!
//! - [`registry`]: `/v2/` (end-1 … end-13, referrers, `_catalog`).
//! - [`federation`]: the index of held bundles and the push policy.
//! - [`api`]: `/akb/v1/` federation, bundles, resolve, concepts, search, token.
//! - [`storage`]: filesystem and in-memory backends.
//! - [`telemetry`]: tracing, OTLP export, Prometheus metrics.

pub mod api;
pub mod auth;
pub mod config;
pub mod errors;
pub mod federation;
pub mod registry;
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

pub use config::Config;
use state::AppState;
use storage::{FsStorage, MemoryStorage, Storage};

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Build the shared state: storage, federation index and metrics.
pub async fn build_state(config: Config) -> anyhow::Result<Arc<AppState>> {
    let (storage, index_dir, tmp): (Arc<dyn Storage>, _, _) = match (&config.storage, config.memory)
    {
        (Some(dir), false) => {
            let fs = FsStorage::open(dir).await?;
            let index = dir.join("akb-index");
            (Arc::new(fs), index, None)
        }
        (None, true) => {
            let tmp = tempfile::Builder::new().prefix("akb-server-").tempdir()?;
            let index = tmp.path().join("akb-index");
            (Arc::new(MemoryStorage::default()), index, Some(tmp))
        }
        _ => anyhow::bail!("pass exactly one of --storage <dir> or --memory"),
    };
    if config.private && config.tokens.iter().all(String::is_empty) {
        anyhow::bail!("--private needs at least one --token");
    }
    std::fs::create_dir_all(&index_dir)?;
    let federation = federation::FederationIndex::new(&config, index_dir);
    Ok(Arc::new(AppState {
        storage,
        uploads: Default::default(),
        federation,
        metrics: telemetry::metrics_handle(),
        ready: AtomicBool::new(false),
        _index_tmp: tmp,
        config,
    }))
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
        .route("/akb/v1/resolve", get(api::resolve))
        .route("/akb/v1/concepts/{namespace}/{*id}", get(api::concept))
        .route("/akb/v1/search", get(api::search_all))
        .route("/akb/v1/token", get(api::token))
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
