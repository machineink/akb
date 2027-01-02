// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The §11 conformance ladder, and the analysis shared with [`crate::validate`].
//!
//! | Level | Requirements |
//! |---|---|
//! | 0 | Valid OKF v0.3: every frontmatter block parses as a mapping with no repeated key; reserved files keep their structures. A `.md` without frontmatter or `type` is only a warning. |
//! | 1 | Level 0, every concept has a unique `id` (without `/`), and a root manifest declaring `ai-xf` and `name`. |
//! | 2 | Level 1, every `links` entry is a valid link object (a `to` qualified with the bundle's own namespace is not), same-bundle links are mirrored in the body, every concept carries a trust signal, every `media` entry has a `uri`, every link `state` is `open`/`resolved` and every `resolved` map has `by`. |
//! | 3 | Level 2, a valid manifest `namespace`, cross-bundle references qualified, and `vocabularies` (bundle or federation). |
//!
//! Broken links never lower the level (§11.1), as in the reference validator.

use std::collections::BTreeSet;

use akb_okf::bundle::{NotConceptReason, ReservedKind};
use akb_okf::markdown::{self, LinkKind};
use akb_okf::model::{Frontmatter, is_absent, list_items, scalar_str, timestamp_problem};
use akb_okf::time::{Instant, TimestampForm};
use akb_okf::yaml::{YamlNote, YamlNoteKind};
use percent_encoding::percent_decode_str;
use serde::Serialize;
use serde_json::Value;

use crate::contradictions::{ContradictionOptions, StateReason, contradictions};
use crate::federation::{FedResolution, Federation, ResolutionStep, resolve_in_bundle};
use crate::identity::{self, AixfBundle};
use crate::lifecycle::{RetirementIssueKind, retirement_issues};
use crate::links::{
    LinkEntry, Rel, ToKind, TypedLink, classify_to, concept_links, is_malformed_qualified,
};
use crate::manifest::is_hash_form;
use crate::validate as r;

/// Where a bundle's conformance is assessed.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Scope<'a> {
    /// The bundle alone.
    Single,
    /// As a member of a federation (the bundle must be held by it).
    Federated(&'a Federation),
}

/// The level a bundle reaches and every unmet requirement.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LevelReport {
    /// Highest level fully satisfied; `None` when not even Level 0 is.
    pub level: Option<u8>,
    /// `(level, reason)` for every unmet requirement, in check order.
    pub unmet: Vec<(u8, String)>,
}

impl LevelReport {
    /// `true` when the bundle satisfies `level`.
    pub fn meets(&self, level: u8) -> bool {
        self.level.is_some_and(|l| l >= level)
    }
}

/// The conformance level of a bundle on its own (§11).
pub fn conformance_level(b: &AixfBundle) -> LevelReport {
    let unmet = analyse(b, Scope::Single).unmet;
    LevelReport {
        level: level_of(&unmet),
        unmet,
    }
}

/// The conformance level of the bundle held under `namespace`, resolving references across
/// the federation and accepting federation-level vocabularies (§9.5). `None` when not held.
pub fn conformance_level_federated(fed: &Federation, namespace: &str) -> Option<LevelReport> {
    let b = fed.bundle(namespace)?;
    let unmet = analyse(b, Scope::Federated(fed)).unmet;
    Some(LevelReport {
        level: level_of(&unmet),
        unmet,
    })
}

pub(crate) fn level_of(unmet: &[(u8, String)]) -> Option<u8> {
    let lowest = unmet.iter().map(|(l, _)| *l).min();
    match lowest {
        None => Some(3),
        Some(0) => None,
        Some(l) => Some(l - 1),
    }
}

pub(crate) struct Finding {
    pub rule: &'static str,
    pub id: String,
    pub path: String,
    pub message: String,
    pub line: Option<usize>,
}

#[derive(Default)]
pub(crate) struct Analysis {
    pub findings: Vec<Finding>,
    pub unmet: Vec<(u8, String)>,
}

impl Analysis {
    fn find(
        &mut self,
        rule: &'static str,
        id: &str,
        path: &str,
        message: String,
        line: Option<usize>,
    ) {
        self.findings.push(Finding {
            rule,
            id: id.to_string(),
            path: path.to_string(),
            message,
            line,
        });
    }
    fn unmet(&mut self, level: u8, reason: String) {
        self.unmet.push((level, reason));
    }
}

const OKF_TRUST_FIELDS: [&str; 5] = ["sources", "generated", "verified", "status", "stale_after"];
const CONFIDENCE: [&str; 3] = ["high", "medium", "low"];
const PROVENANCE_SOURCE: [&str; 4] = ["primary", "secondary", "synthesis", "external"];
const BAD_ACTOR_PREFIXES: [&str; 2] = ["agent:", "pipeline:"];

fn duplicate_notes(notes: &[YamlNote]) -> impl Iterator<Item = &YamlNote> {
    notes
        .iter()
        .filter(|n| n.kind == YamlNoteKind::DuplicateKey)
}

fn level0(b: &AixfBundle, a: &mut Analysis) {
    for n in &b.okf.non_concepts {
        match &n.reason {
            NotConceptReason::InvalidYaml { error } => a.unmet(
                0,
                format!(
                    "{}: frontmatter does not parse as a YAML mapping: {}",
                    n.path, error.message
                ),
            ),
            NotConceptReason::Unclosed => {
                a.unmet(0, format!("{}: frontmatter block is not closed", n.path))
            }
            NotConceptReason::NotUtf8 => a.unmet(0, format!("{}: not valid UTF-8", n.path)),
            _ => {}
        }
        if let Some(fm) = &n.frontmatter {
            for d in duplicate_notes(&fm.notes) {
                a.unmet(
                    0,
                    format!(
                        "{}: frontmatter repeats the key `{}` (OKF §4)",
                        n.path, d.detail
                    ),
                );
            }
        }
    }
    for c in &b.okf.concepts {
        for d in duplicate_notes(&c.frontmatter.notes) {
            a.unmet(
                0,
                format!(
                    "{}: frontmatter repeats the key `{}` (OKF §4)",
                    c.path, d.detail
                ),
            );
        }
    }
    for rf in &b.okf.reserved {
        if let Some(e) = &rf.front_error {
            a.unmet(
                0,
                format!("{}: frontmatter does not parse: {}", rf.path, e.message),
            );
        }
        if let Some(fm) = &rf.frontmatter {
            for d in duplicate_notes(&fm.notes) {
                a.unmet(
                    0,
                    format!(
                        "{}: frontmatter repeats the key `{}` (OKF §4)",
                        rf.path, d.detail
                    ),
                );
            }
        }
        match rf.kind {
            ReservedKind::Log => {
                if rf.raw_front.is_some() {
                    a.unmet(
                        0,
                        format!("{}: log.md has no frontmatter (OKF v0.3 §9)", rf.path),
                    );
                }
                for line in rf.body.lines() {
                    if let Some(h) = line.strip_prefix("## ")
                        && !akb_okf::time::is_iso_date(h.trim())
                    {
                        a.unmet(
                            0,
                            format!(
                                "{}: log.md date heading `{}` must be YYYY-MM-DD (OKF v0.3 §9)",
                                rf.path,
                                h.trim()
                            ),
                        );
                    }
                }
            }
            ReservedKind::Index => {
                if rf.path != "index.md" && rf.raw_front.is_some() {
                    a.unmet(0, format!("{}: an index.md below the bundle root has no frontmatter (OKF v0.3 §8)", rf.path));
                }
            }
        }
    }
}

fn manifest_checks(b: &AixfBundle, scope: Scope<'_>, a: &mut Analysis) {
    let mf = crate::MANIFEST_FILE;
    let (mid, mpath) = ("manifest", b.manifest_file.as_deref().unwrap_or(mf));
    let Some(_) = &b.manifest_file else {
        a.unmet(1, format!("{mf}: missing (required at Level 1)"));
        a.unmet(
            3,
            format!("{mf}: missing, so no namespace (required at Level 3)"),
        );
        a.find(r::MANIFEST_MISSING, mid, mf, format!("no {mf} at the bundle root; AI-XF Core (Level 1) needs one declaring ai-xf and name"), None);
        vocab_check(b, scope, a, false);
        return;
    };
    if mpath != mf {
        a.find(
            r::MANIFEST_LEGACY_SPELLING,
            mid,
            mpath,
            format!("{mpath} is an earlier spelling; rename it to {mf}"),
            None,
        );
    }
    let Some(m) = &b.manifest else {
        let why = b
            .manifest_error
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        a.unmet(1, format!("{mpath}: does not parse ({why})"));
        a.unmet(3, format!("{mpath}: does not parse, so no namespace"));
        a.find(
            r::MANIFEST_INVALID,
            mid,
            mpath,
            format!("{mpath} does not parse as a YAML mapping: {why}"),
            None,
        );
        vocab_check(b, scope, a, false);
        return;
    };
    for k in &m.duplicate_keys {
        a.find(
            r::MANIFEST_DUPLICATE_KEY,
            mid,
            mpath,
            format!("manifest writes `{k}` more than once; the last value is used"),
            None,
        );
    }
    if let Some(old) = &m.legacy_version_key {
        a.find(
            r::MANIFEST_LEGACY_SPELLING,
            mid,
            mpath,
            format!("manifest key `{old}` is an earlier spelling; rename it to `ai-xf`"),
            None,
        );
    }
    if m.ai_xf.is_none() {
        a.unmet(1, format!("{mpath}: does not declare `ai-xf`"));
        a.find(
            r::MANIFEST_VERSION_MISSING,
            mid,
            mpath,
            "manifest does not declare `ai-xf` (the spec version it targets)".into(),
            None,
        );
    }
    if m.name.is_none() {
        a.unmet(1, format!("{mpath}: does not declare `name`"));
        a.find(
            r::MANIFEST_NAME_MISSING,
            mid,
            mpath,
            "manifest does not declare `name`".into(),
            None,
        );
    }
    if m.raw.contains_key("digest") {
        a.find(r::MANIFEST_DIGEST, mid, mpath, "a bundle's own manifest MUST NOT carry its digest: the manifest is inside the hashed content (§9.5)".into(), None);
    }
    match &m.namespace {
        None => {
            a.unmet(3, format!("{mpath}: does not declare `namespace`"));
            a.find(
                r::MANIFEST_NAMESPACE_MISSING,
                mid,
                mpath,
                "manifest declares no `namespace`; a bundle in a federation MUST (§9.1)".into(),
                None,
            );
        }
        Some(ns) if !crate::manifest::is_valid_namespace(ns) => {
            a.unmet(
                3,
                format!("{mpath}: `namespace: {ns}` is not lowercase kebab-case"),
            );
            a.find(
                r::MANIFEST_NAMESPACE_INVALID,
                mid,
                mpath,
                format!("`namespace: {ns}` must be lowercase kebab-case (§9.1)"),
                None,
            );
        }
        _ => {}
    }
    vocab_check(b, scope, a, true);
}

fn vocab_check(b: &AixfBundle, scope: Scope<'_>, a: &mut Analysis, report: bool) {
    let own = b
        .manifest
        .as_ref()
        .and_then(|m| m.vocabularies.as_ref())
        .is_some_and(|v| v.is_complete());
    let fed =
        matches!(scope, Scope::Federated(f) if f.vocabularies().is_some_and(|v| v.is_complete()));
    if !own && !fed {
        a.unmet(
            3,
            format!(
                "{}: no `vocabularies` with `types` and `rels` (bundle or federation)",
                crate::MANIFEST_FILE
            ),
        );
        if report {
            a.find(r::MANIFEST_VOCABULARIES_MISSING, "manifest", b.manifest_file.as_deref().unwrap_or(crate::MANIFEST_FILE), "no `vocabularies` with `types` and `rels` in the manifest (or the federation manifest) (§9.3)".into(), None);
        }
    }
}

fn identity_checks(b: &AixfBundle, a: &mut Analysis) {
    for c in &b.okf.concepts {
        let line = c.frontmatter.line_of("id");
        match identity::declared_id(c) {
            None => {
                a.unmet(1, format!("{}: missing `id`", c.path));
                a.find(
                    r::ID_MISSING,
                    &c.id,
                    &c.path,
                    format!(
                        "concept has no `id`; its identity falls back to the path `{}`",
                        c.id
                    ),
                    c.frontmatter.line_of("type"),
                );
            }
            Some(id) => {
                if id.contains('/') {
                    a.unmet(1, format!("{}: id `{id}` contains `/`", c.path));
                    a.find(r::ID_CONTAINS_SLASH, &c.id, &c.path, format!("id `{id}` must not contain `/`, which is reserved for qualified references (§5.2)"), line);
                } else if !id.split('-').all(|w| {
                    !w.is_empty()
                        && w.chars()
                            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
                }) {
                    a.find(
                        r::ID_PATTERN,
                        &c.id,
                        &c.path,
                        format!("id `{id}` is not lowercase words separated by `-` (§5.2)"),
                        line,
                    );
                }
            }
        }
    }
    for d in b.duplicate_ids() {
        for p in &d.paths[1..] {
            a.unmet(
                1,
                format!("{p}: duplicate id `{}` (also in {})", d.id, d.paths[0]),
            );
            let line = b
                .okf
                .concepts
                .iter()
                .find(|c| &c.path == p)
                .and_then(|c| c.frontmatter.line_of("id"));
            a.find(
                r::ID_DUPLICATE,
                &akb_okf::paths::concept_id(p),
                p,
                format!(
                    "duplicate id `{}` (also in {}); ids MUST be unique (§5.2)",
                    d.id, d.paths[0]
                ),
                line,
            );
        }
    }
    for col in b.alias_collisions() {
        for p in &col.losers {
            let why = if col.shadowed_by_id {
                format!("it is the id of {}", col.winner)
            } else {
                format!("{} claims it first", col.winner)
            };
            let line = b
                .okf
                .concepts
                .iter()
                .find(|c| &c.path == p)
                .and_then(|c| c.frontmatter.line_of("aliases"));
            a.find(
                r::ALIASES_COLLISION,
                &akb_okf::paths::concept_id(p),
                p,
                format!(
                    "alias `{}` cannot name this concept: {why} (§6.6)",
                    col.alias
                ),
                line,
            );
        }
    }
}

/// Body link targets of one concept, for the §6.4 mirroring rule.
struct Mirrors {
    /// Identities of concepts the body links resolve to.
    ids: BTreeSet<String>,
    /// Decoded targets as written (without fragment), their file stems, and `ai-xf://` targets
    /// without the scheme: the reference validator's looser matching.
    texts: BTreeSet<String>,
}

fn stem(s: &str) -> &str {
    let last = s.rsplit('/').next().unwrap_or(s);
    match last.rfind('.') {
        Some(i) if i > 0 => &last[..i],
        _ => last,
    }
}

fn mirrors(b: &AixfBundle, c: &akb_okf::Concept) -> Mirrors {
    let mut m = Mirrors {
        ids: BTreeSet::new(),
        texts: BTreeSet::new(),
    };
    for l in markdown::analyse(&c.body).links {
        if l.kind == LinkKind::Image {
            continue;
        }
        let raw = l.target.trim();
        let no_frag = raw.split('#').next().unwrap_or("");
        let decoded = percent_decode_str(no_frag).decode_utf8_lossy().to_string();
        if let ToKind::Qualified {
            namespace,
            id,
            explicit: true,
            ..
        } = classify_to(&decoded)
        {
            m.texts.insert(format!("{namespace}/{id}"));
        }
        if l.kind == LinkKind::Autolink {
            continue;
        }
        m.texts.insert(stem(&decoded).to_string());
        m.texts.insert(decoded);
        if let Some(t) = b
            .okf
            .resolve_ref(&c.path, raw, false)
            .concept_id()
            .and_then(|cid| b.concept_by_path_id(cid))
        {
            m.ids.insert(identity::identity(t));
        }
    }
    m
}

impl Mirrors {
    fn covers(&self, res: &FedResolution, to: &str) -> bool {
        res.target
            .as_ref()
            .is_some_and(|(_, id)| self.ids.contains(id))
            || self.texts.contains(to)
            || self.texts.contains(stem(to))
    }
}

fn actor_checks(fm: &Frontmatter, links: &[&TypedLink], mut report: impl FnMut(String, String)) {
    let mut actors: Vec<(String, String)> = vec![];
    if let Some(by) = fm.generated().and_then(|g| g.by) {
        actors.push(("generated.by".into(), by));
    }
    for v in fm.verified() {
        if let Some(by) = v.by {
            actors.push((format!("verified[{}].by", v.index), by));
        }
    }
    for s in fm.sources() {
        if let Some(a) = s.author {
            actors.push((format!("sources[{}].author", s.index), a));
        }
    }
    for l in links {
        if let Some(by) = &l.by {
            actors.push((format!("links[{}].by", l.index), by.clone()));
        }
        for v in &l.verified {
            if let Some(by) = &v.by {
                actors.push((
                    format!("links[{}].verified[{}].by", l.index, v.index),
                    by.clone(),
                ));
            }
        }
        if let Some(by) = l.resolved.as_ref().and_then(|r| r.by.clone()) {
            actors.push((format!("links[{}].resolved.by", l.index), by));
        }
    }
    for (where_, actor) in actors {
        if BAD_ACTOR_PREFIXES.iter().any(|p| actor.starts_with(p)) {
            report(where_, actor);
        }
    }
}

fn concept_checks(b: &AixfBundle, scope: Scope<'_>, c: &akb_okf::Concept, a: &mut Analysis) {
    let fm = &c.frontmatter;
    let (cid, path) = (c.id.as_str(), c.path.as_str());
    let line = |k: &str| fm.line_of(k);

    // Trust signals (Level 2) and the provenance map (§7.2, §7.3).
    let prov = fm.get("provenance");
    let has_prov = matches!(prov, Some(Value::Object(_)));
    if !has_prov && !OKF_TRUST_FIELDS.iter().any(|k| !is_absent(fm.get(k))) {
        a.unmet(
            2,
            format!("{path}: no trust signals (a provenance map or an OKF trust field)"),
        );
        a.find(r::TRUST_SIGNALS_MISSING, cid, path, "no trust signals: add a `provenance` map or an OKF trust field (generated, verified, sources, status, stale_after)".into(), None);
    }
    match prov {
        Some(Value::Object(p)) => {
            if let Some(v) = p.get("confidence").and_then(scalar_str)
                && !CONFIDENCE.contains(&v.as_str())
            {
                a.find(
                    r::PROVENANCE_CONFIDENCE_INVALID,
                    cid,
                    path,
                    format!("`provenance.confidence: {v}` is not high, medium or low (§7.2)"),
                    line("provenance"),
                );
            }
            if let Some(v) = p.get("source").and_then(scalar_str)
                && !PROVENANCE_SOURCE.contains(&v.as_str())
            {
                a.find(r::PROVENANCE_SOURCE_INVALID, cid, path, format!("`provenance.source: {v}` is not primary, secondary, synthesis or external (§7.2)"), line("provenance"));
            }
            for k in ["verified", "freshness", "reviewed"] {
                if p.get(k).is_some_and(|v| !v.is_null()) {
                    a.find(
                        r::PROVENANCE_DEPRECATED_KEY,
                        cid,
                        path,
                        format!(
                            "`provenance.{k}` is a deprecated v0.1 key; use the OKF field (§7.3)"
                        ),
                        line("provenance"),
                    );
                }
            }
        }
        Some(v) if !is_absent(Some(v)) => a.find(
            r::PROVENANCE_NOT_A_MAP,
            cid,
            path,
            "`provenance` should be a mapping (§7.2)".into(),
            line("provenance"),
        ),
        _ => {}
    }

    // AI-XF v0.2 spellings (§7.3).
    if fm.status().as_deref() == Some("active") {
        a.find(r::LEGACY_STATUS_ACTIVE, cid, path, "`status: active` is an AI-XF v0.2 spelling; OKF v0.3 consumers leave the concept out; write `status: stable` (§7.3)".into(), line("status"));
    }
    for (i, s) in list_items(fm.get("sources")).into_iter().enumerate() {
        let Value::Object(m) = s else { continue };
        if m.contains_key("withheld") {
            let ok = matches!(m.get("withheld"), Some(Value::Number(n)) if n.as_u64().is_some_and(|n| n >= 1))
                && m.len() == 1;
            if !ok {
                a.find(r::SOURCES_WITHHELD_INVALID, cid, path, format!("sources[{i}]: `withheld` must be the sole key with a positive integer count (§7.5)"), line("sources"));
            }
            continue;
        }
        if is_absent(m.get("resource")) && !is_absent(m.get("uri")) {
            a.find(
                r::LEGACY_SOURCE_URI,
                cid,
                path,
                format!(
                    "sources[{i}] has `uri` but no `resource`; rename `uri` to `resource` (§7.3)"
                ),
                line("sources"),
            );
        }
    }

    // Media (§8).
    let media = fm.get("media");
    if !matches!(media, None | Some(Value::Null) | Some(Value::Array(_))) {
        a.find(
            r::MEDIA_NOT_A_LIST,
            cid,
            path,
            "`media` should be a list".into(),
            line("media"),
        );
    }
    for (i, e) in list_items(media).into_iter().enumerate() {
        let uri = e
            .as_object()
            .and_then(|m| m.get("uri"))
            .and_then(scalar_str);
        if uri.is_none() {
            a.unmet(2, format!("{path}: media[{i}] has no `uri`"));
            a.find(
                r::MEDIA_URI_MISSING,
                cid,
                path,
                format!("media[{i}] must be a mapping with a `uri` (§8)"),
                line("media"),
            );
            continue;
        }
        match e.get("hash").and_then(scalar_str) {
            None => a.find(
                r::MEDIA_HASH_MISSING,
                cid,
                path,
                format!("media[{i}] has no `hash`; asset identity degrades to its URI (§8)"),
                line("media"),
            ),
            Some(h) if !is_hash_form(&h) => a.find(
                r::MEDIA_HASH_INVALID,
                cid,
                path,
                format!("media[{i}] `hash: {h}` is not `<algo>:<hex>` form (§8)"),
                line("media"),
            ),
            _ => {}
        }
    }

    // Links (§6).
    let links = concept_links(c);
    let lline = line("links");
    if links.not_a_list {
        a.find(
            r::LINKS_NOT_A_LIST,
            cid,
            path,
            "`links` should be a list; a single mapping is read as a list of one".into(),
            lline,
        );
    }
    let typed: Vec<&TypedLink> = links.typed().collect();
    actor_checks(fm, &typed, |where_, actor| {
        a.find(r::LEGACY_ACTOR_PREFIX, cid, path, format!("{where_} `{actor}` uses an AI-XF v0.2 actor prefix; use `<producer>/<version>` or `process:<id>` (§7.3, OKF v0.3 §7)"), None)
    });
    let mut mirror_set: Option<Mirrors> = None;
    for e in &links.entries {
        let t = match e {
            LinkEntry::NotAMapping { index } => {
                a.unmet(2, format!("{path}: links[{index}] is not a mapping"));
                a.find(
                    r::LINKS_ENTRY_INVALID,
                    cid,
                    path,
                    format!("links[{index}] must be a mapping with `rel` and `to` (§6.1)"),
                    lline,
                );
                continue;
            }
            LinkEntry::Withheld { index, valid, .. } => {
                if !valid {
                    a.unmet(
                        2,
                        format!("{path}: links[{index}] is a malformed withheld marker"),
                    );
                    a.find(r::LINKS_WITHHELD_INVALID, cid, path, format!("links[{index}]: `withheld` must be the sole key with a positive integer count (§6.1)"), lline);
                }
                continue;
            }
            LinkEntry::Typed(t) => t,
        };
        let w = format!("links[{}]", t.index);
        let rel = t.rel_kind();
        match &rel {
            None => {
                a.unmet(2, format!("{path}: {w} is missing `rel`"));
                a.find(
                    r::LINKS_ENTRY_INVALID,
                    cid,
                    path,
                    format!("{w} is missing `rel` (§6.1)"),
                    lline,
                );
            }
            Some(Rel::Custom(name)) if !b.declared_rels.contains(name) => {
                a.find(
                    r::LINKS_UNKNOWN_REL,
                    cid,
                    path,
                    format!("{w} uses non-core rel `{name}` (allowed; read as relates-to, §6.2)"),
                    lline,
                );
            }
            _ => {}
        }
        // Contradiction lifecycle (§6.5).
        let is_contradiction = rel == Some(Rel::Contradicts);
        if let Some(s) = &t.state {
            match t.declared_state() {
                None => {
                    a.unmet(
                        2,
                        format!("{path}: {w} `state: {s}` is not open or resolved"),
                    );
                    a.find(
                        r::CONTRADICTION_STATE_INVALID,
                        cid,
                        path,
                        format!("{w} `state: {s}` must be `open` or `resolved` (§6.5)"),
                        lline,
                    );
                }
                Some(_) if !is_contradiction => {
                    let shown = rel.as_ref().map_or("no rel", Rel::as_str);
                    a.find(r::CONTRADICTION_STATE_IGNORED, cid, path, format!("{w} `state` is meaningful on `contradicts` only and is ignored on `{shown}` (§6.5)"), lline);
                }
                Some(crate::links::LinkState::Resolved)
                    if t.resolved.is_none() && !t.resolved_malformed =>
                {
                    a.find(
                        r::CONTRADICTION_RESOLVED_WITHOUT_MAP,
                        cid,
                        path,
                        format!(
                            "{w} is `resolved` with no `resolved` map: who ruled, and when? (§6.5)"
                        ),
                        lline,
                    );
                }
                _ => {}
            }
        } else if is_contradiction {
            a.find(
                r::CONTRADICTION_NO_STATE,
                cid,
                path,
                format!("{w} contradicts with no `state`; read as open (§6.5)"),
                lline,
            );
        }
        if t.resolved_malformed || t.resolved.as_ref().is_some_and(|r| r.by.is_none()) {
            a.unmet(2, format!("{path}: {w} `resolved` has no `by`"));
            a.find(
                r::CONTRADICTION_RESOLVED_WITHOUT_BY,
                cid,
                path,
                format!("{w} `resolved` must be a mapping with `by` (§6.5)"),
                lline,
            );
        }
        if let Some(res) = &t.resolved
            && !res.outcome_is_known()
        {
            a.find(
                r::CONTRADICTION_OUTCOME_INVALID,
                cid,
                path,
                format!(
                    "{w} `resolved.outcome: {}` is not superseded, reconciled or both-stand (§6.5)",
                    res.outcome.as_deref().unwrap_or("")
                ),
                lline,
            );
        }
        // Edge verification and timestamps (§5.6, §6.1).
        for v in &t.verified {
            if v.by.is_none() || v.at.is_none() {
                a.find(r::LINKS_VERIFIED_INCOMPLETE, cid, path, format!("{w}.verified[{}] needs both `by` and `at`; it is ignored when the edge tier is derived (§6.1)", v.index), lline);
            }
        }
        for i in t.trust().superseded {
            a.find(r::LINKS_VERIFIED_BEFORE_CHANGE, cid, path, format!("{w}.verified[{i}] predates the edge's `at`, so it does not count toward the edge tier (§6.1)"), lline);
        }
        let mut stamps: Vec<(String, String, bool)> = vec![];
        if let Some(at) = &t.at {
            stamps.push((format!("{w}.at"), at.clone(), true));
        }
        if let Some(at) = t.resolved.as_ref().and_then(|r| r.at.clone()) {
            stamps.push((format!("{w}.resolved.at"), at, false));
        }
        for v in &t.verified {
            if let Some(at) = &v.at {
                stamps.push((format!("{w}.verified[{}].at", v.index), at.clone(), true));
            }
        }
        for (where_, value, compared) in stamps {
            if let Some(why) = timestamp_problem(&value) {
                a.find(
                    r::LINKS_TIMESTAMP_INVALID,
                    cid,
                    path,
                    format!("`{where_}: {value}` is not valid ({why}) (§5.6)"),
                    lline,
                );
            } else if compared
                && matches!(Instant::parse_okf(&value), Ok((_, TimestampForm::DateOnly)))
            {
                a.find(r::LINKS_TIMESTAMP_DATE_ONLY, cid, path, format!("`{where_}: {value}` is a date only; write a date-time, because consumers compare it (§5.6)"), lline);
            }
        }
        // Target (§6.1, §6.4, §9.2).
        let Some(to) = t.to.as_deref() else {
            a.unmet(2, format!("{path}: {w} is missing `to`"));
            a.find(
                r::LINKS_ENTRY_INVALID,
                cid,
                path,
                format!("{w} is missing `to` (§6.1)"),
                lline,
            );
            continue;
        };
        let kind = classify_to(to);
        if matches!(
            kind,
            ToKind::Qualified {
                legacy_scheme: true,
                ..
            } | ToKind::MalformedQualified {
                legacy_scheme: true
            }
        ) {
            a.find(
                r::LINKS_LEGACY_SCHEME,
                cid,
                path,
                format!("{w} `to: {to}` uses an earlier spelling of ai-xf://"),
                lline,
            );
        }
        if rel == Some(Rel::Imported) && !matches!(kind, ToKind::Qualified { .. }) {
            a.find(r::LINKS_IMPORTED_NOT_QUALIFIED, cid, path, format!("{w} `imported` names `{to}`, which is not a qualified reference to another bundle (§9.6)"), lline);
        }
        if is_malformed_qualified(to) {
            a.unmet(
                3,
                format!("{path}: {w} `to: {to}` is not a well-formed qualified reference"),
            );
            a.find(r::LINKS_QUALIFIED_MALFORMED, cid, path, format!("{w} `to: {to}` contains `/` but is neither a path nor a well-formed `namespace/id` (§9.2)"), lline);
        }
        let res = match scope {
            Scope::Single => resolve_in_bundle(b, path, to),
            Scope::Federated(f) => f.resolve(b.namespace.as_deref().unwrap_or_default(), path, to),
        };
        let first_warning = res.warnings.first().cloned().unwrap_or_default();
        let must_mirror = match res.step {
            ResolutionStep::SelfQualified => {
                a.unmet(
                    2,
                    format!("{path}: {w} `to: {to}` qualifies a same-bundle reference"),
                );
                a.find(
                    r::LINKS_SELF_QUALIFIED,
                    cid,
                    path,
                    format!("{w} {}", res.error.clone().unwrap_or_default()),
                    lline,
                );
                false
            }
            ResolutionStep::Qualified => false,
            ResolutionStep::QualifiedAlias => {
                a.find(
                    r::LINKS_ALIAS_TARGET,
                    cid,
                    path,
                    format!("{w} {first_warning}"),
                    lline,
                );
                false
            }
            ResolutionStep::QualifiedBroken => {
                a.find(
                    r::LINKS_UNRESOLVED,
                    cid,
                    path,
                    format!("{w} {first_warning}"),
                    lline,
                );
                false
            }
            ResolutionStep::QualifiedUnheld => {
                if matches!(scope, Scope::Federated(_)) {
                    a.find(
                        r::LINKS_UNRESOLVED,
                        cid,
                        path,
                        format!("{w} {first_warning}"),
                        lline,
                    );
                }
                false
            }
            ResolutionStep::OwnId => true,
            ResolutionStep::OwnPath => {
                if res.target.is_none() {
                    a.find(
                        r::LINKS_UNRESOLVED,
                        cid,
                        path,
                        format!("{w} {first_warning}"),
                        lline,
                    );
                }
                true
            }
            ResolutionStep::OwnAlias => {
                a.find(
                    r::LINKS_ALIAS_TARGET,
                    cid,
                    path,
                    format!("{w} {first_warning}"),
                    lline,
                );
                true
            }
            ResolutionStep::OtherId | ResolutionStep::OtherAlias => {
                a.unmet(
                    3,
                    format!("{path}: {w} `to: {to}` is an unqualified cross-bundle reference"),
                );
                a.find(
                    r::LINKS_CROSS_BUNDLE_UNQUALIFIED,
                    cid,
                    path,
                    format!("{w} {first_warning}"),
                    lline,
                );
                false
            }
            ResolutionStep::Broken | ResolutionStep::PathBroken | ResolutionStep::SourceNotHeld => {
                a.find(
                    r::LINKS_UNRESOLVED,
                    cid,
                    path,
                    format!("{w} {first_warning}"),
                    lline,
                );
                true
            }
        };
        if must_mirror {
            let m = mirror_set.get_or_insert_with(|| mirrors(b, c));
            if !m.covers(&res, to) {
                a.unmet(
                    2,
                    format!("{path}: {w} `to: {to}` is not mirrored by a body link"),
                );
                a.find(r::LINKS_NOT_MIRRORED, cid, path, format!("{w} `to: {to}` is not mirrored by a markdown link in the body; OKF-only consumers cannot see the edge (§6.4)"), lline);
            }
        }
    }
}

fn contradiction_checks(b: &AixfBundle, a: &mut Analysis) {
    for k in contradictions(b, ContradictionOptions::default()) {
        let d = &k.declarations[0];
        let cid = akb_okf::paths::concept_id(&d.path);
        if k.reason == StateReason::SidesDisagree {
            let other = k
                .declarations
                .iter()
                .map(|d| format!("{} says {}", d.from, d.state.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
            a.find(r::CONTRADICTION_STATE_DISAGREEMENT, &cid, &d.path, format!("both sides declare the contradiction and disagree ({other}), so it is open (§6.5)"), None);
        }
        if k.is_machine_only_resolution() {
            a.find(r::CONTRADICTION_RESOLVED_BY_MACHINE, &cid, &d.path, "the contradiction is resolved only by non-human actors; consumers may read it as open (§6.5)".into(), None);
        }
    }
}

fn lifecycle_checks(b: &AixfBundle, a: &mut Analysis) {
    for i in retirement_issues(b) {
        let rule = match i.kind {
            RetirementIssueKind::SuccessorDisagreement => r::LIFECYCLE_SUCCESSOR_DISAGREEMENT,
            RetirementIssueKind::SuccessorFieldMissing => r::LIFECYCLE_SUCCESSOR_FIELD_MISSING,
            RetirementIssueKind::SuccessorAmbiguous => r::LIFECYCLE_SUCCESSOR_AMBIGUOUS,
            RetirementIssueKind::SuccessorCycle => r::LIFECYCLE_SUCCESSOR_CYCLE,
            RetirementIssueKind::ReplacedNotDeprecated => r::LIFECYCLE_REPLACED_NOT_DEPRECATED,
            RetirementIssueKind::NotLogged => r::LIFECYCLE_RETIRED_NOT_LOGGED,
        };
        let line = b
            .okf
            .concepts
            .iter()
            .find(|c| c.path == i.path)
            .and_then(|c| {
                c.frontmatter
                    .line_of("superseded_by")
                    .or_else(|| c.frontmatter.line_of("status"))
            });
        a.find(
            rule,
            &akb_okf::paths::concept_id(&i.path),
            &i.path,
            i.message,
            line,
        );
    }
}

/// Run every AI-XF check once, producing findings and unmet level requirements.
pub(crate) fn analyse(b: &AixfBundle, scope: Scope<'_>) -> Analysis {
    let mut a = Analysis::default();
    level0(b, &mut a);
    manifest_checks(b, scope, &mut a);
    identity_checks(b, &mut a);
    for c in &b.okf.concepts {
        concept_checks(b, scope, c, &mut a);
    }
    contradiction_checks(b, &mut a);
    lifecycle_checks(b, &mut a);
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_from_unmet() {
        assert_eq!(level_of(&[]), Some(3));
        assert_eq!(level_of(&[(3, String::new()), (2, String::new())]), Some(1));
        assert_eq!(level_of(&[(0, String::new())]), None);
    }
}
