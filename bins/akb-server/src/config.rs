//! Command-line and environment configuration (`AKB_SERVER_*`).

use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, ValueEnum};

/// Log output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    /// One JSON object per line.
    Json,
    /// Human-readable.
    Pretty,
}

/// How a pushed bundle's namespace must relate to its repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum NamespacePolicy {
    /// A bundle pushed to `<prefix>/<namespace>` must declare that namespace (AI-XF §9.1).
    Match,
    /// Any repository; bundles without a namespace are stored but not federated.
    Any,
}

/// akb-server: an OCI Distribution v1.1 registry for OKF/AI-XF knowledge bundles that also
/// serves the bundles it holds as an AI-XF federation (§9).
#[derive(Debug, Clone, Parser)]
#[command(name = "akb-server", version)]
pub struct Config {
    /// Address to listen on.
    #[arg(long, env = "AKB_SERVER_LISTEN", default_value = "127.0.0.1:5000")]
    pub listen: SocketAddr,
    /// Filesystem storage directory.
    #[arg(long, env = "AKB_SERVER_STORAGE", conflicts_with = "memory")]
    pub storage: Option<PathBuf>,
    /// Keep everything in memory (tests, throwaway registries).
    #[arg(long, env = "AKB_SERVER_MEMORY")]
    pub memory: bool,
    /// Public base URL (`https://registry.example.com`); its host is used in federation refs.
    /// Default: the request's Host header.
    #[arg(long, env = "AKB_SERVER_PUBLIC_URL")]
    pub public_url: Option<String>,
    /// Repository prefix of federated bundles: `<prefix>/<namespace>`.
    #[arg(long, env = "AKB_SERVER_REPO_PREFIX", default_value = "kb")]
    pub repo_prefix: String,
    /// Refuse every write.
    #[arg(long, env = "AKB_SERVER_READ_ONLY")]
    pub read_only: bool,
    /// Bearer tokens allowed to push (comma-separated). Without any, pushes are anonymous.
    #[arg(long = "token", env = "AKB_SERVER_TOKENS", value_delimiter = ',')]
    pub tokens: Vec<String>,
    /// Require a token for pulls and the federation API too.
    #[arg(long, env = "AKB_SERVER_PRIVATE")]
    pub private: bool,
    /// Largest accepted blob in bytes.
    #[arg(long, env = "AKB_SERVER_MAX_BLOB_SIZE", default_value_t = 1 << 30)]
    pub max_blob_size: u64,
    /// Reject AI-XF bundles below this conformance level (0–3).
    #[arg(long, env = "AKB_SERVER_REQUIRE_LEVEL", value_parser = clap::value_parser!(u8).range(0..=3))]
    pub require_level: Option<u8>,
    /// Reject AI-XF bundles with OKF or AI-XF validation errors.
    #[arg(long, env = "AKB_SERVER_REJECT_INVALID")]
    pub reject_invalid: bool,
    /// Namespace policy for pushed AI-XF bundles.
    #[arg(
        long,
        env = "AKB_SERVER_NAMESPACE_POLICY",
        value_enum,
        default_value = "match"
    )]
    pub namespace_policy: NamespacePolicy,
    /// Federation name in `/akb/v1/federation`.
    #[arg(long, env = "AKB_SERVER_FEDERATION", default_value = "akb")]
    pub federation: String,
    /// Federation `precedence` (comma-separated namespaces, AI-XF §9.5).
    #[arg(long, env = "AKB_SERVER_PRECEDENCE", value_delimiter = ',')]
    pub precedence: Vec<String>,
    /// Federation-wide `vocabularies.types` (§9.3).
    #[arg(long, env = "AKB_SERVER_VOCAB_TYPES")]
    pub vocab_types: Option<String>,
    /// Federation-wide `vocabularies.rels` (§9.3).
    #[arg(long, env = "AKB_SERVER_VOCAB_RELS")]
    pub vocab_rels: Option<String>,
    /// Log format.
    #[arg(
        long,
        env = "AKB_SERVER_LOG_FORMAT",
        value_enum,
        default_value = "pretty"
    )]
    pub log_format: LogFormat,
    /// OTLP/HTTP endpoint for trace export (default: `OTEL_EXPORTER_OTLP_ENDPOINT`).
    #[arg(long, env = "OTEL_EXPORTER_OTLP_ENDPOINT")]
    pub otlp_endpoint: Option<String>,
    /// Timeout in seconds for `/akb/v1/` requests.
    #[arg(long, env = "AKB_SERVER_API_TIMEOUT", default_value_t = 30)]
    pub api_timeout: u64,
}
