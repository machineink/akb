// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Bundles: discovery of concepts, reserved files and assets (OKF v0.3 §3).
//!
//! [`Bundle::from_files`] builds a bundle from in-memory files and works on
//! every target, including `wasm32-unknown-unknown`. With the `fs` feature,
//! [`Bundle::load`](crate::fs) walks a directory.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::model::Frontmatter;
use crate::paths::{self, Resolved};
use crate::yaml::{self, YamlError};

/// Reserved filenames (OKF §3.1).
pub const RESERVED: [&str; 2] = ["index.md", "log.md"];

/// Known OKF spec versions.
pub const KNOWN_VERSIONS: [&str; 3] = ["0.1", "0.2", "0.3"];

/// The latest OKF version this crate implements.
pub const LATEST_VERSION: &str = "0.3";

/// One input file.
#[derive(Debug, Clone)]
pub struct InputFile {
    /// Bundle-relative path with `/` separators.
    pub path: String,
    /// Contents. Required for `.md` files; may be `None` for assets.
    pub contents: Option<Vec<u8>>,
}

impl InputFile {
    /// A file with text contents.
    pub fn text(path: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            contents: Some(text.into().into_bytes()),
        }
    }
    /// An asset whose contents are not needed.
    pub fn asset(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            contents: None,
        }
    }
}

/// Result of splitting a document at its frontmatter delimiters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Split {
    /// The file does not start with a `---` line.
    NoFrontmatter,
    /// An opening `---` without a closing one.
    Unclosed,
    /// Frontmatter and body.
    Parts {
        /// YAML text including the line break before the closing `---` (AI-XF D.1).
        front: String,
        /// Body after the closing line (one leading blank line removed).
        body: String,
        /// 1-indexed line where the body starts.
        body_line: usize,
    },
}

/// Split a document (OKF v0.3 §4: first line exactly `---`, closed by the next `---` line).
pub fn split_frontmatter(text: &str) -> Split {
    let content = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = if let Some(r) = content.strip_prefix("---\n") {
        r
    } else if let Some(r) = content.strip_prefix("---\r\n") {
        r
    } else if content == "---" {
        return Split::Unclosed;
    } else {
        return Split::NoFrontmatter;
    };
    let mut offset = 0usize;
    for (line_no, line) in (2usize..).zip(rest.split_inclusive('\n')) {
        if line.trim_end_matches(['\n', '\r']) == "---" {
            let front = rest[..offset].replace("\r\n", "\n");
            let mut body = &rest[offset + line.len()..];
            let mut body_line = line_no + 1;
            if let Some(b) = body
                .strip_prefix("\r\n")
                .or_else(|| body.strip_prefix('\n'))
            {
                body = b;
                body_line += 1;
            }
            return Split::Parts {
                front,
                body: body.to_string(),
                body_line,
            };
        }
        offset += line.len();
    }
    Split::Unclosed
}

/// A concept document (OKF §3.2 rule 1).
#[derive(Debug, Clone, PartialEq)]
pub struct Concept {
    /// Concept ID: the path without `.md`.
    pub id: String,
    /// Bundle-relative path including `.md`.
    pub path: String,
    /// Absolute filesystem path when loaded from disk.
    pub abs_path: Option<String>,
    /// Parsed frontmatter.
    pub frontmatter: Frontmatter,
    /// Raw YAML text, for byte-faithful round trips.
    pub raw_front: String,
    /// Markdown body.
    pub body: String,
    /// 1-indexed file line where the body starts.
    pub body_line: usize,
}

impl Concept {
    /// Display title: `title`, else the file stem (OKF §4.1).
    pub fn display_title(&self) -> String {
        self.frontmatter
            .title()
            .unwrap_or_else(|| self.id.rsplit('/').next().unwrap_or(&self.id).to_string())
    }
    /// `type`.
    pub fn type_name(&self) -> String {
        self.frontmatter.type_name().unwrap_or_default()
    }
}

/// Which reserved file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReservedKind {
    /// `index.md` (§8).
    Index,
    /// `log.md` (§9).
    Log,
}

/// A reserved file; never a concept.
#[derive(Debug, Clone, PartialEq)]
pub struct ReservedFile {
    /// Kind.
    pub kind: ReservedKind,
    /// Bundle-relative path.
    pub path: String,
    /// Path without `.md`, e.g. `tables/index`.
    pub id: String,
    /// Absolute path when loaded from disk.
    pub abs_path: Option<String>,
    /// Frontmatter, when a block was present and parsed.
    pub frontmatter: Option<Frontmatter>,
    /// Raw YAML text when a block was present.
    pub raw_front: Option<String>,
    /// Parse failure of a present block.
    pub front_error: Option<YamlError>,
    /// Body (whole file when there is no frontmatter).
    pub body: String,
    /// 1-indexed file line where the body starts.
    pub body_line: usize,
    /// The whole file as read.
    pub source: String,
}

/// Why a `.md` file is not a concept.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "kebab-case")]
pub enum NotConceptReason {
    /// No frontmatter block (e.g. README.md).
    NoFrontmatter,
    /// Frontmatter without a non-empty `type`.
    NoType,
    /// Opening `---` but no closing line.
    Unclosed,
    /// Frontmatter that is not a YAML mapping, or a YAML syntax error.
    InvalidYaml {
        /// The error.
        error: YamlErrorInfo,
    },
    /// Not UTF-8.
    NotUtf8,
}

/// Serializable copy of a [`YamlError`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct YamlErrorInfo {
    /// Message.
    pub message: String,
    /// File line.
    pub line: usize,
}

/// A `.md` file that is not a concept (OKF §3.2 rule 2).
#[derive(Debug, Clone, PartialEq)]
pub struct NonConcept {
    /// Bundle-relative path.
    pub path: String,
    /// Why.
    pub reason: NotConceptReason,
    /// Frontmatter if it parsed.
    pub frontmatter: Option<Frontmatter>,
    /// Body when available.
    pub body: String,
}

/// Something skipped while walking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    /// Path.
    pub path: String,
    /// Reason, e.g. `symlink-outside-root`, `nested-bundle`, `unreadable`.
    pub reason: String,
}

/// Bundle metadata from the root `index.md` frontmatter (OKF v0.3 §8.1).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BundleMetadata {
    /// Declared `okf_version`, rendered as a string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub okf_version: Option<String>,
    /// `okf_version` was written unquoted as a number.
    #[serde(skip)]
    pub okf_version_unquoted: bool,
    /// Bundle title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Bundle description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// SPDX expression or path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Every key.
    #[serde(skip)]
    pub raw: Map<String, Value>,
}

/// What a bundle path refers to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TargetKind {
    /// A concept, by ID.
    Concept {
        /// Concept ID.
        id: String,
    },
    /// `index.md` or `log.md`.
    Reserved,
    /// A `.md` file that is not a concept.
    NonConcept,
    /// A non-`.md` file.
    Asset,
    /// A directory.
    Directory,
    /// Nothing at that path.
    Missing,
}

/// How a reference was resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResolvedVia {
    /// As written.
    Direct,
    /// By appending `.md` (okfcli concept-ID style links).
    AddedMd,
    /// From the bundle root (v0.2 compatibility, §6.2/§12.1).
    RootFallback,
}

/// Result of resolving a reference within a bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Resolution {
    /// Syntactic resolution.
    pub resolved: Resolved,
    /// What the path refers to.
    pub target: TargetKind,
    /// How.
    pub via: ResolvedVia,
}

impl Resolution {
    /// Concept ID when the reference points at a concept.
    pub fn concept_id(&self) -> Option<&str> {
        match &self.target {
            TargetKind::Concept { id } => Some(id),
            _ => None,
        }
    }
    /// `true` for an in-bundle path with nothing there.
    pub fn is_broken(&self) -> bool {
        matches!(self.resolved, Resolved::InBundle { .. }) && self.target == TargetKind::Missing
    }
}

/// Result of [`Bundle::attestability`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Attestability {
    /// All requirements met.
    pub attestable: bool,
    /// `inline` or `file:<path>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// What is missing.
    pub reasons: Vec<String>,
}

/// Spec generation used for severities and fallbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum SpecVersion {
    /// v0.1 / v0.2 (okfcli reference semantics).
    #[serde(rename = "0.2")]
    V02,
    /// v0.3.
    #[serde(rename = "0.3")]
    V03,
}

impl SpecVersion {
    /// Parse `"0.1"`, `"0.2"`, `"0.3"`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "0.1" | "0.2" => Some(SpecVersion::V02),
            "0.3" => Some(SpecVersion::V03),
            _ => None,
        }
    }
    /// Wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            SpecVersion::V02 => "0.2",
            SpecVersion::V03 => "0.3",
        }
    }
}

/// A loaded bundle.
#[derive(Debug, Clone, Default)]
pub struct Bundle {
    /// Root label (absolute path on disk, or a caller-supplied name).
    pub root: String,
    /// Concepts sorted by ID.
    pub concepts: Vec<Concept>,
    /// Reserved files sorted by path.
    pub reserved: Vec<ReservedFile>,
    /// `.md` files that are not concepts.
    pub non_concepts: Vec<NonConcept>,
    /// Non-`.md` files.
    pub assets: BTreeSet<String>,
    /// Directories (`""` is the root).
    pub dirs: BTreeSet<String>,
    /// Entries skipped while walking.
    pub skipped: Vec<Skipped>,
    /// Root `index.md` metadata.
    pub metadata: BundleMetadata,
    by_id: HashMap<String, usize>,
    md_paths: HashMap<String, PathClass>,
    lower_paths: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathClass {
    Concept,
    Reserved,
    NonConcept,
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_hidden(path: &str) -> bool {
    path.split('/').any(|seg| seg.starts_with('.'))
}

impl Bundle {
    /// Build a bundle from in-memory files. Hidden paths are ignored (§3.2 rule 4).
    #[allow(clippy::field_reassign_with_default)] // private index fields rule out a struct literal
    pub fn from_files(
        root: impl Into<String>,
        files: impl IntoIterator<Item = InputFile>,
    ) -> Bundle {
        let mut b = Bundle::default();
        b.root = root.into();
        b.dirs.insert(String::new());
        for f in files {
            let path = f
                .path
                .trim_start_matches("./")
                .trim_start_matches('/')
                .replace('\\', "/");
            if path.is_empty() || is_hidden(&path) {
                continue;
            }
            let mut d = paths::dir_of(&path);
            while !d.is_empty() {
                b.dirs.insert(d.to_string());
                d = paths::dir_of(d);
            }
            b.add_file(&path, f.contents.as_deref(), None);
        }
        b.finish();
        b
    }

    pub(crate) fn add_file(
        &mut self,
        path: &str,
        contents: Option<&[u8]>,
        abs_path: Option<String>,
    ) {
        b_add(self, path, contents, abs_path);
    }

    pub(crate) fn finish(&mut self) {
        self.concepts.sort_by(|a, b| a.id.cmp(&b.id));
        self.reserved.sort_by(|a, b| a.path.cmp(&b.path));
        self.non_concepts.sort_by(|a, b| a.path.cmp(&b.path));
        self.by_id = self
            .concepts
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect();
        self.md_paths.clear();
        for c in &self.concepts {
            self.md_paths.insert(c.path.clone(), PathClass::Concept);
        }
        for r in &self.reserved {
            self.md_paths.insert(r.path.clone(), PathClass::Reserved);
        }
        for n in &self.non_concepts {
            self.md_paths.insert(n.path.clone(), PathClass::NonConcept);
        }
        self.lower_paths = self
            .md_paths
            .keys()
            .chain(self.assets.iter())
            .map(|p| (p.to_lowercase(), p.clone()))
            .collect();
        if let Some(root_index) = self.reserved.iter().find(|r| r.path == "index.md")
            && let Some(fm) = &root_index.frontmatter
        {
            let raw = fm.raw.clone();
            let (okf_version, unquoted) = match raw.get("okf_version") {
                Some(Value::String(s)) => (Some(s.trim().to_string()), false),
                Some(Value::Number(n)) => (Some(n.to_string()), true),
                _ => (None, false),
            };
            self.metadata = BundleMetadata {
                okf_version,
                okf_version_unquoted: unquoted,
                title: fm.title(),
                description: fm.description(),
                license: fm.str("license"),
                raw,
            };
        }
    }

    /// Concept by ID.
    pub fn get(&self, id: &str) -> Option<&Concept> {
        let id = id.trim_start_matches('/');
        let id = id.strip_suffix(".md").unwrap_or(id);
        self.by_id.get(id).map(|&i| &self.concepts[i])
    }

    /// `true` when a concept with this ID exists.
    pub fn has_concept(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// Reserved file by path or ID (`sub/index`).
    pub fn reserved_file(&self, path_or_id: &str) -> Option<&ReservedFile> {
        self.reserved
            .iter()
            .find(|r| r.path == path_or_id || r.id == path_or_id)
    }

    /// Declared version, if any.
    pub fn declared_version(&self) -> Option<&str> {
        self.metadata.okf_version.as_deref()
    }

    /// The spec generation to apply: the declared version, else the latest.
    pub fn spec_version(&self) -> SpecVersion {
        self.declared_version()
            .and_then(SpecVersion::parse)
            .unwrap_or(SpecVersion::V03)
    }

    /// v0.2-or-earlier compatibility fallbacks apply: declared ≤ 0.2 or undeclared (§12.1).
    pub fn legacy_fallbacks(&self) -> bool {
        match self.declared_version() {
            None => true,
            Some(v) => matches!(v, "0.1" | "0.2"),
        }
    }

    /// Classify a normalised bundle-relative path.
    pub fn classify(&self, path: &str) -> TargetKind {
        match self.md_paths.get(path) {
            Some(PathClass::Concept) => TargetKind::Concept {
                id: paths::concept_id(path),
            },
            Some(PathClass::Reserved) => TargetKind::Reserved,
            Some(PathClass::NonConcept) => TargetKind::NonConcept,
            None if self.assets.contains(path) => TargetKind::Asset,
            None if self.dirs.contains(path.trim_end_matches('/')) => TargetKind::Directory,
            None => TargetKind::Missing,
        }
    }

    /// Existing path that differs from `path` only by case.
    pub fn case_variant(&self, path: &str) -> Option<&str> {
        self.lower_paths
            .get(&path.to_lowercase())
            .map(String::as_str)
            .filter(|p| *p != path)
    }

    /// Resolve a body link (`path_field = false`) or path field (`true`) written in `from_file`.
    ///
    /// Lenient extras: a body or frontmatter link without `.md` that names a concept by ID resolves
    /// (okfcli convention; never for path fields, AI-XF §6.1); for path fields in v0.2-or-earlier bundles a value without a leading `/`
    /// that does not resolve is retried from the root (§6.2).
    pub fn resolve_ref(&self, from_file: &str, target: &str, path_field: bool) -> Resolution {
        let resolved = paths::resolve(from_file, target);
        let Resolved::InBundle { path, rooted, .. } = &resolved else {
            return Resolution {
                resolved,
                target: TargetKind::Missing,
                via: ResolvedVia::Direct,
            };
        };
        let direct = self.classify(path);
        if direct != TargetKind::Missing {
            return Resolution {
                target: direct,
                resolved,
                via: ResolvedVia::Direct,
            };
        }
        if !path_field && !path.ends_with(".md") {
            let with_md = format!("{path}.md");
            if let k @ TargetKind::Concept { .. } = self.classify(&with_md) {
                return Resolution {
                    target: k,
                    resolved,
                    via: ResolvedVia::AddedMd,
                };
            }
        }
        if path_field
            && !rooted
            && self.legacy_fallbacks()
            && let Resolved::InBundle { path: rp, .. } = paths::resolve_from_root(target)
        {
            let k = self.classify(&rp);
            if k != TargetKind::Missing {
                return Resolution {
                    target: k,
                    resolved,
                    via: ResolvedVia::RootFallback,
                };
            }
        }
        Resolution {
            resolved,
            target: TargetKind::Missing,
            via: ResolvedVia::Direct,
        }
    }

    /// Whether an Attested Computation can be attested (OKF §10.2–10.3): it has a `runtime`,
    /// an `attester.resource`, and a computation that exists — the `computation` path resolving
    /// to a file in the bundle, or else a fenced block under a `Computation` heading.
    pub fn attestability(&self, c: &Concept) -> Attestability {
        let fm = &c.frontmatter;
        let mut reasons = vec![];
        if fm.runtime().is_none() {
            reasons.push("no runtime".to_string());
        }
        if fm.attester().and_then(|a| a.resource).is_none() {
            reasons.push("no attester.resource".to_string());
        }
        let source = match fm.computation() {
            Some(p) => {
                let r = self.resolve_ref(&c.path, &p, true);
                match r.target {
                    TargetKind::Asset | TargetKind::Concept { .. } | TargetKind::NonConcept => {
                        Some(format!("file:{p}"))
                    }
                    _ => {
                        reasons.push(format!("computation {p} does not exist in the bundle"));
                        None
                    }
                }
            }
            None => {
                let a = crate::markdown::analyse(&c.body);
                match crate::markdown::computation_section(&a)
                    .and_then(|s| s.computation(self.legacy_fallbacks()).cloned())
                {
                    Some(_) => Some("inline".to_string()),
                    None => {
                        reasons
                            .push("no fenced code block under a Computation heading".to_string());
                        None
                    }
                }
            }
        };
        Attestability {
            attestable: reasons.is_empty(),
            source,
            reasons,
        }
    }

    /// Concepts whose `type` equals `type_name` (case-insensitive).
    pub fn concepts_of_type<'a>(
        &'a self,
        type_name: &'a str,
    ) -> impl Iterator<Item = &'a Concept> + 'a {
        self.concepts
            .iter()
            .filter(move |c| c.type_name().eq_ignore_ascii_case(type_name))
    }
}

fn b_add(b: &mut Bundle, path: &str, contents: Option<&[u8]>, abs_path: Option<String>) {
    if !path.ends_with(".md") {
        b.assets.insert(path.to_string());
        return;
    }
    let name = file_name(path);
    let Some(bytes) = contents else {
        b.non_concepts.push(NonConcept {
            path: path.into(),
            reason: NotConceptReason::NotUtf8,
            frontmatter: None,
            body: String::new(),
        });
        return;
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        b.non_concepts.push(NonConcept {
            path: path.into(),
            reason: NotConceptReason::NotUtf8,
            frontmatter: None,
            body: String::new(),
        });
        return;
    };
    let reserved = RESERVED.iter().find(|r| name.eq_ignore_ascii_case(r));
    if let Some(r) = reserved {
        let kind = if *r == "index.md" {
            ReservedKind::Index
        } else {
            ReservedKind::Log
        };
        let mut rf = ReservedFile {
            kind,
            path: path.into(),
            id: paths::concept_id(path),
            abs_path,
            frontmatter: None,
            raw_front: None,
            front_error: None,
            body: text.to_string(),
            body_line: 1,
            source: text.to_string(),
        };
        match split_frontmatter(text) {
            Split::NoFrontmatter => {}
            Split::Unclosed => {
                rf.front_error = Some(YamlError {
                    message: "frontmatter block not closed: missing closing ---".into(),
                    line: 1,
                    column: 1,
                })
            }
            Split::Parts {
                front,
                body,
                body_line,
            } => {
                rf.body = body;
                rf.body_line = body_line;
                match yaml::parse_mapping(&front) {
                    Ok((map, doc)) => rf.frontmatter = Some(make_fm(map, doc)),
                    Err(mut e) => {
                        e.line += 1;
                        rf.front_error = Some(e);
                    }
                }
                rf.raw_front = Some(front);
            }
        }
        b.reserved.push(rf);
        return;
    }
    match split_frontmatter(text) {
        Split::NoFrontmatter => b.non_concepts.push(NonConcept {
            path: path.into(),
            reason: NotConceptReason::NoFrontmatter,
            frontmatter: None,
            body: text.into(),
        }),
        Split::Unclosed => b.non_concepts.push(NonConcept {
            path: path.into(),
            reason: NotConceptReason::Unclosed,
            frontmatter: None,
            body: text.into(),
        }),
        Split::Parts {
            front,
            body,
            body_line,
        } => match yaml::parse_mapping(&front) {
            Err(e) => b.non_concepts.push(NonConcept {
                path: path.into(),
                reason: NotConceptReason::InvalidYaml {
                    error: YamlErrorInfo {
                        message: e.message,
                        line: e.line + 1,
                    },
                },
                frontmatter: None,
                body,
            }),
            Ok((map, doc)) => {
                let fm = make_fm(map, doc);
                if fm.type_name().is_none_or(|t| t.is_empty()) {
                    b.non_concepts.push(NonConcept {
                        path: path.into(),
                        reason: NotConceptReason::NoType,
                        frontmatter: Some(fm),
                        body,
                    });
                } else {
                    b.concepts.push(Concept {
                        id: paths::concept_id(path),
                        path: path.into(),
                        abs_path,
                        frontmatter: fm,
                        raw_front: front,
                        body,
                        body_line,
                    });
                }
            }
        },
    }
}

fn make_fm(map: Map<String, Value>, doc: yaml::YamlDoc) -> Frontmatter {
    // YAML lines are relative to the frontmatter text, which starts on file line 2.
    let notes = doc.notes.into_iter().map(|mut n| {
        n.line += 1;
        n
    });
    Frontmatter {
        raw: map,
        notes: notes.collect(),
        key_lines: doc.key_lines.into_iter().map(|(k, l)| (k, l + 1)).collect(),
    }
}

/// Parse one concept document from text (no bundle context).
pub fn parse_concept(path: &str, text: &str) -> Result<Concept, NotConceptReason> {
    let b = Bundle::from_files("", [InputFile::text(path, text)]);
    if let Some(c) = b.concepts.into_iter().next() {
        return Ok(c);
    }
    Err(b
        .non_concepts
        .into_iter()
        .next()
        .map(|n| n.reason)
        .unwrap_or(NotConceptReason::NoFrontmatter))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Bundle {
        Bundle::from_files(
            "mem",
            [
                InputFile::text(
                    "index.md",
                    "---\nokf_version: \"0.3\"\ntitle: T\n---\n\n# Index\n",
                ),
                InputFile::text(
                    "tables/orders.md",
                    "---\ntype: Table\ntitle: Orders\n---\n\nSee [c](customers.md).\n",
                ),
                InputFile::text("tables/customers.md", "---\ntype: Table\n---\nbody\n"),
                InputFile::text("README.md", "# Readme\n"),
                InputFile::text("notype.md", "---\ntitle: x\n---\n"),
                InputFile::text("bad.md", "---\na: [\n---\n"),
                InputFile::text(".hidden/x.md", "---\ntype: X\n---\n"),
                InputFile::asset("attesters/check.py"),
            ],
        )
    }

    #[test]
    fn discovery() {
        let b = sample();
        assert_eq!(
            b.concepts.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["tables/customers", "tables/orders"]
        );
        assert_eq!(b.non_concepts.len(), 3);
        assert_eq!(b.metadata.okf_version.as_deref(), Some("0.3"));
        assert_eq!(b.spec_version(), SpecVersion::V03);
        assert!(!b.legacy_fallbacks());
        assert!(b.assets.contains("attesters/check.py"));
        assert!(b.dirs.contains("attesters"));
        let c = b.get("tables/orders").unwrap();
        assert_eq!(c.body, "See [c](customers.md).\n");
        assert_eq!(c.body_line, 6);
        assert_eq!(c.frontmatter.line_of("title"), Some(3));
    }

    #[test]
    fn resolution() {
        let b = sample();
        let r = b.resolve_ref("tables/orders.md", "customers.md", false);
        assert_eq!(r.concept_id(), Some("tables/customers"));
        let r = b.resolve_ref("tables/orders.md", "/tables/customers", false);
        assert_eq!(
            (r.concept_id(), r.via),
            (Some("tables/customers"), ResolvedVia::AddedMd)
        );
        assert!(b.resolve_ref("index.md", "missing.md", false).is_broken());
        assert_eq!(
            b.resolve_ref("index.md", "attesters/", false).target,
            TargetKind::Directory
        );
        assert_eq!(
            b.resolve_ref("tables/orders.md", "../attesters/check.py", true)
                .target,
            TargetKind::Asset
        );
        // v0.3 bundle: no root fallback for bare path fields.
        assert!(
            b.resolve_ref("tables/orders.md", "attesters/check.py", true)
                .is_broken()
        );
    }

    #[test]
    fn split_rules() {
        assert_eq!(split_frontmatter("no"), Split::NoFrontmatter);
        assert_eq!(split_frontmatter("---\na: 1\n"), Split::Unclosed);
        assert_eq!(
            split_frontmatter("\u{feff}---\r\na: 1\r\n---\r\n\r\nbody"),
            Split::Parts {
                front: "a: 1\n".into(),
                body: "body".into(),
                body_line: 5
            }
        );
    }
}
