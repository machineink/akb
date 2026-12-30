//! `akb-server`: OCI registry for OKF/AI-XF knowledge bundles with AI-XF federation.

use akb_server::{Config, serve, shutdown_signal, telemetry};
use clap::Parser;

fn main() -> anyhow::Result<()> {
    let config = Config::parse();
    // The OTLP exporter's blocking HTTP client must be built outside the async runtime.
    let _telemetry = telemetry::init(&config)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let server = serve(config, shutdown_signal()).await?;
        tracing::info!(url = %server.url(), "ready to accept pushes");
        server.wait().await?;
        Ok(())
    })
}
