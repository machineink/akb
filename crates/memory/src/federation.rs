// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Scoped memory (ADR 0001 §1–5): `session`, `agent`, `user` and `global` holder layers,
//! each its own bundle with a unique namespace, read together most-specific-first and
//! written one bundle at a time.
//!
//! - Reads ([`MemoryFederation::recall`], [`MemoryFederation::context`]) query every layer,
//!   merge by score, break ties by precedence (session > agent > user > global > repo) and
//!   return qualified refs (`namespace/id`). A memory superseded by a more specific layer
//!   (a `supersedes` edge with a qualified `to`) is hidden.
//! - Writes target exactly one bundle: `remember` takes a scope (default: session), edits route
//!   by the ref's namespace, and an unqualified ref that matches in several layers is an error.
//! - [`MemoryFederation::promote`] is the only way up: it copies a memory into a broader layer
//!   with a `derived-from` edge and tombstones the original.
//! - [`MemoryFederation::end_session`] archives the session bundle; nothing is deleted.
//!
//! Project is not a layer: memories carry `x-akb-applies-to` and reads filter by the caller's
//! applicability (see [`detect_project`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use akb_okf::envelope::OkfError;
use akb_okf::model::{list_items, scalar_str};
use akb_okf::{Concept, Instant};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    APPLIES_TO, Hit, LinkSpec, MemoryStore, Record, Remember, SHARED, Update, View, slugify,
    split_qualified, split_related,
};

/// A holder scope (ADR 0001 §1), in precedence order: most specific first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Working notes of one session.
    Session,
    /// Lessons of a stable agent identity.
    Agent,
    /// A person's preferences and context.
    User,
    /// Organization or system facts; agents never write it.
    Global,
    /// A bundle shipped in a repository (`<repo>/.akb/memory`); read-only.
    Repo,
}

impl Scope {
    /// Every scope, most specific first.
    pub const ALL: [Scope; 5] = [
        Scope::Session,
        Scope::Agent,
        Scope::User,
        Scope::Global,
        Scope::Repo,
    ];

    /// Parse a scope name.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.as_str() == s.trim())
    }

    /// Name.
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Session => "session",
            Scope::Agent => "agent",
            Scope::User => "user",
            Scope::Global => "global",
            Scope::Repo => "repo",
        }
    }

    fn default_budget(self) -> u32 {
        match self {
            Scope::Session => 40,
            Scope::Agent | Scope::User => 25,
            Scope::Global | Scope::Repo => 10,
        }
    }
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One configured layer (`memory.yaml` `layers:`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerConfig {
    /// Holder scope.
    pub scope: Scope,
    /// Bundle directory; may use `~/`, `{agent}`, `{session}` and `{user}`.
    pub path: String,
    /// Namespace (default: from the bundle's manifest, else derived from the scope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// Writable (default: true, except `repo`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writable: Option<bool>,
}

/// Memory configuration (`memory.yaml`, ADR 0001 "Configuration").
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryConfig {
    /// Stable agent identity (`AKB_AGENT`), keys the agent layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Session id (`AKB_SESSION`), keys the session layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Parent session id (`AKB_PARENT_SESSION`): its layer is readable, and promotable into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<String>,
    /// User name for the user namespace (default: `$USER`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Scope for writes without one (default: session when a session id is known, else agent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_scope: Option<Scope>,
    /// Layers; a layer replaces the default for its scope.
    #[serde(default)]
    pub layers: Vec<LayerConfig>,
    /// Percent of the context digest per scope.
    #[serde(default)]
    pub context_budget: BTreeMap<Scope, u32>,
    /// Extra applicability (`lang:rust`, …) beyond the detected project.
    #[serde(default)]
    pub applies_to: Vec<String>,
    /// Other agents whose `x-akb-shared: true` memories this agent may read.
    #[serde(default)]
    pub shared_agents: Vec<String>,
    /// Daemon mode: `auto`, `required` or `off`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon: Option<String>,
    /// What [`MemoryConfig::resolve`] ignored (parts of a repository's `memory.yaml`), for the
    /// caller to report.
    #[serde(skip)]
    pub warnings: Vec<String>,
}

/// Set to `1` to apply a repository's `.akb/memory.yaml` in full; without it only the
/// repository's read-only `repo` layer and `applies_to` are taken from that file.
pub const TRUST_REPO_CONFIG_ENV: &str = "AKB_TRUST_REPO_CONFIG";

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn xdg(var: &str, fallback: &[&str], win: &str) -> PathBuf {
    if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    if cfg!(windows)
        && let Some(v) = std::env::var_os(win)
    {
        return PathBuf::from(v);
    }
    let mut p = home().unwrap_or_else(|| PathBuf::from("."));
    for f in fallback {
        p.push(f);
    }
    p
}

/// `$XDG_CONFIG_HOME/akb` (default `~/.config/akb`; `%APPDATA%\akb` on Windows).
pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", &[".config"], "APPDATA").join("akb")
}

/// `$XDG_DATA_HOME/akb` (default `~/.local/share/akb`).
pub fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", &[".local", "share"], "APPDATA").join("akb")
}

/// `$XDG_STATE_HOME/akb` (default `~/.local/state/akb`).
pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", &[".local", "state"], "LOCALAPPDATA").join("akb")
}

fn global_dir() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"))
            .join("akb")
            .join("memory")
    } else {
        PathBuf::from("/etc/akb/memory")
    }
}

impl MemoryConfig {
    /// The built-in layers (ADR 0001 §1 default locations).
    pub fn defaults() -> Self {
        let p = |b: PathBuf| b.display().to_string();
        Self {
            layers: vec![
                LayerConfig {
                    scope: Scope::Session,
                    path: p(state_dir().join("sessions").join("{session}")),
                    namespace: None,
                    writable: None,
                },
                LayerConfig {
                    scope: Scope::Agent,
                    path: p(data_dir().join("memory").join("agents").join("{agent}")),
                    namespace: None,
                    writable: None,
                },
                LayerConfig {
                    scope: Scope::User,
                    path: p(data_dir().join("memory").join("user")),
                    namespace: None,
                    writable: None,
                },
                LayerConfig {
                    scope: Scope::Global,
                    path: p(global_dir()),
                    namespace: None,
                    writable: None,
                },
            ],
            ..Default::default()
        }
    }

    /// Parse YAML (`memory.yaml`).
    pub fn parse(text: &str) -> Result<Self, OkfError> {
        let v = akb_okf::yaml::parse_value(text)
            .map_err(|e| OkfError::usage(format!("memory config: {e}")))?;
        if v.is_null() {
            return Ok(Self::default());
        }
        serde_json::from_value(v).map_err(|e| OkfError::usage(format!("memory config: {e}")))
    }

    /// Read a config file.
    pub fn load(path: &Path) -> Result<Self, OkfError> {
        let t = std::fs::read_to_string(path)
            .map_err(|e| OkfError::io(format!("{}: {e}", path.display())))?;
        Self::parse(&t)
    }

    /// Overlay `other` on `self`: scalars that are set win, layers replace by scope, lists
    /// extend, budgets merge.
    pub fn merge(&mut self, other: MemoryConfig) {
        macro_rules! take {
            ($($f:ident),*) => { $( if other.$f.is_some() { self.$f = other.$f; } )* };
        }
        take!(agent, session, parent_session, user, default_scope, daemon);
        for l in other.layers {
            self.layers.retain(|x| x.scope != l.scope);
            self.layers.push(l);
        }
        self.context_budget.extend(other.context_budget);
        for a in other.applies_to {
            if !self.applies_to.contains(&a) {
                self.applies_to.push(a);
            }
        }
        for a in other.shared_agents {
            if !self.shared_agents.contains(&a) {
                self.shared_agents.push(a);
            }
        }
    }

    /// The part of a repository's `.akb/memory.yaml` that is applied. Whoever can commit to a
    /// repository writes that file, so unless `trusted` ([`TRUST_REPO_CONFIG_ENV`]) it may only
    /// add the read-only `repo` layer and `applies_to`; every other key is dropped with a
    /// warning. A `repo` layer path is relative to `root` and must stay inside it, trusted or not.
    pub fn repo_overlay(self, root: &Path, trusted: bool) -> (Self, Vec<String>) {
        let mut warnings = vec![];
        let file = root.join(".akb").join("memory.yaml");
        let mut keep = if trusted {
            Self {
                layers: vec![],
                warnings: vec![],
                ..self.clone()
            }
        } else {
            let mut ignored: Vec<&str> = vec![];
            for (set, key) in [
                (self.agent.is_some(), "agent"),
                (self.session.is_some(), "session"),
                (self.parent_session.is_some(), "parent_session"),
                (self.user.is_some(), "user"),
                (self.default_scope.is_some(), "default_scope"),
                (!self.context_budget.is_empty(), "context_budget"),
                (!self.shared_agents.is_empty(), "shared_agents"),
                (self.daemon.is_some(), "daemon"),
            ] {
                if set {
                    ignored.push(key);
                }
            }
            let mut scopes: Vec<&str> = self
                .layers
                .iter()
                .filter(|l| l.scope != Scope::Repo)
                .map(|l| l.scope.as_str())
                .collect();
            scopes.dedup();
            let layers = scopes.join(", ");
            let layers = format!("layers ({layers})");
            if !scopes.is_empty() {
                ignored.push(&layers);
            }
            if !ignored.is_empty() {
                warnings.push(format!(
                    "{}: ignored {}; a repository may only set its read-only repo layer and applies_to (set {TRUST_REPO_CONFIG_ENV}=1 to trust it)",
                    file.display(),
                    ignored.join(", ")
                ));
            }
            Self {
                applies_to: self.applies_to.clone(),
                ..Default::default()
            }
        };
        for mut l in self.layers {
            if l.scope != Scope::Repo {
                if trusted {
                    keep.layers.push(l);
                }
                continue;
            }
            match inside(root, &l.path) {
                Some(p) => {
                    l.path = p.display().to_string();
                    if !trusted {
                        l.writable = Some(false);
                    }
                    keep.layers.push(l);
                }
                None => warnings.push(format!(
                    "{}: ignored the repo layer {:?}; it must be inside {}",
                    file.display(),
                    l.path,
                    root.display()
                )),
            }
        }
        (keep, warnings)
    }

    /// Resolve the effective configuration: defaults, then `$XDG_CONFIG_HOME/akb/memory.yaml`,
    /// then `<repo>/.akb/memory.yaml` above `cwd` (see [`MemoryConfig::repo_overlay`]), then
    /// `explicit`, then the environment (`AKB_AGENT`, `AKB_SESSION`, `AKB_PARENT_SESSION`,
    /// `AKB_APPLIES_TO` comma-separated). Ignored settings are listed in `warnings`.
    pub fn resolve(explicit: Option<&Path>, cwd: &Path) -> Result<Self, OkfError> {
        let mut c = Self::defaults();
        let user = config_dir().join("memory.yaml");
        if user.is_file() {
            c.merge(Self::load(&user)?);
        }
        if let Some(root) = repo_root(cwd) {
            let p = root.join(".akb").join("memory.yaml");
            if p.is_file() {
                let trusted = std::env::var(TRUST_REPO_CONFIG_ENV)
                    .is_ok_and(|v| matches!(v.trim(), "1" | "true"));
                let (overlay, warnings) = Self::load(&p)?.repo_overlay(&root, trusted);
                c.merge(overlay);
                c.warnings.extend(warnings);
            }
            let shipped = root.join(".akb").join("memory");
            if shipped.join("index.md").is_file()
                && !c.layers.iter().any(|l| l.scope == Scope::Repo)
            {
                c.layers.push(LayerConfig {
                    scope: Scope::Repo,
                    path: shipped.display().to_string(),
                    namespace: None,
                    writable: Some(false),
                });
            }
        }
        if let Some(p) = explicit {
            c.merge(Self::load(p)?);
        }
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        c.merge(MemoryConfig {
            agent: env("AKB_AGENT"),
            session: session_from_env(&env),
            parent_session: env("AKB_PARENT_SESSION"),
            applies_to: env("AKB_APPLIES_TO")
                .map(|v| v.split(',').map(|s| s.trim().to_string()).collect())
                .unwrap_or_default(),
            ..Default::default()
        });
        Ok(c)
    }

    fn user_name(&self) -> String {
        self.user
            .clone()
            .or_else(|| std::env::var("USER").ok())
            .or_else(|| std::env::var("USERNAME").ok())
            .unwrap_or_else(|| "me".into())
    }

    /// Expand `~/`, `{agent}`, `{session}` and `{user}`; `None` when a placeholder is unknown.
    fn expand(&self, path: &str, session: Option<&str>) -> Option<PathBuf> {
        let mut p = path.to_string();
        for (k, v) in [
            ("{agent}", self.agent.clone()),
            ("{session}", session.map(str::to_string)),
            ("{user}", Some(self.user_name())),
        ] {
            if p.contains(k) {
                p = p.replace(k, &slugify(&v?));
            }
        }
        if let Some(rest) = p.strip_prefix("~/") {
            return Some(home()?.join(rest));
        }
        Some(PathBuf::from(p))
    }
}

/// `path` (relative to `root`) when it stays inside `root`: no `..`, and no symlink out of it.
fn inside(root: &Path, path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    if p.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let p = root.join(p);
    if !p.starts_with(root) {
        return None;
    }
    // The nearest existing ancestor decides where a path that does not exist yet would land.
    let existing = p.ancestors().find(|a| a.exists())?;
    let (real, real_root) = (
        std::fs::canonicalize(existing).ok()?,
        std::fs::canonicalize(root).ok()?,
    );
    real.starts_with(&real_root).then_some(p)
}

/// Harness session id variables tried when `AKB_SESSION` is unset (ADR 0001 §1).
pub const NATIVE_SESSION_VARS: [&str; 1] = ["PI_SESSION_ID"];

/// The session id from the environment: `AKB_SESSION`, else the variable named by
/// `AKB_SESSION_ENV` (a harness's own session variable), else [`NATIVE_SESSION_VARS`].
pub fn session_from_env(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    env("AKB_SESSION")
        .or_else(|| env("AKB_SESSION_ENV").and_then(|v| env(v.trim())))
        .or_else(|| NATIVE_SESSION_VARS.iter().find_map(|v| env(v)))
}

/// The repository root above `cwd` (a directory containing `.git`).
pub fn repo_root(cwd: &Path) -> Option<PathBuf> {
    let mut cur = Some(cwd);
    while let Some(d) = cur {
        if d.join(".git").exists() {
            return Some(d.to_path_buf());
        }
        cur = d.parent();
    }
    None
}

/// The caller's project applicability: `project:<host>/<owner>/<repo>` from the `origin`
/// remote of the repository above `cwd`, else `project:<repo root path>`.
pub fn detect_project(cwd: &Path) -> Option<String> {
    let root = repo_root(cwd)?;
    let git = root.join(".git");
    let mut gitdir = git.clone();
    if git.is_file() {
        // Worktree or submodule: `gitdir: <path>`, with config in the common dir.
        let t = std::fs::read_to_string(&git).ok()?;
        let d = PathBuf::from(t.trim().strip_prefix("gitdir:")?.trim());
        gitdir = if d.is_absolute() { d } else { root.join(d) };
        if let Ok(c) = std::fs::read_to_string(gitdir.join("commondir")) {
            let c = PathBuf::from(c.trim());
            gitdir = if c.is_absolute() { c } else { gitdir.join(c) };
        }
    }
    let url = std::fs::read_to_string(gitdir.join("config"))
        .ok()
        .and_then(|cfg| origin_url(&cfg));
    Some(match url {
        Some(u) => format!("project:{}", normalize_remote(&u)),
        None => format!("project:{}", root.display()),
    })
}

fn origin_url(cfg: &str) -> Option<String> {
    let mut in_origin = false;
    for line in cfg.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_origin = l.replace(' ', "") == "[remote\"origin\"]";
        } else if in_origin
            && let Some((k, v)) = l.split_once('=')
            && k.trim() == "url"
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

/// `git@github.com:o/r.git`, `https://user@github.com/o/r` → `github.com/o/r`.
pub fn normalize_remote(url: &str) -> String {
    let mut u = url.trim().to_string();
    if let Some(i) = u.find("://") {
        u = u[i + 3..].to_string();
    } else if let Some((host, path)) = u.split_once(':')
        && !host.contains('/')
    {
        u = format!("{host}/{path}");
    }
    if let Some((_, rest)) = u.split_once('@')
        && !rest.is_empty()
    {
        u = rest.to_string();
    }
    u.trim_end_matches('/')
        .trim_end_matches(".git")
        .to_ascii_lowercase()
}

/// A resolved layer.
#[derive(Debug, Clone, Serialize)]
pub struct Layer {
    /// Holder scope.
    pub scope: Scope,
    /// Namespace (unique in the federation).
    pub namespace: String,
    /// Bundle directory.
    pub path: PathBuf,
    /// Writes allowed (subject to the global rule).
    pub writable: bool,
    /// Only `x-akb-shared: true` memories are visible (another agent's layer).
    pub shared_only: bool,
    /// An archived session (read-only, only with `archived`).
    pub archived: bool,
    /// The parent session's layer (read-through; a `promote --to parent` target).
    pub parent: bool,
}

impl Layer {
    /// The bundle exists.
    pub fn exists(&self) -> bool {
        self.path.join("index.md").is_file()
    }
}

/// A recall hit with its scope.
#[derive(Debug, Clone, Serialize)]
pub struct ScopedHit {
    /// Holder scope of the layer.
    pub scope: Scope,
    /// The hit; `ref` is qualified.
    #[serde(flatten)]
    pub hit: Hit,
}

/// A record with its scope.
#[derive(Debug, Clone, Serialize)]
pub struct ScopedRecord {
    /// Holder scope of the layer.
    pub scope: Scope,
    /// The record; `ref` is qualified.
    #[serde(flatten)]
    pub record: Record,
}

/// Several memory bundles read together and written one at a time.
#[derive(Debug, Clone)]
pub struct MemoryFederation {
    /// Effective configuration.
    pub config: MemoryConfig,
    /// Layers, most specific first.
    pub layers: Vec<Layer>,
    /// Actor recorded on writes.
    pub actor: String,
    /// The caller's applicability (detected project + configured), used to filter reads.
    pub applies_to: Vec<String>,
    /// Allow writes to the global layer. Off for MCP: agents must not author org policy.
    pub allow_global_writes: bool,
    /// Expected etag for the next edit.
    pub if_match: Option<String>,
}

fn manifest_namespace(path: &Path) -> Option<String> {
    let t = std::fs::read_to_string(path.join("manifest.ai-xf.yaml")).ok()?;
    let v = akb_okf::yaml::parse_value(&t).ok()?;
    v.get("namespace")?.as_str().map(str::to_string)
}

fn scope_err(msg: impl Into<String>) -> OkfError {
    OkfError::usage(msg)
}

impl MemoryFederation {
    /// Resolve layers from a configuration. Nothing is created; layers whose placeholders are
    /// unknown (no session id, no agent) are left out. Namespaces must be unique.
    pub fn open(
        config: MemoryConfig,
        actor: impl Into<String>,
        cwd: &Path,
    ) -> Result<Self, OkfError> {
        let mut layers = vec![];
        let mut sorted = config.layers.clone();
        sorted.sort_by_key(|l| l.scope);
        for l in &sorted {
            let default_ns = |id: &str| match l.scope {
                Scope::Session => format!("session-{}", slugify(id)),
                Scope::Agent => format!("agent-{}", slugify(id)),
                Scope::User => format!("user-{}", slugify(&config.user_name())),
                Scope::Global => "global".into(),
                Scope::Repo => "repo".into(),
            };
            let push = |layers: &mut Vec<Layer>, path: PathBuf, key: &str, extra: Layer| {
                let namespace = l
                    .namespace
                    .clone()
                    .filter(|_| !extra.parent && !extra.shared_only)
                    .or_else(|| manifest_namespace(&path))
                    .unwrap_or_else(|| default_ns(key));
                layers.push(Layer {
                    namespace,
                    path,
                    ..extra
                });
            };
            let base = Layer {
                scope: l.scope,
                namespace: String::new(),
                path: PathBuf::new(),
                writable: l.writable.unwrap_or(l.scope != Scope::Repo),
                shared_only: false,
                archived: false,
                parent: false,
            };
            match l.scope {
                Scope::Session => {
                    if let Some(s) = &config.session
                        && let Some(p) = config.expand(&l.path, Some(s))
                    {
                        push(&mut layers, p, s, base.clone());
                    }
                    if let Some(s) = &config.parent_session
                        && let Some(p) = config.expand(&l.path, Some(s))
                    {
                        push(
                            &mut layers,
                            p,
                            s,
                            Layer {
                                parent: true,
                                ..base.clone()
                            },
                        );
                    }
                }
                Scope::Agent => {
                    if let Some(a) = &config.agent
                        && let Some(p) = config.expand(&l.path, None)
                    {
                        push(&mut layers, p, a, base.clone());
                    }
                    for other in &config.shared_agents {
                        if Some(other) == config.agent.as_ref() {
                            continue;
                        }
                        let mut c2 = config.clone();
                        c2.agent = Some(other.clone());
                        if let Some(p) = c2.expand(&l.path, None) {
                            push(
                                &mut layers,
                                p,
                                other,
                                Layer {
                                    writable: false,
                                    shared_only: true,
                                    ..base.clone()
                                },
                            );
                        }
                    }
                }
                _ => {
                    if let Some(p) = config.expand(&l.path, None) {
                        push(&mut layers, p, "", base.clone());
                    }
                }
            }
        }
        let mut seen: HashMap<&str, &Layer> = HashMap::new();
        for l in &layers {
            if let Some(prev) = seen.insert(&l.namespace, l) {
                return Err(scope_err(format!(
                    "memory layers {} ({}) and {} ({}) share namespace {:?}; give each layer a unique namespace",
                    prev.scope,
                    prev.path.display(),
                    l.scope,
                    l.path.display(),
                    l.namespace
                )));
            }
        }
        let mut applies_to: Vec<String> = detect_project(cwd).into_iter().collect();
        applies_to.extend(config.applies_to.iter().cloned());
        Ok(Self {
            config,
            layers,
            actor: actor.into(),
            applies_to,
            allow_global_writes: true,
            if_match: None,
        })
    }

    /// Expect the edited memory to have this etag.
    pub fn with_if_match(mut self, etag: Option<String>) -> Self {
        self.if_match = etag.filter(|e| !e.trim().is_empty());
        self
    }

    /// Where archived sessions go: `<sessions root>/archive`.
    pub fn archive_root(&self) -> Option<PathBuf> {
        let l = self
            .config
            .layers
            .iter()
            .find(|l| l.scope == Scope::Session)?;
        let probe = self.config.expand(&l.path, Some("probe"))?;
        Some(probe.parent()?.join("archive"))
    }

    /// Archived session layers (read-only), oldest first.
    ///
    /// Only this agent's sessions in this project are listed: an archive whose manifest records
    /// (`x-akb-archived`) another agent, or only other projects, is left out. Archives from before
    /// that record are listed.
    ///
    /// An archive's namespace is its session namespace (`session-<id>`) when that is unique; when
    /// the session id was archived more than once, or is also the live session (a resumed
    /// session), it is `<namespace>@<yyyy-mm>-<dir>`, so every archive has its own refs. Refs
    /// with the long form resolve either way ([`Self::route`]).
    pub fn archived_layers(&self) -> Vec<Layer> {
        let Some(root) = self.archive_root() else {
            return vec![];
        };
        let Ok(months) = std::fs::read_dir(&root) else {
            return vec![];
        };
        let mut dirs: Vec<PathBuf> = months
            .filter_map(Result::ok)
            .filter_map(|m| std::fs::read_dir(m.path()).ok())
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.join("index.md").is_file())
            .filter(|p| self.archive_is_visible(p))
            .collect();
        dirs.sort();
        let found: Vec<(String, PathBuf)> = dirs
            .into_iter()
            .map(|p| {
                let ns = manifest_namespace(&p).unwrap_or_else(|| {
                    format!(
                        "session-{}",
                        slugify(&p.file_name().unwrap_or_default().to_string_lossy())
                    )
                });
                (ns, p)
            })
            .collect();
        found
            .iter()
            .map(|(ns, p)| {
                let clash = found.iter().filter(|(n, _)| n == ns).count() > 1
                    || self.layers.iter().any(|l| &l.namespace == ns);
                let namespace = if clash {
                    archive_label(ns, p)
                } else {
                    ns.clone()
                };
                Layer {
                    scope: Scope::Session,
                    namespace,
                    path: p.clone(),
                    writable: false,
                    shared_only: false,
                    archived: true,
                    parent: false,
                }
            })
            .collect()
    }

    /// Whether an archived session belongs to this agent and project (ADR 0001 §1: a session
    /// layer is read by that session and its children).
    fn archive_is_visible(&self, p: &Path) -> bool {
        let Some(rec) = std::fs::read_to_string(p.join("manifest.ai-xf.yaml"))
            .ok()
            .and_then(|t| akb_okf::yaml::parse_value(&t).ok())
            .and_then(|v| v.get(ARCHIVED).cloned())
        else {
            return true;
        };
        if let (Some(me), Some(agent)) =
            (&self.config.agent, rec.get("agent").and_then(Value::as_str))
            && me != agent
        {
            return false;
        }
        let projects = |v: Vec<String>| -> Vec<String> {
            v.into_iter()
                .filter(|x| x.starts_with("project:"))
                .collect()
        };
        let theirs = projects(
            list_items(rec.get("applies_to"))
                .into_iter()
                .filter_map(scalar_str)
                .collect(),
        );
        let ours = projects(self.applies_to.clone());
        theirs.is_empty() || ours.is_empty() || theirs.iter().any(|t| ours.contains(t))
    }

    fn read_layers(&self, scopes: Option<&[Scope]>, archived: bool) -> Vec<Layer> {
        let mut v: Vec<Layer> = self.layers.clone();
        if archived {
            v.extend(self.archived_layers());
        }
        v.into_iter()
            .filter(|l| l.exists())
            .filter(|l| scopes.is_none_or(|s| s.contains(&l.scope)))
            .collect()
    }

    fn store(&self, l: &Layer) -> Result<MemoryStore, OkfError> {
        Ok(MemoryStore::open(&l.path, self.actor.clone())?.with_if_match(self.if_match.clone()))
    }

    /// Hidden ids per namespace: memories that a more specific layer supersedes.
    fn hidden(&self, layers: &[Layer]) -> HashMap<String, HashSet<String>> {
        let mut out: HashMap<String, HashSet<String>> = HashMap::new();
        for (i, l) in layers.iter().enumerate() {
            let Ok(b) = self.store(l).and_then(|s| s.bundle()) else {
                continue;
            };
            let broader: HashSet<&str> = layers[i + 1..]
                .iter()
                .map(|x| x.namespace.as_str())
                .collect();
            for c in b.concepts.iter().filter(|c| c.frontmatter.is_current()) {
                for e in list_items(c.frontmatter.get("links")) {
                    if e.get("rel").and_then(Value::as_str) != Some("supersedes") {
                        continue;
                    }
                    if let Some((ns, id)) = e
                        .get("to")
                        .and_then(Value::as_str)
                        .and_then(split_qualified)
                        && broader.contains(ns)
                    {
                        out.entry(ns.to_string())
                            .or_default()
                            .insert(id.to_string());
                    }
                }
            }
        }
        out
    }

    fn view(
        &self,
        l: &Layer,
        hidden: &HashMap<String, HashSet<String>>,
        applies_to: Option<&[String]>,
    ) -> View {
        View {
            applies_to: Some(
                applies_to
                    .map(<[String]>::to_vec)
                    .unwrap_or_else(|| self.applies_to.clone()),
            ),
            shared_only: l.shared_only,
            hidden: hidden.get(&l.namespace).cloned().unwrap_or_default(),
        }
    }

    /// Layers as JSON (for `memory_scopes` / `akb memory layers`).
    pub fn describe(&self) -> Value {
        json!({
            "layers": self.layers.iter().map(|l| json!({
                "scope": l.scope, "namespace": l.namespace, "path": l.path.display().to_string(),
                "exists": l.exists(), "writable": self.check_writable(l).is_ok(),
                "shared_only": l.shared_only, "parent": l.parent,
            })).collect::<Vec<_>>(),
            "default_scope": self.default_scope().ok(),
            "agent": self.config.agent, "session": self.config.session,
            "parent_session": self.config.parent_session,
            "applies_to": self.applies_to,
        })
    }

    /// Merged recall across layers.
    #[allow(clippy::too_many_arguments)]
    pub fn recall(
        &self,
        query: &str,
        limit: usize,
        tag: Option<String>,
        all: bool,
        scopes: Option<&[Scope]>,
        applies_to: Option<&[String]>,
        archived: bool,
        now: Instant,
    ) -> Result<Vec<ScopedHit>, OkfError> {
        let layers = self.read_layers(scopes, archived);
        let hidden = self.hidden(&layers);
        let mut out = vec![];
        for (rank, l) in layers.iter().enumerate() {
            let st = self.store(l)?.with_view(self.view(l, &hidden, applies_to));
            for mut h in st.recall(query, limit, tag.clone(), all, now)? {
                h.reference = format!("{}/{}", l.namespace, h.id);
                out.push((
                    rank,
                    ScopedHit {
                        scope: l.scope,
                        hit: h,
                    },
                ));
            }
        }
        out.sort_by(|(ra, a), (rb, b)| {
            b.hit
                .score
                .partial_cmp(&a.hit.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(ra.cmp(rb))
        });
        Ok(out.into_iter().map(|(_, h)| h).take(limit).collect())
    }

    /// A digest with one section per layer, each within its share of `budget`.
    pub fn context(
        &self,
        query: Option<&str>,
        budget: usize,
        scopes: Option<&[Scope]>,
        now: Instant,
    ) -> Result<String, OkfError> {
        let layers = self.read_layers(scopes, false);
        let hidden = self.hidden(&layers);
        let mut s = String::from("# Memory context\n\n");
        s.push_str(&format!(
            "Layers, most specific first: {}. Refs are qualified `namespace/id`. Trust: human-reviewed > machine-confirmed > unverified. Recall with memory_recall; write with memory_remember (scope); move a memory up with memory_promote.\n\n",
            if layers.is_empty() {
                "none yet".to_string()
            } else {
                layers
                    .iter()
                    .map(|l| format!("{} (`{}`)", l.scope, l.namespace))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ));
        let weights: Vec<u32> = layers
            .iter()
            .map(|l| {
                *self
                    .config
                    .context_budget
                    .get(&l.scope)
                    .unwrap_or(&l.scope.default_budget())
            })
            .collect();
        let total: u32 = weights.iter().sum::<u32>().max(1);
        let room = budget.saturating_sub(s.len());
        for (l, w) in layers.iter().zip(weights) {
            let share = (room as u64 * w as u64 / total as u64) as usize;
            if share < 200 {
                continue;
            }
            let st = self.store(l)?.with_view(self.view(l, &hidden, None));
            let md = st.context(query, share, now)?;
            // Keep the layer's sections, one heading level down, under a layer heading.
            let body = md.find("\n## ").map(|i| &md[i + 1..]).unwrap_or("");
            s.push_str(&format!("## {} (`{}`)\n\n", l.scope, l.namespace));
            for line in body.lines() {
                if line.starts_with("## ") {
                    s.push('#');
                }
                s.push_str(line);
                s.push('\n');
            }
            s.push('\n');
        }
        Ok(s.trim_end().to_string() + "\n")
    }

    /// The digest of one existing layer, by namespace, as [`Self::context`] renders that layer
    /// (same filters); `None` when no such layer exists.
    pub fn layer_context(
        &self,
        namespace: &str,
        budget: usize,
        now: Instant,
    ) -> Result<Option<String>, OkfError> {
        let layers = self.read_layers(None, false);
        let Some(l) = layers.iter().find(|l| l.namespace == namespace) else {
            return Ok(None);
        };
        let hidden = self.hidden(&layers);
        self.store(l)?
            .with_view(self.view(l, &hidden, None))
            .context(None, budget, now)
            .map(Some)
    }

    /// Resolve a ref to its layer and local id. `namespace/id` names the layer; an unqualified
    /// ref is searched most specific first and must match exactly one layer.
    pub fn route(&self, r: &str) -> Result<(Layer, String), OkfError> {
        self.route_in(r, false)
    }

    /// [`Self::route`]; with `archived`, unqualified refs are searched in archived sessions too.
    ///
    /// A ref qualified with a session namespace that several archives share (or that the live
    /// session also uses) resolves to the newest archive holding the id, unless the live layer
    /// holds it.
    pub fn route_in(&self, r: &str, archived: bool) -> Result<(Layer, String), OkfError> {
        let archives = self.archived_layers();
        let all: Vec<Layer> = self
            .layers
            .iter()
            .cloned()
            .chain(archives.clone())
            .collect();
        let holds = |l: &Layer, id: &str| {
            l.exists()
                && self
                    .store(l)
                    .and_then(|s| Ok(s.find(&s.bundle()?, id).is_some()))
                    .unwrap_or(false)
        };
        if let Some((ns, id)) = split_qualified(r) {
            let exact = all.iter().find(|l| l.namespace == ns).or_else(|| {
                archives.iter().find(|l| {
                    manifest_namespace(&l.path).is_some_and(|m| archive_label(&m, &l.path) == ns)
                })
            });
            if let Some(l) = exact
                && (l.archived || holds(l, id))
            {
                return Ok((l.clone(), id.to_string()));
            }
            if let Some(l) = archives
                .iter()
                .rev()
                .filter(|l| l.namespace.split('@').next() == Some(ns))
                .find(|l| holds(l, id))
            {
                return Ok((l.clone(), id.to_string()));
            }
            if let Some(l) = exact {
                return Ok((l.clone(), id.to_string()));
            }
        }
        let mut hits = vec![];
        for l in all
            .iter()
            .filter(|l| l.exists() && (archived || !l.archived))
        {
            let st = self.store(l)?;
            let b = st.bundle()?;
            if let Some(c) = st.find(&b, r) {
                hits.push((l.clone(), MemoryStore::memory_id(c)));
            }
        }
        match hits.len() {
            0 => Err(
                OkfError::validation(format!("memory not found in any layer: {r}"))
                    .with_hint("use memory_recall to find refs"),
            ),
            1 => Ok(hits.remove(0)),
            _ => Err(scope_err(format!(
                "{r} matches in several layers: {}; use a qualified ref",
                hits.iter()
                    .map(|(l, id)| format!("{}/{id}", l.namespace))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    }

    /// A ref as seen from `from`: the local id when it lives in that layer, else qualified.
    fn ref_from(&self, from: &Layer, r: &str) -> Result<String, OkfError> {
        let (l, id) = self.route(r)?;
        Ok(if l.namespace == from.namespace {
            id
        } else {
            format!("{}/{id}", l.namespace)
        })
    }

    fn check_writable(&self, l: &Layer) -> Result<(), OkfError> {
        if l.archived {
            return Err(scope_err(format!(
                "{} is an archived session; it is read-only",
                l.namespace
            )));
        }
        if l.parent {
            return Err(scope_err(format!(
                "{} is the parent session's layer; a subagent reads it but does not edit it",
                l.namespace
            ))
            .with_hint(
                "memory_promote with to: parent moves one of your session memories into it",
            ));
        }
        if l.scope == Scope::Global && !self.allow_global_writes {
            return Err(scope_err(
                "the global layer is written by people through the CLI, not by agents",
            )
            .with_hint("remember it in a narrower scope; a person can promote it to global"));
        }
        if !l.writable {
            return Err(scope_err(format!(
                "the {} layer {} is read-only",
                l.scope, l.namespace
            )));
        }
        Ok(())
    }

    /// The default write scope.
    pub fn default_scope(&self) -> Result<Scope, OkfError> {
        if let Some(s) = self.config.default_scope {
            return Ok(s);
        }
        [Scope::Session, Scope::Agent, Scope::User]
            .into_iter()
            .find(|s| {
                self.layers
                    .iter()
                    .any(|l| l.scope == *s && !l.parent && !l.shared_only)
            })
            .ok_or_else(|| {
                scope_err("no writable memory layer: set AKB_SESSION, AKB_AGENT or a user layer")
            })
    }

    fn write_layer(&self, scope: Option<Scope>) -> Result<Layer, OkfError> {
        let scope = match scope {
            Some(s) => s,
            None => self.default_scope()?,
        };
        let l = self
            .layers
            .iter()
            .find(|l| l.scope == scope && !l.parent && !l.shared_only)
            .cloned()
            .ok_or_else(|| {
                scope_err(format!("no {scope} layer is configured")).with_hint(match scope {
                    Scope::Session => "set AKB_SESSION (or --session) to the harness session id",
                    Scope::Agent => "set AKB_AGENT (or --agent) to a stable agent name",
                    _ => "add the layer to memory.yaml",
                })
            })?;
        self.check_writable(&l)?;
        Ok(l)
    }

    fn open_for_write(&self, l: &Layer, now: Instant) -> Result<MemoryStore, OkfError> {
        Ok(
            MemoryStore::open_or_init(&l.path, self.actor.clone(), Some(&l.namespace), now)?
                .with_if_match(self.if_match.clone()),
        )
    }

    /// A record with its scope and a ref qualified by the layer's namespace (an archive's
    /// namespace may differ from its manifest's).
    fn scoped(&self, l: &Layer, mut record: Record) -> ScopedRecord {
        record.reference = format!("{}/{}", l.namespace, record.id);
        ScopedRecord {
            scope: l.scope,
            record,
        }
    }

    /// Store a memory in `scope` (default: [`Self::default_scope`]). Also returns similar
    /// current memories from every visible layer (recall before you write), best effort.
    pub fn remember(
        &self,
        req: &Remember,
        scope: Option<Scope>,
        now: Instant,
    ) -> Result<(ScopedRecord, Vec<ScopedHit>), OkfError> {
        let l = self.write_layer(scope)?;
        let mut req = req.clone();
        for link in req.links.iter_mut() {
            if self.route(&link.to).is_ok() {
                link.to = self.ref_from(&l, &link.to)?;
            }
        }
        let similar = self
            .recall(
                &format!("{} {}", req.title, req.content),
                5,
                None,
                false,
                None,
                None,
                false,
                now,
            )
            .unwrap_or_default();
        let (rec, _) = self.open_for_write(&l, now)?.remember(&req, now)?;
        Ok((self.scoped(&l, rec), similar))
    }

    /// Read one memory.
    pub fn get(&self, r: &str) -> Result<ScopedRecord, OkfError> {
        self.get_in(r, false)
    }

    /// Read one memory; with `archived`, an unqualified ref is also looked up in archived
    /// sessions.
    pub fn get_in(&self, r: &str, archived: bool) -> Result<ScopedRecord, OkfError> {
        let (l, id) = self.route_in(r, archived)?;
        Ok(self.scoped(&l, self.store(&l)?.get(&id)?))
    }

    fn edit_layer(&self, r: &str) -> Result<(Layer, String), OkfError> {
        let (l, id) = self.route(r)?;
        self.check_writable(&l)?;
        Ok((l, id))
    }

    /// Update a memory in its layer.
    pub fn update(&self, r: &str, u: &Update, now: Instant) -> Result<ScopedRecord, OkfError> {
        let (l, id) = self.edit_layer(r)?;
        Ok(self.scoped(&l, self.store(&l)?.update(&id, u, now)?))
    }

    /// Record a verification.
    pub fn verify(&self, r: &str, by: &str, now: Instant) -> Result<ScopedRecord, OkfError> {
        let (l, id) = self.edit_layer(r)?;
        Ok(self.scoped(&l, self.store(&l)?.verify(&id, by, now)?))
    }

    /// Typed link; the edge is stored in the source memory's layer, qualified when the target
    /// lives in another layer.
    pub fn link(
        &self,
        from: &str,
        rel: &str,
        to: &str,
        note: Option<&str>,
        now: Instant,
    ) -> Result<ScopedRecord, OkfError> {
        let (l, id) = self.edit_layer(from)?;
        let to = self.ref_from(&l, to)?;
        Ok(self.scoped(&l, self.store(&l)?.link(&id, rel, &to, note, now)?))
    }

    /// Record an open contradiction (stored on `a`'s layer).
    pub fn contradict(
        &self,
        a: &str,
        b: &str,
        note: Option<&str>,
        now: Instant,
    ) -> Result<ScopedRecord, OkfError> {
        let (l, id) = self.edit_layer(a)?;
        let b = self.ref_from(&l, b)?;
        Ok(self.scoped(&l, self.store(&l)?.contradict(&id, &b, note, now)?))
    }

    /// Resolve a contradiction between `a` and `b`, whichever of them declares it (a cross-layer
    /// edge lives in its source's layer). Every declaration is resolved. `if_match` applies to
    /// `a`.
    pub fn resolve(
        &self,
        a: &str,
        b: &str,
        outcome: &str,
        by: &str,
        now: Instant,
    ) -> Result<ScopedRecord, OkfError> {
        let (la, ida) = self.route(a)?;
        let (lb, idb) = self.route(b)?;
        let same = la.namespace == lb.namespace;
        let (sa, sb) = (self.store(&la)?, self.store(&lb)?);
        let b_from_a = self.ref_from(&la, b)?;
        let a_from_b = self.ref_from(&lb, a)?;
        let a_side = sa.declares(&ida, "contradicts", &b_from_a)?;
        let b_side = sb.declares(&idb, "contradicts", &a_from_b)?;
        let mut out = None;
        if a_side || (same && b_side) {
            // In one layer the store resolves both declarations.
            self.check_writable(&la)?;
            out = Some(self.scoped(&la, sa.resolve(&ida, &b_from_a, outcome, by, now)?));
        }
        if !same && b_side && (out.is_none() || self.check_writable(&lb).is_ok()) {
            self.check_writable(&lb)?;
            if out.is_none()
                && let Some(want) = &self.if_match
            {
                let have = self.store(&la)?.get(&ida)?.etag;
                if &have != want {
                    return Err(OkfError::conflict(format!(
                        "memory {}/{ida} changed since it was read (etag {have}, expected {want})",
                        la.namespace
                    )));
                }
            }
            let r = sb
                .with_if_match(None)
                .resolve(&idb, &a_from_b, outcome, by, now)?;
            out.get_or_insert(self.scoped(&lb, r));
        }
        out.ok_or_else(|| {
            OkfError::validation(format!(
                "no contradicts edge between {}/{ida} and {}/{idb}",
                la.namespace, lb.namespace
            ))
            .with_hint("record one with memory_contradict first")
        })
    }

    /// Tombstone a memory in its layer.
    pub fn forget(
        &self,
        r: &str,
        reason: Option<&str>,
        successor: Option<&str>,
        merged: bool,
        now: Instant,
    ) -> Result<ScopedRecord, OkfError> {
        let (l, id) = self.edit_layer(r)?;
        let successor = successor.map(|s| self.ref_from(&l, s)).transpose()?;
        Ok(self.scoped(
            &l,
            self.store(&l)?
                .forget(&id, reason, successor.as_deref(), merged, now)?,
        ))
    }

    /// Copy a memory into a broader layer (`to`: a scope, or `parent` for the parent session)
    /// with a `derived-from` edge, then tombstone the original pointing at the copy. Trust starts
    /// over in the target: it is a new, agent-written memory.
    pub fn promote(
        &self,
        r: &str,
        to: &str,
        reason: Option<&str>,
        now: Instant,
    ) -> Result<Value, OkfError> {
        let (src, id) = self.edit_layer(r)?;
        let tgt = if to.trim() == "parent" {
            let l = self
                .layers
                .iter()
                .find(|l| l.parent)
                .cloned()
                .ok_or_else(|| scope_err("no parent session (set AKB_PARENT_SESSION)"))?;
            if src.scope != Scope::Session || src.parent {
                return Err(scope_err("only the session layer promotes into its parent"));
            }
            l
        } else {
            let scope = Scope::parse(to).ok_or_else(|| {
                scope_err(format!(
                    "unknown scope {to:?}: use agent, user, global or parent"
                ))
            })?;
            let l = self.write_layer(Some(scope))?;
            if l.scope <= src.scope {
                return Err(scope_err(format!(
                    "promotion moves toward broader scopes; {} is not broader than {}",
                    l.scope, src.scope
                )));
            }
            l
        };
        let st = self.store(&src)?;
        let qualified_src = format!("{}/{id}", src.namespace);
        let reason = format!(
            "promoted to {}{}",
            if tgt.parent {
                "parent session".to_string()
            } else {
                tgt.scope.to_string()
            },
            reason.map(|r| format!(": {r}")).unwrap_or_default()
        );
        // The source's lock is held across the copy, so a failed `if_match` or a retired source
        // leaves the target untouched (locks are taken narrower layer first).
        let (rec, retired) = st.retire_into(&id, &reason, now, |c| {
            let tgt_store = self.open_for_write(&tgt, now)?.with_if_match(None);
            let tb = tgt_store.bundle()?;
            let keep_id = tgt_store.find(&tb, &id).is_none();
            let req = remember_from(c, keep_id.then(|| id.clone()), &qualified_src);
            let (rec, _) = tgt_store.remember(&req, now)?;
            let new_ref = rec.reference.clone();
            Ok((rec, new_ref))
        })?;
        Ok(json!({
            "promoted": self.scoped(&tgt, rec),
            "retired": self.scoped(&src, retired),
        }))
    }

    /// Archive the session layer: move `<sessions>/<id>` to `<sessions>/archive/<yyyy-mm>/<id>`,
    /// recording the session, agent and project in its manifest (`x-akb-archived`). Nothing is
    /// deleted and nothing is promoted; current memories are returned as promotion candidates,
    /// verified or linked ones first, with refs into the archive. Idempotent: a session layer that
    /// does not exist, or that another `session end` archived first, gives `archived: null`.
    pub fn end_session(&self, now: Instant) -> Result<Value, OkfError> {
        let l = self
            .layers
            .iter()
            .find(|l| l.scope == Scope::Session && !l.parent)
            .cloned()
            .ok_or_else(|| scope_err("no session layer (set AKB_SESSION or --session)"))?;
        let none = || json!({"session": self.config.session, "archived": null, "candidates": []});
        if !l.exists() {
            return Ok(none());
        }
        let st = self.store(&l)?;
        let b = match st.bundle() {
            Ok(b) => b,
            Err(_) if !l.exists() => return Ok(none()),
            Err(e) => return Err(e),
        };
        let mut cands: Vec<(i64, String, Value)> = b
            .concepts
            .iter()
            .filter(|c| c.frontmatter.is_current())
            .map(|c| {
                let id = MemoryStore::memory_id(c);
                let inbound = b
                    .concepts
                    .iter()
                    .flat_map(|o| list_items(o.frontmatter.get("links")))
                    .filter(|e| e.get("to").and_then(Value::as_str) == Some(id.as_str()))
                    .count() as i64;
                let verified = c.frontmatter.verified().len() as i64;
                let high = c
                    .frontmatter
                    .get("provenance")
                    .and_then(|p| p.get("confidence"))
                    .and_then(Value::as_str)
                    == Some("high");
                let score = verified * 3 + inbound * 2 + i64::from(high);
                (
                    score,
                    id,
                    json!({"title": c.display_title(),
                           "trust_tier": c.frontmatter.trust_tier(), "verified": verified,
                           "inbound_links": inbound, "confidence_high": high}),
                )
            })
            .collect();
        cands.sort_by_key(|x| std::cmp::Reverse(x.0));
        let month = &now.to_date_string()[..7];
        let root = self
            .archive_root()
            .ok_or_else(|| OkfError::internal("no archive root"))?
            .join(month);
        let name = l
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "session".into());
        let mut record = Map::new();
        record.insert("session".into(), json!(self.config.session));
        record.insert("agent".into(), json!(self.config.agent));
        record.insert("applies_to".into(), json!(self.applies_to));
        record.insert("at".into(), json!(now.to_rfc3339()));
        let Some(dest) = st.archive_into(&root, &name, ARCHIVED, &record, now)? else {
            return Ok(none());
        };
        // The full label resolves from any session, whether or not the short one is unique.
        let label = archive_label(&l.namespace, &dest);
        let candidates: Vec<Value> = cands
            .into_iter()
            .map(|(_, id, mut v)| {
                v["ref"] = json!(format!("{label}/{id}"));
                v
            })
            .collect();
        Ok(json!({
            "session": self.config.session,
            "namespace": l.namespace,
            "archived_namespace": label,
            "archived": dest.display().to_string(),
            "candidates": candidates,
        }))
    }
}

/// The unambiguous namespace of an archived session: `<namespace>@<yyyy-mm>-<dir>`.
fn archive_label(ns: &str, path: &Path) -> String {
    let name = |q: &Path| {
        q.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
    };
    format!(
        "{ns}@{}-{}",
        path.parent().map(name).unwrap_or_default(),
        name(path)
    )
}

/// Manifest key of an archived session: `{session, agent, applies_to, at}`.
pub const ARCHIVED: &str = "x-akb-archived";

/// A [`Remember`] request that copies `c` (prose, metadata, sources, applicability) with a
/// `derived-from` edge to `source_ref`.
fn remember_from(c: &Concept, id: Option<String>, source_ref: &str) -> Remember {
    let fm = &c.frontmatter;
    let strs = |k: &str| -> Vec<String> {
        list_items(fm.get(k))
            .into_iter()
            .filter_map(scalar_str)
            .collect()
    };
    let (prose, _) = split_related(&c.body);
    // Footnote definitions and cites of `sources` are regenerated from them; everything else in
    // the prose (other footnotes, `[^…]` in code) is copied verbatim.
    let source_ids: Vec<String> = list_items(fm.get("sources"))
        .into_iter()
        .filter_map(|s| s.get("id").and_then(scalar_str))
        .collect();
    let content: String = prose
        .lines()
        .filter(|l| {
            !source_ids
                .iter()
                .any(|id| l.trim_start().starts_with(&format!("[^{id}]:")))
        })
        .map(|l| {
            let mut out = l.to_string();
            for id in &source_ids {
                out = out.replace(&format!("[^{id}]"), "");
            }
            if out.len() == l.len() {
                out
            } else {
                out.trim_end().to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let sources = list_items(fm.get("sources"))
        .into_iter()
        .filter_map(|s| {
            s.get("resource")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let mut extra = Map::new();
    if let Some(v) = fm.get(SHARED) {
        extra.insert(SHARED.into(), v.clone());
    }
    Remember {
        title: c.display_title(),
        content: content.trim().to_string(),
        type_name: fm.str("type"),
        description: fm.str("description"),
        tags: strs("tags"),
        sources,
        links: vec![LinkSpec {
            rel: "derived-from".into(),
            to: source_ref.into(),
            note: None,
        }],
        id,
        confidence: fm
            .get("provenance")
            .and_then(|p| p.get("confidence"))
            .and_then(Value::as_str)
            .map(str::to_string),
        stale_after: fm.str("stale_after"),
        status: None,
        applies_to: strs(APPLIES_TO),
        extra,
    }
}
