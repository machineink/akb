// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Stable identity (§5.2), aliases (§6.6) and the [`AixfBundle`].

use std::collections::{BTreeSet, HashMap};

use akb_okf::bundle::{Bundle, Concept, InputFile};
use akb_okf::model::{list_items, scalar_str};
use serde::Serialize;
use serde_json::Value;

use crate::manifest::{BundleManifest, ManifestError};
use crate::{LEGACY_MANIFEST_FILES, MANIFEST_FILE};

/// The declared `id` of a concept, if any (null and empty strings are absent, OKF §11.2).
pub fn declared_id(c: &Concept) -> Option<String> {
    c.frontmatter
        .get("id")
        .and_then(scalar_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The identity of a concept: its `id`, else its bundle-relative path without `.md` (§5.2).
pub fn identity(c: &Concept) -> String {
    declared_id(c).unwrap_or_else(|| c.id.clone())
}

/// String `aliases` of a concept, in order.
pub fn aliases(c: &Concept) -> Vec<String> {
    list_items(c.frontmatter.get("aliases"))
        .into_iter()
        .filter_map(|v| match v {
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            _ => None,
        })
        .collect()
}

/// An `id` declared by more than one concept (§5.2: MUST be unique).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DuplicateId {
    /// The id.
    pub id: String,
    /// Paths of every concept declaring it, in path order; the first one wins lookups.
    pub paths: Vec<String>,
}

/// An alias that cannot name one concept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AliasCollision {
    /// The alias.
    pub alias: String,
    /// Path of the concept the alias resolves to (or the id owner when shadowed).
    pub winner: String,
    /// Paths of concepts whose alias lost.
    pub losers: Vec<String>,
    /// The alias equals another concept's `id`, which always wins (§6.6).
    pub shadowed_by_id: bool,
}

/// A successful lookup by reference.
#[derive(Debug, Clone, Copy)]
pub struct RefHit<'a> {
    /// The concept found.
    pub concept: &'a Concept,
    /// Found through `aliases` rather than `id`: consumers warn and recommend the id (§6.6, §9.2).
    pub alias_hit: bool,
}

/// An AI-XF bundle: an OKF bundle plus its manifest and identity index.
#[derive(Debug, Clone, Default)]
pub struct AixfBundle {
    /// The underlying OKF bundle (nested bundles already excluded when loaded from disk).
    pub okf: Bundle,
    /// The parsed root `manifest.ai-xf.yaml`, if present and readable.
    pub manifest: Option<BundleManifest>,
    /// Why a present manifest could not be read.
    pub manifest_error: Option<ManifestError>,
    /// Name of the manifest file found (`manifest.ai-xf.yaml` or a legacy spelling), if any.
    pub manifest_file: Option<String>,
    /// The bundle's namespace: the manifest's `namespace`, or the federation entry's.
    pub namespace: Option<String>,
    /// Rel names the bundle declares in a local `vocabularies.rels` document (§9.3).
    pub declared_rels: BTreeSet<String>,
    by_id: HashMap<String, usize>,
    by_alias: HashMap<String, usize>,
    duplicates: Vec<DuplicateId>,
    alias_collisions: Vec<AliasCollision>,
}

impl AixfBundle {
    /// Build from an OKF bundle and the text of its root `manifest.ai-xf.yaml`, if any.
    pub fn new(okf: Bundle, manifest_text: Option<&str>) -> Self {
        let mut b = AixfBundle {
            okf,
            ..Default::default()
        };
        if let Some(text) = manifest_text {
            b.manifest_file = Some(MANIFEST_FILE.to_string());
            b.set_manifest(text);
        }
        b.reindex();
        b
    }

    /// Read the bundle's local `vocabularies.rels` document, if any, into
    /// [`declared_rels`](Self::declared_rels) from the bundle directory `root` (feature `fs`).
    /// [`new`](Self::new) sees only the manifest text, so callers that have the directory call
    /// this next; [`load`](Self::load) does it itself.
    #[cfg(feature = "fs")]
    pub fn read_local_rels(&mut self, root: impl AsRef<std::path::Path>) {
        if let Some(rels) = self.local_rels_path()
            && let Ok(t) = std::fs::read_to_string(root.as_ref().join(rels))
        {
            self.declared_rels = crate::manifest::parse_vocabulary(&t).unwrap_or_default();
        }
    }

    fn set_manifest(&mut self, text: &str) {
        match BundleManifest::parse(text) {
            Ok(m) => {
                self.namespace = m.namespace.clone();
                self.manifest = Some(m);
                self.manifest_error = None;
            }
            Err(e) => {
                self.manifest = None;
                self.manifest_error = Some(e);
            }
        }
    }

    /// Build from in-memory files (WASM-friendly). The root manifest (or a legacy spelling) is
    /// read from the files; files below a directory holding its own manifest belong to a nested
    /// bundle and are excluded (§9.1). A local `vocabularies.rels` JSON document among the files
    /// is read for [`declared_rels`](Self::declared_rels).
    pub fn from_files(root: impl Into<String>, files: impl IntoIterator<Item = InputFile>) -> Self {
        let files: Vec<InputFile> = files
            .into_iter()
            .map(|mut f| {
                f.path = f
                    .path
                    .trim_start_matches("./")
                    .trim_start_matches('/')
                    .replace('\\', "/");
                f
            })
            .collect();
        let is_manifest_name =
            |name: &str| name == MANIFEST_FILE || LEGACY_MANIFEST_FILES.contains(&name);
        let nested: Vec<String> = files
            .iter()
            .filter_map(|f| {
                f.path
                    .rsplit_once('/')
                    .filter(|(_, name)| is_manifest_name(name))
                    .map(|(dir, _)| format!("{dir}/"))
            })
            .collect();
        let text_of = |path: &str| {
            files
                .iter()
                .find(|f| f.path == path)
                .and_then(|f| f.contents.as_deref())
                .and_then(|b| std::str::from_utf8(b).ok())
                .map(str::to_string)
        };
        let mut manifest = None;
        for name in std::iter::once(MANIFEST_FILE).chain(LEGACY_MANIFEST_FILES) {
            if let Some(t) = text_of(name) {
                manifest = Some((name.to_string(), t));
                break;
            }
        }
        let mut b = AixfBundle::default();
        if let Some((name, text)) = &manifest {
            b.manifest_file = Some(name.clone());
            b.set_manifest(text);
            if let Some(rels) = b.local_rels_path()
                && let Some(t) = text_of(&rels)
            {
                b.declared_rels = crate::manifest::parse_vocabulary(&t).unwrap_or_default();
            }
        }
        let kept = files
            .into_iter()
            .filter(|f| !nested.iter().any(|d| f.path.starts_with(d.as_str())));
        b.okf = Bundle::from_files(root, kept);
        b.reindex();
        b
    }

    /// Bundle-relative path of a local (non-URL) `vocabularies.rels` document.
    pub fn local_rels_path(&self) -> Option<String> {
        let rels = self
            .manifest
            .as_ref()?
            .vocabularies
            .as_ref()?
            .rels
            .clone()?;
        if akb_okf::paths::has_scheme(&rels) {
            return None;
        }
        match akb_okf::paths::resolve("", &rels) {
            akb_okf::paths::Resolved::InBundle { path, .. } => Some(path),
            _ => None,
        }
    }

    /// Load a bundle from a directory (feature `fs`). Nested bundles are excluded (§9.1), the
    /// root manifest is read (legacy spellings too), and a local `vocabularies.rels` document
    /// is read for [`declared_rels`](Self::declared_rels).
    #[cfg(feature = "fs")]
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, crate::AixfError> {
        let root = path.as_ref();
        let opts = akb_okf::fs::LoadOptions {
            nested_bundle_marker: Some(MANIFEST_FILE.to_string()),
        };
        let okf = akb_okf::fs::load_with(root, &opts)?;
        let mut b = AixfBundle {
            okf,
            ..Default::default()
        };
        for name in std::iter::once(MANIFEST_FILE).chain(LEGACY_MANIFEST_FILES) {
            let p = root.join(name);
            if p.is_file() {
                let text = std::fs::read_to_string(&p).map_err(|source| crate::AixfError::Io {
                    path: p.display().to_string(),
                    source,
                })?;
                b.manifest_file = Some(name.to_string());
                b.set_manifest(&text);
                break;
            }
        }
        b.read_local_rels(root);
        b.reindex();
        Ok(b)
    }

    /// Rebuild the id and alias index after changing [`okf`](Self::okf).
    pub fn reindex(&mut self) {
        self.by_id.clear();
        self.by_alias.clear();
        self.duplicates.clear();
        self.alias_collisions.clear();
        let mut dup: HashMap<String, Vec<String>> = HashMap::new();
        // Concepts are sorted by path, so "first" is deterministic.
        for (i, c) in self.okf.concepts.iter().enumerate() {
            if let Some(id) = declared_id(c) {
                if let Some(&j) = self.by_id.get(&id) {
                    dup.entry(id)
                        .or_insert_with(|| vec![self.okf.concepts[j].path.clone()])
                        .push(c.path.clone());
                } else {
                    self.by_id.insert(id, i);
                }
            }
        }
        // Path fallback identities never shadow a declared id.
        for (i, c) in self.okf.concepts.iter().enumerate() {
            if declared_id(c).is_none() {
                self.by_id.entry(c.id.clone()).or_insert(i);
            }
        }
        let mut dups: Vec<DuplicateId> = dup
            .into_iter()
            .map(|(id, paths)| DuplicateId { id, paths })
            .collect();
        dups.sort_by(|a, b| a.id.cmp(&b.id));
        self.duplicates = dups;

        let mut collisions: HashMap<String, AliasCollision> = HashMap::new();
        for (i, c) in self.okf.concepts.iter().enumerate() {
            for alias in aliases(c) {
                if let Some(&owner) = self.by_id.get(&alias) {
                    if owner != i {
                        let e = collisions
                            .entry(alias.clone())
                            .or_insert_with(|| AliasCollision {
                                alias: alias.clone(),
                                winner: self.okf.concepts[owner].path.clone(),
                                losers: vec![],
                                shadowed_by_id: true,
                            });
                        e.losers.push(c.path.clone());
                    }
                    continue;
                }
                match self.by_alias.get(&alias) {
                    Some(&j) if j != i => {
                        let e = collisions
                            .entry(alias.clone())
                            .or_insert_with(|| AliasCollision {
                                alias: alias.clone(),
                                winner: self.okf.concepts[j].path.clone(),
                                losers: vec![],
                                shadowed_by_id: false,
                            });
                        e.losers.push(c.path.clone());
                    }
                    Some(_) => {}
                    None => {
                        self.by_alias.insert(alias, i);
                    }
                }
            }
        }
        let mut cs: Vec<AliasCollision> = collisions.into_values().collect();
        cs.sort_by(|a, b| a.alias.cmp(&b.alias));
        self.alias_collisions = cs;
    }

    /// Concept by identity (declared `id`, or path fallback for concepts without one).
    pub fn concept_by_id(&self, id: &str) -> Option<&Concept> {
        self.by_id.get(id).map(|&i| &self.okf.concepts[i])
    }

    /// Concept by alias (aliases equal to an id are never indexed).
    pub fn concept_by_alias(&self, alias: &str) -> Option<&Concept> {
        self.by_alias.get(alias).map(|&i| &self.okf.concepts[i])
    }

    /// Look up a reference by id, then by alias (§6.6, §9.2 steps 1–2).
    pub fn concept_by_ref(&self, r: &str) -> Option<RefHit<'_>> {
        if let Some(c) = self.concept_by_id(r) {
            return Some(RefHit {
                concept: c,
                alias_hit: false,
            });
        }
        self.concept_by_alias(r).map(|c| RefHit {
            concept: c,
            alias_hit: true,
        })
    }

    /// Concept by OKF concept ID (bundle-relative path without `.md`).
    pub fn concept_by_path_id(&self, path_id: &str) -> Option<&Concept> {
        self.okf.get(path_id)
    }

    /// Ids declared more than once.
    pub fn duplicate_ids(&self) -> &[DuplicateId] {
        &self.duplicates
    }

    /// Aliases shared by several concepts or shadowed by an id.
    pub fn alias_collisions(&self) -> &[AliasCollision] {
        &self.alias_collisions
    }

    /// Every concept with its identity, in path order.
    pub fn identities(&self) -> impl Iterator<Item = (String, &Concept)> {
        self.okf.concepts.iter().map(|c| (identity(c), c))
    }

    /// Display label: `namespace/id` when the namespace is known, else the id.
    pub fn qualify(&self, id: &str) -> String {
        match &self.namespace {
            Some(ns) => format!("{ns}/{id}"),
            None => id.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_and_lookup() {
        let b = AixfBundle::from_files(
            "m",
            [
                InputFile::text(
                    "manifest.ai-xf.yaml",
                    "ai-xf: \"0.6\"\nname: m\nnamespace: m\n",
                ),
                InputFile::text(
                    "a.md",
                    "---\ntype: X\nid: alpha\naliases: [Old A, beta]\n---\n",
                ),
                InputFile::text("b.md", "---\ntype: X\nid: beta\naliases: [Old A]\n---\n"),
                InputFile::text("c.md", "---\ntype: X\nid: beta\n---\n"),
                InputFile::text("plain.md", "---\ntype: X\n---\n"),
                InputFile::text("team/manifest.ai-xf.yaml", "ai-xf: \"0.6\"\nname: t\n"),
                InputFile::text("team/x.md", "---\ntype: X\nid: alpha\n---\n"),
            ],
        );
        assert_eq!(b.namespace.as_deref(), Some("m"));
        assert_eq!(b.okf.concepts.len(), 4, "nested bundle excluded");
        assert_eq!(
            b.duplicate_ids(),
            &[DuplicateId {
                id: "beta".into(),
                paths: vec!["b.md".into(), "c.md".into()]
            }]
        );
        let hit = b.concept_by_ref("Old A").unwrap();
        assert!(hit.alias_hit);
        assert_eq!(hit.concept.path, "a.md");
        assert!(!b.concept_by_ref("plain").unwrap().alias_hit);
        let cs = b.alias_collisions();
        assert_eq!(cs.len(), 2);
        assert!(cs.iter().any(|c| c.alias == "beta" && c.shadowed_by_id));
        assert!(
            cs.iter()
                .any(|c| c.alias == "Old A" && c.losers == vec!["b.md".to_string()])
        );
    }
}
