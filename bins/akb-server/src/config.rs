// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Command-line and environment configuration (`AKB_SERVER_*`).
//!
//! `akb-server [serve] [flags]` runs the registry (the default command); `akb-server gc` runs
//! one garbage collection over a storage and prints its JSON report.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};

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

/// Which digests an AI-XF bundle manifest must use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BundleDigest {
    /// The manifest digest and the bundle layer digest are sha512 (`akb push` does this by
    /// default; a push by tag is addressed with sha512).
    Sha512,
    /// Any supported algorithm.
    Any,
}

/// Parse a duration: `<n><unit>` terms (`ms`, `s`, `m`, `h`, `d`), e.g. `90s`, `1h30m`, `24h`;
/// a bare number is seconds.
pub fn parse_duration(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty duration".into());
    }
    if let Ok(secs) = s.parse::<u64>() {
        return Ok(Duration::from_secs(secs));
    }
    let mut total = Duration::ZERO;
    let mut rest = s;
    while !rest.is_empty() {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return Err(format!("{s:?}: expected a number at {rest:?}"));
        }
        let n: u64 = rest[..digits].parse().map_err(|e| format!("{s:?}: {e}"))?;
        rest = &rest[digits..];
        let unit_len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        let unit = &rest[..unit_len];
        rest = &rest[unit_len..];
        let d = match unit {
            "ms" => Duration::from_millis(n),
            "s" => Duration::from_secs(n),
            "m" => Duration::from_secs(n.saturating_mul(60)),
            "h" => Duration::from_secs(n.saturating_mul(3600)),
            "d" => Duration::from_secs(n.saturating_mul(86_400)),
            other => {
                return Err(format!(
                    "{s:?}: unknown unit {other:?} (use ms, s, m, h or d)"
                ));
            }
        };
        total = total.saturating_add(d);
    }
    Ok(total)
}

/// Parse `--public-url`: `http://` or `https://`, a plain `host[:port]` (no user info) and an
/// optional path of unreserved characters (no query or fragment), since the value goes into
/// token realms, `Location` headers and federation refs verbatim.
pub fn parse_public_url(s: &str) -> Result<String, String> {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .ok_or_else(|| format!("{s:?}: expected an http:// or https:// URL"))?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if !crate::auth::is_plain_host(host) {
        return Err(format!("{s:?}: {host:?} is not a host[:port]"));
    }
    let path_ok = path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'.' | b'_' | b'~' | b'%'));
    if !path_ok {
        return Err(format!(
            "{s:?}: the path may only hold letters, digits and - . _ ~ % / (no query or fragment)"
        ));
    }
    Ok(s.to_string())
}

/// Where the registry keeps its data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageSpec {
    /// In process memory.
    Memory,
    /// A local directory.
    Dir(PathBuf),
    /// An S3-compatible bucket.
    S3(S3Location),
}

/// `s3://<bucket>[/<prefix>]` or `r2://<bucket>[/<prefix>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Location {
    /// Bucket name.
    pub bucket: String,
    /// Key prefix without leading or trailing `/` (empty for the bucket root).
    pub prefix: String,
    /// `r2://`: Cloudflare R2 (the endpoint defaults to the account's R2 endpoint).
    pub r2: bool,
}

impl S3Location {
    /// Parse `s3://…` or `r2://…`; `None` for anything else (a directory).
    pub fn parse(s: &str) -> Option<Result<S3Location, String>> {
        let (r2, rest) = match s.strip_prefix("s3://") {
            Some(r) => (false, r),
            None => (true, s.strip_prefix("r2://")?),
        };
        let (bucket, prefix) = rest.split_once('/').unwrap_or((rest, ""));
        if bucket.is_empty() {
            return Some(Err(format!("{s:?}: no bucket name")));
        }
        Some(Ok(S3Location {
            bucket: bucket.to_string(),
            prefix: prefix.trim_matches('/').to_string(),
            r2,
        }))
    }
}

/// S3-compatible storage options (`--storage s3://…` or `r2://…`).
#[derive(Debug, Clone, Args)]
pub struct S3Args {
    /// S3 endpoint URL (default: AWS for s3://, `https://<account>.r2.cloudflarestorage.com`
    /// for r2://).
    #[arg(long, env = "AKB_SERVER_S3_ENDPOINT")]
    pub s3_endpoint: Option<String>,
    /// S3 region (`auto` for R2).
    #[arg(long, env = "AKB_SERVER_S3_REGION", default_value = "auto")]
    pub s3_region: String,
    /// Access key id (default: `AWS_ACCESS_KEY_ID`).
    #[arg(long, env = "AKB_SERVER_S3_ACCESS_KEY_ID", hide_env_values = true)]
    pub s3_access_key_id: Option<String>,
    /// Secret access key (default: `AWS_SECRET_ACCESS_KEY`).
    #[arg(long, env = "AKB_SERVER_S3_SECRET_ACCESS_KEY", hide_env_values = true)]
    pub s3_secret_access_key: Option<String>,
    /// Cloudflare account id: the default endpoint of `r2://` storage.
    #[arg(long, env = "AKB_SERVER_R2_ACCOUNT_ID")]
    pub r2_account_id: Option<String>,
    /// Allow a plain-HTTP endpoint (emulators).
    #[arg(long, env = "AKB_SERVER_S3_ALLOW_HTTP")]
    pub s3_allow_http: bool,
    /// Path-style requests (`<endpoint>/<bucket>/<key>`). Default: true with a custom or R2
    /// endpoint, false (virtual-hosted style) for AWS.
    #[arg(
        long,
        env = "AKB_SERVER_S3_PATH_STYLE",
        num_args = 0..=1,
        default_missing_value = "true",
        value_name = "BOOL"
    )]
    pub s3_path_style: Option<bool>,
    /// Multipart part size in bytes for chunked uploads (at least 5 MiB; every part but the
    /// last has exactly this size, as R2 requires).
    #[arg(
        long,
        env = "AKB_SERVER_S3_PART_SIZE",
        default_value_t = 8 << 20,
        value_parser = clap::value_parser!(u64).range(5 << 20..=5 << 30)
    )]
    pub s3_part_size: u64,
}

/// Storage selection shared by `serve` and `gc`.
#[derive(Debug, Clone, Args)]
pub struct StorageArgs {
    /// Storage: a directory, `s3://<bucket>[/<prefix>]` or `r2://<bucket>[/<prefix>]`.
    #[arg(long, env = "AKB_SERVER_STORAGE", conflicts_with = "memory")]
    pub storage: Option<String>,
    /// Keep everything in memory (tests, throwaway registries).
    #[arg(long, env = "AKB_SERVER_MEMORY")]
    pub memory: bool,
    /// S3 options.
    #[command(flatten)]
    pub s3: S3Args,
}

impl StorageArgs {
    /// The selected storage.
    pub fn spec(&self) -> Result<StorageSpec, String> {
        match (&self.storage, self.memory) {
            (Some(s), false) => match S3Location::parse(s) {
                Some(loc) => loc.map(StorageSpec::S3),
                None => Ok(StorageSpec::Dir(PathBuf::from(s))),
            },
            (None, true) => Ok(StorageSpec::Memory),
            _ => Err(
                "pass exactly one of --storage <dir|s3://bucket[/prefix]|r2://bucket[/prefix]> or --memory"
                    .into(),
            ),
        }
    }
}

/// akb-server: an OCI Distribution v1.1 registry for OKF/AI-XF knowledge bundles that also
/// serves the bundles it holds as an AI-XF federation (§9).
#[derive(Debug, Clone, Parser)]
#[command(name = "akb-server", version)]
pub struct Config {
    /// Address to listen on.
    #[arg(long, env = "AKB_SERVER_LISTEN", default_value = "127.0.0.1:5000")]
    pub listen: SocketAddr,
    /// Storage.
    #[command(flatten)]
    pub store: StorageArgs,
    /// Public base URL (`https://registry.example.com`, optionally with a path); its host is
    /// used in federation refs. Default: the request's Host header.
    #[arg(long, env = "AKB_SERVER_PUBLIC_URL", value_parser = parse_public_url)]
    pub public_url: Option<String>,
    /// Repository prefix of federated bundles: `<prefix>/<namespace>`.
    #[arg(long, env = "AKB_SERVER_REPO_PREFIX", default_value = "kb")]
    pub repo_prefix: String,
    /// Refuse every write.
    #[arg(long, env = "AKB_SERVER_READ_ONLY")]
    pub read_only: bool,
    /// Tokens (comma-separated). A plain `<secret>` has full access; `<name>:<secret>:<scope>`
    /// with scopes `pull:<pattern>` or `push:<pattern>` (push implies pull; a pattern is a
    /// repository, `<prefix>/*` or `*`), e.g. `ci:s3cret:push:kb/*,pull:*`. A scope item
    /// extends the scoped token before it; one that follows no scoped token is refused at
    /// startup. Without any token (here or in --tokens-file), pushes are anonymous.
    #[arg(
        long = "token",
        env = "AKB_SERVER_TOKENS",
        value_delimiter = ',',
        hide_env_values = true
    )]
    pub tokens: Vec<String>,
    /// YAML or JSON token list: `[{token, name?, push: [patterns], pull: [patterns]}]`.
    #[arg(long, env = "AKB_SERVER_TOKENS_FILE")]
    pub tokens_file: Option<PathBuf>,
    /// The same token list inline, as JSON or YAML text (for secrets passed through the
    /// environment). Merged with --token and --tokens-file.
    #[arg(long, env = "AKB_SERVER_TOKENS_JSON", hide_env_values = true)]
    pub tokens_json: Option<String>,
    /// Require a token for pulls and the federation API too.
    #[arg(long, env = "AKB_SERVER_PRIVATE")]
    pub private: bool,
    /// Largest accepted blob in bytes.
    #[arg(long, env = "AKB_SERVER_MAX_BLOB_SIZE", default_value_t = 1 << 30)]
    pub max_blob_size: u64,
    /// Largest AI-XF bundle layer in bytes that the federation index unpacks; a bigger bundle
    /// push is refused (`MANIFEST_INVALID`). Layers are streamed to disk, never held in memory.
    #[arg(long, env = "AKB_SERVER_MAX_BUNDLE_SIZE", default_value_t = 256 << 20)]
    pub max_bundle_size: u64,
    /// Upload sessions idle for longer than this are deleted (e.g. `24h`, `30m`).
    #[arg(long, env = "AKB_SERVER_UPLOAD_TTL", default_value = "24h", value_parser = parse_duration)]
    pub upload_ttl: Duration,
    /// Run garbage collection of unreferenced blobs this often (off by default).
    #[arg(long, env = "AKB_SERVER_GC_INTERVAL", value_parser = parse_duration)]
    pub gc_interval: Option<Duration>,
    /// Grace period of the periodic garbage collection: younger blobs are kept.
    #[arg(long, env = "AKB_SERVER_GC_GRACE", default_value = "1h", value_parser = parse_duration)]
    pub gc_grace: Duration,
    /// Reject AI-XF bundles below this conformance level (0–3).
    #[arg(long, env = "AKB_SERVER_REQUIRE_LEVEL", value_parser = clap::value_parser!(u8).range(0..=3))]
    pub require_level: Option<u8>,
    /// Reject AI-XF bundles with OKF or AI-XF validation errors.
    #[arg(long, env = "AKB_SERVER_REJECT_INVALID")]
    pub reject_invalid: bool,
    /// Digest policy for AI-XF bundle manifests (other artifacts are not affected).
    #[arg(
        long,
        env = "AKB_SERVER_BUNDLE_DIGEST",
        value_enum,
        default_value = "sha512"
    )]
    pub bundle_digest: BundleDigest,
    /// Namespace policy for pushed AI-XF bundles. Under `any`, a namespace already held from
    /// one repository is only taken over by a push to another repository when the pusher may
    /// also push to the holding repository or to `<prefix>/<namespace>`; without tokens every
    /// pusher may, so keep `match` for registries shared by teams.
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
    /// Without --public-url, take the public scheme and host (token realms, absolute
    /// `Location` headers, federation refs) from `X-Forwarded-Proto` / `X-Forwarded-Host`
    /// (else `Host`). Only behind a proxy that sets them.
    #[arg(long, env = "AKB_SERVER_TRUST_FORWARDED_HEADERS")]
    pub trust_forwarded_headers: bool,
    /// Require `Authorization: Bearer <token>` on `/metrics` (open when unset).
    #[arg(
        long,
        env = "AKB_SERVER_METRICS_TOKEN",
        hide_env_values = true,
        value_parser = MetricsToken::parse
    )]
    pub metrics_token: Option<MetricsToken>,
    /// On a push of an AI-XF bundle, generate its validation report (OKF, AI-XF, LinkML and
    /// SHACL findings) and store it as a referrer of the bundle manifest, produced by
    /// `akb-server`.
    #[arg(long, env = "AKB_SERVER_ATTACH_REPORTS")]
    pub attach_reports: bool,
    /// Answer `404` on the referrers API and omit `OCI-Subject`, like a registry without the
    /// referrers API (clients then use the referrers tag schema). For interoperability tests.
    #[arg(long, env = "AKB_SERVER_DISABLE_REFERRERS_API")]
    pub disable_referrers_api: bool,
}

/// The `/metrics` bearer token; `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct MetricsToken(String);

impl MetricsToken {
    fn parse(s: &str) -> Result<MetricsToken, String> {
        if s.is_empty() {
            return Err("the metrics token is empty".into());
        }
        Ok(MetricsToken(s.to_string()))
    }

    /// `true` when `presented` is the token (constant-time comparison).
    pub fn matches(&self, presented: &str) -> bool {
        crate::auth::constant_time_eq(self.0.as_bytes(), presented.as_bytes())
    }
}

impl std::fmt::Debug for MetricsToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MetricsToken(<redacted>)")
    }
}

/// `akb-server gc`: one mark-and-sweep garbage collection. `--memory` is refused (an
/// in-memory store is always empty here), and so is a `--storage` directory that does not
/// exist (it is never created).
#[derive(Debug, Clone, Args)]
#[command(mut_arg("memory", |a| a.hide(true)))]
pub struct GcArgs {
    /// Storage.
    #[command(flatten)]
    pub store: StorageArgs,
    /// Report what would be deleted without deleting anything.
    #[arg(long)]
    pub dry_run: bool,
    /// Unreferenced blobs (and repository links) younger than this are kept, so uploads whose
    /// manifest has not been pushed yet survive.
    #[arg(long, default_value = "1h", value_parser = parse_duration)]
    pub grace: Duration,
    /// Upload sessions idle for longer than this are deleted (as a running server's
    /// `--upload-ttl` does).
    #[arg(long, env = "AKB_SERVER_UPLOAD_TTL", default_value = "24h", value_parser = parse_duration)]
    pub upload_ttl: Duration,
}

/// Subcommands.
#[derive(Debug, Clone, Subcommand)]
#[allow(clippy::large_enum_variant)]
pub enum Command {
    /// Run the registry (the default when no subcommand is given).
    Serve(Config),
    /// Delete blobs that no manifest references (mark and sweep) and print a JSON report.
    /// Against a storage that a running server also uses, prefer `serve --gc-interval`, which
    /// excludes concurrent pushes; a standalone run relies on the grace period.
    Gc(GcArgs),
}

/// The `akb-server` command line: `akb-server [serve] [flags]` or `akb-server gc [flags]`.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "akb-server",
    version,
    args_conflicts_with_subcommands = true,
    about = "OCI Distribution v1.1 registry for OKF/AI-XF knowledge bundles, with AI-XF federation"
)]
pub struct Cli {
    /// Subcommand.
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Serve flags (when no subcommand is given).
    #[command(flatten)]
    pub serve: Config,
}

impl Cli {
    /// The command to run (`serve` with the top-level flags by default).
    pub fn into_command(self) -> Command {
        self.command.unwrap_or(Command::Serve(self.serve))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_parse() {
        assert_eq!(parse_duration("90"), Ok(Duration::from_secs(90)));
        assert_eq!(parse_duration("24h"), Ok(Duration::from_secs(86_400)));
        assert_eq!(parse_duration("1h30m"), Ok(Duration::from_secs(5400)));
        assert_eq!(parse_duration("250ms"), Ok(Duration::from_millis(250)));
        assert_eq!(parse_duration("2d"), Ok(Duration::from_secs(172_800)));
        assert!(parse_duration("1w").is_err());
        assert!(parse_duration("h").is_err());
        assert!(parse_duration("").is_err());
    }

    #[test]
    fn storage_specs() {
        let spec = |args: &[&str]| {
            let mut argv = vec!["akb-server"];
            argv.extend(args);
            Config::try_parse_from(argv).map(|c| c.store.spec())
        };
        assert_eq!(
            spec(&["--storage", "./reg"]).unwrap(),
            Ok(StorageSpec::Dir("./reg".into()))
        );
        assert_eq!(spec(&["--memory"]).unwrap(), Ok(StorageSpec::Memory));
        assert_eq!(
            spec(&["--storage", "s3://bucket"]).unwrap(),
            Ok(StorageSpec::S3(S3Location {
                bucket: "bucket".into(),
                prefix: String::new(),
                r2: false
            }))
        );
        assert_eq!(
            spec(&["--storage", "r2://kb/registry/prod/"]).unwrap(),
            Ok(StorageSpec::S3(S3Location {
                bucket: "kb".into(),
                prefix: "registry/prod".into(),
                r2: true
            }))
        );
        assert!(spec(&["--storage", "s3://"]).unwrap().is_err());
        assert!(spec(&["--storage", "x", "--memory"]).is_err());
        assert!(spec(&[]).unwrap().is_err());
    }

    #[test]
    fn metrics_tokens_compare_and_never_print() {
        let c = Config::try_parse_from(["akb-server", "--memory", "--metrics-token", "m3tr1cs"])
            .unwrap();
        let t = c.metrics_token.clone().unwrap();
        assert!(t.matches("m3tr1cs"));
        assert!(!t.matches("m3tr1c") && !t.matches("m3tr1cs!") && !t.matches(""));
        assert!(!format!("{c:?}").contains("m3tr1cs"));
        assert!(Config::try_parse_from(["akb-server", "--memory", "--metrics-token", ""]).is_err());
    }

    #[test]
    fn serve_is_the_default_command() {
        let c = Cli::try_parse_from(["akb-server", "--memory", "--listen", "127.0.0.1:0"])
            .unwrap()
            .into_command();
        assert!(matches!(c, Command::Serve(c) if c.store.memory));
        let c = Cli::try_parse_from(["akb-server", "serve", "--memory"])
            .unwrap()
            .into_command();
        assert!(matches!(c, Command::Serve(c) if c.store.memory));
        let c = Cli::try_parse_from([
            "akb-server",
            "gc",
            "--storage",
            "/r",
            "--dry-run",
            "--grace",
            "10m",
        ])
        .unwrap()
        .into_command();
        match c {
            Command::Gc(g) => {
                assert!(g.dry_run);
                assert_eq!(g.grace, Duration::from_secs(600));
                assert_eq!(g.store.storage.as_deref(), Some("/r"));
            }
            other => panic!("{other:?}"),
        }
        let c = Cli::try_parse_from(["akb-server", "gc", "--storage", "/r"])
            .unwrap()
            .into_command();
        assert!(
            matches!(c, Command::Gc(g) if g.grace == Duration::from_secs(3600)
            && g.upload_ttl == Duration::from_secs(86_400))
        );
        // Serve flags do not combine with a subcommand.
        assert!(Cli::try_parse_from(["akb-server", "--memory", "gc"]).is_err());
    }
}
