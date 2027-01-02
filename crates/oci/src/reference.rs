// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Artifact references: `[registry[:port]/]repository[:tag][@digest]` (the distribution
//! reference grammar) and the federation form `ai-xf://<namespace>[:tag][@digest]`.

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;

use crate::digest::Digest;

/// Repository names (OCI Distribution Spec, "Pulling manifests").
static REPOSITORY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-z0-9]+((\.|_|__|-+)[a-z0-9]+)*(/[a-z0-9]+((\.|_|__|-+)[a-z0-9]+)*)*$")
        .expect("repository regex")
});
/// Tags (OCI Distribution Spec).
static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_][a-zA-Z0-9._-]{0,127}$").expect("tag regex"));
/// `host[:port]`: a DNS name, IPv4 address or bracketed IPv6 address.
static REGISTRY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(([a-zA-Z0-9]|[a-zA-Z0-9][a-zA-Z0-9-]*[a-zA-Z0-9])(\.([a-zA-Z0-9]|[a-zA-Z0-9][a-zA-Z0-9-]*[a-zA-Z0-9]))*|\[[0-9a-fA-F:.]+\])(:[0-9]+)?$")
        .expect("registry regex")
});

/// The scheme prefix of the federation reference form (AI-XF §9.2).
pub const AIXF_SCHEME: &str = "ai-xf://";

/// The default tag when a reference names neither a tag nor a digest.
pub const DEFAULT_TAG: &str = "latest";

/// The default repository prefix for `ai-xf://<namespace>` references.
pub const DEFAULT_REPO_PREFIX: &str = "kb";

/// `true` for a valid repository name, nested names included (`kb/payments`).
pub fn is_valid_repository(name: &str) -> bool {
    name.len() <= 255 && REPOSITORY.is_match(name)
}

/// `true` for a valid tag.
pub fn is_valid_tag(tag: &str) -> bool {
    TAG.is_match(tag)
}

/// Why a reference was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReferenceError {
    /// Empty input.
    #[error("empty reference")]
    Empty,
    /// A repository name outside the spec's grammar.
    #[error(
        "invalid repository name {0:?}: lowercase [a-z0-9] components separated by `.`, `_`, `__`, `-` or `/`"
    )]
    Repository(String),
    /// A tag outside the spec's grammar.
    #[error("invalid tag {0:?}")]
    Tag(String),
    /// A malformed digest.
    #[error(transparent)]
    Digest(#[from] crate::digest::DigestError),
    /// A malformed registry host.
    #[error("invalid registry {0:?}")]
    Registry(String),
    /// The reference names no registry and none is configured.
    #[error(
        "reference {0:?} names no registry; write host[:port]/repository or set AKB_REGISTRY / --registry"
    )]
    NoRegistry(String),
    /// A malformed `ai-xf://` reference.
    #[error("invalid ai-xf reference {0:?}: expected ai-xf://<namespace>[:tag][@digest]")]
    Aixf(String),
}

/// How bare and `ai-xf://` references are completed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefConfig {
    /// Registry for references without one (`host[:port]`, or a URL whose scheme is
    /// recorded in [`plain_http`](Self::plain_http)).
    pub default_registry: Option<String>,
    /// Repository prefix for `ai-xf://<namespace>`: the repository is `<prefix>/<namespace>`.
    pub repo_prefix: String,
    /// The default registry was given as an `http://` URL.
    pub plain_http: bool,
}

impl Default for RefConfig {
    fn default() -> Self {
        RefConfig {
            default_registry: None,
            repo_prefix: DEFAULT_REPO_PREFIX.to_string(),
            plain_http: false,
        }
    }
}

impl RefConfig {
    /// A config with this default registry (`host[:port]` or an `http(s)://` URL) and prefix.
    pub fn new(default_registry: Option<&str>, repo_prefix: Option<&str>) -> Self {
        let mut c = RefConfig::default();
        if let Some(r) = default_registry.filter(|r| !r.is_empty()) {
            let (host, plain) = split_scheme(r);
            c.default_registry = Some(host.to_string());
            c.plain_http = plain;
        }
        if let Some(p) = repo_prefix {
            c.repo_prefix = p.trim_matches('/').to_string();
        }
        c
    }

    /// From `AKB_REGISTRY` and `AKB_REPO_PREFIX`.
    pub fn from_env() -> Self {
        RefConfig::new(
            std::env::var("AKB_REGISTRY").ok().as_deref(),
            std::env::var("AKB_REPO_PREFIX").ok().as_deref(),
        )
    }
}

/// Strip `http://` / `https://` and a trailing `/`; `true` for `http://`.
pub fn split_scheme(s: &str) -> (&str, bool) {
    let (rest, plain) = if let Some(r) = s.strip_prefix("http://") {
        (r, true)
    } else if let Some(r) = s.strip_prefix("https://") {
        (r, false)
    } else {
        (s, false)
    };
    (rest.trim_end_matches('/'), plain)
}

/// A fully qualified artifact reference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reference {
    /// `host[:port]`.
    pub registry: String,
    /// Repository name, possibly nested (`kb/payments`).
    pub repository: String,
    /// Tag; `None` when only a digest was given.
    pub tag: Option<String>,
    /// Manifest digest.
    pub digest: Option<Digest>,
}

impl Reference {
    /// Parse a reference, completing it with `cfg`. Accepts
    /// `[registry[:port]/]repository[:tag][@digest]` and `ai-xf://<namespace>[:tag][@digest]`.
    /// A reference with neither tag nor digest gets the tag `latest`.
    pub fn parse_with(s: &str, cfg: &RefConfig) -> Result<Self, ReferenceError> {
        let s = s.trim();
        if s.is_empty() {
            return Err(ReferenceError::Empty);
        }
        if let Some(rest) = s.strip_prefix(AIXF_SCHEME) {
            return Self::parse_aixf(s, rest, cfg);
        }
        let (name_tag, digest) = match s.split_once('@') {
            Some((n, d)) => (n, Some(Digest::parse(d)?)),
            None => (s, None),
        };
        let last_slash = name_tag.rfind('/');
        let (name, tag) = match name_tag.rfind(':') {
            Some(i) if last_slash.is_none_or(|j| i > j) => {
                (&name_tag[..i], Some(name_tag[i + 1..].to_string()))
            }
            _ => (name_tag, None),
        };
        let (registry, repository) = match name.split_once('/') {
            Some((first, rest))
                if first.contains('.') || first.contains(':') || first == "localhost" =>
            {
                if !REGISTRY.is_match(first) {
                    return Err(ReferenceError::Registry(first.to_string()));
                }
                (first.to_string(), rest.to_string())
            }
            _ => (
                cfg.default_registry
                    .clone()
                    .ok_or_else(|| ReferenceError::NoRegistry(s.to_string()))?,
                name.to_string(),
            ),
        };
        Self::finish(registry, repository, tag, digest)
    }

    /// Parse a reference that must name its registry (no defaults).
    pub fn parse(s: &str) -> Result<Self, ReferenceError> {
        Self::parse_with(s, &RefConfig::default())
    }

    fn parse_aixf(whole: &str, rest: &str, cfg: &RefConfig) -> Result<Self, ReferenceError> {
        let (ns_tag, digest) = match rest.split_once('@') {
            Some((n, d)) => (n, Some(Digest::parse(d)?)),
            None => (rest, None),
        };
        let (ns, tag) = match ns_tag.split_once(':') {
            Some((n, t)) => (n, Some(t.to_string())),
            None => (ns_tag, None),
        };
        if !akb_aixf::manifest::is_valid_namespace(ns) {
            return Err(ReferenceError::Aixf(whole.to_string()));
        }
        let registry = cfg
            .default_registry
            .clone()
            .ok_or_else(|| ReferenceError::NoRegistry(whole.to_string()))?;
        let repository = if cfg.repo_prefix.is_empty() {
            ns.to_string()
        } else {
            format!("{}/{ns}", cfg.repo_prefix)
        };
        Self::finish(registry, repository, tag, digest)
    }

    fn finish(
        registry: String,
        repository: String,
        tag: Option<String>,
        digest: Option<Digest>,
    ) -> Result<Self, ReferenceError> {
        if !REGISTRY.is_match(&registry) {
            return Err(ReferenceError::Registry(registry));
        }
        if !is_valid_repository(&repository) {
            return Err(ReferenceError::Repository(repository));
        }
        if let Some(t) = &tag
            && !is_valid_tag(t)
        {
            return Err(ReferenceError::Tag(t.clone()));
        }
        let tag = match (&tag, &digest) {
            (None, None) => Some(DEFAULT_TAG.to_string()),
            _ => tag,
        };
        Ok(Reference {
            registry,
            repository,
            tag,
            digest,
        })
    }

    /// What goes after `/manifests/`: the digest when known, else the tag.
    pub fn target(&self) -> String {
        match (&self.digest, &self.tag) {
            (Some(d), _) => d.to_string(),
            (None, Some(t)) => t.clone(),
            (None, None) => DEFAULT_TAG.to_string(),
        }
    }

    /// The same repository, pinned to `digest` (tag kept).
    pub fn with_digest(&self, digest: Digest) -> Self {
        Reference {
            digest: Some(digest),
            ..self.clone()
        }
    }

    /// `true` when the registry is a loopback host, where plain HTTP is allowed by default.
    pub fn is_loopback(&self) -> bool {
        is_loopback_host(&self.registry)
    }
}

/// `true` for `localhost`, `127.*` and `[::1]`, with or without a port.
pub fn is_loopback_host(registry: &str) -> bool {
    let host = if let Some(rest) = registry.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        registry.split(':').next().unwrap_or("")
    };
    host == "localhost" || host.starts_with("127.") || host == "::1"
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.registry, self.repository)?;
        if let Some(t) = &self.tag {
            write!(f, ":{t}")?;
        }
        if let Some(d) = &self.digest {
            write!(f, "@{d}")?;
        }
        Ok(())
    }
}

/// A concept reference in the explicit federation form `ai-xf://<namespace>/<id>` (§9.2);
/// the bare `namespace/id` spelling is accepted too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConceptRef {
    /// Namespace.
    pub namespace: String,
    /// Concept id.
    pub id: String,
}

impl ConceptRef {
    /// Parse `ai-xf://<namespace>/<id>` or `<namespace>/<id>`.
    pub fn parse(s: &str) -> Result<Self, ReferenceError> {
        let rest = s.strip_prefix(AIXF_SCHEME).unwrap_or(s);
        match rest.split_once('/') {
            Some((ns, id))
                if akb_aixf::manifest::is_valid_namespace(ns)
                    && !id.is_empty()
                    && !id.contains('/') =>
            {
                Ok(ConceptRef {
                    namespace: ns.to_string(),
                    id: id.to_string(),
                })
            }
            _ => Err(ReferenceError::Aixf(s.to_string())),
        }
    }
}

impl fmt::Display for ConceptRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{AIXF_SCHEME}{}/{}", self.namespace, self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = "sha256:9308e291b9057189c894f1d36d7f93424f08364c556603854c3cdb5b673976df";

    #[test]
    fn distribution_grammar() {
        let r = Reference::parse("registry.example.com/kb/vendor-kb:2026-09").unwrap();
        assert_eq!(
            (r.registry.as_str(), r.repository.as_str(), r.tag.as_deref()),
            ("registry.example.com", "kb/vendor-kb", Some("2026-09"))
        );
        let r = Reference::parse(&format!("localhost:5000/kb/x@{D}")).unwrap();
        assert_eq!(
            (r.registry.as_str(), r.tag.as_deref(), r.target()),
            ("localhost:5000", None, D.to_string())
        );
        assert!(r.is_loopback());
        let r = Reference::parse(&format!("127.0.0.1:5000/a/b/c:v1@{D}")).unwrap();
        assert_eq!(
            (r.repository.as_str(), r.tag.as_deref()),
            ("a/b/c", Some("v1"))
        );
        assert_eq!(
            Reference::parse("ghcr.io/org/kb").unwrap().tag.as_deref(),
            Some("latest")
        );
        for bad in [
            "",
            "localhost:5000/UPPER:tag",
            "localhost:5000/a//b",
            "localhost:5000/a:-bad",
            "localhost:5000/a@sha256:xyz",
            "kb/no-registry:tag",
        ] {
            assert!(Reference::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn default_registry_and_aixf_form() {
        let cfg = RefConfig::new(Some("http://localhost:5000/"), None);
        assert!(cfg.plain_http);
        let r = Reference::parse_with("kb/payments:v1", &cfg).unwrap();
        assert_eq!(r.to_string(), "localhost:5000/kb/payments:v1");
        let r = Reference::parse_with("ai-xf://data-eng:2026-09", &cfg).unwrap();
        assert_eq!(r.to_string(), "localhost:5000/kb/data-eng:2026-09");
        let r = Reference::parse_with(&format!("ai-xf://data-eng@{D}"), &cfg).unwrap();
        assert_eq!(r.to_string(), format!("localhost:5000/kb/data-eng@{D}"));
        let r = Reference::parse_with(
            "ai-xf://household",
            &RefConfig::new(Some("reg.example.com"), Some("teams/kb")),
        )
        .unwrap();
        assert_eq!(r.to_string(), "reg.example.com/teams/kb/household:latest");
        assert!(Reference::parse_with("ai-xf://Bad_NS", &cfg).is_err());
        assert!(matches!(
            Reference::parse_with("ai-xf://x", &RefConfig::default()),
            Err(ReferenceError::NoRegistry(_))
        ));
    }

    #[test]
    fn display_round_trips() {
        let cfg = RefConfig::new(Some("localhost:5000"), None);
        for s in [
            "registry.example.com/kb/vendor-kb:2026-09".to_string(),
            format!("localhost:5000/kb/x@{D}"),
            format!("[::1]:5000/kb/x:v1@{D}"),
            "ai-xf://data-eng:v2".to_string(),
            "kb/a.b__c-d".to_string(),
        ] {
            let r = Reference::parse_with(&s, &cfg).unwrap();
            assert_eq!(Reference::parse(&r.to_string()).unwrap(), r, "{s}");
        }
    }

    #[test]
    fn concept_refs() {
        let c = ConceptRef::parse("ai-xf://data-eng/orders-table").unwrap();
        assert_eq!(
            (c.namespace.as_str(), c.id.as_str()),
            ("data-eng", "orders-table")
        );
        assert_eq!(c.to_string(), "ai-xf://data-eng/orders-table");
        assert_eq!(ConceptRef::parse("data-eng/orders-table").unwrap(), c);
        assert!(ConceptRef::parse("ai-xf://data-eng").is_err());
    }
}
