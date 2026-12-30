//! `memory_*` tools.

use akb_memory::{LinkSpec, MemoryStore, Remember, Update};
use akb_okf::envelope::OkfError;
use serde_json::{Map, Value, json};

use crate::tools::{Entry, ToolSpec, Toolbox, flag, list, now, num, obj, req, s, write_now};

fn store(tb: &Toolbox, a: &Map<String, Value>, create: bool) -> Result<MemoryStore, OkfError> {
    let root = tb.memory_path(a)?;
    let actor = s(a, "actor").unwrap_or_else(|| tb.config.actor.clone());
    tb.check_actor(&actor)?;
    let st = if create {
        MemoryStore::open_or_init(root, actor, None, write_now())
    } else {
        MemoryStore::open(root, actor)
    }?;
    Ok(st.with_if_match(s(a, "if_match")))
}

fn im() -> Value {
    json!({"type": "string", "description": "etag from memory_get or a previous write; the call fails with a conflict if the memory changed since"})
}

fn mb() -> Value {
    json!({"type": "string", "description": "Memory bundle directory. Defaults to the server's memory bundle."})
}

pub(crate) fn tools() -> Vec<Entry> {
    vec![
        Entry {
            spec: ToolSpec {
                name: "memory_recall",
                title: "Recall memories",
                description: "Ranked recall of current memories (deprecated ones only with all: true, each with its successor). Call this before memory_remember to avoid duplicates. Returns id, ref, title, score, trust tier, status, staleness and a snippet.",
                input_schema: obj(
                    json!({"bundle": mb(), "query": {"type": "string"}, "limit": {"type": "integer", "minimum": 1, "default": 10}, "tag": {"type": "string"}, "all": {"type": "boolean"}}),
                    &["query"],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                let hits = store(tb, a, false)?.recall(
                    &req(a, "query")?,
                    num(a, "limit", 10),
                    s(a, "tag"),
                    flag(a, "all"),
                    now(a)?,
                )?;
                Ok(json!({"results": hits, "count": hits.len()}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_get",
                title: "Get memory",
                description: "Read one memory by id, alias or namespace/id: verbatim frontmatter (provenance, verified events, typed links) and body.",
                input_schema: obj(json!({"bundle": mb(), "id": {"type": "string"}}), &["id"]),
                read_only: true,
            },
            handler: |tb, a| Ok(json!(store(tb, a, false)?.get(&req(a, "id")?)?)),
        },
        Entry {
            spec: ToolSpec {
                name: "memory_context",
                title: "Memory context digest",
                description: "A compact markdown digest of the memory for the context window: relevant or most trusted current memories, open contradictions and recent activity.",
                input_schema: obj(
                    json!({"bundle": mb(), "query": {"type": "string"}, "budget": {"type": "integer", "minimum": 500, "default": 6000}}),
                    &[],
                ),
                read_only: true,
            },
            handler: |tb, a| {
                Ok(
                    json!({"markdown": store(tb, a, false)?.context(s(a, "query").as_deref(), num(a, "budget", 6000), now(a)?)?}),
                )
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_stats",
                title: "Memory statistics",
                description: "Counts by trust tier and status, stale memories, open contradictions, log activity and the update:creation ratio (is the memory compounding or just accumulating?).",
                input_schema: obj(json!({"bundle": mb()}), &[]),
                read_only: true,
            },
            handler: |tb, a| store(tb, a, false)?.stats(now(a)?),
        },
        Entry {
            spec: ToolSpec {
                name: "memory_remember",
                title: "Remember",
                description: "Store a new memory as an OKF concept with provenance (generated.by = your actor), optional sources, tags, confidence, freshness deadline and typed links (rel: depends-on, supports, references, derived-from, relates-to, …). Titles should be falsifiable claims. Returns the record and similar existing memories — if one matches, prefer memory_update or memory_link.",
                input_schema: obj(
                    json!({
                        "bundle": mb(),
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
                };
                let (rec, similar) = store(tb, a, true)?.remember(&r, write_now())?;
                Ok(json!({"memory": rec, "similar": similar}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_update",
                title: "Update memory",
                description: "Replace or append content, or change title/tags/description. Moves generated.at, so earlier verifications stop counting toward trust (a human must re-verify).",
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
                Ok(json!(store(tb, a, false)?.update(
                    &req(a, "id")?,
                    &u,
                    write_now()
                )?))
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
                tb.check_actor(&by)?;
                Ok(json!(store(tb, a, false)?.verify(
                    &req(a, "id")?,
                    &by,
                    write_now()
                )?))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "memory_link",
                title: "Link memories",
                description: "Add a typed AI-XF relationship from one memory to another (depends-on, supports, references, derived-from, part-of, relates-to, describes, …) with a body mirror link.",
                input_schema: obj(
                    json!({"bundle": mb(), "if_match": im(), "from": {"type": "string"}, "rel": {"type": "string"}, "to": {"type": "string"}, "note": {"type": "string"}, "actor": {"type": "string"}}),
                    &["from", "rel", "to"],
                ),
                read_only: false,
            },
            handler: |tb, a| {
                Ok(json!(store(tb, a, false)?.link(
                    &req(a, "from")?,
                    &req(a, "rel")?,
                    &req(a, "to")?,
                    s(a, "note").as_deref(),
                    write_now()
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
                Ok(json!(store(tb, a, false)?.contradict(
                    &req(a, "a")?,
                    &req(a, "b")?,
                    s(a, "note").as_deref(),
                    write_now()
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
                tb.check_actor(&by)?;
                Ok(json!(store(tb, a, false)?.resolve(
                    &req(a, "a")?,
                    &req(a, "b")?,
                    &req(a, "outcome")?,
                    &by,
                    write_now()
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
                Ok(json!(store(tb, a, false)?.forget(
                    &req(a, "id")?,
                    s(a, "reason").as_deref(),
                    s(a, "successor").as_deref(),
                    flag(a, "merged"),
                    write_now()
                )?))
            },
        },
    ]
}
