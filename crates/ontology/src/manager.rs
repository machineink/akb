// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The ontology registry of a bundle: `.okf/ontology.yaml` and `.okf/ontologies/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use akb_okf::bundle::{Bundle, Concept};
use akb_okf::time::Instant;
use oxrdf::NamedNode;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::parse::{
    OntologyFormat, OntologyInfo, OntologyTerm, TermKind, local_name, parse_ontology,
};
use crate::{OntologyError, Result};
use crate::{builtin, synonyms};

/// Bundle-relative path of the registry.
pub const CONFIG_PATH: &str = ".okf/ontology.yaml";
/// Bundle-relative directory of imported ontology copies.
pub const ONTOLOGIES_DIR: &str = ".okf/ontologies";
/// Frontmatter extension key that overrides a concept's class (CURIE or IRI).
pub const CLASS_OVERRIDE_KEY: &str = "x-okf-class";

const CONFIG_HEADER: &str = "# Ontology registry of this OKF bundle (managed by akb-ontology).\n";

/// One registered ontology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OntologyEntry {
    /// Prefix used in CURIEs.
    pub prefix: String,
    /// Namespace IRI.
    pub iri: String,
    /// Bundle-relative path of the stored copy.
    pub file: String,
    /// Ontology title.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "opt_scalar"
    )]
    pub title: Option<String>,
    /// Ontology version (`owl:versionInfo`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "opt_scalar"
    )]
    pub version: Option<String>,
    /// RFC 3339 instant of the import.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "opt_scalar"
    )]
    pub imported_at: Option<String>,
}

/// Accept any YAML scalar (hand-edited `version: 3`) as a string.
fn opt_scalar<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    Ok(Option::<Value>::deserialize(d)?
        .as_ref()
        .and_then(akb_okf::model::scalar_str))
}

/// `.okf/ontology.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OntologyConfig {
    /// Registered ontologies.
    #[serde(default)]
    pub ontologies: Vec<OntologyEntry>,
    /// OKF `type` → class CURIE or IRI.
    #[serde(default)]
    pub type_map: BTreeMap<String, String>,
    /// Tag → concept or class CURIE or IRI (used by the SKOS export).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tag_map: BTreeMap<String, String>,
}

/// Summary of a registered ontology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OntologySummary {
    /// Prefix.
    pub prefix: String,
    /// Namespace IRI.
    pub iri: String,
    /// Stored copy.
    pub file: String,
    /// Title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Import instant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported_at: Option<String>,
    /// Number of classes.
    pub classes: usize,
    /// Number of properties.
    pub properties: usize,
    /// Why the stored copy could not be loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Metadata and counts of one ontology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OntologyDetails {
    /// Registry entry and counts.
    #[serde(flatten)]
    pub summary: OntologySummary,
    /// The `owl:Ontology` IRI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ontology_iri: Option<String>,
    /// `owl:versionIRI`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_iri: Option<String>,
    /// Description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Most frequent namespace among defined terms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detected_namespace: Option<String>,
    /// Deprecated terms.
    pub deprecated: usize,
    /// Terms outside the registered namespace.
    pub foreign_terms: usize,
    /// Number of triples.
    pub triples: usize,
    /// OKF types mapped to classes of this ontology.
    pub mapped_types: Vec<String>,
}

/// A term in search results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TermSummary {
    /// Prefix of the ontology that defines it.
    pub prefix: String,
    /// IRI.
    pub iri: String,
    /// CURIE (or the IRI when it cannot be compacted).
    pub curie: String,
    /// Class or property.
    pub kind: TermKind,
    /// Preferred label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Preferred comment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Deprecated.
    pub deprecated: bool,
    /// Parents as CURIEs.
    pub parents: Vec<String>,
}

/// Result of [`OntologyManager::map`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mapping {
    /// OKF type.
    #[serde(rename = "type")]
    pub type_name: String,
    /// The class as stored (CURIE or IRI).
    pub class: String,
    /// The expanded class IRI.
    pub class_iri: String,
    /// Label of the class, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The class is defined by a registered ontology.
    pub known: bool,
    /// The class is deprecated.
    pub deprecated: bool,
}

/// Result of [`OntologyManager::remove`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoveOutcome {
    /// Removed prefix.
    pub prefix: String,
    /// The stored copy was deleted.
    pub file_removed: bool,
    /// Types whose mapping used this ontology's namespace and now dangles.
    pub dangling_types: Vec<String>,
}

/// A ranked class for a type.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    /// Class IRI.
    pub iri: String,
    /// CURIE.
    pub curie: String,
    /// Defining ontology prefix.
    pub prefix: String,
    /// Preferred label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Similarity score (higher is better).
    pub score: f64,
}

/// Suggestions for one OKF type.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TypeSuggestions {
    /// OKF type.
    #[serde(rename = "type")]
    pub type_name: String,
    /// Number of concepts of this type in the bundle.
    pub count: usize,
    /// Current mapping, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mapped_class: Option<String>,
    /// Candidates, best first.
    pub candidates: Vec<Candidate>,
}

/// The ontology registry of one bundle.
#[derive(Debug, Clone)]
pub struct OntologyManager {
    root: PathBuf,
    config: OntologyConfig,
    loaded: BTreeMap<String, std::result::Result<OntologyInfo, String>>,
}

fn io_err(path: &Path, source: std::io::Error) -> OntologyError {
    OntologyError::Io {
        path: path.display().to_string(),
        source,
    }
}

fn valid_prefix(p: &str) -> bool {
    let mut chars = p.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn check_iri(iri: &str) -> Result<()> {
    NamedNode::new(iri)
        .map(|_| ())
        .map_err(|e| OntologyError::InvalidIri {
            iri: iri.to_string(),
            message: e.to_string(),
        })
}

/// `true` when a registry `file` value names a stored copy under `.okf/ontologies/`.
fn is_store_path(file: &str) -> bool {
    akb_okf::paths::normalize(file).is_some_and(|n| {
        n.starts_with(&format!("{ONTOLOGIES_DIR}/"))
            && !file.contains('\\')
            && !file.starts_with('/')
    })
}

fn load_entry(root: &Path, e: &OntologyEntry) -> std::result::Result<OntologyInfo, String> {
    if !is_store_path(&e.file) {
        return Err(format!(
            "{}: registry files must live under {ONTOLOGIES_DIR}/",
            e.file
        ));
    }
    let path = akb_okf::fs::safe_path(root, &e.file).map_err(|err| format!("{}: {err}", e.file))?;
    let text = fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    parse_ontology(&text, OntologyFormat::detect(&path, &text)).map_err(|err| err.to_string())
}

impl OntologyManager {
    /// Open the registry of the bundle at `bundle_root` (an absent registry is empty).
    pub fn open(bundle_root: impl AsRef<Path>) -> Result<Self> {
        let root = bundle_root.as_ref().to_path_buf();
        let path = root.join(CONFIG_PATH);
        let config = if path.is_file() {
            let text = fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
            if text.trim().is_empty()
                || text
                    .lines()
                    .all(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
            {
                OntologyConfig::default()
            } else {
                let (map, _) = akb_okf::yaml::parse_mapping(&text)
                    .map_err(|e| OntologyError::Config(format!("{CONFIG_PATH}: {e}")))?;
                serde_json::from_value(Value::Object(map))
                    .map_err(|e| OntologyError::Config(format!("{CONFIG_PATH}: {e}")))?
            }
        } else {
            OntologyConfig::default()
        };
        let loaded = config
            .ontologies
            .iter()
            .map(|e| (e.prefix.clone(), load_entry(&root, e)))
            .collect();
        Ok(Self {
            root,
            config,
            loaded,
        })
    }

    /// The bundle root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The registry contents.
    pub fn config(&self) -> &OntologyConfig {
        &self.config
    }

    /// Write `.okf/ontology.yaml`.
    pub fn save(&self) -> Result<()> {
        let path = self.root.join(CONFIG_PATH);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
        }
        let value =
            serde_json::to_value(&self.config).map_err(|e| OntologyError::Config(e.to_string()))?;
        let body = match &value {
            Value::Object(m) => akb_okf::edit::emit_mapping(m),
            _ => String::new(),
        };
        akb_okf::fs::write_file(&self.root, CONFIG_PATH, &format!("{CONFIG_HEADER}{body}"))
            .map(|_| ())
            .map_err(|e| io_err(&path, e))
    }

    /// The parsed ontology registered under `prefix`.
    pub fn ontology(&self, prefix: &str) -> Result<&OntologyInfo> {
        match self.loaded.get(prefix) {
            None => Err(OntologyError::UnknownOntology(prefix.to_string())),
            Some(Err(message)) => Err(OntologyError::Unloadable {
                prefix: prefix.to_string(),
                message: message.clone(),
            }),
            Some(Ok(info)) => Ok(info),
        }
    }

    /// Loaded ontologies with their registry entries (unloadable ones are skipped).
    pub fn loaded(&self) -> impl Iterator<Item = (&OntologyEntry, &OntologyInfo)> {
        self.config
            .ontologies
            .iter()
            .filter_map(|e| match self.loaded.get(&e.prefix) {
                Some(Ok(info)) => Some((e, info)),
                _ => None,
            })
    }

    fn summary(&self, e: &OntologyEntry) -> OntologySummary {
        let (classes, properties, error) = match self.loaded.get(&e.prefix) {
            Some(Ok(info)) => (info.classes().count(), info.properties().count(), None),
            Some(Err(m)) => (0, 0, Some(m.clone())),
            None => (0, 0, Some("not loaded".to_string())),
        };
        OntologySummary {
            prefix: e.prefix.clone(),
            iri: e.iri.clone(),
            file: e.file.clone(),
            title: e.title.clone(),
            version: e.version.clone(),
            imported_at: e.imported_at.clone(),
            classes,
            properties,
            error,
        }
    }

    /// Registered ontologies.
    pub fn list(&self) -> Vec<OntologySummary> {
        self.config
            .ontologies
            .iter()
            .map(|e| self.summary(e))
            .collect()
    }

    /// Import `source` (a file path, absolute or relative to the current directory
    /// or the bundle root, or a built-in name) under `prefix` with namespace `iri`.
    ///
    /// Defaults: the built-in's prefix and namespace; for files the file stem and
    /// the most frequent namespace among defined terms. The document is copied to
    /// `.okf/ontologies/<prefix>.<ext>` and the registry is written. Importing an
    /// already registered prefix replaces it.
    pub fn import(
        &mut self,
        source: &str,
        prefix: Option<&str>,
        iri: Option<&str>,
    ) -> Result<OntologySummary> {
        self.import_at(source, prefix, iri, Instant::now())
    }

    /// [`import`](Self::import) recording `now` as `imported_at` (reproducible builds).
    pub fn import_at(
        &mut self,
        source: &str,
        prefix: Option<&str>,
        iri: Option<&str>,
        now: Instant,
    ) -> Result<OntologySummary> {
        let candidates = [PathBuf::from(source), self.root.join(source)];
        let file = candidates.iter().find(|p| p.is_file());
        let (text, format, default_prefix, default_iri) = match file {
            Some(path) => {
                let text = fs::read_to_string(path).map_err(|e| io_err(path, e))?;
                let format = OntologyFormat::detect(path, &text);
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                let sanitized: String = stem
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                            c.to_ascii_lowercase()
                        } else {
                            '-'
                        }
                    })
                    .collect();
                (text, format, sanitized, None)
            }
            None => match builtin::builtin_turtle(source)? {
                Some(text) => {
                    let b = builtin::builtin(source)
                        .ok_or_else(|| OntologyError::SourceNotFound(source.to_string()))?;
                    (
                        text,
                        OntologyFormat::Turtle,
                        b.name.to_string(),
                        Some(b.namespace.to_string()),
                    )
                }
                None => return Err(OntologyError::SourceNotFound(source.to_string())),
            },
        };
        let info = parse_ontology(&text, format)?;
        let prefix = prefix
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .unwrap_or(default_prefix);
        if !valid_prefix(&prefix) {
            return Err(OntologyError::InvalidPrefix(prefix));
        }
        let iri = match iri.map(str::trim).filter(|i| !i.is_empty()) {
            Some(i) => i.to_string(),
            None => default_iri
                .or_else(|| info.detected_namespace())
                .ok_or_else(|| OntologyError::NoNamespace(source.to_string()))?,
        };
        check_iri(&iri)?;

        let rel = format!("{ONTOLOGIES_DIR}/{prefix}.{}", format.extension());
        if let Some(old) = self.config.ontologies.iter().find(|e| e.prefix == prefix)
            && old.file != rel
            && is_store_path(&old.file)
        {
            // Best effort: a stale copy under another extension.
            let _ = akb_okf::fs::remove_file(&self.root, &old.file);
        }
        let dest = self.root.join(&rel);
        akb_okf::fs::write_file(&self.root, &rel, &text).map_err(|e| io_err(&dest, e))?;

        let entry = OntologyEntry {
            prefix: prefix.clone(),
            iri,
            file: rel,
            title: info.title.clone(),
            version: info.version.clone(),
            imported_at: Some(now.to_rfc3339()),
        };
        match self
            .config
            .ontologies
            .iter_mut()
            .find(|e| e.prefix == prefix)
        {
            Some(e) => *e = entry.clone(),
            None => self.config.ontologies.push(entry.clone()),
        }
        self.loaded.insert(prefix, Ok(info));
        self.save()?;
        Ok(self.summary(&entry))
    }

    /// Unregister `prefix` and delete its stored copy (when under `.okf/ontologies/`).
    pub fn remove(&mut self, prefix: &str) -> Result<RemoveOutcome> {
        let pos = self
            .config
            .ontologies
            .iter()
            .position(|e| e.prefix == prefix)
            .ok_or_else(|| OntologyError::UnknownOntology(prefix.to_string()))?;
        let entry = self.config.ontologies.remove(pos);
        self.loaded.remove(prefix);
        let mut file_removed = false;
        if is_store_path(&entry.file) {
            let path = self.root.join(&entry.file);
            if let Ok(safe) = akb_okf::fs::safe_path(&self.root, &entry.file)
                && safe.is_file()
            {
                fs::remove_file(&safe).map_err(|e| io_err(&path, e))?;
                file_removed = true;
            }
        }
        let curie_prefix = format!("{prefix}:");
        let dangling_types = self
            .config
            .type_map
            .iter()
            .filter(|(_, c)| {
                c.starts_with(&curie_prefix) || c.trim_start_matches('<').starts_with(&entry.iri)
            })
            .map(|(t, _)| t.clone())
            .collect();
        self.save()?;
        Ok(RemoveOutcome {
            prefix: prefix.to_string(),
            file_removed,
            dangling_types,
        })
    }

    /// Metadata and counts of `prefix`.
    pub fn show(&self, prefix: &str) -> Result<OntologyDetails> {
        let entry = self
            .config
            .ontologies
            .iter()
            .find(|e| e.prefix == prefix)
            .ok_or_else(|| OntologyError::UnknownOntology(prefix.to_string()))?;
        let info = self.ontology(prefix)?;
        let mapped_types = self
            .config
            .type_map
            .iter()
            .filter(|(_, c)| self.expand(c).is_some_and(|i| info.terms.contains_key(&i)))
            .map(|(t, _)| t.clone())
            .collect();
        Ok(OntologyDetails {
            summary: self.summary(entry),
            ontology_iri: info.ontology_iri.clone(),
            version_iri: info.version_iri.clone(),
            description: info.description.clone(),
            detected_namespace: info.detected_namespace(),
            deprecated: info.terms.values().filter(|t| t.deprecated).count(),
            foreign_terms: info
                .terms
                .keys()
                .filter(|k| !k.starts_with(&entry.iri))
                .count(),
            triples: info.triples.len(),
            mapped_types,
        })
    }

    fn term_summary(&self, prefix: &str, t: &OntologyTerm) -> TermSummary {
        TermSummary {
            prefix: prefix.to_string(),
            iri: t.iri.clone(),
            curie: self.compact(&t.iri),
            kind: t.kind.unwrap_or(TermKind::Class),
            label: t.label().map(str::to_string),
            comment: t.comment().map(str::to_string),
            deprecated: t.deprecated,
            parents: t.parents.iter().map(|p| self.compact(p)).collect(),
        }
    }

    /// Terms of one ontology (or all), filtered by a case-insensitive `search` over
    /// local names, labels and comments. `limit == 0` means no limit.
    pub fn terms(
        &self,
        prefix: Option<&str>,
        search: Option<&str>,
        classes_only: bool,
        limit: usize,
    ) -> Result<Vec<TermSummary>> {
        let needle = search
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty());
        let mut out = Vec::new();
        let sources: Vec<(&str, &OntologyInfo)> = match prefix {
            Some(p) => vec![(p, self.ontology(p)?)],
            None => self.loaded().map(|(e, i)| (e.prefix.as_str(), i)).collect(),
        };
        for (p, info) in sources {
            for t in info.terms.values() {
                if classes_only && !t.is_class() {
                    continue;
                }
                if let Some(n) = &needle {
                    let hit = t.local_name().to_lowercase().contains(n)
                        || t.labels.iter().any(|l| l.to_lowercase().contains(n))
                        || t.comments.iter().any(|c| c.to_lowercase().contains(n));
                    if !hit {
                        continue;
                    }
                }
                out.push(self.term_summary(p, t));
                if limit > 0 && out.len() >= limit {
                    return Ok(out);
                }
            }
        }
        Ok(out)
    }

    /// Expand a CURIE with the registered prefixes. `<iri>`, absolute IRIs and
    /// `urn:` IRIs are returned as they are; `None` for an unregistered prefix.
    pub fn expand(&self, curie: &str) -> Option<String> {
        let s = curie.trim();
        if let Some(inner) = s.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
            return Some(inner.to_string());
        }
        if s.contains("://") || s.starts_with("urn:") {
            return Some(s.to_string());
        }
        let (prefix, local) = s.split_once(':')?;
        self.config
            .ontologies
            .iter()
            .find(|e| e.prefix == prefix)
            .map(|e| format!("{}{local}", e.iri))
    }

    /// Compact an IRI to a CURIE with the longest matching registered namespace.
    pub fn compact(&self, iri: &str) -> String {
        self.config
            .ontologies
            .iter()
            .filter(|e| {
                iri.len() > e.iri.len()
                    && iri.starts_with(&e.iri)
                    && !iri[e.iri.len()..].contains(['/', '#'])
            })
            .max_by_key(|e| e.iri.len())
            .map(|e| format!("{}:{}", e.prefix, &iri[e.iri.len()..]))
            .unwrap_or_else(|| iri.to_string())
    }

    /// The term with this IRI in any loaded ontology, with the defining prefix.
    pub fn lookup(&self, iri: &str) -> Option<(&str, &OntologyTerm)> {
        self.loaded()
            .find_map(|(e, info)| info.terms.get(iri).map(|t| (e.prefix.as_str(), t)))
    }

    /// Map OKF `type_name` to `class` (CURIE or IRI). Without `force`, the class must
    /// be a class of a registered ontology.
    pub fn map(&mut self, type_name: &str, class: &str, force: bool) -> Result<Mapping> {
        let type_name = type_name.trim();
        if type_name.is_empty() {
            return Err(OntologyError::EmptyType);
        }
        let class = class.trim();
        let class_iri = self
            .expand(class)
            .ok_or_else(|| OntologyError::UnknownPrefix(class.to_string()))?;
        check_iri(&class_iri)?;
        let term = self.lookup(&class_iri).map(|(_, t)| t.clone());
        match &term {
            Some(t) if !t.is_class() && !force => {
                return Err(OntologyError::NotAClass(class.to_string()));
            }
            None if !force => return Err(OntologyError::UnknownClass(class.to_string())),
            _ => {}
        }
        self.config
            .type_map
            .insert(type_name.to_string(), class.to_string());
        self.save()?;
        Ok(Mapping {
            type_name: type_name.to_string(),
            class: class.to_string(),
            class_iri,
            label: term.as_ref().and_then(|t| t.label().map(str::to_string)),
            known: term.as_ref().is_some_and(OntologyTerm::is_class),
            deprecated: term.as_ref().is_some_and(|t| t.deprecated),
        })
    }

    /// Remove the mapping of `type_name`; returns the previous class.
    pub fn unmap(&mut self, type_name: &str) -> Result<Option<String>> {
        let key = self.type_key(type_name.trim()).map(str::to_string);
        let previous = key.and_then(|k| self.config.type_map.remove(&k));
        if previous.is_some() {
            self.save()?;
        }
        Ok(previous)
    }

    fn type_key(&self, type_name: &str) -> Option<&str> {
        if let Some((k, _)) = self.config.type_map.get_key_value(type_name) {
            return Some(k);
        }
        self.config
            .type_map
            .keys()
            .find(|k| k.eq_ignore_ascii_case(type_name))
            .map(String::as_str)
    }

    /// The class (as written) mapped to `type_name` (exact, then case-insensitive match).
    pub fn mapped_class(&self, type_name: &str) -> Option<&str> {
        self.type_key(type_name)
            .and_then(|k| self.config.type_map.get(k))
            .map(String::as_str)
    }

    /// The expanded class IRI mapped to `type_name`.
    pub fn class_iri_for_type(&self, type_name: &str) -> Option<String> {
        self.mapped_class(type_name).and_then(|c| self.expand(c))
    }

    /// The class IRI of a concept: its `x-okf-class` override, else its type's mapping.
    pub fn class_iri_for_concept(&self, concept: &Concept) -> Option<String> {
        match concept.frontmatter.str(CLASS_OVERRIDE_KEY) {
            Some(c) => self.expand(&c),
            None => self.class_iri_for_type(&concept.type_name()),
        }
    }

    /// Rank classes of the registered ontologies for OKF types by token similarity:
    /// the type name against class local names and labels (Jaccard plus a substring
    /// bonus), the type name against class comments, and the frequent words of the
    /// titles and descriptions of the type's concepts against the class text. The
    /// curated classes of [`synonyms`](crate::synonyms) for the type rank first, in
    /// their order (scores 5.0, 4.9, …). A
    /// class that several ontologies declare is listed once.
    ///
    /// `type_name: None` suggests for every unmapped type of the bundle.
    pub fn suggest(
        &self,
        bundle: &Bundle,
        type_name: Option<&str>,
        limit: usize,
    ) -> Vec<TypeSuggestions> {
        let types: Vec<String> = match type_name {
            Some(t) => vec![t.trim().to_string()],
            None => {
                let all: BTreeSet<String> =
                    bundle.concepts.iter().map(Concept::type_name).collect();
                all.into_iter()
                    .filter(|t| self.mapped_class(t).is_none())
                    .collect()
            }
        };
        let classes: Vec<(&str, &OntologyTerm, ClassTokens)> = self
            .loaded()
            .flat_map(|(e, info)| info.classes().map(move |t| (e.prefix.as_str(), t)))
            .map(|(p, t)| (p, t, ClassTokens::of(t)))
            .collect();
        types
            .into_iter()
            .map(|t| {
                let concepts: Vec<&Concept> = bundle.concepts_of_type(&t).collect();
                let type_tokens: BTreeSet<String> = tokens(&t).into_iter().collect();
                let context = context_tokens(&concepts, &type_tokens);
                let norm_type = normalize(&t);
                let curated = synonyms::synonym_classes(&t);
                let mut candidates: Vec<Candidate> = classes
                    .iter()
                    .filter_map(|(p, term, ct)| {
                        let mut score = jaccard(&type_tokens, &ct.name);
                        if !type_tokens.is_empty() {
                            score += 0.5 * type_tokens.intersection(&ct.comment).count() as f64
                                / type_tokens.len() as f64;
                        }
                        let mut all = ct.name.clone();
                        all.extend(ct.comment.iter().cloned());
                        score += 0.3 * jaccard(&context, &all);
                        if ct.names_normalized.contains(&norm_type) {
                            score += 1.0;
                        } else if norm_type.len() >= 3
                            && ct.names_normalized.iter().any(|n| {
                                n.len() >= 3
                                    && (n.contains(&norm_type) || norm_type.contains(n.as_str()))
                            })
                        {
                            score += 0.3;
                        }
                        // Curated classes rank above any similarity score (at most about 2.8).
                        if let Some(i) = curated.iter().position(|c| *c == term.iri) {
                            score = 5.0 - 0.1 * i as f64;
                        }
                        if term.deprecated {
                            score *= 0.5;
                        }
                        (score > 0.05).then(|| Candidate {
                            iri: term.iri.clone(),
                            curie: self.compact(&term.iri),
                            prefix: p.to_string(),
                            label: term.label().map(str::to_string),
                            score: (score * 1000.0).round() / 1000.0,
                        })
                    })
                    .collect();
                candidates
                    .sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.iri.cmp(&b.iri)));
                let mut seen = BTreeSet::new();
                candidates.retain(|c| seen.insert(c.iri.clone()));
                if limit > 0 {
                    candidates.truncate(limit);
                }
                TypeSuggestions {
                    count: concepts.len(),
                    mapped_class: self.mapped_class(&t).map(str::to_string),
                    type_name: t,
                    candidates,
                }
            })
            .collect()
    }
}

struct ClassTokens {
    name: BTreeSet<String>,
    comment: BTreeSet<String>,
    names_normalized: Vec<String>,
}

impl ClassTokens {
    fn of(t: &OntologyTerm) -> Self {
        let mut name: BTreeSet<String> = tokens(local_name(&t.iri)).into_iter().collect();
        for l in &t.labels {
            name.extend(tokens(l));
        }
        let comment = t.comments.iter().flat_map(|c| tokens(c)).collect();
        let mut names_normalized = vec![normalize(local_name(&t.iri))];
        names_normalized.extend(t.labels.iter().map(|l| normalize(l)));
        Self {
            name,
            comment,
            names_normalized,
        }
    }
}

const STOPWORDS: [&str; 40] = [
    "a", "an", "the", "of", "and", "or", "to", "in", "on", "for", "by", "with", "is", "are", "be",
    "as", "at", "it", "its", "that", "this", "from", "which", "such", "e", "g", "etc", "use",
    "used", "can", "may", "some", "any", "other", "one", "more", "into", "than", "not", "has",
];

/// Lowercase alphanumeric only (for whole-name comparisons).
fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn stem(w: &str) -> String {
    if let Some(base) = w.strip_suffix("ies").filter(|b| b.len() >= 3) {
        return format!("{base}y");
    }
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") {
        return w[..w.len() - 1].to_string();
    }
    w.to_string()
}

/// Words split at non-alphanumerics and camelCase boundaries, lowercased, stemmed, without stopwords.
fn tokens(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
        .into_iter()
        .filter(|w| w.len() > 1 && !STOPWORDS.contains(&w.as_str()))
        .map(|w| stem(&w))
        .collect()
}

/// The 20 most frequent words of the concepts' titles and descriptions, minus the type's own words.
fn context_tokens(concepts: &[&Concept], exclude: &BTreeSet<String>) -> BTreeSet<String> {
    let mut freq: BTreeMap<String, usize> = BTreeMap::new();
    for c in concepts {
        let text = format!(
            "{} {}",
            c.frontmatter.title().unwrap_or_default(),
            c.frontmatter.description().unwrap_or_default()
        );
        for t in tokens(&text) {
            if !exclude.contains(&t) {
                *freq.entry(t).or_default() += 1;
            }
        }
    }
    let mut v: Vec<(String, usize)> = freq.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.into_iter().take(20).map(|(t, _)| t).collect()
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    inter / union
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizer() {
        assert_eq!(
            tokens("SoftwareSourceCode"),
            vec!["software", "source", "code"]
        );
        assert_eq!(
            tokens("Attested Computation"),
            vec!["attested", "computation"]
        );
        assert_eq!(tokens("policies and metrics"), vec!["policy", "metric"]);
        assert!(
            valid_prefix("dcat")
                && valid_prefix("my-onto_2")
                && !valid_prefix("2x")
                && !valid_prefix("")
        );
    }
}
