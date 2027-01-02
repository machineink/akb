// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Transport-agnostic tool registry. Every tool takes a JSON object and returns
//! JSON; errors are [`OkfError`] envelopes. The rmcp server in [`crate::server`]
//! is one adapter; tests and other transports call [`Toolbox::call`] directly.
//!
//! Following AI-XF §9.8, every concept item carries `namespace`, `id` and
//! `ref` (`namespace/id`), and `okf_get` returns frontmatter verbatim.

use std::path::PathBuf;

use akb_okf::envelope::OkfError;
use akb_okf::{
    Bundle, Concept, Instant, SpecVersion, TrustTier, authoring, graph, rules, search, validate,
};
use serde_json::{Map, Value, json};

/// Server configuration.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Config {
    /// Default bundle for tools whose `bundle` argument is omitted.
    pub bundle: Option<PathBuf>,
    /// Memory bundle (defaults to `bundle`).
    pub memory: Option<PathBuf>,
    /// Hide and refuse tools that write files.
    pub read_only: bool,
    /// Actor recorded by memory writes.
    pub actor: String,
    /// Allow tool calls to record `human:` actors (verifications, resolutions, actor overrides).
    /// Off by default: an agent must not certify its own work as human-reviewed (OKF §5.3, §7).
    pub allow_human_actor: bool,
    /// Allow `bundle`/`schema`/`federation` arguments outside the configured roots.
    pub unrestricted: bool,
    /// Offer only these tools: names, or prefixes ending in `*` (`memory_*`). `None` offers all.
    pub tools: Option<Vec<String>>,
    /// Never offer these tools (same patterns). Wins over `tools`. Optional on the wire: daemon
    /// clients that predate it leave it out.
    #[serde(default)]
    pub deny_tools: Vec<String>,
    /// Scoped memory (ADR 0001): when set, `memory_*` calls without a `bundle` argument use
    /// the session/agent/user/global layers instead of one bundle.
    pub scopes: Option<akb_memory::federation::MemoryConfig>,
    /// Working directory for project detection (default: the process's).
    pub cwd: Option<PathBuf>,
    /// The clock for every tool (`--now` / `AKB_NOW`): staleness, `generated.at`, verification
    /// and log dates, session archive months. Set by the operator, never by a tool argument, so
    /// an agent cannot back-date provenance. `None` uses the system clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<Instant>,
}

/// Whether `pattern`, a tool name or a prefix ending in `*`, matches `name`.
fn matches_tool(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

impl Config {
    fn offers(&self, name: &str) -> bool {
        let any = |list: &[String]| list.iter().any(|p| matches_tool(p, name));
        self.tools.as_deref().is_none_or(any) && !any(&self.deny_tools)
    }
}

/// A tool description.
#[derive(Debug, Clone)]
pub struct ToolSpec {
    /// Name.
    pub name: &'static str,
    /// Human title.
    pub title: &'static str,
    /// Description for the model.
    pub description: &'static str,
    /// JSON Schema of the arguments.
    pub input_schema: Value,
    /// Does not modify files.
    pub read_only: bool,
}

type Handler = fn(&Toolbox, &Map<String, Value>) -> Result<Value, OkfError>;

pub(crate) struct Entry {
    pub spec: ToolSpec,
    pub handler: Handler,
}

/// The tool registry.
pub struct Toolbox {
    /// Configuration.
    pub config: Config,
    entries: Vec<Entry>,
    /// When set, `memory_*` calls go to the memory daemon (proxy mode).
    pub remote: Option<std::sync::Arc<crate::remote::RemoteClient>>,
}

/// Schema helper: an object with properties and required keys.
pub fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// The optional/required `bundle` property.
pub fn bundle_prop() -> Value {
    json!({"type": "string", "description": "Bundle directory. Defaults to the server's configured bundle."})
}

impl Toolbox {
    /// Build the registry with every built-in tool.
    pub fn new(config: Config) -> Self {
        let mut tb = Toolbox {
            config,
            entries: vec![],
            remote: None,
        };
        tb.entries.extend(core_tools());
        tb.entries.extend(crate::ext_tools::tools());
        tb
    }

    /// Entries of [`Config::tools`] and [`Config::deny_tools`] that match no tool. `akb mcp`
    /// refuses to start on an unknown `tools` entry (a typo would hide a tool) and warns on an
    /// unknown `deny_tools` entry (it may name a tool of a newer akb).
    pub fn unknown_tools(&self) -> Vec<&str> {
        let c = &self.config;
        c.tools
            .iter()
            .flatten()
            .chain(&c.deny_tools)
            .filter(|p| !self.entries.iter().any(|e| matches_tool(p, e.spec.name)))
            .map(String::as_str)
            .collect()
    }

    /// Tool specs visible under the configuration.
    pub fn list(&self) -> Vec<&ToolSpec> {
        self.entries
            .iter()
            .map(|e| &e.spec)
            .filter(|s| s.read_only || !self.config.read_only)
            .filter(|s| self.config.offers(s.name))
            .collect()
    }

    /// Call a tool: `memory_*` through the daemon in proxy mode, everything else here.
    pub fn call(&self, name: &str, args: &Map<String, Value>) -> Result<Value, OkfError> {
        let (e, args) = self.admit(name, args)?;
        if let Some(r) = &self.remote
            && name.starts_with("memory_")
        {
            return r.call(name, &args);
        }
        (e.handler)(self, &args)
    }

    /// Call a tool in this process.
    pub fn call_local(&self, name: &str, args: &Map<String, Value>) -> Result<Value, OkfError> {
        let (e, args) = self.admit(name, args)?;
        (e.handler)(self, &args)
    }

    /// Whether the server offers any `memory_*` tool, the only tools the memory daemon serves.
    /// Without one, `akb mcp` has no reason to connect to (or start) the daemon.
    pub fn uses_memory_daemon(&self) -> bool {
        self.list().iter().any(|t| t.name.starts_with("memory_"))
    }

    /// Whether `name` is a tool offered by this server (what MCP `tools/list` shows).
    pub fn offers(&self, name: &str) -> bool {
        self.list().iter().any(|t| t.name == name)
    }

    /// Check that the tool exists and is enabled, and that the arguments match its input
    /// schema. Returns the entry and the arguments without `null` values (an absent optional
    /// argument).
    fn admit(
        &self,
        name: &str,
        args: &Map<String, Value>,
    ) -> Result<(&Entry, Map<String, Value>), OkfError> {
        let e = self
            .entries
            .iter()
            .find(|e| e.spec.name == name)
            .ok_or_else(|| OkfError::usage(format!("unknown tool {name:?}")))?;
        if !self.config.offers(name) {
            return Err(OkfError::usage(format!(
                "tool {name} is not enabled on this server"
            )));
        }
        if !e.spec.read_only && self.config.read_only {
            return Err(OkfError::usage(format!(
                "tool {name} writes files and the server is read-only"
            )));
        }
        let args: Map<String, Value> = args
            .iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        check_args(name, &e.spec.input_schema, &args)?;
        Ok((e, args))
    }

    /// Confine a caller-supplied path to the configured roots (`--bundle`, `--memory` and the
    /// scoped memory layers, whether or not they exist yet) unless the server is unrestricted.
    /// With no root configured, every path is refused.
    pub fn check_path(&self, p: &std::path::Path) -> Result<PathBuf, OkfError> {
        if self.config.unrestricted {
            return Ok(p.to_path_buf());
        }
        let mut roots: Vec<PathBuf> = [&self.config.bundle, &self.config.memory]
            .into_iter()
            .flatten()
            .filter_map(|r| canonical_lenient(r).ok().flatten())
            .collect();
        // Configured memory layers are roots too (ADR 0001 "Configuration"), including layers
        // that are created on first write.
        if let Some(f) = self.federation("mcp").ok().flatten() {
            roots.extend(
                f.layers
                    .iter()
                    .filter_map(|l| canonical_lenient(&l.path).ok().flatten()),
            );
        }
        let outside = || {
            OkfError::usage(format!(
                "{} is outside the server's bundles (start the server with --unrestricted to allow)",
                p.display()
            ))
        };
        let canon = canonical_lenient(p)?.ok_or_else(outside)?;
        if roots.iter().any(|r| canon.starts_with(r)) {
            Ok(canon)
        } else {
            Err(outside())
        }
    }

    /// The scoped memory layer (or archived session) that contains the canonical path `p`, named
    /// for error messages. Such paths are written only through the federation, which applies the
    /// layer's write rules.
    pub fn scoped_layer_of(&self, p: &std::path::Path) -> Option<String> {
        let f = self.federation("mcp").ok().flatten()?;
        let inside = |root: &std::path::Path| {
            canonical_lenient(root)
                .ok()
                .flatten()
                .is_some_and(|r| p.starts_with(r))
        };
        if let Some(l) = f.layers.iter().find(|l| inside(&l.path)) {
            return Some(format!("the {} memory layer {}", l.scope, l.namespace));
        }
        f.archive_root()
            .filter(|r| inside(r))
            .map(|_| "an archived memory session".to_string())
    }

    /// The scoped memory federation, when the server runs with scopes. MCP callers never write
    /// the global layer.
    pub fn federation(
        &self,
        actor: &str,
    ) -> Result<Option<akb_memory::federation::MemoryFederation>, OkfError> {
        let Some(cfg) = &self.config.scopes else {
            return Ok(None);
        };
        let cwd = self
            .config
            .cwd
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let mut f = akb_memory::federation::MemoryFederation::open(cfg.clone(), actor, &cwd)?;
        f.allow_global_writes = false;
        Ok(Some(f))
    }

    /// Reject `human:` actors supplied by a tool call unless the server allows them: an agent
    /// must not certify its own work as human-reviewed (OKF §5.3, §7). `person` is what a person
    /// runs instead (the CLI command for this tool), for the message.
    pub fn check_actor(&self, actor: &str, person: &str) -> Result<(), OkfError> {
        if !self.config.allow_human_actor && actor.trim_start().starts_with("human:") {
            return Err(OkfError::usage(format!(
                "{actor}: an agent cannot record a human: actor through MCP; a person runs `{person}` (or start the server with --allow-human-actor)"
            )));
        }
        Ok(())
    }

    /// The current time: [`Config::now`], else the system clock.
    pub fn now(&self) -> Instant {
        self.config.now.unwrap_or_else(Instant::now)
    }

    /// Resolve the bundle path from arguments or configuration.
    pub fn bundle_path(&self, args: &Map<String, Value>) -> Result<PathBuf, OkfError> {
        match args.get("bundle").and_then(Value::as_str) {
            Some(p) if !p.trim().is_empty() => self.check_path(std::path::Path::new(p)),
            _ => self.config.bundle.clone().ok_or_else(|| OkfError::usage("bundle is required (no default bundle configured; start the server with --bundle)")),
        }
    }

    /// Resolve the memory bundle path.
    pub fn memory_path(&self, args: &Map<String, Value>) -> Result<PathBuf, OkfError> {
        match args.get("bundle").and_then(Value::as_str) {
            Some(p) if !p.trim().is_empty() => self.check_path(std::path::Path::new(p)),
            _ => self
                .config
                .memory
                .clone()
                .or_else(|| self.config.bundle.clone())
                .ok_or_else(|| {
                    OkfError::usage(
                        "memory bundle is required (start the server with --memory or --bundle)",
                    )
                }),
        }
    }

    /// Load the bundle named by the arguments.
    pub fn load(&self, args: &Map<String, Value>) -> Result<Bundle, OkfError> {
        let p = self.bundle_path(args)?;
        akb_okf::fs::load(&p).map_err(|e| OkfError::io(format!("load bundle {}: {e}", p.display())))
    }
}

/// Check tool arguments against the subset of JSON Schema the tool schemas use: `type`
/// (`string`, `integer`, `number`, `boolean`, `array`, `object`), `enum`, `minimum`, `items`,
/// `properties`, `required` and `additionalProperties: false`.
pub fn check_args(tool: &str, schema: &Value, args: &Map<String, Value>) -> Result<(), OkfError> {
    check_object(tool, schema, args, "")
}

fn check_object(
    tool: &str,
    schema: &Value,
    obj: &Map<String, Value>,
    at: &str,
) -> Result<(), OkfError> {
    let empty = Map::new();
    let props = schema
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let path = |k: &str| {
        if at.is_empty() {
            k.to_string()
        } else {
            format!("{at}.{k}")
        }
    };
    if schema.get("additionalProperties") == Some(&Value::Bool(false))
        && let Some(k) = obj.keys().find(|k| !props.contains_key(*k))
    {
        let mut known: Vec<&str> = props.keys().map(String::as_str).collect();
        known.sort_unstable();
        return Err(OkfError::usage(format!(
            "{tool}: unknown argument {:?}; expected {}",
            path(k),
            if known.is_empty() {
                "no arguments".to_string()
            } else {
                format!("one of {}", known.join(", "))
            }
        )));
    }
    for k in schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !obj.contains_key(k) {
            return Err(OkfError::usage(format!(
                "{tool}: argument {:?} is required",
                path(k)
            )));
        }
    }
    for (k, v) in obj {
        if let Some(s) = props.get(k) {
            check_value(tool, s, v, &path(k))?;
        }
    }
    Ok(())
}

fn check_value(tool: &str, schema: &Value, v: &Value, at: &str) -> Result<(), OkfError> {
    let kind = |v: &Value| match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "an integer",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    };
    let bad = |want: &str| {
        OkfError::usage(format!(
            "{tool}: argument {at:?} must be {want}, got {}",
            kind(v)
        ))
    };
    match schema.get("type").and_then(Value::as_str) {
        Some("string") if !v.is_string() => return Err(bad("a string")),
        Some("integer") if !(v.is_i64() || v.is_u64()) => return Err(bad("an integer")),
        Some("number") if !v.is_number() => return Err(bad("a number")),
        Some("boolean") if !v.is_boolean() => return Err(bad("a boolean")),
        Some("array") if !v.is_array() => return Err(bad("an array")),
        Some("object") if !v.is_object() => return Err(bad("an object")),
        _ => {}
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(v)
    {
        let names: Vec<String> = allowed.iter().map(Value::to_string).collect();
        return Err(OkfError::usage(format!(
            "{tool}: argument {at:?} must be one of {}, got {v}",
            names.join(", ")
        )));
    }
    if let (Some(min), Some(n)) = (schema.get("minimum").and_then(Value::as_f64), v.as_f64())
        && n < min
    {
        return Err(OkfError::usage(format!(
            "{tool}: argument {at:?} must be at least {min}, got {v}"
        )));
    }
    if let (Some(items), Value::Array(a)) = (schema.get("items"), v) {
        for (i, x) in a.iter().enumerate() {
            check_value(tool, items, x, &format!("{at}[{i}]"))?;
        }
    }
    if let Value::Object(o) = v
        && schema.get("properties").is_some()
    {
        check_object(tool, schema, o, at)?;
    }
    Ok(())
}

/// `p` made absolute and canonical without requiring it to exist: the nearest existing ancestor
/// is canonicalised and the remaining components re-appended. `None` when a remaining component
/// is `..` (it could climb out of any root).
pub fn canonical_lenient(p: &std::path::Path) -> Result<Option<PathBuf>, OkfError> {
    let mut existing = p.to_path_buf();
    let mut rest = vec![];
    while !existing.as_os_str().is_empty() && !existing.exists() {
        match (
            existing.file_name().map(|n| n.to_os_string()),
            existing.parent(),
        ) {
            (Some(n), Some(parent)) => {
                rest.push(n);
                existing = parent.to_path_buf();
            }
            // `..` or a root: `file_name` is `None`.
            _ => return Ok(None),
        }
    }
    let base = if existing.as_os_str().is_empty() {
        std::path::Path::new(".")
    } else {
        existing.as_path()
    };
    let mut canon =
        std::fs::canonicalize(base).map_err(|e| OkfError::io(format!("{}: {e}", p.display())))?;
    for n in rest.iter().rev() {
        if n == ".." || n == "." {
            return Ok(None);
        }
        canon.push(n);
    }
    Ok(Some(canon))
}

/// Whether the bundle at `root` is an akb memory bundle: its manifest declares `x-akb-memory`.
fn declares_memory(root: &std::path::Path) -> bool {
    std::fs::read_to_string(root.join("manifest.ai-xf.yaml"))
        .ok()
        .and_then(|t| akb_okf::yaml::parse_value(&t).ok())
        .is_some_and(|v| v.get("x-akb-memory").is_some())
}

/// `human:` actors named in concept frontmatter: `generated.by`, `verified[].by`, `links[].by`,
/// `links[].verified[].by` and `links[].resolved.by`. A `verified` or `links` value may be one
/// map or a list of maps.
pub fn human_actors(fm: &Map<String, Value>) -> Vec<String> {
    let by = |v: &Value| v.get("by").and_then(Value::as_str).map(str::to_string);
    let mut out: Vec<String> = fm.get("generated").and_then(by).into_iter().collect();
    let items = |v: Option<&Value>| -> Vec<Value> {
        match v {
            Some(Value::Array(a)) => a.clone(),
            Some(v @ Value::Object(_)) => vec![v.clone()],
            _ => vec![],
        }
    };
    out.extend(items(fm.get("verified")).iter().filter_map(by));
    for l in items(fm.get("links")) {
        out.extend(by(&l));
        out.extend(items(l.get("verified")).iter().filter_map(by));
        out.extend(l.get("resolved").and_then(by));
    }
    out.retain(|a| a.trim_start().starts_with("human:"));
    out
}

/// String argument.
pub fn s(args: &Map<String, Value>, k: &str) -> Option<String> {
    args.get(k)
        .and_then(|v| v.as_str().map(str::to_string))
        .filter(|x| !x.trim().is_empty())
}

/// Required string argument.
pub fn req(args: &Map<String, Value>, k: &str) -> Result<String, OkfError> {
    s(args, k).ok_or_else(|| OkfError::usage(format!("argument {k:?} is required")))
}

/// Boolean argument.
pub fn flag(args: &Map<String, Value>, k: &str) -> bool {
    args.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// Integer argument.
pub fn num(args: &Map<String, Value>, k: &str, default: usize) -> usize {
    args.get(k)
        .and_then(Value::as_u64)
        .map_or(default, |n| n as usize)
}

/// String list argument.
pub fn list(args: &Map<String, Value>, k: &str) -> Vec<String> {
    match args.get(k) {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(Value::String(x)) if !x.is_empty() => vec![x.clone()],
        _ => vec![],
    }
}

/// Bundle namespace: AI-XF manifest namespace if present, else the directory name.
pub fn namespace(b: &Bundle) -> String {
    let root = std::path::Path::new(&b.root);
    if let Ok(text) = std::fs::read_to_string(root.join("manifest.ai-xf.yaml"))
        && let Ok(v) = akb_okf::yaml::parse_value(&text)
        && let Some(ns) = v.get("namespace").and_then(Value::as_str)
    {
        return ns.to_string();
    }
    root.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Identity fields for one concept item.
pub fn item(ns: &str, c: &Concept) -> Value {
    let id = c.frontmatter.str("id").unwrap_or_else(|| c.id.clone());
    json!({
        "namespace": ns,
        "id": id,
        "concept_id": c.id,
        "ref": format!("{ns}/{id}"),
        "type": c.type_name(),
        "title": c.display_title(),
        "description": c.frontmatter.description(),
        "status": c.frontmatter.effective_status(),
        "trust_tier": c.frontmatter.trust_tier(),
    })
}

fn find<'a>(b: &'a Bundle, r: &str) -> Option<&'a Concept> {
    let r = r.strip_prefix("ai-xf://").unwrap_or(r);
    b.get(r)
        .or_else(|| {
            b.concepts
                .iter()
                .find(|c| c.frontmatter.str("id").as_deref() == Some(r))
        })
        .or_else(|| {
            // namespace/id
            r.split_once('/').and_then(|(_, id)| {
                b.concepts
                    .iter()
                    .find(|c| c.frontmatter.str("id").as_deref() == Some(id))
            })
        })
}

fn filters(args: &Map<String, Value>) -> search::Filters {
    search::Filters {
        tag: s(args, "tag"),
        type_name: s(args, "type"),
        text: s(args, "text"),
        status: s(args, "status"),
        stale: flag(args, "stale"),
        min_trust: s(args, "min_trust").as_deref().and_then(TrustTier::parse),
        current: flag(args, "current"),
        prefix: s(args, "prefix"),
    }
}

fn spec_arg(args: &Map<String, Value>) -> Option<SpecVersion> {
    s(args, "okf_version")
        .as_deref()
        .and_then(SpecVersion::parse)
}

fn core_tools() -> Vec<Entry> {
    let b = bundle_prop;
    vec![
        Entry {
            spec: ToolSpec {
                name: "okf_describe",
                title: "Describe bundle",
                description: "Bundle metadata (okf_version, title, description, license) and counts of concepts by type, tag, lifecycle status and trust tier. Start here to learn a bundle's vocabulary.",
                input_schema: obj(json!({"bundle": b()}), &[]),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let mut v = serde_json::to_value(authoring::describe(&b))
                    .map_err(|e| OkfError::internal(e.to_string()))?;
                v["namespace"] = json!(namespace(&b));
                v["bundle"] = json!(b.root);
                Ok(v)
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_list",
                title: "List concepts",
                description: "List concepts (namespace, id, ref, type, title, description, status, trust tier), optionally filtered by type, tag, status, trust or ID prefix.",
                input_schema: obj(
                    json!({"bundle": b(), "type": {"type": "string"}, "tag": {"type": "string"}, "status": {"type": "string", "enum": ["draft", "stable", "deprecated"]}, "min_trust": {"type": "string", "enum": ["unverified", "machine-confirmed", "human-reviewed"]}, "current": {"type": "boolean"}, "prefix": {"type": "string"}, "limit": {"type": "integer", "minimum": 1}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let ns = namespace(&b);
                let now = tb.now();
                let f = filters(a);
                let all: Vec<Value> = search::search(&b, &f, now)
                    .into_iter()
                    .map(|c| item(&ns, c))
                    .collect();
                let total = all.len();
                let items: Vec<Value> = all.into_iter().take(num(a, "limit", usize::MAX)).collect();
                Ok(json!({"namespace": ns, "items": items, "count": items.len(), "total": total}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_search",
                title: "Search concepts",
                description: "Ranked full-text search (BM25 over title, aliases, tags, description and body), boosted for human-reviewed and current concepts and lowered for deprecated or stale ones. Returns namespace/id refs to pass to okf_get.",
                input_schema: obj(
                    json!({"bundle": b(), "query": {"type": "string"}, "limit": {"type": "integer", "minimum": 1, "default": 10}, "type": {"type": "string"}, "tag": {"type": "string"}, "current": {"type": "boolean", "description": "only stable/draft concepts"}, "min_trust": {"type": "string", "enum": ["unverified", "machine-confirmed", "human-reviewed"]}}),
                    &["query"],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let ns = namespace(&b);
                let q = req(a, "query")?;
                let hits = search::rank(&b, &q, &filters(a), tb.now(), num(a, "limit", 10));
                let items: Vec<Value> = hits
                    .iter()
                    .filter_map(|h| {
                        b.get(&h.id).map(|c| {
                            let mut v = item(&ns, c);
                            v["score"] = json!(h.score);
                            v
                        })
                    })
                    .collect();
                Ok(json!({"namespace": ns, "query": q, "items": items, "count": items.len()}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_get",
                title: "Get concept",
                description: "Read one concept by concept ID (path without .md), AI-XF id, or namespace/id: verbatim frontmatter, derived trust tier, freshness, successor chain for deprecated concepts, and the markdown body.",
                input_schema: obj(json!({"bundle": b(), "id": {"type": "string"}}), &["id"]),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let ns = namespace(&b);
                let r = req(a, "id")?;
                let c = find(&b, &r)
                    .ok_or_else(|| OkfError::validation(format!("concept not found: {r}")))?;
                let fm = &c.frontmatter;
                let now = tb.now();
                let mut v = item(&ns, c);
                v["path"] = json!(c.path);
                v["frontmatter"] = Value::Object(fm.raw.clone());
                v["trust"] = json!(fm.trust());
                v["freshness"] = json!(fm.freshness(now));
                v["current"] = json!(fm.is_current());
                if fm.superseded_by().is_some() {
                    v["successor_chain"] = json!(graph::successor_chain(&b, &c.id));
                }
                v["backlinks"] = json!(graph::backlinks(&b, &c.id).unwrap_or_default());
                v["body"] = json!(c.body);
                Ok(v)
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_backlinks",
                title: "Backlinks",
                description: "Concepts that reference a concept through body links, frontmatter links or path fields (sources, computation, executor, attester, superseded_by).",
                input_schema: obj(json!({"bundle": b(), "id": {"type": "string"}}), &["id"]),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let r = req(a, "id")?;
                let c = find(&b, &r)
                    .ok_or_else(|| OkfError::validation(format!("concept not found: {r}")))?;
                let ns = namespace(&b);
                let items: Vec<Value> = graph::backlinks(&b, &c.id)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|i| b.get(i))
                    .map(|c| item(&ns, c))
                    .collect();
                Ok(json!({"concept_id": c.id, "items": items, "count": items.len()}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_graph",
                title: "Graph",
                description: "The bundle graph (OKF §6.4): nodes, directed edges with their kinds (link, source, computation, executor, attester, superseded-by), and statistics (isolated nodes, max backlinks, density).",
                input_schema: obj(json!({"bundle": b()}), &[]),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let g = graph::build(&b);
                Ok(json!({"nodes": g.nodes, "edges": g.edges, "stats": g.stats()}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_validate",
                title: "Validate bundle",
                description: "Validate against OKF v0.3 (or the declared okf_version). Every finding has a stable rule ID, severity, file path, line and, where available, a suggestion. Use after writing concepts; fix errors first.",
                input_schema: obj(
                    json!({"bundle": b(), "strict_citations": {"type": "boolean"}, "okf_version": {"type": "string", "enum": ["0.2", "0.3"]}, "aixf": {"type": "boolean", "description": "also run AI-XF checks"}, "path": {"type": "string", "description": "only findings for this file"}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let opts = validate::Options {
                    now: tb.now(),
                    strict_citations: flag(a, "strict_citations"),
                    spec_version: spec_arg(a),
                };
                let mut r = validate::validate(&b, opts);
                if flag(a, "aixf") {
                    crate::ext_tools::aixf_checks(&b, opts, &mut r)?;
                }
                r.sort();
                if let Some(p) = s(a, "path") {
                    r.findings.retain(|f| f.path == p || f.concept_id == p);
                }
                Ok(
                    json!({"valid": r.is_valid(), "spec_version": r.spec_version, "errors": r.errors, "warnings": r.warnings, "infos": r.infos, "findings": r.findings}),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_template",
                title: "Concept template",
                description: "A draft concept in Markdown for a type (Table, Playbook, Metric, Meeting Note, Attested Computation, or any other). Replace placeholders with verified facts.",
                input_schema: obj(
                    json!({"type": {"type": "string", "default": "Reference"}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |_tb, a| {
                let t = s(a, "type").unwrap_or_else(|| "Reference".into());
                let md = authoring::template(&t).map_err(|e| OkfError::usage(e.to_string()))?;
                Ok(json!({"type": t, "markdown": md}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_schema",
                title: "Authoring schema and rules",
                description: "OKF v0.3 authoring conventions (fields, timestamps, actors, citations, Attested Computation contract) and the validation rule catalog with severities and suggestions.",
                input_schema: obj(
                    json!({"topic": {"type": "string", "enum": ["concept", "rules"], "default": "concept"}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |_tb, a| match s(a, "topic").as_deref() {
                Some("rules") => Ok(json!({"rules": rules::catalog(SpecVersion::V03)})),
                _ => Ok(authoring::concept_schema()),
            },
        },
        Entry {
            spec: ToolSpec {
                name: "okf_write_concept",
                title: "Write concept",
                description: "Create or replace a concept file from full Markdown (frontmatter + body), then validate that file. Refuses reserved names and paths outside the bundle. Prefer memory_* tools for agent memories.",
                input_schema: obj(
                    json!({"bundle": b(), "path": {"type": "string", "description": "bundle-relative path ending in .md"}, "markdown": {"type": "string"}, "overwrite": {"type": "boolean", "default": false}}),
                    &["path", "markdown"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let root = tb.bundle_path(a)?;
                let path = req(a, "path")?;
                let md = req(a, "markdown")?;
                let norm = akb_okf::paths::normalize(path.trim_start_matches('/'))
                    .filter(|p| p.ends_with(".md") && !p.split('/').any(|seg| seg.starts_with('.')))
                    .ok_or_else(|| OkfError::usage(format!("invalid concept path {path:?}")))?;
                let name = norm.rsplit('/').next().unwrap_or(&norm).to_lowercase();
                if akb_okf::bundle::RESERVED.contains(&name.as_str()) {
                    return Err(OkfError::usage(format!("{name} is reserved (OKF §3.1)")));
                }
                let concept = akb_okf::bundle::parse_concept(&norm, &md).map_err(|e| {
                    OkfError::validation(format!(
                        "not a concept: {}",
                        serde_json::to_string(&e).unwrap_or_default()
                    ))
                })?;
                if !tb.config.allow_human_actor
                    && let Some(h) = human_actors(&concept.frontmatter.raw).first()
                {
                    return Err(OkfError::usage(format!(
                        "{h}: an agent cannot record a human: actor through MCP (generated.by, verified[].by, links[].by, links[].verified[].by and links[].resolved.by); a person edits the file or runs `akb memory verify --by {h}` (or start the server with --allow-human-actor)"
                    )));
                }
                let full = root.join(&norm);
                let canon = canonical_lenient(&full)?.unwrap_or_else(|| full.clone());
                let memory = tb.scoped_layer_of(&canon).or_else(|| {
                    // The bundle memory_* tools use without a `bundle` argument: --memory, else
                    // --bundle. The --bundle fallback only counts when it is an akb memory
                    // bundle, so knowledge bundles stay writable.
                    let m = tb.memory_path(&Map::new()).ok()?;
                    if tb.config.memory.is_none() && !declares_memory(&m) {
                        return None;
                    }
                    let m = canonical_lenient(&m).ok().flatten()?;
                    canon
                        .starts_with(&m)
                        .then(|| "the server's memory bundle".to_string())
                });
                if let Some(layer) = memory {
                    return Err(OkfError::usage(format!(
                        "{} is in {layer}; write memories with the memory_* tools",
                        full.display()
                    ))
                    .with_hint("memory_remember, memory_update, memory_link and memory_forget apply the layer's write rules"));
                }
                if full.exists() && !flag(a, "overwrite") {
                    return Err(OkfError::validation(format!(
                        "{norm} exists; pass overwrite: true to replace it"
                    )));
                }
                akb_okf::fs::write_file(&root, &norm, &md)
                    .map_err(|e| OkfError::io(e.to_string()))?;
                let b = akb_okf::fs::load(&root).map_err(|e| OkfError::io(e.to_string()))?;
                let mut r = validate::validate(&b, validate::Options::at(tb.now()));
                r.findings.retain(|f| f.path == norm);
                Ok(json!({"written": norm, "findings": r.findings}))
            },
        },
    ]
}
