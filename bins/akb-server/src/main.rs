// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `akb-server`: OCI registry for OKF/AI-XF knowledge bundles with AI-XF federation.
//!
//! `akb-server [serve] [flags]` serves; `akb-server gc [flags]` collects garbage once and
//! prints the JSON report.

use akb_server::{Cli, Command, serve, shutdown_signal, telemetry};
use clap::Parser;

fn main() -> anyhow::Result<()> {
    match Cli::parse().into_command() {
        Command::Serve(config) => {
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
        Command::Gc(args) => {
            tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .with_env_filter(
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
                )
                .init();
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            let report = rt.block_on(akb_server::run_gc(&args))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
    }
}
