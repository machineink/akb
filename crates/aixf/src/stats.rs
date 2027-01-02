// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Curation health, as the reference validator's `--stats` (§6.5, §7.2, §10.2).
//!
//! Informational only: these numbers never affect conformance. They measure whether a bundle
//! is compounding (updates, contradictions, retirements) or merely accumulating.

use std::collections::{BTreeMap, BTreeSet};

use akb_okf::bundle::ReservedKind;
use akb_okf::markdown;
use akb_okf::model::{Freshness, is_absent, list_items, scalar_str};
use akb_okf::time::Instant;
use serde::Serialize;
use serde_json::Value;

use crate::contradictions::{ContradictionOptions, contradictions};
use crate::identity::{self, AixfBundle};
use crate::lifecycle::successor;
use crate::links::{EdgeEnd, LinkEntry, LinkState, Rel, concept_links, edge_end};
use crate::log::{self, LogWord};

/// Identity coverage.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct IdStats {
    /// Concepts with an `id`.
    pub declared: usize,
    /// Concepts without one (path fallback).
    pub missing: usize,
    /// Ids declared more than once.
    pub duplicates: usize,
    /// Aliases declared across the bundle.
    pub aliases: usize,
}

/// Staleness at `as_of`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Staleness {
    /// Live (not deprecated) concepts at or past `stale_after`, or with an unparseable one.
    pub past_stale_after: usize,
    /// Concepts with no `stale_after`.
    pub no_stale_after: usize,
    /// Concepts whose `stale_after` does not parse (never fresh).
    pub malformed_stale_after: usize,
}

/// Contradictions by effective state.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ContradictionStats {
    /// Open (including both sides disagreeing).
    pub open: usize,
    /// Resolved by a `human:` actor.
    pub resolved: usize,
    /// Resolved by non-human actors only.
    pub resolved_machine_only: usize,
}

/// Per-claim attribution (§7.4).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CitationStats {
    /// Concepts with a non-empty `sources`.
    pub concepts_with_sources: usize,
    /// Of those, concepts citing some source id in a footnote.
    pub citing_per_claim: usize,
    /// Footnote labels matching no `sources[].id` (in concepts that declare ids).
    pub footnotes_matching_no_source: usize,
}

/// Freshness signals (E8).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FreshnessStats {
    /// Concept files no `index.md` links to; `None` when the bundle has no `index.md`.
    pub unindexed: Option<Vec<String>>,
    /// Edges from live concepts into deprecated concepts that name no successor.
    pub edges_into_retired: usize,
    /// Edges from live concepts into deprecated concepts that redirect.
    pub edges_into_redirects: usize,
    /// Concepts replaced by another (or naming a successor) but not deprecated.
    pub superseded_not_deprecated: Vec<String>,
    /// Concepts whose sources changed after their latest verification.
    pub sources_changed_since_verified: Vec<String>,
    /// Concepts changed (`generated.at`) after their latest verification.
    pub changed_since_verified: Vec<String>,
}

/// `log.md` activity (§10.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LogStats {
    /// Count per known leading word (only words that occur).
    pub entries: BTreeMap<String, usize>,
    /// `Update` per `Creation`, two decimals; `None` without creations.
    pub update_to_creation: Option<f64>,
}

/// Curation health of one bundle.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stats {
    /// The `YYYY-MM-DD` date staleness was measured at.
    pub as_of: String,
    /// Concept count.
    pub concepts: usize,
    /// Identity coverage.
    pub ids: IdStats,
    /// Concepts per `status` (absent counts as `stable`).
    pub status: BTreeMap<String, usize>,
    /// Concepts per trust tier.
    pub trust_tiers: BTreeMap<String, usize>,
    /// Staleness.
    pub staleness: Staleness,
    /// Contradictions.
    pub contradictions: ContradictionStats,
    /// Typed links per `rel` as written (withheld markers excluded).
    pub rels: BTreeMap<String, usize>,
    /// Change edges (`supports`, `supersedes`, `superseded-by`, `merged-into`, `split-from`).
    pub edges: BTreeMap<String, usize>,
    /// Deprecated concepts.
    pub tombstones: usize,
    /// Deprecated concepts naming no successor (retired).
    pub deprecated_without_successor: Vec<String>,
    /// Per-claim attribution.
    pub per_claim_citation: CitationStats,
    /// Concepts per `provenance.confidence`.
    pub confidence: BTreeMap<String, usize>,
    /// At least ten labels and one value carries 70% or more: the label no longer discriminates (§7.2).
    pub confidence_lopsided: bool,
    /// Freshness.
    pub freshness: FreshnessStats,
    /// Sources removed behind withheld markers.
    pub withheld_sources: u64,
    /// Links removed behind withheld markers.
    pub withheld_links: u64,
    /// Typed links carrying `verified` events.
    pub verified_edges: usize,
    /// Log activity.
    pub log: LogStats,
    /// Human-readable warnings about curation health.
    pub flags: Vec<String>,
}

const CHANGE_EDGES: [&str; 5] = [
    "supports",
    "supersedes",
    "superseded-by",
    "merged-into",
    "split-from",
];

/// Compute curation health at `now`.
pub fn stats(b: &AixfBundle, now: Instant) -> Stats {
    let mut s = Stats {
        as_of: now.to_date_string(),
        concepts: b.okf.concepts.len(),
        ..Default::default()
    };
    s.ids.duplicates = b.duplicate_ids().len();
    let deprecated = |c: &akb_okf::Concept| c.frontmatter.status().as_deref() == Some("deprecated");
    let mut retired: BTreeMap<String, bool> = BTreeMap::new();
    let mut replaced: BTreeSet<String> = BTreeSet::new();

    for c in &b.okf.concepts {
        let fm = &c.frontmatter;
        let me = identity::identity(c);
        if identity::declared_id(c).is_some() {
            s.ids.declared += 1;
        } else {
            s.ids.missing += 1;
        }
        s.ids.aliases += identity::aliases(c).len();
        *s.status
            .entry(fm.status().unwrap_or_else(|| "stable".into()))
            .or_default() += 1;
        *s.trust_tiers
            .entry(fm.trust_tier().as_str().to_string())
            .or_default() += 1;
        if let Some(Value::Object(p)) = fm.get("provenance")
            && let Some(conf) = p.get("confidence").and_then(scalar_str)
        {
            *s.confidence.entry(conf).or_default() += 1;
        }
        if is_absent(fm.get("stale_after")) {
            s.staleness.no_stale_after += 1;
        } else {
            match fm.freshness(now) {
                Freshness::Malformed => {
                    s.staleness.malformed_stale_after += 1;
                    if !deprecated(c) {
                        s.staleness.past_stale_after += 1;
                    }
                }
                Freshness::Stale if !deprecated(c) => s.staleness.past_stale_after += 1,
                _ => {}
            }
        }

        // Sources and per-claim citation.
        let sources = list_items(fm.get("sources"));
        let src_ids: BTreeSet<String> = fm.sources().into_iter().filter_map(|x| x.id).collect();
        s.withheld_sources += fm.sources().iter().filter_map(|x| x.withheld).sum::<u64>();
        let refs: BTreeSet<String> = markdown::footnotes(&markdown::analyse(&c.body).masked)
            .refs
            .into_iter()
            .collect();
        if !sources.is_empty() {
            s.per_claim_citation.concepts_with_sources += 1;
            if refs.iter().any(|r| src_ids.contains(r)) {
                s.per_claim_citation.citing_per_claim += 1;
            }
        }
        if !src_ids.is_empty() {
            s.per_claim_citation.footnotes_matching_no_source +=
                refs.iter().filter(|r| !src_ids.contains(*r)).count();
        }

        // Links.
        let links = concept_links(c);
        s.withheld_links += links.withheld();
        for e in &links.entries {
            if let LinkEntry::Typed(t) = e {
                *s.rels.entry(t.rel.clone().unwrap_or_default()).or_default() += 1;
                if !t.verified.is_empty() {
                    s.verified_edges += 1;
                }
                if matches!(t.rel_kind(), Some(Rel::Supersedes | Rel::MergedFrom))
                    && let Some(to) = t.to.as_deref()
                    && let EdgeEnd::Local { id } = edge_end(b, c, to)
                {
                    replaced.insert(id);
                }
            }
        }
        let info = successor(b, c);
        if !info.edges.is_empty() || info.field.is_some() {
            replaced.insert(me.clone());
        }
        if deprecated(c) {
            s.tombstones += 1;
            retired.insert(me.clone(), !info.names_successor());
            if !info.names_successor() {
                s.deprecated_without_successor.push(me.clone());
            }
        }

        // Event-based staleness (lenient timestamps, as the reference).
        let checked = fm
            .verified()
            .into_iter()
            .filter_map(|v| v.at.and_then(|a| Instant::parse_lenient(&a)))
            .max();
        let gen_at = fm
            .generated()
            .and_then(|g| g.at)
            .and_then(|a| Instant::parse_lenient(&a));
        let changed = fm
            .sources()
            .into_iter()
            .filter_map(|x| x.last_modified.and_then(|a| Instant::parse_lenient(&a)))
            .max();
        if let (Some(chk), Some(g)) = (checked, gen_at)
            && g > chk
        {
            s.freshness.changed_since_verified.push(me.clone());
        }
        if let (Some(chk), Some(ch)) = (checked, changed)
            && ch > chk
        {
            s.freshness.sources_changed_since_verified.push(me.clone());
        }
    }
    for (rel, n) in &s.rels {
        if CHANGE_EDGES.contains(&rel.as_str()) {
            s.edges.insert(rel.clone(), *n);
        }
    }

    // Live edges into retired concepts and redirects.
    for c in b.okf.concepts.iter().filter(|c| !deprecated(c)) {
        for t in concept_links(c).typed() {
            let Some(to) = t.to.as_deref() else { continue };
            if matches!(
                t.rel_kind(),
                Some(Rel::SupersededBy | Rel::MergedInto | Rel::Supersedes | Rel::MergedFrom)
            ) {
                continue;
            }
            if let EdgeEnd::Local { id } = edge_end(b, c, to)
                && let Some(&is_retired) = retired.get(&id)
            {
                if is_retired {
                    s.freshness.edges_into_retired += 1;
                } else {
                    s.freshness.edges_into_redirects += 1;
                }
            }
        }
    }
    s.freshness.superseded_not_deprecated = replaced
        .into_iter()
        .filter(|id| b.concept_by_id(id).is_some_and(|c| !deprecated(c)))
        .collect();

    // Concepts no index.md lists.
    let indexes: Vec<_> = b
        .okf
        .reserved
        .iter()
        .filter(|r| r.kind == ReservedKind::Index)
        .collect();
    if !indexes.is_empty() {
        let mut listed: BTreeSet<String> = BTreeSet::new();
        for ix in &indexes {
            for l in markdown::analyse(&ix.body).links {
                if let Some(id) = b.okf.resolve_ref(&ix.path, &l.target, false).concept_id() {
                    listed.insert(id.to_string());
                }
            }
        }
        s.freshness.unindexed = Some(
            b.okf
                .concepts
                .iter()
                .filter(|c| !listed.contains(&c.id))
                .map(|c| c.path.clone())
                .collect(),
        );
    }

    // Contradictions.
    for k in contradictions(b, ContradictionOptions::default()) {
        match k.state {
            LinkState::Open => s.contradictions.open += 1,
            LinkState::Resolved if k.resolved_by_human => s.contradictions.resolved += 1,
            LinkState::Resolved => s.contradictions.resolved_machine_only += 1,
        }
    }
    let has_contradictions =
        s.contradictions.open + s.contradictions.resolved + s.contradictions.resolved_machine_only
            > 0;

    // Log.
    let mut created = 0;
    let mut updated = 0;
    for r in b
        .okf
        .reserved
        .iter()
        .filter(|r| r.kind == ReservedKind::Log)
    {
        let l = log::parse(&r.body);
        for w in LogWord::ALL {
            let n = l.count(w);
            if n > 0 {
                *s.log.entries.entry(w.as_str().to_string()).or_default() += n;
            }
        }
        created += l.count(LogWord::Creation);
        updated += l.count(LogWord::Update);
    }
    s.log.update_to_creation =
        (created > 0).then(|| (updated as f64 / created as f64 * 100.0).round() / 100.0);

    // Flags.
    let total_conf: usize = s.confidence.values().sum();
    if let Some((label, &top)) = s.confidence.iter().max_by_key(|(_, n)| **n)
        && total_conf >= 10
        && top as f64 / total_conf as f64 >= 0.7
    {
        s.confidence_lopsided = true;
        s.flags.push(format!("{top} of {total_conf} confidence labels say `{label}`: a label nearly everyone gets carries no information (§7.2)"));
    }
    if s.concepts >= 10 && !has_contradictions {
        s.flags.push("no `contradicts` edge in the bundle: either nothing here has ever disagreed, or the curator is reconciling silently (§6.5)".into());
    }
    if created >= 10 && updated == 0 {
        s.flags.push(
            "log.md records creations but no updates: accumulating, not compounding (§10.2)".into(),
        );
    }
    if let Some(u) = s.freshness.unindexed.as_ref().filter(|u| !u.is_empty()) {
        s.flags.push(format!("{} concept file(s) listed in no index.md: retire them as tombstones or index them (§6.6)", u.len()));
    }
    if !s.freshness.superseded_not_deprecated.is_empty() {
        s.flags.push(format!(
            "{} concept(s) replaced by another but not `status: deprecated`: {} (§6.6)",
            s.freshness.superseded_not_deprecated.len(),
            s.freshness.superseded_not_deprecated.join(", ")
        ));
    }
    if !s.freshness.changed_since_verified.is_empty() {
        s.flags.push(format!("{} concept(s) changed after they were last verified; they count as unverified until checked again (OKF v0.3 §5.3)", s.freshness.changed_since_verified.len()));
    }
    if s.staleness.malformed_stale_after > 0 {
        s.flags.push(format!("{} concept(s) with a `stale_after` that is not a valid timestamp, counted as stale (OKF v0.3 §5.5)", s.staleness.malformed_stale_after));
    }
    if !s.freshness.sources_changed_since_verified.is_empty() {
        s.flags.push(format!(
            "{} concept(s) whose sources changed after they were last verified: re-check them",
            s.freshness.sources_changed_since_verified.len()
        ));
    }
    if s.freshness.edges_into_retired > 0 {
        s.flags.push(format!("{} edge(s) from live concepts point at retired concepts with no successor: re-point or drop them (§6.6)", s.freshness.edges_into_retired));
    }
    s
}
