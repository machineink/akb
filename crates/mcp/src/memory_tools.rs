// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `memory_*` tools.
//!
//! Two modes: one memory bundle (`--memory`/`--bundle`, or a `bundle` argument), or scoped
//! layers (ADR 0001: session, agent, user, global) when the server runs with scopes. In
//! scoped mode records and hits carry `scope` and qualified refs, `memory_remember` takes a
//! `scope`, and the global layer is read-only to agents.

use akb_memory::federation::{MemoryFederation, Scope};
use akb_memory::{LinkSpec, MemoryStore, Remember, Update};
use akb_okf::envelope::OkfError;
use serde_json::{Map, Value, json};

use crate::tools::{Entry, ToolSpec, Toolbox, canonical_lenient, flag, list, num, obj, req, s};

fn actor(tb: &Toolbox, a: &Map<String, Value>) -> Result<String, OkfError> {
    let actor = s(a, "actor").unwrap_or_else(|| tb.config.actor.clone());
    tb.check_actor(&actor, &format!("akb memory … --actor {actor}"))?;
    Ok(actor)
}

/// `if_match`, refusing a blank etag: it would silently turn the check off.
fn if_match(a: &Map<String, Value>) -> Result<Option<String>, OkfError> {
    match a.get("if_match").and_then(Value::as_str) {
        Some(e) if e.trim().is_empty() => Err(OkfError::usage(
            "if_match is empty; pass the etag from memory_get, or leave if_match out",
        )),
        e => Ok(e.map(str::to_string)),
    }
}

fn store(tb: &Toolbox, a: &Map<String, Value>, create: bool) -> Result<MemoryStore, OkfError> {
    let root = tb.memory_path(a)?;
    let actor = actor(tb, a)?;
    let st = if create {
        MemoryStore::open_or_init(root, actor, None, tb.now())
    } else {
        MemoryStore::open(root, actor)
    }?;
    Ok(st.with_if_match(if_match(a)?))
}

/// Scoped mode for this call: the server has scopes and the call names no `bundle`. A `bundle`
/// inside a scoped layer is refused: single-bundle mode would skip the layer's write rules
/// (global is read-only to agents, archives and the parent session are read-only, other agents'
/// layers show only shared memories).
fn fed(tb: &Toolbox, a: &Map<String, Value>) -> Result<Option<MemoryFederation>, OkfError> {
    if let Some(b) = s(a, "bundle") {
        if tb.config.scopes.is_some() {
            let p = tb.check_path(std::path::Path::new(&b))?;
            let p = canonical_lenient(&p)?.unwrap_or(p);
            if let Some(layer) = tb.scoped_layer_of(&p) {
                return Err(OkfError::usage(format!(
                    "{b} is {layer}; on a scoped server omit bundle and pass scope (writes) or a qualified ref (namespace/id)"
                ))
                .with_hint("memory_scopes lists the layers and their namespaces"));
            }
        }
        return Ok(None);
    }
    let actor = actor(tb, a)?;
    let etag = if_match(a)?;
    Ok(tb.federation(&actor)?.map(|f| f.with_if_match(etag)))
}

fn scopes(a: &Map<String, Value>) -> Result<Option<Vec<Scope>>, OkfError> {
    let v = list(a, "scopes");
    if v.is_empty() {
        return Ok(None);
    }
    v.iter()
        .map(|x| Scope::parse(x).ok_or_else(|| OkfError::usage(format!("unknown scope {x:?}"))))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn scope(a: &Map<String, Value>) -> Result<Option<Scope>, OkfError> {
    s(a, "scope")
        .map(|x| Scope::parse(&x).ok_or_else(|| OkfError::usage(format!("unknown scope {x:?}"))))
        .transpose()
}

fn mb() -> Value {
    json!({"type": "string", "description": "Memory bundle directory. Defaults to the server's memory bundle, or its scoped layers."})
}

fn im() -> Value {
    json!({"type": "string", "description": "etag from memory_get or a previous write; the call fails with a conflict if the memory changed since"})
}

fn scope_prop() -> Value {
    json!({"type": "string", "enum": ["session", "agent", "user", "global"], "description": "Scoped servers: the layer to write (default: session). Agents cannot write global."})
}

fn scopes_prop() -> Value {
    json!({"type": "array", "items": {"type": "string", "enum": ["session", "agent", "user", "global", "repo"]}, "description": "Scoped servers: only these layers (default: all)."})
}

fn applies_prop() -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": "Applicability, e.g. project:github.com/o/r, lang:rust. On reads: the caller's (default: the detected project; [\"*\"] for all). On writes: where the memory applies (x-akb-applies-to)."})
}

/// URI scheme of memory resources: `akb-memory://<namespace>` is one layer (or the single memory
/// bundle), `akb-memory://` all of them. The daemon's change notifications use the same URIs.
pub const RESOURCE_SCHEME: &str = "akb-memory://";

impl Toolbox {
    /// MCP resources: one `akb-memory://<namespace>` per memory layer that exists (or the single
    /// memory bundle). None when the server offers no `memory_*` tool.
    pub fn resources(&self) -> Vec<Value> {
        let entry = |ns: &str, title: String, path: &std::path::Path| {
            json!({
                "uri": format!("{RESOURCE_SCHEME}{ns}"), "name": ns, "title": title,
                "description": format!("Memory digest of {} (memory_context for this layer)", path.display()),
                "mimeType": "text/markdown",
            })
        };
        if !self.uses_memory_daemon() {
            return vec![];
        }
        if let Ok(Some(f)) = self.federation(&self.config.actor) {
            return f
                .layers
                .iter()
                .filter(|l| l.exists())
                .map(|l| {
                    entry(
                        &l.namespace,
                        format!("{} memory ({})", l.scope, l.namespace),
                        &l.path,
                    )
                })
                .collect();
        }
        self.memory_path(&Map::new())
            .ok()
            .and_then(|p| MemoryStore::open(&p, "akb-mcp").ok())
            .filter(|st| st.root().join("index.md").is_file())
            .map(|st| {
                let ns = st.namespace();
                vec![entry(&ns, format!("memory ({ns})"), st.root())]
            })
            .unwrap_or_default()
    }

    /// The Markdown of a memory resource: the `memory_context` digest of that layer, or of every
    /// layer for `akb-memory://`.
    pub fn read_resource(&self, uri: &str) -> Result<String, OkfError> {
        let unknown = || {
            OkfError::validation(format!("unknown resource {uri}"))
                .with_hint("resources/list names the memory resources")
        };
        let ns = uri.strip_prefix(RESOURCE_SCHEME).ok_or_else(unknown)?;
        if !self.uses_memory_daemon() {
            return Err(unknown());
        }
        let budget = 6000;
        if let Some(f) = self.federation(&self.config.actor)? {
            if ns.is_empty() {
                return f.context(None, budget, None, self.now());
            }
            return f.layer_context(ns, budget, self.now())?.ok_or_else(unknown);
        }
        let st = MemoryStore::open(self.memory_path(&Map::new())?, "akb-mcp")?;
        if ns.is_empty() || ns == st.namespace() {
            return st.context(None, budget, self.now());
        }
        Err(unknown())
    }
}

pub(crate) fn tools() -> Vec<Entry> {
    vec![
        Entry {
            spec: ToolSpec {
                name: "memory_recall",
                title: "Recall memories",
                description: "Ranked recall of current memories (deprecated ones only with all: true, each with its successor). Call this before memory_remember to avoid duplicates. Returns id, ref, title, score, trust tier, status, staleness and a snippet; scoped servers merge every layer (session > agent > user > global) and add scope.",
                input_schema: obj(
                    json!({"bundle": mb(), "query": {"type": "string"}, "limit": {"type": "integer", "minimum": 1, "default": 10}, "tag": {"type": "string"}, "all": {"type": "boolean"}, "scopes": scopes_prop(), "applies_to": applies_prop(), "archived": {"type": "boolean", "description": "Scoped servers: also search archived sessions"}}),
                    &["query"],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let q = req(a, "query")?;
                let limit = num(a, "limit", 10);
                if let Some(f) = fed(tb, a)? {
                    let at = a.get("applies_to").map(|_| list(a, "applies_to"));
                    let hits = f.recall(
                        &q,
                        limit,
                        s(a, "tag"),
                        flag(a, "all"),
                        scopes(a)?.as_deref(),
                        at.as_deref(),
                        flag(a, "archived"),
                        tb.now(),
                    )?;
                    return Ok(json!({"results": hits, "count": hits.len()}));
                }
                let hits = store(tb, a, false)?.recall(
                    &q,
                    limit,
                    s(a, "tag"),
                    flag(a, "all"),
                    tb.now(),
                )?;
                Ok(json!({"results": hits, "count": hits.len()}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_get",
                title: "Get memory",
                description: "Read one memory by id, alias or namespace/id: verbatim frontmatter (provenance, verified events, typed links), body and etag (pass it as if_match when editing). Refs from archived recall (memory_recall with archived: true) work as returned.",
                input_schema: obj(
                    json!({"bundle": mb(), "id": {"type": "string"}, "archived": {"type": "boolean", "description": "Scoped servers: also look up an unqualified id in archived sessions"}}),
                    &["id"],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let id = req(a, "id")?;
                if let Some(f) = fed(tb, a)? {
                    return Ok(json!(f.get_in(&id, flag(a, "archived"))?));
                }
                Ok(json!(store(tb, a, false)?.get(&id)?))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_context",
                title: "Memory context digest",
                description: "A compact markdown digest of the memory for the context window: relevant or most trusted current memories, open contradictions and recent activity. Scoped servers give one section per layer within a budget share.",
                input_schema: obj(
                    json!({"bundle": mb(), "query": {"type": "string"}, "budget": {"type": "integer", "minimum": 500, "default": 6000}, "scopes": scopes_prop()}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let q = s(a, "query");
                let budget = num(a, "budget", 6000);
                if let Some(f) = fed(tb, a)? {
                    return Ok(
                        json!({"markdown": f.context(q.as_deref(), budget, scopes(a)?.as_deref(), tb.now())?}),
                    );
                }
                Ok(
                    json!({"markdown": store(tb, a, false)?.context(q.as_deref(), budget, tb.now())?}),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_stats",
                title: "Memory statistics",
                description: "Counts by trust tier and status, stale memories, open contradictions, log activity and the update:creation ratio (is the memory compounding or just accumulating?). Scoped servers report each layer.",
                input_schema: obj(json!({"bundle": mb()}), &[]),
                read_only: true,
            },
            handler: |tb, a| {
                if let Some(f) = fed(tb, a)? {
                    let mut out = vec![];
                    for l in f.layers.iter().filter(|l| l.exists()) {
                        let mut v = MemoryStore::open(&l.path, f.actor.clone())?.stats(tb.now())?;
                        v["scope"] = json!(l.scope);
                        out.push(v);
                    }
                    return Ok(json!({"layers": out}));
                }
                store(tb, a, false)?.stats(tb.now())
            },
        },
        Entry {
            spec: ToolSpec {
                name: "akb_prime",
                title: "Briefing",
                description: "A short Markdown briefing for re-orienting after a lost or compacted session: the knowledge bundles in the working directory (what each holds, where to start, recent changes, open contradictions), the memory layers with recent memories and the last archived session, and with query the most relevant concepts and memories. Call it first when you do not know what is here.",
                input_schema: obj(
                    json!({"query": {"type": "string", "description": "the task, to list the most relevant concepts and memories"}, "bundles": {"type": "array", "items": {"type": "string"}, "description": "knowledge bundles (default: discovered in the working directory)"}, "budget": {"type": "integer", "minimum": 500, "default": 6000}, "limit": {"type": "integer", "minimum": 1, "default": 5}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let cwd = tb
                    .config
                    .cwd
                    .clone()
                    .or_else(|| std::env::current_dir().ok())
                    .unwrap_or_else(|| std::path::PathBuf::from("."));
                let bundles = {
                    let v = list(a, "bundles");
                    if v.is_empty() {
                        tb.config.bundle.clone().map(|b| vec![b])
                    } else {
                        Some(
                            v.iter()
                                .map(|p| tb.check_path(std::path::Path::new(p)))
                                .collect::<Result<Vec<_>, _>>()?,
                        )
                    }
                };
                let memory = tb.federation(&actor(tb, a)?).ok().flatten();
                let b = akb_memory::prime::brief(
                    &cwd,
                    akb_memory::prime::PrimeOptions {
                        query: s(a, "query"),
                        bundles,
                        memory,
                        limit: num(a, "limit", 5),
                        ..Default::default()
                    },
                    tb.now(),
                )?;
                Ok(
                    json!({"markdown": akb_memory::prime::render(&b, num(a, "budget", 6000)), "briefing": b}),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_scopes",
                title: "Memory layers",
                description: "Scoped servers: the configured layers (scope, namespace, path, writable), the default write scope, agent and session ids, and the detected applicability.",
                input_schema: obj(json!({}), &[]),
                read_only: true,
            },
            handler: |tb, a| match fed(tb, a)? {
                Some(f) => Ok(f.describe()),
                None => Ok(json!({"layers": [], "scoped": false})),
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_remember",
                title: "Remember",
                description: "Store a new memory as an OKF concept with provenance (generated.by = your actor), optional sources, tags, confidence, freshness deadline and typed links (rel: depends-on, supports, references, derived-from, relates-to, supersedes, …). Titles should be falsifiable claims. Scoped servers write to one layer (scope, default session). Returns the record and similar existing memories — if one matches, prefer memory_update or memory_link.",
                input_schema: obj(
                    json!({
                        "bundle": mb(),
                        "scope": scope_prop(),
                        "title": {"type": "string"},
                        "content": {"type": "string", "description": "markdown"},
                        "type": {"type": "string", "default": "Memory", "description": "e.g. Memory, Claim, Decision, Observation, Preference"},
                        "description": {"type": "string"},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "sources": {"type": "array", "items": {"type": "string"}, "description": "URLs or bundle paths"},
                        "links": {"type": "array", "items": {"type": "object", "properties": {"rel": {"type": "string"}, "to": {"type": "string"}, "note": {"type": "string"}}, "required": ["rel", "to"]}},
                        "id": {"type": "string"},
                        "confidence": {"type": "string", "enum": ["high", "medium", "low"]},
                        "stale_after": {"type": "string", "description": "RFC 3339 instant or YYYY-MM-DD"},
                        "applies_to": applies_prop(),
                        "shared": {"type": "boolean", "description": "Agent scope: other agents configured to read shared memories may see it (x-akb-shared)"},
                        "actor": {"type": "string"}
                    }),
                    &["title", "content"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let links: Vec<LinkSpec> = match a.get("links") {
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|e| OkfError::usage(format!("links: {e}")))?,
                    None => vec![],
                };
                let mut extra = Map::new();
                if flag(a, "shared") {
                    extra.insert(akb_memory::SHARED.into(), json!(true));
                }
                let r = Remember {
                    title: req(a, "title")?,
                    content: req(a, "content")?,
                    type_name: s(a, "type"),
                    description: s(a, "description"),
                    tags: list(a, "tags"),
                    sources: list(a, "sources"),
                    links,
                    id: s(a, "id"),
                    confidence: s(a, "confidence"),
                    stale_after: s(a, "stale_after"),
                    status: None,
                    applies_to: list(a, "applies_to"),
                    extra,
                };
                if let Some(f) = fed(tb, a)? {
                    let (rec, similar) = f.remember(&r, scope(a)?, tb.now())?;
                    return Ok(json!({"memory": rec, "similar": similar}));
                }
                let (rec, similar) = store(tb, a, true)?.remember(&r, tb.now())?;
                Ok(json!({"memory": rec, "similar": similar}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_update",
                title: "Update memory",
                description: "Replace or append content, or change title/tags/description. Moves generated.at, so earlier verifications stop counting toward trust (a human must re-verify). Pass if_match (the etag you read) so a concurrent edit is not overwritten.",
                input_schema: obj(
                    json!({"bundle": mb(), "if_match": im(), "id": {"type": "string"}, "content": {"type": "string"}, "append": {"type": "string"}, "title": {"type": "string"}, "description": {"type": "string"}, "tags": {"type": "array", "items": {"type": "string"}}, "actor": {"type": "string"}}),
                    &["id"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let u = Update {
                    content: s(a, "content"),
                    append: s(a, "append"),
                    title: s(a, "title"),
                    description: s(a, "description"),
                    tags: a.get("tags").map(|_| list(a, "tags")),
                };
                let id = req(a, "id")?;
                if let Some(f) = fed(tb, a)? {
                    return Ok(json!(f.update(&id, &u, tb.now())?));
                }
                Ok(json!(store(tb, a, false)?.update(&id, &u, tb.now())?))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_verify",
                title: "Verify memory",
                description: "Record a verification event. Only record one when the content was actually checked; a human:<id> actor makes the memory human-reviewed.",
                input_schema: obj(
                    json!({"bundle": mb(), "if_match": im(), "id": {"type": "string"}, "by": {"type": "string", "description": "actor, e.g. human:jane or process:nightly-check"}}),
                    &["id", "by"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let by = req(a, "by")?;
                let id = req(a, "id")?;
                tb.check_actor(&by, &format!("akb memory verify <bundle> {id} --by {by}"))?;
                if let Some(f) = fed(tb, a)? {
                    return Ok(json!(f.verify(&id, &by, tb.now())?));
                }
                Ok(json!(store(tb, a, false)?.verify(&id, &by, tb.now())?))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_link",
                title: "Link memories",
                description: "Add a typed AI-XF relationship from one memory to another (depends-on, supports, references, derived-from, part-of, relates-to, describes, supersedes, …) with a body mirror link. Scoped servers store the edge in the source's layer, qualified when the target is in another layer; `supersedes` toward a broader layer hides the broader memory.",
                input_schema: obj(
                    json!({"bundle": mb(), "if_match": im(), "from": {"type": "string"}, "rel": {"type": "string"}, "to": {"type": "string"}, "note": {"type": "string"}, "actor": {"type": "string"}}),
                    &["from", "rel", "to"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let (from, rel, to) = (req(a, "from")?, req(a, "rel")?, req(a, "to")?);
                let note = s(a, "note");
                if let Some(f) = fed(tb, a)? {
                    return Ok(json!(f.link(
                        &from,
                        &rel,
                        &to,
                        note.as_deref(),
                        tb.now()
                    )?));
                }
                Ok(json!(store(tb, a, false)?.link(
                    &from,
                    &rel,
                    &to,
                    note.as_deref(),
                    tb.now()
                )?))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_contradict",
                title: "Record contradiction",
                description: "Record that two memories disagree (an open contradicts edge). Do not rewrite either memory to make them agree; a person resolves it.",
                input_schema: obj(
                    json!({"bundle": mb(), "if_match": im(), "a": {"type": "string"}, "b": {"type": "string"}, "note": {"type": "string"}, "actor": {"type": "string"}}),
                    &["a", "b"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let (x, y) = (req(a, "a")?, req(a, "b")?);
                let note = s(a, "note");
                if let Some(f) = fed(tb, a)? {
                    return Ok(json!(f.contradict(&x, &y, note.as_deref(), tb.now())?));
                }
                Ok(json!(store(tb, a, false)?.contradict(
                    &x,
                    &y,
                    note.as_deref(),
                    tb.now()
                )?))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_resolve",
                title: "Resolve contradiction",
                description: "Resolve a contradiction with an outcome: superseded (then retire the loser with memory_forget), reconciled, or both-stand.",
                input_schema: obj(
                    json!({"bundle": mb(), "if_match": im(), "a": {"type": "string"}, "b": {"type": "string"}, "outcome": {"type": "string", "enum": ["superseded", "reconciled", "both-stand"]}, "by": {"type": "string"}}),
                    &["a", "b", "outcome", "by"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let by = req(a, "by")?;
                let (x, y, o) = (req(a, "a")?, req(a, "b")?, req(a, "outcome")?);
                tb.check_actor(
                    &by,
                    &format!("akb memory resolve <bundle> {x} {y} --outcome {o} --by {by}"),
                )?;
                if let Some(f) = fed(tb, a)? {
                    return Ok(json!(f.resolve(&x, &y, &o, &by, tb.now())?));
                }
                Ok(json!(store(tb, a, false)?.resolve(
                    &x,
                    &y,
                    &o,
                    &by,
                    tb.now()
                )?))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_forget",
                title: "Retire memory",
                description: "Retire a memory as a tombstone (status: deprecated, optional successor via superseded_by and a superseded-by/merged-into edge, log entry). Files are never deleted.",
                input_schema: obj(
                    json!({"bundle": mb(), "if_match": im(), "id": {"type": "string"}, "reason": {"type": "string"}, "successor": {"type": "string"}, "merged": {"type": "boolean"}, "actor": {"type": "string"}}),
                    &["id"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let id = req(a, "id")?;
                let (reason, succ) = (s(a, "reason"), s(a, "successor"));
                if let Some(f) = fed(tb, a)? {
                    return Ok(json!(f.forget(
                        &id,
                        reason.as_deref(),
                        succ.as_deref(),
                        flag(a, "merged"),
                        tb.now()
                    )?));
                }
                Ok(json!(store(tb, a, false)?.forget(
                    &id,
                    reason.as_deref(),
                    succ.as_deref(),
                    flag(a, "merged"),
                    tb.now()
                )?))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_promote",
                title: "Promote memory",
                description: "Scoped servers: move a memory to a broader layer (to: agent or user; parent for a subagent's parent session). Copies it with a derived-from edge and tombstones the original. Trust starts over in the target. Agents cannot promote to global.",
                input_schema: obj(
                    json!({"if_match": im(), "id": {"type": "string"}, "to": {"type": "string", "enum": ["agent", "user", "global", "parent"]}, "reason": {"type": "string"}, "actor": {"type": "string"}}),
                    &["id", "to"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                let f = fed(tb, a)?.ok_or_else(|| {
                    OkfError::usage("memory_promote needs a scoped server (akb mcp --scoped)")
                })?;
                f.promote(
                    &req(a, "id")?,
                    &req(a, "to")?,
                    s(a, "reason").as_deref(),
                    tb.now(),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_session_end",
                title: "End session",
                description: "Scoped servers: archive this session's layer (moved, never deleted) and list promotion candidates. Promote what should outlive the session first.",
                input_schema: obj(json!({"actor": {"type": "string"}}), &[]),
                read_only: false,
            },
            handler: |tb, a| {
                let f = fed(tb, a)?.ok_or_else(|| {
                    OkfError::usage("memory_session_end needs a scoped server (akb mcp --scoped)")
                })?;
                f.end_session(tb.now())
            },
        },
    ]
}
