// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Bundle and federation manifests (§9.3, §9.5, §10.3).
//!
//! Both are plain YAML read with the OKF YAML 1.2 core-schema reader, so a short git SHA
//! written unquoted (`ref: 1408535`) arrives as a number and is reported (§9.5).

use std::collections::BTreeSet;

use akb_okf::model::{list_items, scalar_str};
use akb_okf::rules::Severity;
use akb_okf::yaml::{self, YamlError, YamlNoteKind};
use serde::Serialize;
use serde_json::{Map, Value};

/// Why a manifest could not be read at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    /// YAML syntax error.
    #[error(transparent)]
    Yaml(#[from] YamlError),
    /// The document is not a mapping.
    #[error("manifest must be a YAML mapping")]
    NotAMapping,
}

/// A non-fatal problem found in a manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManifestIssue {
    /// Error for a MUST violation, warning otherwise.
    pub severity: Severity,
    /// Human-readable message.
    pub message: String,
}

impl ManifestIssue {
    fn error(message: String) -> Self {
        Self {
            severity: Severity::Error,
            message,
        }
    }
    fn warning(message: String) -> Self {
        Self {
            severity: Severity::Warning,
            message,
        }
    }
}

/// Shared vocabulary pointers (§9.3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Vocabularies {
    /// Where the `type` vocabulary lives (URL or path).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<String>,
    /// Where the `rel` vocabulary lives (URL or path).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rels: Option<String>,
}

impl Vocabularies {
    fn from_value(v: Option<&Value>) -> Option<Self> {
        match v {
            Some(Value::Object(m)) => Some(Self {
                types: m.get("types").and_then(scalar_str),
                rels: m.get("rels").and_then(scalar_str),
            }),
            _ => None,
        }
    }

    /// Both `types` and `rels` are declared, as Level 3 requires (§11).
    pub fn is_complete(&self) -> bool {
        self.types.is_some() && self.rels.is_some()
    }
}

/// `true` for a lowercase kebab-case namespace: `[a-z0-9][a-z0-9-]*` (§9.1).
pub fn is_valid_namespace(ns: &str) -> bool {
    let mut chars = ns.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn parse_map(text: &str) -> Result<(Map<String, Value>, yaml::YamlDoc), ManifestError> {
    let doc = yaml::parse(text)?;
    match &doc.value {
        Value::Object(m) => Ok((m.clone(), doc)),
        Value::Null => Ok((Map::new(), doc)),
        _ => Err(ManifestError::NotAMapping),
    }
}

/// A bundle's `manifest.ai-xf.yaml` (§10.3).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BundleManifest {
    /// The spec version the bundle targets (`ai-xf`, or a legacy `ai-x` / `aix` key).
    #[serde(rename = "ai-xf", skip_serializing_if = "Option::is_none")]
    pub ai_xf: Option<String>,
    /// The version key was an earlier spelling (`ai-x` or `aix`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legacy_version_key: Option<String>,
    /// Bundle identifier (descriptive; MAY change).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Federation namespace (referential; MUST NOT change).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// One-line summary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Tool or person that generated the bundle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub producer: Option<String>,
    /// When the bundle was generated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generated: Option<String>,
    /// Highest conformance level the producer claims (§11).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conformance: Option<u8>,
    /// Shared vocabulary pointers (§9.3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vocabularies: Option<Vocabularies>,
    /// Informational counts (`counts.concepts`, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counts: Option<Map<String, Value>>,
    /// Keys written more than once.
    #[serde(skip)]
    pub duplicate_keys: Vec<String>,
    /// Every key as written.
    #[serde(skip)]
    pub raw: Map<String, Value>,
}

impl BundleManifest {
    /// Parse manifest text.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let (raw, doc) = parse_map(text)?;
        let mut legacy_version_key = None;
        let mut ai_xf = raw.get("ai-xf").and_then(scalar_str);
        if ai_xf.is_none() {
            for old in ["ai-x", "aix"] {
                if let Some(v) = raw.get(old).and_then(scalar_str) {
                    ai_xf = Some(v);
                    legacy_version_key = Some(old.to_string());
                    break;
                }
            }
        }
        let conformance = match raw.get("conformance") {
            Some(Value::Number(n)) => n.as_u64().and_then(|n| u8::try_from(n).ok()),
            Some(Value::String(s)) => s.trim().parse().ok(),
            _ => None,
        };
        Ok(Self {
            ai_xf,
            legacy_version_key,
            name: raw.get("name").and_then(scalar_str),
            namespace: raw.get("namespace").and_then(scalar_str),
            description: raw.get("description").and_then(scalar_str),
            producer: raw.get("producer").and_then(scalar_str),
            generated: raw.get("generated").and_then(scalar_str),
            conformance,
            vocabularies: Vocabularies::from_value(raw.get("vocabularies")),
            counts: raw.get("counts").and_then(Value::as_object).cloned(),
            duplicate_keys: doc
                .notes
                .iter()
                .filter(|n| n.kind == YamlNoteKind::DuplicateKey)
                .map(|n| n.detail.clone())
                .collect(),
            raw,
        })
    }

    /// The declared namespace when it is valid lowercase kebab-case (§9.1).
    pub fn valid_namespace(&self) -> Option<&str> {
        self.namespace
            .as_deref()
            .filter(|ns| is_valid_namespace(ns))
    }
}

/// Where a federated bundle comes from (§9.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BundleSource {
    /// A git repository (`repo`, `ref`, `subdir`).
    Git,
    /// A directory relative to the federation manifest (`path`).
    Path,
    /// An OCI artifact (`ref`, `digest`; Appendix C).
    Oci,
    /// Any other value, as written (empty when absent).
    Other(String),
}

impl BundleSource {
    fn parse(v: Option<&Value>) -> Self {
        match v.and_then(scalar_str).as_deref() {
            Some("git") => BundleSource::Git,
            Some("path") => BundleSource::Path,
            Some("oci") => BundleSource::Oci,
            Some(other) => BundleSource::Other(other.to_string()),
            None => BundleSource::Other(String::new()),
        }
    }

    /// Wire name.
    pub fn as_str(&self) -> &str {
        match self {
            BundleSource::Git => "git",
            BundleSource::Path => "path",
            BundleSource::Oci => "oci",
            BundleSource::Other(s) => s,
        }
    }
}

/// One `bundles[]` entry of a federation manifest.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FederatedBundle {
    /// Position in `bundles`.
    pub index: usize,
    /// Namespace; MUST equal the bundle manifest's.
    pub namespace: String,
    /// Source kind.
    pub source: BundleSource,
    /// Git repository URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// Git commit or OCI reference.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub ref_: Option<String>,
    /// Bundle root within the git repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
    /// Bundle root relative to the federation manifest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// OCI manifest digest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// The entry as written.
    #[serde(skip)]
    pub raw: Map<String, Value>,
}

/// A `federation.ai-xf.yaml` (§9.5).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FederationManifest {
    /// Spec version.
    #[serde(rename = "ai-xf", skip_serializing_if = "Option::is_none")]
    pub ai_xf: Option<String>,
    /// Federation name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub federation: Option<String>,
    /// Federation-wide vocabularies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vocabularies: Option<Vocabularies>,
    /// Declared resolution order, first occurrence kept (§9.2).
    pub precedence: Vec<String>,
    /// Well-formed bundle entries, in order; entries with no `namespace` or a repeated one are dropped.
    pub bundles: Vec<FederatedBundle>,
    /// Problems found while reading.
    pub issues: Vec<ManifestIssue>,
    /// Every key as written.
    #[serde(skip)]
    pub raw: Map<String, Value>,
}

/// `true` for `<algo>:<hex>` (an ellipsis is tolerated, as in the spec's own examples).
pub fn is_hash_form(s: &str) -> bool {
    let Some((algo, hex)) = s.split_once(':') else {
        return false;
    };
    !algo.is_empty()
        && algo
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !hex.is_empty()
        && hex.chars().all(|c| c.is_ascii_hexdigit() || c == '…')
}

impl FederationManifest {
    /// Parse federation manifest text, collecting issues (duplicate namespaces, repeated
    /// `precedence` names, numeric `ref`/`digest`, malformed entries).
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let (raw, _) = parse_map(text)?;
        let mut m = FederationManifest {
            ai_xf: raw.get("ai-xf").and_then(scalar_str),
            federation: raw.get("federation").and_then(scalar_str),
            vocabularies: Vocabularies::from_value(raw.get("vocabularies")),
            ..Default::default()
        };
        let mut seen: Vec<String> = Vec::new();
        for (i, entry) in list_items(raw.get("bundles")).into_iter().enumerate() {
            let Value::Object(e) = entry else {
                m.issues.push(ManifestIssue::error(format!(
                    "bundles[{i}] is not a mapping"
                )));
                continue;
            };
            let Some(ns) = e.get("namespace").and_then(scalar_str) else {
                m.issues.push(ManifestIssue::error(format!(
                    "bundles[{i}] is missing `namespace`"
                )));
                continue;
            };
            let where_ = format!("bundles[{i}] ({ns})");
            if seen.contains(&ns) {
                m.issues.push(ManifestIssue::error(format!("{where_}: duplicate namespace `{ns}`; two entries MUST NOT share a namespace (§9.5)")));
                continue;
            }
            seen.push(ns.clone());
            for key in ["ref", "digest"] {
                if let Some(Value::Number(n)) = e.get(key) {
                    m.issues.push(ManifestIssue::warning(format!(
                        "{where_}: `{key}: {n}` is a number; quote it as a string (§9.5)"
                    )));
                }
            }
            let source = BundleSource::parse(e.get("source"));
            let fb = FederatedBundle {
                index: i,
                namespace: ns,
                source,
                repo: e.get("repo").and_then(scalar_str),
                ref_: e.get("ref").and_then(scalar_str),
                subdir: e.get("subdir").and_then(scalar_str),
                path: e.get("path").and_then(scalar_str),
                digest: e.get("digest").and_then(scalar_str),
                raw: e.clone(),
            };
            match &fb.source {
                BundleSource::Path if fb.path.is_none() => m.issues.push(ManifestIssue::error(
                    format!("{where_}: source: path is missing `path`"),
                )),
                BundleSource::Oci => {
                    if fb.ref_.is_none() {
                        m.issues.push(ManifestIssue::error(format!(
                            "{where_}: source: oci is missing `ref`"
                        )));
                    }
                    match &fb.digest {
                        None => m.issues.push(ManifestIssue::warning(format!(
                            "{where_}: source: oci has no `digest`, so no provenance (§9.5)"
                        ))),
                        Some(d) if !is_hash_form(d) => m.issues.push(ManifestIssue::warning(
                            format!("{where_}: `digest: {d}` is not `<algo>:<hex>` form"),
                        )),
                        _ => {}
                    }
                }
                BundleSource::Git if fb.ref_.is_none() => m.issues.push(ManifestIssue::warning(
                    format!("{where_}: source: git has no `ref`, so no provenance (§9.5)"),
                )),
                BundleSource::Other(s) => m.issues.push(ManifestIssue::error(format!(
                    "{where_}: unknown `source: {s}` (expected path, git or oci)"
                ))),
                _ => {}
            }
            m.bundles.push(fb);
        }
        match raw.get("precedence") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) => {
                for v in items {
                    let Some(ns) = scalar_str(v) else { continue };
                    if m.precedence.contains(&ns) {
                        m.issues.push(ManifestIssue::error(format!(
                            "`precedence` names `{ns}` twice; the first occurrence is kept (§9.5)"
                        )));
                        continue;
                    }
                    if !seen.contains(&ns) {
                        m.issues.push(ManifestIssue::warning(format!(
                            "`precedence` names `{ns}`, which no bundles[] entry declares (ignored)"
                        )));
                    }
                    m.precedence.push(ns);
                }
            }
            Some(_) => m.issues.push(ManifestIssue::error(
                "`precedence` must be a list of namespaces".into(),
            )),
        }
        m.raw = raw;
        Ok(m)
    }

    /// Entry by namespace.
    pub fn bundle(&self, namespace: &str) -> Option<&FederatedBundle> {
        self.bundles.iter().find(|b| b.namespace == namespace)
    }
}

/// Rel names declared by a vocabulary document `{"values": [{"name", "inverse"?}]}` (§9.3),
/// including declared inverses. `None` when the text is not JSON of that shape.
pub fn parse_vocabulary(json: &str) -> Option<BTreeSet<String>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let values = v.get("values")?.as_array()?;
    let mut out = BTreeSet::new();
    for item in values {
        for key in ["name", "inverse"] {
            if let Some(s) = item.get(key).and_then(scalar_str) {
                out.insert(s);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_manifest() {
        let m = BundleManifest::parse("ai-xf: \"0.4\"\nname: x\nnamespace: x-y\nconformance: 3\nvocabularies:\n  types: a\n  rels: b\ncounts:\n  concepts: 7\n").unwrap();
        assert_eq!(m.ai_xf.as_deref(), Some("0.4"));
        assert_eq!(m.valid_namespace(), Some("x-y"));
        assert_eq!(m.conformance, Some(3));
        assert!(m.vocabularies.unwrap().is_complete());
        let legacy = BundleManifest::parse("ai-x: \"0.3\"\nname: x\n").unwrap();
        assert_eq!(legacy.legacy_version_key.as_deref(), Some("ai-x"));
        assert!(BundleManifest::parse("- a\n").is_err());
        assert!(!is_valid_namespace("Data_Eng"));
    }

    #[test]
    fn federation_manifest_issues() {
        let m = FederationManifest::parse(
            "ai-xf: \"0.5\"\nbundles:\n  - namespace: a\n    source: git\n    ref: 1408535\n  - namespace: a\n    source: path\n    path: ./a\n  - source: path\n  - namespace: o\n    source: oci\n    ref: r\nprecedence: [o, o, zz]\n",
        )
        .unwrap();
        assert_eq!(
            m.bundles
                .iter()
                .map(|b| b.namespace.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "o"]
        );
        assert_eq!(m.bundles[0].ref_.as_deref(), Some("1408535"));
        assert_eq!(m.precedence, vec!["o", "zz"]);
        let msgs: Vec<&str> = m.issues.iter().map(|i| i.message.as_str()).collect();
        assert!(msgs.iter().any(|s| s.contains("is a number")));
        assert!(msgs.iter().any(|s| s.contains("duplicate namespace")));
        assert!(msgs.iter().any(|s| s.contains("missing `namespace`")));
        assert!(msgs.iter().any(|s| s.contains("twice")));
        assert!(msgs.iter().any(|s| s.contains("no `digest`")));
    }

    #[test]
    fn vocabulary() {
        let v =
            parse_vocabulary(r#"{"values":[{"name":"owns","inverse":"owned-by"},{"name":"x"}]}"#)
                .unwrap();
        assert_eq!(
            v.into_iter().collect::<Vec<_>>(),
            vec!["owned-by", "owns", "x"]
        );
    }
}
