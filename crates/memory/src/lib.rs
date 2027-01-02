// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! # akb-memory
//!
//! An agent memory interface backed by an OKF v0.3 / AI-XF bundle. Every
//! memory is a concept file with provenance (`generated`), derived trust
//! (`verified`), lifecycle (`status`, `stale_after`, `superseded_by`) and
//! typed AI-XF relationships, so memories stay human-readable, diffable and
//! portable between agent harnesses.
//!
//! Policy follows AI-XF's curation guidance: recall before you write, keep
//! claims rather than topics, record disagreements as `contradicts` edges
//! instead of rewriting, and retire memories as tombstones — this store never
//! deletes a file. Every move is logged in `log.md` with the AI-XF vocabulary.
//!
//! Edits are minimal-diff ([`akb_okf::edit`]): only the keys a call
//! changes are rewritten.
#![warn(missing_docs)]

pub mod cache;
pub mod doctor;
pub mod federation;
pub mod harness;
pub mod prime;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use akb_okf::envelope::OkfError;
use akb_okf::model::{list_items, scalar_str};
use akb_okf::{Bundle, Concept, Instant, TrustTier, edit, fs as okffs, graph, paths, search};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// `.gitignore` for memory bundles: coordination state and temp files.
const GITIGNORE: &str = ".akb/\n*.okf-tmp\n";

/// Default directory for memory files inside the bundle.
pub const MEMORY_DIR: &str = "memories";

/// A memory store rooted at a bundle directory.
#[derive(Debug, Clone)]
pub struct MemoryStore {
    root: PathBuf,
    /// Actor recorded in `generated.by` and link `by` (OKF §7).
    pub actor: String,
    /// Directory (bundle-relative) for new memories.
    pub dir: String,
    /// Expected `etag` of the memory the next write targets (`if_match`).
    pub if_match: Option<String>,
    /// How long to wait for the bundle lock (default: `AKB_LOCK_TIMEOUT_MS` or 5 s).
    pub lock_timeout: Option<std::time::Duration>,
    /// Filters for `recall` and `context`.
    pub view: View,
}

/// Memory write protocol implemented by this crate (manifest `x-akb-memory.protocol`).
pub const PROTOCOL: u64 = 1;

/// Default wait for the bundle lock; override with `AKB_LOCK_TIMEOUT_MS`.
pub const DEFAULT_LOCK_TIMEOUT_MS: u64 = 5000;

fn lock_timeout() -> std::time::Duration {
    std::time::Duration::from_millis(
        std::env::var("AKB_LOCK_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_LOCK_TIMEOUT_MS),
    )
}

fn lock(
    root: &Path,
    holder: &str,
    timeout: Option<std::time::Duration>,
) -> Result<okffs::BundleLock, OkfError> {
    okffs::BundleLock::acquire(root, holder, timeout.unwrap_or_else(lock_timeout)).map_err(|e| {
        match e.kind() {
            std::io::ErrorKind::WouldBlock => OkfError::busy(e.to_string())
                .with_hint("another writer holds the bundle lock; retry"),
            // The bundle moved while this writer waited: a session layer being archived.
            std::io::ErrorKind::NotFound => OkfError::busy(e.to_string()).with_hint(
                "the memory layer was archived or moved (session ended?); retry, and the write goes to a fresh layer",
            ),
            _ => io(e),
        }
    })
}

/// The `etag` of a memory file: its AI-XF canonical content hash (Appendix D), or a hash of
/// the raw text when it does not parse.
pub fn etag(text: &str) -> String {
    akb_aixf::canonical::content_hash_text(text).unwrap_or_else(|_| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        format!("raw:{:016x}", h.finish())
    })
}

/// A request to store a memory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Remember {
    /// Title; ideally a falsifiable statement (AI-XF §7.6).
    pub title: String,
    /// Markdown content.
    pub content: String,
    /// Concept type (default `Memory`).
    #[serde(default, rename = "type")]
    pub type_name: Option<String>,
    /// One-sentence description.
    #[serde(default)]
    pub description: Option<String>,
    /// Tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Source URLs or paths.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Typed links `(rel, target id)`.
    #[serde(default)]
    pub links: Vec<LinkSpec>,
    /// Explicit stable id.
    #[serde(default)]
    pub id: Option<String>,
    /// Asserted confidence: high, medium, low (AI-XF §7.2).
    #[serde(default)]
    pub confidence: Option<String>,
    /// Freshness deadline.
    #[serde(default)]
    pub stale_after: Option<String>,
    /// Lifecycle status (default stable).
    #[serde(default)]
    pub status: Option<String>,
    /// Where the memory applies (`x-akb-applies-to`), e.g. `project:github.com/o/r`, `lang:rust`.
    #[serde(default)]
    pub applies_to: Vec<String>,
    /// Extra frontmatter keys (extension keys such as `x-akb-shared`).
    #[serde(default)]
    pub extra: Map<String, Value>,
}

/// Frontmatter key: where a memory applies (ADR 0001 §2).
pub const APPLIES_TO: &str = "x-akb-applies-to";
/// Frontmatter key: an agent-scope memory other agents may read (ADR 0001 §1).
pub const SHARED: &str = "x-akb-shared";

/// Which memories a read operation admits (scoped federation filters).
#[derive(Debug, Clone, Default)]
pub struct View {
    /// The caller's applicability (`project:…`, `lang:…`). `None` or `*` admits everything;
    /// otherwise a memory with `x-akb-applies-to` is admitted only when the lists intersect.
    pub applies_to: Option<Vec<String>>,
    /// Admit only memories marked `x-akb-shared: true`.
    pub shared_only: bool,
    /// Memory ids hidden because a more specific layer supersedes them.
    pub hidden: HashSet<String>,
}

impl View {
    /// Does this view admit the memory?
    pub fn admits(&self, c: &Concept) -> bool {
        if self.hidden.contains(&MemoryStore::memory_id(c)) {
            return false;
        }
        if self.shared_only && c.frontmatter.get(SHARED).and_then(Value::as_bool) != Some(true) {
            return false;
        }
        match &self.applies_to {
            Some(want) if !want.iter().any(|w| w == "*") => {
                let has: Vec<String> = list_items(c.frontmatter.get(APPLIES_TO))
                    .into_iter()
                    .filter_map(scalar_str)
                    .collect();
                has.is_empty() || has.iter().any(|h| want.contains(h))
            }
            _ => true,
        }
    }
}

/// A link or successor target: a memory in this bundle or a qualified reference to another
/// bundle of the federation (`namespace/id`, AI-XF §9.2).
enum Target<'a> {
    Local(&'a Concept),
    External(String),
}

/// Split `ai-xf://ns/id` or `ns/id` into `(ns, id)`.
pub fn split_qualified(r: &str) -> Option<(&str, &str)> {
    let r = r.strip_prefix("ai-xf://").unwrap_or(r);
    let (ns, id) = r.split_once('/')?;
    (!ns.is_empty() && !id.is_empty() && !id.contains('/')).then_some((ns, id))
}

/// A typed link to create.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LinkSpec {
    /// Relationship (AI-XF §6.2).
    pub rel: String,
    /// Target memory id.
    pub to: String,
    /// One-line note.
    #[serde(default)]
    pub note: Option<String>,
}

impl LinkSpec {
    /// Parse `rel:target`.
    pub fn parse(s: &str) -> Option<Self> {
        let (rel, to) = s.split_once(':')?;
        (!rel.trim().is_empty() && !to.trim().is_empty()).then(|| LinkSpec {
            rel: rel.trim().into(),
            to: to.trim().into(),
            note: None,
        })
    }
}

/// Changes for [`MemoryStore::update`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Update {
    /// Replace the body.
    #[serde(default)]
    pub content: Option<String>,
    /// Append to the body.
    #[serde(default)]
    pub append: Option<String>,
    /// New title.
    #[serde(default)]
    pub title: Option<String>,
    /// Replace tags.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// New description.
    #[serde(default)]
    pub description: Option<String>,
}

/// A recall hit.
#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    /// Memory id.
    pub id: String,
    /// `namespace/id`.
    #[serde(rename = "ref")]
    pub reference: String,
    /// Title.
    pub title: String,
    /// Relevance.
    pub score: f64,
    /// Derived trust tier.
    pub trust_tier: TrustTier,
    /// Effective status.
    pub status: String,
    /// Not fresh.
    pub stale: bool,
    /// First lines of the body.
    pub snippet: String,
    /// Current successor of a deprecated memory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub successor: Option<String>,
}

/// A memory as returned by `get` and write operations.
#[derive(Debug, Clone, Serialize)]
pub struct Record {
    /// Memory id.
    pub id: String,
    /// `namespace/id`.
    #[serde(rename = "ref")]
    pub reference: String,
    /// Bundle-relative path.
    pub path: String,
    /// Frontmatter, verbatim.
    pub frontmatter: Map<String, Value>,
    /// Body.
    pub body: String,
    /// Derived trust tier.
    pub trust_tier: TrustTier,
    /// Effective status.
    pub status: String,
    /// Content hash of the file; pass it back as `if_match` to detect concurrent edits.
    pub etag: String,
}

fn io(e: impl std::fmt::Display) -> OkfError {
    OkfError::io(e.to_string())
}

/// Lowercase kebab-case id from a title (AI-XF §5.2: no `/`).
pub fn slugify(title: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            s.push(c);
            dash = false;
        } else if !dash && !s.is_empty() {
            s.push('-');
            dash = true;
        }
        if s.len() >= 64 {
            break;
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() { "memory".into() } else { s }
}

/// Atomic write of a bundle-relative path; refuses symlinks and paths outside the root.
fn atomic_write(root: &Path, rel: &str, text: &str) -> Result<(), OkfError> {
    okffs::write_file(root, rel, text).map(|_| ()).map_err(io)
}

/// Append an entry to `log.md` under today's date, newest date first; existing entries are kept
/// (AI-XF §10.2: read-then-add, never regenerate).
pub fn append_log(existing: &str, date: &str, word: &str, text: &str) -> String {
    let entry = format!("* **{word}**: {text}\n");
    let heading = format!("## {date}");
    if existing.trim().is_empty() {
        return format!("# Directory Update Log\n\n{heading}\n{entry}");
    }
    let lines: Vec<&str> = existing.lines().collect();
    if let Some(i) = lines.iter().position(|l| l.trim() == heading) {
        // Insert after the heading's existing entries.
        let mut j = i + 1;
        while j < lines.len() && !lines[j].starts_with("## ") {
            j += 1;
        }
        while j > i + 1 && lines[j - 1].trim().is_empty() {
            j -= 1;
        }
        let mut out: Vec<String> = lines[..j].iter().map(|s| s.to_string()).collect();
        out.push(entry.trim_end().to_string());
        out.extend(lines[j..].iter().map(|s| s.to_string()));
        return out.join("\n") + "\n";
    }
    // Date groups are newest first: insert before the first older group.
    match lines
        .iter()
        .position(|l| l.strip_prefix("## ").is_some_and(|d| d.trim() < date))
    {
        Some(i) => {
            let mut out: Vec<String> = lines[..i].iter().map(|s| s.to_string()).collect();
            out.push(heading);
            out.push(entry.trim_end().to_string());
            out.push(String::new());
            out.extend(lines[i..].iter().map(|s| s.to_string()));
            out.join("\n") + "\n"
        }
        None => format!("{}\n\n{heading}\n{entry}", existing.trim_end()),
    }
}

#[cfg(test)]
mod log_order_tests {
    #[test]
    fn older_dates_go_below() {
        let l = super::append_log(
            "# Log\n\n## 2026-07-03\n* a\n\n## 2026-07-01\n* b\n",
            "2026-07-02",
            "Update",
            "c",
        );
        assert_eq!(
            l,
            "# Log\n\n## 2026-07-03\n* a\n\n## 2026-07-02\n* **Update**: c\n\n## 2026-07-01\n* b\n"
        );
    }
}

impl MemoryStore {
    /// Open an existing memory bundle (or any OKF bundle).
    pub fn open(root: impl Into<PathBuf>, actor: impl Into<String>) -> Result<Self, OkfError> {
        let root = root.into();
        if !root.is_dir() {
            return Err(OkfError::io(format!(
                "memory bundle {} does not exist; run akb memory init",
                root.display()
            )));
        }
        Ok(Self {
            root,
            actor: actor.into(),
            dir: MEMORY_DIR.into(),
            if_match: None,
            lock_timeout: None,
            view: View::default(),
        })
    }

    /// Open, creating the bundle (root index, AI-XF manifest, log) when missing.
    pub fn open_or_init(
        root: impl Into<PathBuf>,
        actor: impl Into<String>,
        namespace: Option<&str>,
        now: Instant,
    ) -> Result<Self, OkfError> {
        let root = root.into();
        let actor = actor.into();
        if !root.join("index.md").exists() {
            Self::init(&root, namespace, now)?;
        }
        match Self::open(&root, actor.clone()) {
            // Moved away after the check (a session layer being archived): start a fresh one.
            Err(_) if !root.is_dir() => {
                Self::init(&root, namespace, now)?;
                Self::open(root, actor)
            }
            r => r,
        }
    }

    /// Create a memory bundle. Existing files are left untouched.
    pub fn init(
        root: &Path,
        namespace: Option<&str>,
        now: Instant,
    ) -> Result<Vec<String>, OkfError> {
        std::fs::create_dir_all(root.join(MEMORY_DIR)).map_err(io)?;
        // Concurrent first use converges: reserved files are created exclusively under the lock.
        let _lock = lock(root, "memory init", None)?;
        let ns = namespace.map(str::to_string).unwrap_or_else(|| {
            slugify(
                &root
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "memory".into()),
            )
        });
        let mut written = vec![];
        let mut put = |rel: &str, text: String| -> Result<(), OkfError> {
            match okffs::create_file(root, rel, &text) {
                Ok(_) => written.push(rel.to_string()),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(io(e)),
            }
            Ok(())
        };
        // The manifest goes first: `index.md` marks the bundle as existing, and a reader that sees
        // it without the manifest would take the directory name for the namespace.
        put(
            "manifest.ai-xf.yaml",
            format!(
                "ai-xf: \"0.6\"\nname: {ns}\nnamespace: {ns}\ndescription: Agent memory.\nproducer: akb-memory/{}\ngenerated: \"{}\"\nconformance: 2\nx-akb-memory:\n  protocol: {PROTOCOL}\n",
                env!("CARGO_PKG_VERSION"),
                now.to_rfc3339()
            ),
        )?;
        put(
            "index.md",
            format!(
                "---\nokf_version: \"0.3\"\ntitle: {}\ndescription: Agent memory. Claims, decisions and observations with provenance, trust and lifecycle.\n---\n\n# Directories\n\n* [{MEMORY_DIR}/]({MEMORY_DIR}/) - memories\n",
                serde_json::to_string(&format!("Memory ({ns})")).unwrap_or_default()
            ),
        )?;
        put(
            "log.md",
            format!(
                "# Directory Update Log\n\n## {}\n* **Initialization**: Created the memory bundle.\n",
                now.to_date_string()
            ),
        )?;
        put(".gitignore", GITIGNORE.into())?;
        Ok(written)
    }

    /// Root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Load the bundle.
    pub fn bundle(&self) -> Result<Bundle, OkfError> {
        cache::load(&self.root, || {
            okffs::load_with(
                &self.root,
                &okffs::LoadOptions {
                    nested_bundle_marker: Some("manifest.ai-xf.yaml".into()),
                },
            )
            .map_err(io)
        })
    }

    /// Namespace from the manifest, else the directory name.
    pub fn namespace(&self) -> String {
        std::fs::read_to_string(self.root.join("manifest.ai-xf.yaml"))
            .ok()
            .and_then(|t| akb_okf::yaml::parse_value(&t).ok())
            .and_then(|v| {
                v.get("namespace")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| {
                slugify(
                    &self
                        .root
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                )
            })
    }

    /// A memory's AI-XF id (frontmatter `id`, else the concept ID).
    pub fn memory_id(c: &Concept) -> String {
        c.frontmatter.str("id").unwrap_or_else(|| c.id.clone())
    }

    /// Find a memory by AI-XF id, alias, concept ID or `namespace/id`.
    pub fn find<'a>(&self, b: &'a Bundle, r: &str) -> Option<&'a Concept> {
        let r = r.strip_prefix("ai-xf://").unwrap_or(r);
        let ns = self.namespace();
        let r = r.strip_prefix(&format!("{ns}/")).unwrap_or(r);
        b.concepts
            .iter()
            .find(|c| c.frontmatter.str("id").as_deref() == Some(r))
            .or_else(|| b.get(r))
            .or_else(|| {
                b.concepts.iter().find(|c| {
                    list_items(c.frontmatter.get("aliases"))
                        .iter()
                        .filter_map(|v| scalar_str(v))
                        .any(|a| a == r)
                })
            })
    }

    fn require<'a>(&self, b: &'a Bundle, r: &str) -> Result<&'a Concept, OkfError> {
        self.find(b, r).ok_or_else(|| {
            OkfError::validation(format!("memory not found: {r}"))
                .with_hint("use memory_recall to find ids")
        })
    }

    /// Find a memory or fail with "memory not found".
    pub fn require_pub<'a>(&self, b: &'a Bundle, r: &str) -> Result<&'a Concept, OkfError> {
        self.require(b, r)
    }

    /// Append a `log.md` entry under the bundle lock (AI-XF §10.2 leading word).
    pub fn log_event(&self, now: Instant, word: &str, text: &str) -> Result<(), OkfError> {
        self.write("log", |s| s.log(now, word, text))
    }

    /// Move the whole bundle to a free `<dir>/<name>` (else `<name>-2`, …) under its lock, after
    /// logging the move and adding `record` to the manifest under `key`. Returns the destination,
    /// or `None` when the bundle was moved or removed first (another archiver won).
    pub fn archive_into(
        &self,
        dir: &Path,
        name: &str,
        key: &str,
        record: &Map<String, Value>,
        now: Instant,
    ) -> Result<Option<PathBuf>, OkfError> {
        let gone = || !self.root.join("index.md").is_file();
        if gone() {
            return Ok(None);
        }
        std::fs::create_dir_all(dir).map_err(io)?;
        let l = match lock(
            &self.root,
            &format!("memory archive by {}", self.actor),
            self.lock_timeout,
        ) {
            Ok(l) => l,
            Err(_) if gone() => return Ok(None),
            Err(e) => return Err(e),
        };
        if gone() {
            return Ok(None);
        }
        self.check_protocol()?;
        let mut dest = dir.join(name);
        let mut n = 2;
        while dest.exists() {
            dest = dir.join(format!("{name}-{n}"));
            n += 1;
        }
        self.log(
            now,
            "Update",
            &format!("Session archived to {}", dest.display()),
        )?;
        if !record.is_empty() {
            let m = "manifest.ai-xf.yaml";
            let mut text = std::fs::read_to_string(self.root.join(m)).unwrap_or_default();
            text = text.trim_end().to_string();
            text.push_str(&format!("\n{key}:\n"));
            for (k, v) in record {
                // JSON scalars and arrays are valid YAML flow values.
                text.push_str(&format!("  {k}: {v}\n"));
            }
            atomic_write(&self.root, m, &text)?;
        }
        l.bump().map_err(io)?;
        // Hold the lock while moving where the OS allows renaming a directory with an open
        // handle inside it; Windows does not, so there the lock is released first.
        if cfg!(windows) {
            drop(l);
            std::fs::rename(&self.root, &dest).map_err(io)?;
        } else {
            std::fs::rename(&self.root, &dest).map_err(io)?;
            drop(l);
        }
        Ok(Some(dest))
    }

    fn target<'a>(&self, b: &'a Bundle, r: &str) -> Result<Target<'a>, OkfError> {
        if let Some(c) = self.find(b, r) {
            return Ok(Target::Local(c));
        }
        match split_qualified(r) {
            Some((ns, id)) if ns != self.namespace() => Ok(Target::External(format!("{ns}/{id}"))),
            _ => self.require(b, r).map(Target::Local),
        }
    }

    fn target_id(&self, t: &Target) -> String {
        match t {
            Target::Local(c) => Self::memory_id(c),
            Target::External(q) => q.clone(),
        }
    }

    fn target_md(&self, from_path: &str, t: &Target) -> String {
        match t {
            Target::Local(c) => format!(
                "[{}]({})",
                c.display_title().replace(['[', ']'], ""),
                relative_path(from_path, &c.path)
            ),
            Target::External(q) => format!("[{q}](ai-xf://{q})"),
        }
    }

    fn record(&self, c: &Concept) -> Record {
        let id = Self::memory_id(c);
        Record {
            etag: etag(&std::fs::read_to_string(self.root.join(&c.path)).unwrap_or_default()),
            reference: format!("{}/{id}", self.namespace()),
            id,
            path: c.path.clone(),
            frontmatter: c.frontmatter.raw.clone(),
            body: c.body.clone(),
            trust_tier: c.frontmatter.trust_tier(),
            status: c.frontmatter.effective_status(),
        }
    }

    /// Expect the next write's target memory to have this `etag` (optimistic concurrency).
    pub fn with_if_match(mut self, etag: Option<String>) -> Self {
        self.if_match = etag.filter(|e| !e.trim().is_empty());
        self
    }

    /// Filter reads through `view`.
    pub fn with_view(mut self, view: View) -> Self {
        self.view = view;
        self
    }

    /// Wait at most `timeout` for the bundle lock before failing with `busy`.
    pub fn with_lock_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.lock_timeout = Some(timeout);
        self
    }

    /// Fail with a conflict when `if_match` is set and the memory's file changed.
    fn check_if_match(&self, c: &Concept) -> Result<(), OkfError> {
        let Some(want) = &self.if_match else {
            return Ok(());
        };
        let have = etag(&self.read_doc(c)?);
        if &have != want {
            return Err(OkfError::conflict(format!(
                "memory {} changed since it was read (etag {have}, expected {want})",
                Self::memory_id(c)
            ))
            .with_hint("memory_get it again, reapply your change, and pass the new etag"));
        }
        Ok(())
    }

    /// Run one write operation under the bundle lock: check the protocol, apply, bump the
    /// generation. Every public mutation goes through here; inner steps never re-lock.
    fn write<T>(
        &self,
        op: &str,
        f: impl FnOnce(&Self) -> Result<T, OkfError>,
    ) -> Result<T, OkfError> {
        let l = lock(
            &self.root,
            &format!("memory {op} by {}", self.actor),
            self.lock_timeout,
        )?;
        self.check_protocol()?;
        let out = f(self)?;
        l.bump().map_err(io)?;
        Ok(out)
    }

    /// The bundle's declared memory protocol (`x-akb-memory.protocol`), if any.
    pub fn protocol(&self) -> Option<u64> {
        std::fs::read_to_string(self.root.join("manifest.ai-xf.yaml"))
            .ok()
            .and_then(|t| akb_okf::yaml::parse_value(&t).ok())
            .and_then(|v| v.get("x-akb-memory")?.get("protocol")?.as_u64())
    }

    /// Refuse bundles from a newer protocol; upgrade older ones in place (under the lock).
    fn check_protocol(&self) -> Result<(), OkfError> {
        match self.protocol() {
            Some(p) if p > PROTOCOL => {
                return Err(OkfError::usage(format!(
                    "memory bundle {} uses write protocol {p}; this akb implements {PROTOCOL}",
                    self.root.display()
                ))
                .with_hint("upgrade akb before writing to this bundle"));
            }
            Some(_) => {}
            None => {
                let m = self.root.join("manifest.ai-xf.yaml");
                if let Ok(text) = std::fs::read_to_string(&m) {
                    let mut text = text.trim_end().to_string();
                    text.push_str(&format!("\nx-akb-memory:\n  protocol: {PROTOCOL}\n"));
                    atomic_write(&self.root, "manifest.ai-xf.yaml", &text)?;
                }
            }
        }
        let gi = self.root.join(".gitignore");
        let cur = std::fs::read_to_string(&gi).unwrap_or_default();
        let missing: Vec<&str> = GITIGNORE
            .lines()
            .filter(|l| !cur.lines().any(|c| c.trim() == *l))
            .collect();
        if !missing.is_empty() {
            let mut t = cur.trim_end().to_string();
            if !t.is_empty() {
                t.push('\n');
            }
            t.push_str(&missing.join("\n"));
            t.push('\n');
            atomic_write(&self.root, ".gitignore", &t)?;
        }
        Ok(())
    }

    fn read_doc(&self, c: &Concept) -> Result<String, OkfError> {
        std::fs::read_to_string(self.root.join(&c.path)).map_err(io)
    }

    fn reload(&self, path: &str) -> Result<Record, OkfError> {
        let b = self.bundle()?;
        let c = b.get(path).ok_or_else(|| {
            OkfError::internal(format!("{path} did not load as a concept after writing"))
        })?;
        Ok(self.record(c))
    }

    fn log(&self, now: Instant, word: &str, text: &str) -> Result<(), OkfError> {
        // One line per entry: newlines in titles or reasons must not inject headings.
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = text.as_str();
        let p = self.root.join("log.md");
        let existing = std::fs::read_to_string(&p).unwrap_or_default();
        atomic_write(
            &self.root,
            "log.md",
            &append_log(&existing, &now.to_date_string(), word, text),
        )
    }

    /// Similar existing memories (search before writing).
    pub fn similar(&self, b: &Bundle, text: &str, now: Instant, limit: usize) -> Vec<Hit> {
        self.hits(
            b,
            &search::rank(
                b,
                text,
                &search::Filters {
                    current: true,
                    ..Default::default()
                },
                now,
                limit,
            ),
            now,
        )
    }

    fn hits(&self, b: &Bundle, hits: &[search::Hit], now: Instant) -> Vec<Hit> {
        let ns = self.namespace();
        hits.iter()
            .filter_map(|h| b.get(&h.id).map(|c| (h, c)))
            .map(|(h, c)| {
                let fm = &c.frontmatter;
                let id = Self::memory_id(c);
                let chain = graph::successor_chain(b, &c.id);
                Hit {
                    reference: format!("{ns}/{id}"),
                    id,
                    title: c.display_title(),
                    score: h.score,
                    trust_tier: fm.trust_tier(),
                    status: fm.effective_status(),
                    stale: fm.is_stale(now),
                    snippet: snippet(&c.body, 240),
                    successor: (chain.len() > 1).then(|| {
                        chain
                            .last()
                            .and_then(|l| b.get(l))
                            .map(Self::memory_id)
                            .unwrap_or_default()
                    }),
                }
            })
            .collect()
    }

    /// Store a new memory. Returns the record and similar existing memories.
    pub fn remember(&self, req: &Remember, now: Instant) -> Result<(Record, Vec<Hit>), OkfError> {
        if req.title.trim().is_empty() {
            return Err(OkfError::usage("title is required"));
        }
        self.write("remember", |s| s.remember_locked(req, now))
    }

    fn remember_locked(
        &self,
        req: &Remember,
        now: Instant,
    ) -> Result<(Record, Vec<Hit>), OkfError> {
        let b = self.bundle()?;
        let similar = self.similar(&b, &format!("{} {}", req.title, req.content), now, 5);
        let base = req
            .id
            .clone()
            .map(|i| slugify(&i))
            .unwrap_or_else(|| slugify(&req.title));
        // `index` and `log` would write the reserved `index.md` / `log.md` (OKF §3.1).
        let reserved = |id: &str| {
            akb_okf::bundle::RESERVED
                .iter()
                .any(|r| r.eq_ignore_ascii_case(&format!("{id}.md")))
        };
        if req.id.is_some() && reserved(&base) {
            return Err(OkfError::usage(format!(
                "memory id {base} is reserved ({base}.md is a bundle file); choose another id"
            )));
        }
        let mut id = base.clone();
        let mut n = 2;
        loop {
            let taken = reserved(&id)
                || self.find(&b, &id).is_some()
                || self.root.join(&self.dir).join(format!("{id}.md")).exists();
            if !taken {
                break;
            }
            if req.id.is_some() {
                return Err(OkfError::validation(format!(
                    "memory id {id} already exists; use memory_update"
                )));
            }
            id = format!("{base}-{n}");
            n += 1;
        }
        let path = format!("{}/{id}.md", self.dir.trim_matches('/'));
        let at = now.to_rfc3339();
        let mut fm = Map::new();
        fm.insert(
            "type".into(),
            json!(req.type_name.clone().unwrap_or_else(|| "Memory".into())),
        );
        fm.insert("id".into(), json!(id));
        fm.insert("title".into(), json!(req.title.trim()));
        if let Some(d) = &req.description {
            fm.insert("description".into(), json!(d));
        }
        if !req.tags.is_empty() {
            fm.insert("tags".into(), json!(req.tags));
        }
        fm.insert("generated".into(), json!({"by": self.actor, "at": at}));
        fm.insert(
            "status".into(),
            json!(req.status.clone().unwrap_or_else(|| "stable".into())),
        );
        if let Some(s) = &req.stale_after {
            if akb_okf::model::timestamp_problem(s).is_some() {
                return Err(OkfError::usage(format!(
                    "stale_after {s:?} is not an RFC 3339 date-time with offset or YYYY-MM-DD"
                )));
            }
            fm.insert("stale_after".into(), json!(s));
        }
        if !req.sources.is_empty() {
            let srcs: Vec<Value> = req
                .sources
                .iter()
                .enumerate()
                .map(|(i, s)| json!({"id": format!("s{}", i + 1), "resource": s}))
                .collect();
            fm.insert("sources".into(), Value::Array(srcs));
        }
        let mut prov = Map::new();
        if let Some(c) = &req.confidence {
            if !matches!(c.as_str(), "high" | "medium" | "low") {
                return Err(OkfError::usage("confidence must be high, medium or low"));
            }
            prov.insert("confidence".into(), json!(c));
        }
        prov.insert(
            "source".into(),
            json!(if req.sources.is_empty() {
                "synthesis"
            } else {
                "secondary"
            }),
        );
        fm.insert("provenance".into(), Value::Object(prov));
        if !req.applies_to.is_empty() {
            fm.insert(APPLIES_TO.into(), json!(req.applies_to));
        }
        for (k, v) in &req.extra {
            fm.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let mut body = req.content.trim().to_string();
        if !req.sources.is_empty() {
            body.push_str("\n\n");
            for (i, s) in req.sources.iter().enumerate() {
                body.push_str(&format!("[^s{}]: {}\n", i + 1, s));
            }
            // Cite every source once so footnotes are referenced (OKF §5.1).
            let cites: String = (1..=req.sources.len())
                .map(|i| format!("[^s{i}]"))
                .collect();
            body = body.replacen("\n\n[^s1]:", &format!(" {cites}\n\n[^s1]:"), 1);
        }
        let mut links = vec![];
        let mut mirrors = vec![];
        for l in &req.links {
            let target = self.target(&b, &l.to)?;
            let mut e = Map::new();
            e.insert("rel".into(), json!(l.rel));
            e.insert("to".into(), json!(self.target_id(&target)));
            if let Some(n) = &l.note {
                e.insert("note".into(), json!(n));
            }
            e.insert("by".into(), json!(self.actor));
            e.insert("at".into(), json!(at));
            if l.rel == "contradicts" {
                e.insert("state".into(), json!("open"));
            }
            links.push(Value::Object(e));
            mirrors.push(format!("- {}: {}", l.rel, self.target_md(&path, &target)));
        }
        if !links.is_empty() {
            fm.insert("links".into(), Value::Array(links));
            body.push_str(&format!("\n\n## Related\n\n{}\n", mirrors.join("\n")));
        }
        // Exclusive creation: a writer outside the lock protocol cannot be overwritten.
        okffs::create_file(
            &self.root,
            &path,
            &edit::render(&edit::emit_mapping(&fm), &body),
        )
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                OkfError::conflict(format!("{path} was created concurrently; retry"))
            } else {
                io(e)
            }
        })?;
        self.log(
            now,
            "Creation",
            &format!("[{}]({}) by {}", req.title.trim(), path, self.actor),
        )?;
        let rec = self.reload(&path)?;
        Ok((rec, similar.into_iter().filter(|h| h.id != id).collect()))
    }

    /// Ranked recall. `all` includes deprecated memories (with their successors).
    pub fn recall(
        &self,
        query: &str,
        limit: usize,
        tag: Option<String>,
        all: bool,
        now: Instant,
    ) -> Result<Vec<Hit>, OkfError> {
        let b = self.bundle()?;
        let f = search::Filters {
            tag,
            current: !all,
            ..Default::default()
        };
        // Over-fetch, then apply the view (applicability, sharing, cross-layer supersession).
        let ranked: Vec<search::Hit> =
            search::rank(&b, query, &f, now, limit.saturating_mul(4) + 10)
                .into_iter()
                .filter(|h| b.get(&h.id).is_some_and(|c| self.view.admits(c)))
                .take(limit)
                .collect();
        Ok(self.hits(&b, &ranked, now))
    }

    /// Read one memory.
    pub fn get(&self, r: &str) -> Result<Record, OkfError> {
        let b = self.bundle()?;
        Ok(self.record(self.require(&b, r)?))
    }

    /// Change content or metadata. Moves `generated.at`, so earlier verifications stop counting (OKF §5.3).
    pub fn update(&self, r: &str, u: &Update, now: Instant) -> Result<Record, OkfError> {
        if u.content.is_none()
            && u.append.is_none()
            && u.title.is_none()
            && u.description.is_none()
            && u.tags.is_none()
        {
            return Err(OkfError::usage(
                "nothing to update: pass content, append, title, description or tags",
            ));
        }
        self.write("update", |s| s.update_locked(r, u, now))
    }

    fn update_locked(&self, r: &str, u: &Update, now: Instant) -> Result<Record, OkfError> {
        let b = self.bundle()?;
        let c = self.require(&b, r)?;
        self.check_if_match(c)?;
        let mut doc = self.read_doc(c)?;
        let ed = |e: edit::EditError| OkfError::validation(e.to_string());
        if let Some(t) = &u.title {
            doc = edit::set_key(&doc, "title", &json!(t)).map_err(ed)?;
        }
        if let Some(d) = &u.description {
            doc = edit::set_key(&doc, "description", &json!(d)).map_err(ed)?;
        }
        if let Some(tags) = &u.tags {
            doc = edit::set_key(&doc, "tags", &json!(tags)).map_err(ed)?;
        }
        let changed_content = u.content.is_some() || u.append.is_some();
        let (prose, related) = split_related(&c.body);
        if let Some(content) = &u.content {
            doc = edit::set_body(&doc, &join_related(content.trim(), related)).map_err(ed)?;
        } else if let Some(extra) = &u.append {
            doc = edit::set_body(
                &doc,
                &join_related(
                    &format!("{}\n\n{}", prose.trim_end(), extra.trim()),
                    related,
                ),
            )
            .map_err(ed)?;
        }
        if changed_content || u.title.is_some() {
            // The new generated.at must be strictly after every earlier verification, so
            // that none of them counts for the changed content (OKF §5.3).
            let at = bump_after_verifications(c, now);
            doc = edit::set_key(
                &doc,
                "generated",
                &json!({"by": self.actor, "at": at.to_rfc3339()}),
            )
            .map_err(ed)?;
        }
        atomic_write(&self.root, &c.path, &doc)?;
        self.log(
            now,
            "Update",
            &format!("[{}]({}) by {}", c.display_title(), c.path, self.actor),
        )?;
        self.reload(&c.path)
    }

    /// Append a verification event (`human:<id>` gives human-reviewed).
    pub fn verify(&self, r: &str, by: &str, now: Instant) -> Result<Record, OkfError> {
        if akb_okf::model::ActorKind::of(by) == akb_okf::model::ActorKind::Unknown {
            return Err(OkfError::usage(format!(
                "{by:?} is not an actor: use <producer>/<version> or <scheme>:<id> such as human:<id> (OKF §7)"
            )));
        }
        self.write("verify", |s| {
            let b = s.bundle()?;
            let c = s.require(&b, r)?;
            s.check_if_match(c)?;
            s.verify_locked(c, by, now)
        })
    }

    fn verify_locked(&self, c: &Concept, by: &str, now: Instant) -> Result<Record, OkfError> {
        let mut events: Vec<Value> = list_items(c.frontmatter.get("verified"))
            .into_iter()
            .cloned()
            .collect();
        events.push(json!({"by": by, "at": now.to_rfc3339()}));
        let doc = edit::set_key(&self.read_doc(c)?, "verified", &Value::Array(events))
            .map_err(|e| OkfError::validation(e.to_string()))?;
        atomic_write(&self.root, &c.path, &doc)?;
        self.reload(&c.path)
    }

    fn add_link(
        &self,
        from: &Concept,
        to: &Target,
        entry: Map<String, Value>,
    ) -> Result<(), OkfError> {
        let mut links: Vec<Value> = list_items(from.frontmatter.get("links"))
            .into_iter()
            .cloned()
            .collect();
        links.push(Value::Object(entry.clone()));
        let mut doc = edit::set_key(&self.read_doc(from)?, "links", &Value::Array(links))
            .map_err(|e| OkfError::validation(e.to_string()))?;
        // Body mirror (AI-XF §6.4).
        let rel = entry
            .get("rel")
            .and_then(Value::as_str)
            .unwrap_or("relates-to");
        let line = format!("- {rel}: {}", self.target_md(&from.path, to));
        let (prose, related) = split_related(&from.body);
        let related = match related {
            Some(r) => format!("{}\n{line}\n", r.trim_end()),
            None => format!("## Related\n\n{line}\n"),
        };
        let body = join_related(prose.trim_end(), Some(&related));
        doc = edit::set_body(&doc, &body).map_err(|e| OkfError::validation(e.to_string()))?;
        atomic_write(&self.root, &from.path, &doc)
    }

    /// Add a typed relationship with its body mirror.
    pub fn link(
        &self,
        from: &str,
        rel: &str,
        to: &str,
        note: Option<&str>,
        now: Instant,
    ) -> Result<Record, OkfError> {
        self.write("link", |s| s.link_locked(from, rel, to, note, now))
    }

    fn link_locked(
        &self,
        from: &str,
        rel: &str,
        to: &str,
        note: Option<&str>,
        now: Instant,
    ) -> Result<Record, OkfError> {
        let rel = rel.trim();
        if rel.is_empty() || !rel.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
            return Err(OkfError::usage(
                "rel must be lowercase kebab-case, e.g. depends-on, supports, references",
            ));
        }
        let b = self.bundle()?;
        let f = self.require(&b, from)?;
        self.check_if_match(f)?;
        let t = self.target(&b, to)?;
        if matches!(&t, Target::Local(t) if t.id == f.id) {
            return Err(OkfError::usage("a memory cannot link to itself"));
        }
        let to_id = self.target_id(&t);
        // The same edge again is a no-op (an open one, for contradicts: a resolved contradiction
        // may be reopened).
        let exists = list_items(f.frontmatter.get("links")).iter().any(|l| {
            l.get("rel").and_then(Value::as_str) == Some(rel)
                && l.get("to").and_then(Value::as_str) == Some(to_id.as_str())
                && (rel != "contradicts"
                    || l.get("state").and_then(Value::as_str).unwrap_or("open") == "open")
        });
        if exists {
            return Ok(self.record(f));
        }
        let mut e = Map::new();
        e.insert("rel".into(), json!(rel));
        e.insert("to".into(), json!(to_id));
        if let Some(n) = note {
            e.insert("note".into(), json!(n));
        }
        e.insert("by".into(), json!(self.actor));
        e.insert("at".into(), json!(now.to_rfc3339()));
        if rel == "contradicts" {
            e.insert("state".into(), json!("open"));
        }
        self.add_link(f, &t, e)?;
        let id = Self::memory_id(f);
        let note = note.map(|n| format!(": {n}")).unwrap_or_default();
        if rel == "contradicts" {
            self.log(
                now,
                "Contradiction",
                &format!("`{id}` contradicts `{to_id}`{note}"),
            )?;
        } else {
            self.log(
                now,
                "Update",
                &format!(
                    "[{}]({}) {rel} `{to_id}` by {}{note}",
                    f.display_title(),
                    f.path,
                    self.actor
                ),
            )?;
        }
        self.reload(&f.path)
    }

    /// Record an open contradiction (AI-XF §6.5). Both memories stay intact.
    pub fn contradict(
        &self,
        a: &str,
        b_ref: &str,
        note: Option<&str>,
        now: Instant,
    ) -> Result<Record, OkfError> {
        self.write("contradict", |s| s.contradict_locked(a, b_ref, note, now))
    }

    fn contradict_locked(
        &self,
        a: &str,
        b_ref: &str,
        note: Option<&str>,
        now: Instant,
    ) -> Result<Record, OkfError> {
        // link_locked logs the Contradiction entry.
        self.link_locked(a, "contradicts", b_ref, note, now)
    }

    /// Resolve a contradiction declared on `a` (or on `b`).
    pub fn resolve(
        &self,
        a: &str,
        b_ref: &str,
        outcome: &str,
        by: &str,
        now: Instant,
    ) -> Result<Record, OkfError> {
        if !matches!(outcome, "superseded" | "reconciled" | "both-stand") {
            return Err(OkfError::usage(
                "outcome must be superseded, reconciled or both-stand",
            ));
        }
        self.write("resolve", |s| s.resolve_locked(a, b_ref, outcome, by, now))
    }

    fn resolve_locked(
        &self,
        a: &str,
        b_ref: &str,
        outcome: &str,
        by: &str,
        now: Instant,
    ) -> Result<Record, OkfError> {
        let b = self.bundle()?;
        let ca = self.require(&b, a)?;
        self.check_if_match(ca)?;
        let cb = self.target(&b, b_ref)?;
        let mut pairs = vec![(ca, self.target_id(&cb))];
        if let Target::Local(cb) = cb {
            pairs.push((cb, Self::memory_id(ca)));
        }
        // Both memories may declare the edge; resolve every declaration, then log once.
        let mut resolved: Vec<(&Concept, String)> = vec![];
        for (decl, other_id) in pairs {
            let mut links: Vec<Value> = list_items(decl.frontmatter.get("links"))
                .into_iter()
                .cloned()
                .collect();
            let mut hit = false;
            for l in links.iter_mut() {
                if l.get("rel").and_then(Value::as_str) == Some("contradicts")
                    && l.get("to").and_then(Value::as_str) == Some(other_id.as_str())
                {
                    l["state"] = json!("resolved");
                    l["resolved"] = json!({"by": by, "at": now.to_rfc3339(), "outcome": outcome});
                    hit = true;
                }
            }
            if hit {
                let doc = edit::set_key(&self.read_doc(decl)?, "links", &Value::Array(links))
                    .map_err(|e| OkfError::validation(e.to_string()))?;
                atomic_write(&self.root, &decl.path, &doc)?;
                resolved.push((decl, other_id));
            }
        }
        let Some((decl, other_id)) = resolved.first() else {
            return Err(OkfError::validation(format!(
                "no contradicts edge between {a} and {b_ref}"
            )));
        };
        self.log(
            now,
            "Resolution",
            &format!(
                "`{}` vs `{}`: {outcome} (by {by})",
                Self::memory_id(decl),
                other_id
            ),
        )?;
        self.reload(&decl.path)
    }

    /// Whether memory `from` has a `rel` edge to `to` (a memory here or a qualified ref).
    pub fn declares(&self, from: &str, rel: &str, to: &str) -> Result<bool, OkfError> {
        let b = self.bundle()?;
        let f = self.require(&b, from)?;
        let to = self.target_id(&self.target(&b, to)?);
        Ok(list_items(f.frontmatter.get("links")).iter().any(|l| {
            l.get("rel").and_then(Value::as_str) == Some(rel)
                && l.get("to").and_then(Value::as_str) == Some(to.as_str())
        }))
    }

    /// Retire a memory as a tombstone: `status: deprecated`, optional successor
    /// (`superseded_by` + `superseded-by`/`merged-into` edge), a log entry. Never deletes.
    pub fn forget(
        &self,
        r: &str,
        reason: Option<&str>,
        successor: Option<&str>,
        merged: bool,
        now: Instant,
    ) -> Result<Record, OkfError> {
        self.write("forget", |s| {
            s.forget_locked(r, reason, successor, merged, now)
        })
    }

    fn forget_locked(
        &self,
        r: &str,
        reason: Option<&str>,
        successor: Option<&str>,
        merged: bool,
        now: Instant,
    ) -> Result<Record, OkfError> {
        let b = self.bundle()?;
        let c = self.require(&b, r)?;
        self.check_if_match(c)?;
        if c.frontmatter.effective_status() == "deprecated" {
            // Retiring again is a no-op, unless it names a different successor.
            let recorded = |s: &str| -> Result<bool, OkfError> {
                let to = self.target_id(&self.target(&b, s)?);
                Ok(list_items(c.frontmatter.get("links")).iter().any(|l| {
                    matches!(
                        l.get("rel").and_then(Value::as_str),
                        Some("superseded-by" | "merged-into")
                    ) && l.get("to").and_then(Value::as_str) == Some(to.as_str())
                }))
            };
            return match successor {
                Some(s) if !recorded(s)? => Err(OkfError::usage(format!(
                    "memory {} is already retired; to name a successor now, memory_link it with rel superseded-by",
                    Self::memory_id(c)
                ))),
                _ => Ok(self.record(c)),
            };
        }
        let ed = |e: edit::EditError| OkfError::validation(e.to_string());
        let mut doc =
            edit::set_key(&self.read_doc(c)?, "status", &json!("deprecated")).map_err(ed)?;
        let mut note = format!(
            "> **Retired** {}{}.",
            now.to_date_string(),
            reason.map(|r| format!(": {r}")).unwrap_or_default()
        );
        if let Some(s) = successor {
            let t = self.target(&b, s)?;
            match &t {
                Target::Local(t) if t.id == c.id => {
                    return Err(OkfError::usage("a memory cannot succeed itself"));
                }
                // superseded_by is a path (AI-XF §6.6), so only a local successor sets it; a
                // successor in another bundle is named by the qualified edge alone.
                Target::Local(t) => {
                    doc = edit::set_key(
                        &doc,
                        "superseded_by",
                        &json!(relative_path(&c.path, &t.path)),
                    )
                    .map_err(ed)?;
                }
                Target::External(_) => {}
            }
            let mut links: Vec<Value> = list_items(c.frontmatter.get("links"))
                .into_iter()
                .cloned()
                .collect();
            links.push(json!({"rel": if merged { "merged-into" } else { "superseded-by" }, "to": self.target_id(&t), "by": self.actor, "at": now.to_rfc3339()}));
            doc = edit::set_key(&doc, "links", &Value::Array(links)).map_err(ed)?;
            note.push_str(&format!(" See {}.", self.target_md(&c.path, &t)));
        }
        doc = edit::set_body(&doc, &format!("{note}\n\n{}", c.body.trim())).map_err(ed)?;
        atomic_write(&self.root, &c.path, &doc)?;
        let word = if merged { "Merge" } else { "Deprecation" };
        self.log(
            now,
            word,
            &format!(
                "[{}]({}){}{}",
                c.display_title(),
                c.path,
                successor.map(|s| format!(" → `{s}`")).unwrap_or_default(),
                reason.map(|r| format!(": {r}")).unwrap_or_default()
            ),
        )?;
        self.reload(&c.path)
    }

    /// Retire memory `r` in favour of a copy written elsewhere (promotion), all under this
    /// bundle's lock: check `if_match` and that the memory is current, run `copy` (which writes
    /// the successor and returns it with its qualified ref), then tombstone the memory pointing
    /// at the successor. Nothing is written when a check or `copy` fails.
    pub fn retire_into<T>(
        &self,
        r: &str,
        reason: &str,
        now: Instant,
        copy: impl FnOnce(&Concept) -> Result<(T, String), OkfError>,
    ) -> Result<(T, Record), OkfError> {
        self.write("promote", |s| {
            let b = s.bundle()?;
            let c = s.require(&b, r)?;
            s.check_if_match(c)?;
            if !c.frontmatter.is_current() {
                return Err(OkfError::validation(format!(
                    "memory {} is {}; only current memories can be promoted",
                    Self::memory_id(c),
                    c.frontmatter.effective_status()
                ))
                .with_hint("promote its successor instead"));
            }
            let (out, successor) = copy(c)?;
            let rec = s.forget_locked(r, Some(reason), Some(&successor), false, now)?;
            Ok((out, rec))
        })
    }

    /// Open contradictions as `(declaring id, other id, note)`.
    pub fn open_contradictions(&self, b: &Bundle) -> Vec<Value> {
        let mut out = vec![];
        for c in &b.concepts {
            for l in list_items(c.frontmatter.get("links")) {
                if l.get("rel").and_then(Value::as_str) == Some("contradicts")
                    && l.get("state").and_then(Value::as_str).unwrap_or("open") == "open"
                {
                    out.push(json!({"from": Self::memory_id(c), "to": l.get("to"), "note": l.get("note"), "by": l.get("by"), "at": l.get("at")}));
                }
            }
        }
        out
    }

    /// A markdown digest for an agent's context window, within `budget` characters.
    pub fn context(
        &self,
        query: Option<&str>,
        budget: usize,
        now: Instant,
    ) -> Result<String, OkfError> {
        let b = self.bundle()?;
        let ns = self.namespace();
        let mut s = format!("# Memory context ({ns})\n\n");
        if let Some(d) = &b.metadata.description {
            s.push_str(d);
            s.push_str("\n\n");
        }
        s.push_str("Trust: human-reviewed > machine-confirmed > unverified. Recall with memory_recall; record conflicts with memory_contradict; retire with memory_forget.\n\n");
        let mut picked: Vec<&Concept> = match query {
            Some(q) if !q.trim().is_empty() => search::rank(
                &b,
                q,
                &search::Filters {
                    current: true,
                    ..Default::default()
                },
                now,
                25,
            )
            .iter()
            .filter_map(|h| b.get(&h.id))
            .filter(|c| self.view.admits(c))
            .collect(),
            _ => {
                let mut v: Vec<&Concept> = b
                    .concepts
                    .iter()
                    .filter(|c| c.frontmatter.is_current() && self.view.admits(c))
                    .collect();
                v.sort_by(|x, y| {
                    let k = |c: &Concept| {
                        (
                            std::cmp::Reverse(c.frontmatter.trust_tier()),
                            std::cmp::Reverse(
                                c.frontmatter.generated_at().map(|t| t.secs).unwrap_or(0),
                            ),
                        )
                    };
                    k(x).cmp(&k(y))
                });
                v
            }
        };
        picked.truncate(40);
        s.push_str(if query.is_some() {
            "## Relevant memories\n\n"
        } else {
            "## Memories\n\n"
        });
        for c in picked {
            let fm = &c.frontmatter;
            let mut line = format!(
                "- **{}** (`{}`, {}",
                c.display_title(),
                Self::memory_id(c),
                fm.trust_tier().as_str()
            );
            if fm.is_stale(now) {
                line.push_str(", stale");
            }
            line.push(')');
            let summary = fm.description().unwrap_or_else(|| snippet(&c.body, 160));
            if !summary.is_empty() {
                line.push_str(" — ");
                line.push_str(&summary);
            }
            line.push('\n');
            if s.len() + line.len() > budget.saturating_sub(400) {
                s.push_str("- …\n");
                break;
            }
            s.push_str(&line);
        }
        let open = self.open_contradictions(&b);
        if !open.is_empty() {
            s.push_str("\n## Open contradictions\n\n");
            for o in open.iter().take(10) {
                s.push_str(&format!(
                    "- `{}` ⟂ `{}`{}\n",
                    o["from"].as_str().unwrap_or(""),
                    o["to"].as_str().unwrap_or(""),
                    o["note"]
                        .as_str()
                        .map(|n| format!(": {n}"))
                        .unwrap_or_default()
                ));
            }
        }
        if let Ok(log) = std::fs::read_to_string(self.root.join("log.md")) {
            let recent = recent_log_entries(&log, 12);
            if !recent.is_empty() {
                s.push_str("\n## Recent activity\n\n");
                for (date, entries) in recent {
                    s.push_str(&format!("{date}:\n"));
                    for e in entries {
                        s.push_str(&format!("  {e}\n"));
                    }
                }
            }
        }
        if s.len() > budget {
            let mut cut = budget.min(s.len());
            while !s.is_char_boundary(cut) {
                cut -= 1;
            }
            s.truncate(cut);
            s.push_str("\n…\n");
        }
        Ok(s)
    }

    /// Health statistics.
    pub fn stats(&self, now: Instant) -> Result<Value, OkfError> {
        let b = self.bundle()?;
        let mut trust: BTreeMap<&str, usize> = BTreeMap::new();
        let mut status: BTreeMap<String, usize> = BTreeMap::new();
        let mut stale = 0;
        for c in &b.concepts {
            *trust
                .entry(c.frontmatter.trust_tier().as_str())
                .or_default() += 1;
            *status.entry(c.frontmatter.effective_status()).or_default() += 1;
            stale += usize::from(c.frontmatter.is_stale(now));
        }
        let mut words: BTreeMap<String, usize> = BTreeMap::new();
        if let Ok(log) = std::fs::read_to_string(self.root.join("log.md")) {
            for l in log.lines() {
                if let Some(rest) = l.strip_prefix("* **")
                    && let Some((w, _)) = rest.split_once("**")
                {
                    *words.entry(w.to_string()).or_default() += 1;
                }
            }
        }
        let creations = *words.get("Creation").unwrap_or(&0) as f64;
        let updates = *words.get("Update").unwrap_or(&0) as f64;
        Ok(json!({
            "namespace": self.namespace(),
            "memories": b.concepts.len(),
            "trust": trust,
            "status": status,
            "stale": stale,
            "open_contradictions": self.open_contradictions(&b).len(),
            "log": words,
            "update_creation_ratio": if creations > 0.0 { (updates / creations * 100.0).round() / 100.0 } else { 0.0 },
        }))
    }
}

/// The newest `n` entries of a `log.md`, newest first, grouped by date. [`append_log`] keeps
/// dates newest first but entries within a date oldest first.
pub fn recent_log_entries(log: &str, n: usize) -> Vec<(&str, Vec<&str>)> {
    let mut groups: Vec<(&str, Vec<&str>)> = vec![];
    for l in log.lines() {
        if let Some(d) = l.strip_prefix("## ") {
            groups.push((d.trim(), vec![]));
        } else if l.starts_with("* ")
            && let Some(g) = groups.last_mut()
        {
            g.1.push(l);
        }
    }
    let mut left = n;
    let mut out = vec![];
    for (date, entries) in groups {
        if left == 0 {
            break;
        }
        let newest: Vec<&str> = entries.into_iter().rev().take(left).collect();
        if !newest.is_empty() {
            left -= newest.len();
            out.push((date, newest));
        }
    }
    out
}

/// Split a body at its `## Related` section (typed-link mirrors), wherever it is.
pub fn split_related(body: &str) -> (&str, Option<&str>) {
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        if line.trim_end() == "## Related" {
            return (&body[..offset], Some(&body[offset..]));
        }
        offset += line.len();
    }
    (body, None)
}

fn join_related(prose: &str, related: Option<&str>) -> String {
    match related {
        Some(r) if prose.trim().is_empty() => r.trim_end().to_string() + "\n",
        Some(r) => format!("{}\n\n{}\n", prose.trim_end(), r.trim_end()),
        None => prose.to_string(),
    }
}

/// `now`, moved to one second after the latest verification when that is not earlier.
fn bump_after_verifications(c: &Concept, now: Instant) -> Instant {
    let latest = c
        .frontmatter
        .verified()
        .iter()
        .filter_map(|v| {
            v.at.as_deref()
                .and_then(|a| Instant::parse_okf(a).ok())
                .map(|(t, _)| t)
        })
        .max();
    match latest {
        Some(l) if l.secs >= now.secs => Instant::from_secs(l.secs + 1),
        _ => Instant::from_secs(now.secs),
    }
}

/// Relative path from one bundle file to another (`a/b.md`, `a/c/d.md` → `c/d.md`).
pub fn relative_path(from: &str, to: &str) -> String {
    let fd: Vec<&str> = paths::dir_of(from)
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let td: Vec<&str> = to.split('/').collect();
    let common = fd.iter().zip(td.iter()).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = std::iter::repeat_n("..".to_string(), fd.len() - common).collect();
    parts.extend(td[common..].iter().map(|s| s.to_string()));
    let p = parts.join("/");
    percent_encode_spaces(&p)
}

fn percent_encode_spaces(p: &str) -> String {
    p.replace(' ', "%20")
}

fn snippet(body: &str, n: usize) -> String {
    let (body, _) = split_related(body);
    let text: String = body
        .lines()
        .filter(|l| {
            !l.trim().is_empty()
                && !l.starts_with('#')
                && !l.starts_with("[^")
                && !l.starts_with('>')
        })
        .collect::<Vec<_>>()
        .join(" ");
    let text = text
        .split_whitespace()
        .filter(|w| !(w.starts_with("[^") && w.ends_with(']')))
        .collect::<Vec<_>>()
        .join(" ");
    let text = text.split("[^").next().unwrap_or("").trim().to_string();
    if text.chars().count() <= n {
        return text;
    }
    let cut: String = text.chars().take(n).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_and_paths() {
        assert_eq!(
            slugify("Sub-200 ms voice replies need on-device processing!"),
            "sub-200-ms-voice-replies-need-on-device-processing"
        );
        assert_eq!(slugify("///"), "memory");
        assert_eq!(relative_path("memories/a.md", "memories/b.md"), "b.md");
        assert_eq!(
            relative_path("memories/a.md", "tables/x y.md"),
            "../tables/x%20y.md"
        );
        assert_eq!(relative_path("a.md", "memories/b.md"), "memories/b.md");
    }

    #[test]
    fn related_split() {
        assert_eq!(
            split_related("## Related\n\n- a\n"),
            ("", Some("## Related\n\n- a\n"))
        );
        assert_eq!(
            split_related("x\n\n## Related\n- a\n"),
            ("x\n\n", Some("## Related\n- a\n"))
        );
        assert_eq!(
            join_related("new", Some("## Related\n- a\n")),
            "new\n\n## Related\n- a\n"
        );
    }

    #[test]
    fn recent_activity_lists_the_latest_entries_first() {
        let mut log = append_log("", "2026-07-01", "Creation", "old");
        for i in 0..14 {
            log = append_log(&log, "2026-07-02", "Creation", &format!("c{i}"));
        }
        log = append_log(&log, "2026-07-02", "Deprecation", "latest");
        let r = recent_log_entries(&log, 12);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].0, "2026-07-02");
        assert_eq!(r[0].1[0], "* **Deprecation**: latest");
        assert_eq!(r[0].1[1], "* **Creation**: c13");
        assert_eq!(r[0].1.len(), 12);
        let r = recent_log_entries(&log, 20);
        assert_eq!(r[1], ("2026-07-01", vec!["* **Creation**: old"]));
    }

    #[test]
    fn log_append_keeps_history() {
        let l = append_log("", "2026-07-01", "Creation", "x");
        assert_eq!(
            l,
            "# Directory Update Log\n\n## 2026-07-01\n* **Creation**: x\n"
        );
        let l = append_log(&l, "2026-07-01", "Update", "y");
        assert_eq!(
            l,
            "# Directory Update Log\n\n## 2026-07-01\n* **Creation**: x\n* **Update**: y\n"
        );
        let l = append_log(&l, "2026-07-02", "Gap", "z");
        assert!(l.starts_with("# Directory Update Log\n\n## 2026-07-02\n* **Gap**: z\n\n## 2026-07-01\n* **Creation**: x\n* **Update**: y\n"), "{l}");
    }
}
