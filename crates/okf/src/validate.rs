// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Bundle validation against OKF v0.3 (with v0.2/v0.1 compatibility).

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::Value;

use crate::bundle::{
    Bundle, Concept, KNOWN_VERSIONS, NotConceptReason, ReservedFile, ReservedKind, Resolution,
    ResolvedVia, SpecVersion, TargetKind,
};
use crate::markdown::{self, BodyAnalysis, LinkKind};
use crate::model::{ActorKind, FrontLink, timestamp_problem};
use crate::paths::{self, Resolved};
use crate::rules::{self as r, Severity};
use crate::time::Instant;
use crate::yaml::YamlNoteKind;

/// One finding.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// Concept ID (or the path without `.md` for non-concepts and reserved files).
    pub concept_id: String,
    /// Bundle-relative file path.
    pub path: String,
    /// Stable rule ID.
    pub rule: String,
    /// Severity under the applied spec version.
    pub severity: Severity,
    /// Message.
    pub message: String,
    /// 1-indexed file line, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Fix hint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

/// Validation report.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    /// Findings in file order.
    pub findings: Vec<Finding>,
    /// Error count.
    pub errors: usize,
    /// Warning count.
    pub warnings: usize,
    /// Info count.
    pub infos: usize,
    /// Spec generation applied.
    pub spec_version: Option<SpecVersion>,
}

impl Report {
    /// No errors.
    pub fn is_valid(&self) -> bool {
        self.errors == 0
    }

    /// Add a finding with the rule's severity under `v`.
    pub fn add(
        &mut self,
        v: SpecVersion,
        id: &str,
        path: &str,
        rule: &str,
        message: String,
        line: Option<usize>,
    ) {
        let severity = r::severity(rule, v);
        match severity {
            Severity::Error => self.errors += 1,
            Severity::Warning => self.warnings += 1,
            Severity::Info => self.infos += 1,
        }
        let suggestion = r::rule(rule).and_then(|d| d.suggestion).map(str::to_string);
        self.findings.push(Finding {
            concept_id: id.into(),
            path: path.into(),
            rule: rule.into(),
            severity,
            message,
            line,
            suggestion,
        });
    }

    /// Merge findings from another report (e.g. an extension validator).
    pub fn extend(&mut self, other: Report) {
        self.errors += other.errors;
        self.warnings += other.warnings;
        self.infos += other.infos;
        self.findings.extend(other.findings);
    }

    /// Sort findings by path, line, rule for stable output.
    pub fn sort(&mut self) {
        self.findings.sort_by(|a, b| {
            (a.path.as_str(), a.line.unwrap_or(0), a.rule.as_str()).cmp(&(
                b.path.as_str(),
                b.line.unwrap_or(0),
                b.rule.as_str(),
            ))
        });
    }
}

/// Validation options.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// The current time (staleness). Pass `Instant::now()` natively, `Date.now()` on WASM.
    pub now: Instant,
    /// Flag footnotes without matching `sources[].id` even when no IDs are declared.
    pub strict_citations: bool,
    /// Override the spec generation instead of using the declared `okf_version`.
    pub spec_version: Option<SpecVersion>,
}

impl Options {
    /// Options at `now`.
    pub fn at(now: Instant) -> Self {
        Self {
            now,
            strict_citations: false,
            spec_version: None,
        }
    }
}

struct Ctx<'a> {
    b: &'a Bundle,
    v: SpecVersion,
    opts: Options,
    report: Report,
}

impl Ctx<'_> {
    fn add(&mut self, id: &str, path: &str, rule: &str, msg: String, line: Option<usize>) {
        self.report.add(self.v, id, path, rule, msg, line);
    }
}

/// Validate a bundle.
pub fn validate(b: &Bundle, opts: Options) -> Report {
    let v = opts.spec_version.unwrap_or_else(|| b.spec_version());
    let mut cx = Ctx {
        b,
        v,
        opts,
        report: Report {
            spec_version: Some(v),
            ..Default::default()
        },
    };
    bundle_checks(&mut cx);
    for c in &b.concepts {
        let a = markdown::analyse(&c.body);
        concept_checks(&mut cx, c, &a);
    }
    for rf in &b.reserved {
        reserved_checks(&mut cx, rf);
    }
    let mut report = cx.report;
    report.sort();
    report
}

fn bundle_checks(cx: &mut Ctx<'_>) {
    let b = cx.b;
    for n in &b.non_concepts {
        let id = paths::concept_id(&n.path);
        match &n.reason {
            NotConceptReason::NoFrontmatter => cx.add(
                &id,
                &n.path,
                r::BUNDLE_NOT_A_CONCEPT,
                format!(
                    "{} has no YAML frontmatter block, so it is not a concept (OKF §3.2)",
                    n.path
                ),
                Some(1),
            ),
            NotConceptReason::NoType => {
                let line = n
                    .frontmatter
                    .as_ref()
                    .and_then(|f| f.line_of("type"))
                    .or(Some(1));
                cx.add(&id, &n.path, r::FM_TYPE_REQUIRED, "frontmatter: 'type' is required; without it the file is not a concept (OKF §3.2, §4.1)".into(), line);
                if let Some(fm) = &n.frontmatter {
                    yaml_notes(cx, &id, &n.path, fm);
                }
            }
            NotConceptReason::Unclosed => cx.add(
                &id,
                &n.path,
                r::FM_UNCLOSED,
                "frontmatter block not closed: missing closing ---".into(),
                Some(1),
            ),
            NotConceptReason::InvalidYaml { error } => cx.add(
                &id,
                &n.path,
                r::FM_INVALID,
                format!("frontmatter does not parse: {}", error.message),
                Some(error.line),
            ),
            NotConceptReason::NotUtf8 => cx.add(
                &id,
                &n.path,
                r::BUNDLE_NOT_UTF8,
                format!("{} is not valid UTF-8", n.path),
                None,
            ),
        }
    }
    for s in &b.skipped {
        if s.reason == "symlink-outside-root" {
            cx.add(
                &paths::concept_id(&s.path),
                &s.path,
                r::BUNDLE_SYMLINK_OUTSIDE,
                format!(
                    "{} is a symbolic link out of the bundle root and was not followed",
                    s.path
                ),
                None,
            );
        }
    }
    if b.concepts.is_empty() && b.non_concepts.is_empty() && b.reserved_file("index.md").is_none() {
        cx.add(
            "index",
            "index.md",
            r::BUNDLE_EMPTY,
            "the directory holds no concepts and no root index.md; is this the bundle root?".into(),
            None,
        );
    }
    if b.reserved_file("index.md")
        .and_then(|r| r.frontmatter.as_ref())
        .is_none_or(|f| !f.raw.contains_key("okf_version"))
        && cx.v == SpecVersion::V03
    {
        cx.add("index", "index.md", r::RESERVED_OKF_VERSION_MISSING, "bundle does not declare okf_version in a root index.md; v0.2 compatibility fallbacks apply (OKF §8.1, §12.1)".into(), None);
    }
}

fn yaml_notes(cx: &mut Ctx<'_>, id: &str, path: &str, fm: &crate::model::Frontmatter) {
    for n in &fm.notes {
        match n.kind {
            YamlNoteKind::DuplicateKey => cx.add(id, path, r::FM_DUPLICATE_KEY, format!("frontmatter: key '{}' is written more than once; the last value is used (OKF §4)", n.detail), Some(n.line)),
            YamlNoteKind::CustomTag => cx.add(id, path, r::FM_CUSTOM_TAG, format!("frontmatter: custom YAML tag {} (OKF §4: SHOULD NOT)", n.detail), Some(n.line)),
            _ => {}
        }
    }
}

fn concept_checks(cx: &mut Ctx<'_>, c: &Concept, a: &BodyAnalysis) {
    let fm = &c.frontmatter;
    let (id, path) = (c.id.as_str(), c.path.as_str());
    let line = |k: &str| fm.line_of(k);
    yaml_notes(cx, id, path, fm);

    // §4.1 recommended fields.
    if fm.title().is_none() {
        cx.add(
            id,
            path,
            r::FM_TITLE_RECOMMENDED,
            "frontmatter: 'title' is recommended".into(),
            None,
        );
    }
    if fm.description().is_none() {
        cx.add(
            id,
            path,
            r::FM_DESCRIPTION_RECOMMENDED,
            "frontmatter: 'description' is recommended".into(),
            None,
        );
    }
    match fm.get("tags") {
        Some(Value::String(s)) if s.contains(',') => cx.add(id, path, r::FM_TAGS_COMMA, format!("frontmatter: 'tags' is the single tag {s:?}; write a YAML list to give several tags (OKF §11.2)"), line("tags")),
        Some(Value::Object(_)) => cx.add(id, path, r::FM_SHAPE, "frontmatter: 'tags' should be a list of strings; a mapping is ignored".into(), line("tags")),
        _ => {}
    }
    if fm.tags().is_empty() {
        cx.add(
            id,
            path,
            r::FM_TAGS_RECOMMENDED,
            "frontmatter: 'tags' is recommended (empty or missing)".into(),
            None,
        );
    }
    for key in [
        "status",
        "stale_after",
        "superseded_by",
        "title",
        "description",
        "type",
    ] {
        if matches!(fm.get(key), Some(Value::Array(a)) if !a.is_empty())
            || matches!(fm.get(key), Some(Value::Object(_)))
        {
            cx.add(id, path, r::FM_SHAPE, format!("frontmatter: '{key}' should be a single value, not a list or mapping (OKF §11.2)"), line(key));
        }
    }
    for key in ["generated", "usage_window", "executor", "attester"] {
        if let Some(v) = fm.get(key)
            && !v.is_null()
            && !v.is_object()
            && !(matches!(key, "executor" | "attester") && v.is_string())
        {
            cx.add(
                id,
                path,
                r::FM_SHAPE,
                format!(
                    "frontmatter: '{key}' should be a mapping; the value is ignored (OKF §11.2)"
                ),
                line(key),
            );
        }
    }

    // §4.2 body.
    if c.body.trim().is_empty() {
        cx.add(
            id,
            path,
            r::BODY_EMPTY,
            "body is empty - structural markdown is recommended (OKF §4.2)".into(),
            None,
        );
    }

    lifecycle(cx, c);
    trust(cx, c);
    legacy(cx, c, a);
    sources(cx, c, a);
    links(cx, c, a);
    if fm.is_attested_computation() {
        computation(cx, c, a);
    }
}

fn lifecycle(cx: &mut Ctx<'_>, c: &Concept) {
    let fm = &c.frontmatter;
    let (id, path) = (c.id.as_str(), c.path.as_str());
    if let Some(s) = fm.status()
        && !fm.status_is_known()
    {
        cx.add(id, path, r::LIFECYCLE_STATUS_INVALID, format!("frontmatter: 'status' must be draft, stable, or deprecated, got {s:?}; the concept is not current (OKF §5.4)"), fm.line_of("status"));
    }
    if let Some(s) = fm.stale_after() {
        match Instant::parse_okf(&s) {
            Err(_) => {
                let why = timestamp_problem(&s).unwrap_or("malformed");
                cx.add(id, path, r::LIFECYCLE_STALE_AFTER_INVALID, format!("frontmatter: 'stale_after' {s:?} is not valid ({why}); it is never fresh (OKF §5.5)"), fm.line_of("stale_after"));
            }
            Ok((t, _)) if cx.opts.now >= t => {
                cx.add(
                    id,
                    path,
                    r::LIFECYCLE_STALE,
                    format!("concept is stale: now >= stale_after ({s}) (OKF §5.5)"),
                    fm.line_of("stale_after"),
                );
            }
            Ok(_) => {}
        }
    }
    if let Some(sb) = fm.superseded_by() {
        if fm.effective_status() != "deprecated" {
            cx.add(id, path, r::LIFECYCLE_SUPERSEDED_NOT_DEPRECATED, format!("frontmatter: 'superseded_by' ({sb}) has a meaning only with status: deprecated (OKF §5.4)"), fm.line_of("superseded_by"));
        }
        let res = cx.b.resolve_ref(path, &sb, true);
        if res.concept_id().is_none() && !matches!(res.resolved, Resolved::External { .. }) {
            cx.add(
                id,
                path,
                r::LIFECYCLE_SUPERSEDED_BROKEN,
                format!(
                    "frontmatter: 'superseded_by' ({sb}) does not resolve to a concept (OKF §5.4)"
                ),
                fm.line_of("superseded_by"),
            );
        }
    }
}

fn check_actor(cx: &mut Ctx<'_>, c: &Concept, field: &str, actor: &str) {
    if ActorKind::of(actor) == ActorKind::Unknown {
        cx.add(&c.id, &c.path, r::TRUST_ACTOR_CONVENTION, format!("frontmatter: '{field}' ({actor:?}) does not follow the actor convention: <producer>/<version> or <scheme>:<id> such as human:<id> (OKF §7)"), c.frontmatter.line_of(field.split(['.', '[']).next().unwrap_or(field)));
    }
}

fn trust(cx: &mut Ctx<'_>, c: &Concept) {
    let fm = &c.frontmatter;
    let (id, path) = (c.id.as_str(), c.path.as_str());
    if let Some(g) = fm.generated() {
        match &g.by {
            None => cx.add(
                id,
                path,
                r::TRUST_GENERATED_BY_REQUIRED,
                "frontmatter: 'generated' requires 'by' (OKF §5.2)".into(),
                fm.line_of("generated"),
            ),
            Some(by) => check_actor(cx, c, "generated.by", by),
        }
        match &g.at {
            Some(at) => {
                if let Some(why) = timestamp_problem(at) {
                    cx.add(id, path, r::TRUST_GENERATED_AT_INVALID, format!("frontmatter: 'generated.at' {at:?} is not valid ({why}) (OKF §5.2)"), fm.line_of("generated"));
                }
            }
            None if !fm.verified().is_empty() => cx.add(id, path, r::TRUST_GENERATED_AT_MISSING, "frontmatter: 'generated' has no 'at', so no verification event counts toward the trust tier (OKF §5.3)".into(), fm.line_of("generated")),
            None => {}
        }
    }
    for v in fm.verified() {
        let (Some(by), Some(at)) = (&v.by, &v.at) else {
            cx.add(id, path, r::TRUST_VERIFIED_INCOMPLETE, format!("frontmatter: 'verified[{}]' needs both 'by' and 'at'; the event is ignored (OKF §5.2)", v.index), fm.line_of("verified"));
            continue;
        };
        check_actor(cx, c, &format!("verified[{}].by", v.index), by);
        if let Some(why) = timestamp_problem(at) {
            cx.add(
                id,
                path,
                r::TRUST_VERIFIED_AT_INVALID,
                format!(
                    "frontmatter: 'verified[{}].at' {at:?} is not valid ({why}) (OKF §5.2)",
                    v.index
                ),
                fm.line_of("verified"),
            );
        }
    }
    for i in fm.trust().superseded {
        cx.add(id, path, r::TRUST_VERIFIED_BEFORE_CHANGE, format!("frontmatter: 'verified[{i}]' predates generated.at, so it is history and does not count toward the trust tier (OKF §5.3)"), fm.line_of("verified"));
    }
}

fn legacy(cx: &mut Ctx<'_>, c: &Concept, a: &BodyAnalysis) {
    let fm = &c.frontmatter;
    if let Some(ts) = fm.legacy_timestamp() {
        cx.add(
            &c.id,
            &c.path,
            r::LEGACY_TIMESTAMP,
            "frontmatter: legacy 'timestamp' is superseded by 'generated.at' (OKF Appendix B)"
                .into(),
            fm.line_of("timestamp"),
        );
        if let Some(t) = Instant::parse_lenient(&ts)
            && t.secs > cx.opts.now.secs + 366 * 86_400
        {
            cx.add(
                &c.id,
                &c.path,
                r::FM_TIMESTAMP_FUTURE,
                "frontmatter: 'timestamp' is more than a year in the future".into(),
                fm.line_of("timestamp"),
            );
        }
    }
    if let Some(l) = markdown::citations_heading(a) {
        cx.add(&c.id, &c.path, r::LEGACY_CITATIONS, "body: legacy '# Citations' list is superseded by the 'sources' frontmatter family (OKF Appendix B)".into(), Some(c.body_line + l - 1));
    }
}

fn sources(cx: &mut Ctx<'_>, c: &Concept, a: &BodyAnalysis) {
    let fm = &c.frontmatter;
    let (id, path) = (c.id.as_str(), c.path.as_str());
    let sline = fm.line_of("sources");
    let mut ids: HashSet<String> = HashSet::new();
    let shared = fm.usage_window();
    for s in fm.sources() {
        let i = s.index;
        if s.malformed {
            cx.add(
                id,
                path,
                r::SOURCES_MALFORMED,
                format!("frontmatter: 'sources[{i}]' is not a mapping and is ignored (OKF §11.2)"),
                sline,
            );
            continue;
        }
        if s.withheld.is_some() {
            continue; // AI-XF §7.5 marker
        }
        if s.resource.is_none() {
            cx.add(id, path, r::SOURCES_RESOURCE_REQUIRED, format!("frontmatter: 'sources[{i}]' requires 'resource'; the entry is ignored (OKF §5.1)"), sline);
        }
        if let Some(sid) = &s.id
            && !ids.insert(sid.clone())
        {
            cx.add(id, path, r::SOURCES_ID_DUPLICATE, format!("frontmatter: 'sources[{i}].id' {sid:?} is declared more than once - footnotes join by id, so which entry a reader sees is undefined (OKF §5.1)"), sline);
        }
        if s.usage_count.is_some() && s.usage_window.is_none() && shared.is_none() {
            cx.add(id, path, r::SOURCES_USAGE_WINDOW_MISSING, format!("frontmatter: 'sources[{i}].usage_count' has no framing 'usage_window' (entry or shared) (OKF §5.1)"), sline);
        }
        if let Some(lm) = &s.last_modified
            && let Some(why) = timestamp_problem(lm)
        {
            cx.add(
                id,
                path,
                r::SOURCES_LAST_MODIFIED_INVALID,
                format!("frontmatter: 'sources[{i}].last_modified' {lm:?} is not valid ({why})"),
                sline,
            );
        }
        if let Some(author) = &s.author {
            check_actor(cx, c, &format!("sources[{i}].author"), author);
        }
        if let Some(w) = &s.usage_window {
            window(cx, c, &format!("sources[{i}].usage_window"), w);
        }
    }
    if let Some(w) = &shared {
        window(cx, c, "usage_window", w);
    }

    let f = markdown::footnotes(&a.masked);
    let line_of = |label: &str| {
        f.lines
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, l)| c.body_line + l - 1)
    };
    let defs: HashSet<&str> = f.defs.iter().map(String::as_str).collect();
    let refs: HashSet<&str> = f.refs.iter().map(String::as_str).collect();
    for l in &f.refs {
        if !defs.contains(l.as_str()) {
            cx.add(id, path, r::SOURCES_FOOTNOTE_UNDEFINED, format!("body: footnote [^{l}] is referenced but never defined - renders as a dangling marker (OKF §5.1)"), line_of(l));
        }
    }
    for l in &f.defs {
        if !refs.contains(l.as_str()) {
            cx.add(id, path, r::SOURCES_FOOTNOTE_UNREFERENCED, format!("body: footnote [^{l}] is defined but never referenced - renders as nothing, so a source that reads as cited is absent from the output (OKF §5.1)"), line_of(l));
        }
    }
    for l in &f.dup_defs {
        cx.add(id, path, r::SOURCES_FOOTNOTE_DUPLICATE, format!("body: footnote [^{l}] is defined more than once - renderers disagree about which definition wins (OKF §5.1)"), line_of(l));
    }
    if ids.is_empty() && !cx.opts.strict_citations {
        return;
    }
    for l in &f.refs {
        if !ids.contains(l) {
            cx.add(id, path, r::SOURCES_FOOTNOTE_UNMATCHED, format!("body: footnote label [^{l}] has no matching 'sources[].id' - labels are the join key for per-claim attribution (OKF §5.1)"), line_of(l));
        }
    }
}

fn window(cx: &mut Ctx<'_>, c: &Concept, field: &str, w: &crate::model::UsageWindow) {
    for (k, v) in [("from", &w.from), ("to", &w.to)] {
        if let Some(v) = v
            && let Some(why) = timestamp_problem(v)
        {
            cx.add(
                &c.id,
                &c.path,
                r::SOURCES_USAGE_WINDOW_INVALID,
                format!("frontmatter: '{field}.{k}' {v:?} is not valid ({why})"),
                c.frontmatter
                    .line_of(field.split('[').next().unwrap_or(field)),
            );
        }
    }
}

fn links(cx: &mut Ctx<'_>, c: &Concept, a: &BodyAnalysis) {
    let (id, path) = (c.id.as_str(), c.path.as_str());
    for l in &a.links {
        if l.kind == LinkKind::Autolink {
            continue;
        }
        let res = cx.b.resolve_ref(path, &l.target, false);
        let line = Some(c.body_line + l.line - 1);
        report_link(
            cx,
            c,
            &res,
            &l.text,
            &l.target,
            line,
            l.kind == LinkKind::Image,
        );
    }
    for (w, line) in markdown::wikilinks(&a.masked) {
        cx.add(
            id,
            path,
            r::LINKS_WIKILINK,
            format!("body: [[{w}]] is not a link in OKF; write [text](path.md) (OKF §6.1)"),
            Some(c.body_line + line - 1),
        );
    }
    for fl in c.frontmatter.links() {
        // Only okfcli-style string targets are OKF links; typed AI-XF links are checked by the AI-XF validator.
        if let FrontLink::Target { to } = fl {
            let res = cx.b.resolve_ref(path, &to, false);
            report_link(cx, c, &res, "", &to, c.frontmatter.line_of("links"), false);
        }
    }
    // Contract paths of Attested Computations are reported by `computation`.
    let is_ac = c.frontmatter.is_attested_computation();
    for (field, value) in c.frontmatter.path_fields() {
        if field.starts_with("sources[")
            || field == "superseded_by"
            || field == "resource"
            || (is_ac
                && matches!(
                    field.as_str(),
                    "computation" | "executor.resource" | "attester.resource"
                ))
        {
            continue;
        }
        let res = cx.b.resolve_ref(path, &value, true);
        if res.is_broken() {
            cx.add(
                id,
                path,
                r::COMPUTATION_PATH_MISSING,
                format!(
                    "'{field}' points at {value}, which does not exist in the bundle (OKF §6.2)"
                ),
                c.frontmatter
                    .line_of(field.split('.').next().unwrap_or(&field)),
            );
        }
    }
}

fn report_link(
    cx: &mut Ctx<'_>,
    c: &Concept,
    res: &Resolution,
    text: &str,
    target: &str,
    line: Option<usize>,
    image: bool,
) {
    let (id, path) = (c.id.as_str(), c.path.as_str());
    match &res.resolved {
        Resolved::Outside => cx.add(id, path, r::LINKS_OUTSIDE, format!("link [{text}] -> {target} resolves outside the bundle root and is external (OKF §6)"), line),
        Resolved::InBundle { path: p, rooted, .. } if res.target == TargetKind::Missing => {
            if let Some(variant) = cx.b.case_variant(p) {
                cx.add(id, path, r::LINKS_CASE, format!("link [{text}] -> {target} differs only by case from {variant}; paths are case-sensitive (OKF §6)"), line);
                return;
            }
            let what = if image { "embedded asset" } else { "link" };
            // Suggest the bundle-root form when a relative link would resolve from the root.
            if !rooted
                && let Resolved::InBundle { path: rp, .. } = paths::resolve_from_root(target)
                && cx.b.resolve_ref("", &format!("/{rp}"), false).target != TargetKind::Missing
            {
                let frag = target.find('#').map(|i| &target[i..]).unwrap_or("");
                cx.add(id, path, r::LINKS_BROKEN, format!("broken {what}: [{text}] -> {target} (relative links resolve from the current concept's directory; use /{rp}{frag} for an absolute path)"), line);
                return;
            }
            cx.add(id, path, r::LINKS_BROKEN, format!("broken {what}: [{text}] -> {target} ({} not found)", paths::concept_id(p)), line);
        }
        _ => {}
    }
}

fn computation(cx: &mut Ctx<'_>, c: &Concept, a: &BodyAnalysis) {
    let fm = &c.frontmatter;
    let (id, path) = (c.id.as_str(), c.path.as_str());
    if fm.runtime().is_none() {
        cx.add(
            id,
            path,
            r::COMPUTATION_RUNTIME_REQUIRED,
            "frontmatter: 'runtime' is required for type Attested Computation (OKF §10.2)".into(),
            fm.line_of("type"),
        );
    }
    let section = markdown::computation_section(a);
    let allow_indented = cx.v == SpecVersion::V02 || cx.b.legacy_fallbacks();
    let inline = section
        .as_ref()
        .and_then(|s| s.computation(allow_indented))
        .is_some();
    let has_file = fm.computation().is_some();
    match (inline, has_file) {
        (true, true) => cx.add(id, path, r::COMPUTATION_DUPLICATE, "computation is provided both inline (body Computation section) and via the 'computation' path; the path wins (OKF §10.3)".into(), fm.line_of("computation")),
        (false, false) => cx.add(id, path, r::COMPUTATION_MISSING, "no computation found: provide a fenced code block under a Computation heading or a 'computation' path; the concept is not attestable (OKF §10.3)".into(), section.as_ref().map(|s| c.body_line + s.heading_line - 1)),
        _ => {}
    }
    if let Some(s) = &section
        && s.blocks.iter().filter(|b| b.fenced).count() > 1
    {
        cx.add(id, path, r::COMPUTATION_MULTIPLE_FENCES, "the Computation section has more than one fenced code block; only the first is the computation (OKF §10.3)".into(), Some(c.body_line + s.heading_line - 1));
    }
    for (i, p) in fm.parameters().iter().enumerate() {
        if p.name.is_none() || p.type_name.is_none() {
            cx.add(
                id,
                path,
                r::COMPUTATION_PARAMETER_INCOMPLETE,
                format!("frontmatter: parameter {i} should carry 'name' and 'type' (OKF §10.2)"),
                fm.line_of("parameters"),
            );
        }
        if p.required_malformed {
            cx.add(
                id,
                path,
                r::COMPUTATION_PARAMETER_REQUIRED_TYPE,
                format!("frontmatter: parameter {i} 'required' must be true or false (OKF §10.2)"),
                fm.line_of("parameters"),
            );
        }
    }
    if fm.attester().and_then(|a| a.resource).is_none() {
        cx.add(id, path, r::COMPUTATION_ATTESTER_MISSING, "frontmatter: no 'attester.resource'; consumers must not show values from this computation as attested (OKF §10.2)".into(), None);
    }
    let mut check = |field: &str, value: Option<String>| {
        if let Some(v) = value {
            let res = cx.b.resolve_ref(path, &v, true);
            if res.is_broken()
                || (field == "computation" && matches!(res.resolved, Resolved::Outside))
            {
                cx.add(
                    id,
                    path,
                    r::COMPUTATION_PATH_MISSING,
                    format!(
                        "'{field}' points at {v}, which does not exist in the bundle (OKF §6.2)"
                    ),
                    fm.line_of(field.split('.').next().unwrap_or(field)),
                );
            }
        }
    };
    check("computation", fm.computation());
    check("executor.resource", fm.executor().and_then(|e| e.resource));
    check("attester.resource", fm.attester().and_then(|a| a.resource));
}

fn reserved_checks(cx: &mut Ctx<'_>, rf: &ReservedFile) {
    let (id, path) = (rf.id.as_str(), rf.path.as_str());
    if let Some(e) = &rf.front_error {
        cx.add(
            id,
            path,
            r::RESERVED_INVALID,
            format!("{path} frontmatter does not parse: {}", e.message),
            Some(e.line),
        );
    }
    match rf.kind {
        ReservedKind::Index => index_file(cx, rf),
        ReservedKind::Log => log_file(cx, rf),
    }
}

fn index_file(cx: &mut Ctx<'_>, rf: &ReservedFile) {
    let (id, path) = (rf.id.as_str(), rf.path.as_str());
    if rf.raw_front.is_none() {
        return;
    }
    if path != "index.md" {
        cx.add(id, path, r::RESERVED_INDEX_FRONTMATTER, "index.md files below the bundle root must not contain frontmatter; only the bundle-root index.md may carry bundle metadata (OKF §8)".into(), Some(1));
        return;
    }
    let Some(fm) = &rf.frontmatter else { return };
    yaml_notes(cx, id, path, fm);
    for (k, line) in &fm.key_lines {
        let permitted = match cx.v {
            SpecVersion::V02 => k == "okf_version",
            SpecVersion::V03 => k != "type",
        };
        if !permitted {
            let msg = if k == "type" {
                "root index.md carries 'type'; index.md is never a concept and the key is ignored (OKF §3.1, §8.1)".to_string()
            } else {
                format!(
                    "root index.md frontmatter carries {k:?}; only 'okf_version' is permitted under OKF v0.2 (OKF §8, §12)"
                )
            };
            cx.add(
                id,
                path,
                r::RESERVED_INDEX_FRONTMATTER_KEY,
                msg,
                Some(*line),
            );
        }
    }
    let md = &cx.b.metadata;
    if let Some(ver) = &md.okf_version {
        if !KNOWN_VERSIONS.contains(&ver.as_str()) {
            cx.add(id, path, r::RESERVED_OKF_VERSION_UNKNOWN, format!("root index.md declares okf_version {ver:?}, which this tool does not recognize (known: {}); consumption is best-effort (OKF §12)", KNOWN_VERSIONS.join(", ")), fm.line_of("okf_version"));
        }
        if md.okf_version_unquoted {
            cx.add(id, path, r::RESERVED_OKF_VERSION_UNQUOTED, format!("okf_version is written as a number; quote it: okf_version: \"{ver}\" (OKF §8.1)"), fm.line_of("okf_version"));
        }
    }
    if let Some(lic) = &md.license {
        let looks_like_path = lic.contains('/')
            || lic.ends_with(".md")
            || lic.ends_with(".txt")
            || lic.eq_ignore_ascii_case("LICENSE");
        if looks_like_path
            && !paths::has_scheme(lic)
            && cx.b.resolve_ref(path, lic, true).is_broken()
        {
            cx.add(id, path, r::RESERVED_LICENSE_MISSING, format!("'license' {lic:?} looks like a path but does not exist in the bundle (OKF §8.1)"), fm.line_of("license"));
        }
    }
}

fn log_file(cx: &mut Ctx<'_>, rf: &ReservedFile) {
    let (id, path) = (rf.id.as_str(), rf.path.as_str());
    if rf.raw_front.is_some() {
        cx.add(
            id,
            path,
            r::RESERVED_LOG_FRONTMATTER,
            "log.md has no frontmatter (OKF v0.3 §9)".into(),
            Some(1),
        );
    }
    let mut dates: Vec<(String, usize)> = vec![];
    for (i, line) in rf.body.lines().enumerate() {
        let Some(h) = line.strip_prefix("## ") else {
            continue;
        };
        let h = h.trim();
        let file_line = rf.body_line + i;
        if crate::time::is_iso_date(h) {
            dates.push((h.to_string(), file_line));
        } else {
            cx.add(
                id,
                path,
                r::RESERVED_LOG_DATE_HEADING,
                format!("log.md date heading {h:?} must use ISO 8601 YYYY-MM-DD form (OKF §9)"),
                Some(file_line),
            );
        }
    }
    let mut seen: HashMap<&str, ()> = HashMap::new();
    for w in dates.windows(2) {
        if w[1].0 > w[0].0 && seen.insert(&w[1].0, ()).is_none() {
            cx.add(id, path, r::RESERVED_LOG_ORDER, format!("log.md date group {} follows the older {}; date groups should be newest first (OKF §9)", w[1].0, w[0].0), Some(w[1].1));
        }
    }
}

/// Convenience: does a resolution go through the v0.2 root fallback?
pub fn used_root_fallback(res: &Resolution) -> bool {
    res.via == ResolvedVia::RootFallback
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::InputFile;

    fn now() -> Instant {
        Instant::parse_okf("2026-07-01T00:00:00Z").unwrap().0
    }

    fn rules_of(rep: &Report) -> Vec<&str> {
        rep.findings.iter().map(|f| f.rule.as_str()).collect()
    }

    #[test]
    fn spec_example_is_clean() {
        let ac = "---\ntype: Attested Computation\ntitle: Revenue\ndescription: d\ntags: [finance]\nruntime: bigquery\nparameters:\n  - { name: year, type: integer, required: true }\nexecutor:\n  resource: /references/skills/run-on-bq.md\n  receipt: [job_id]\nattester:\n  resource: /references/attesters/sql-equality.py\ngenerated: { by: reference_agent/gemini-2.5-pro, at: \"2026-06-20T14:00:00Z\" }\nverified: { by: \"human:ahormati\", at: \"2026-06-25T09:00:00Z\" }\nstale_after: \"2026-12-31T00:00:00Z\"\nsources:\n  - id: rev-policy\n    resource: https://wiki.acme/finance/revenue-recognition\n---\n\n# Computation\n\n```sql\nSELECT 1\n```\n\nPer policy.[^rev-policy]\n\n[^rev-policy]: Revenue recognition policy\n";
        let b = Bundle::from_files(
            "m",
            [
                InputFile::text(
                    "index.md",
                    "---\nokf_version: \"0.3\"\ntitle: Acme\n---\n\n# Index\n",
                ),
                InputFile::text("computations/revenue.md", ac),
                InputFile::text(
                    "references/skills/run-on-bq.md",
                    "---\ntype: Skill\ntitle: Run\ndescription: d\ntags: [x]\n---\nRun it.\n",
                ),
                InputFile::asset("references/attesters/sql-equality.py"),
            ],
        );
        let rep = validate(&b, Options::at(now()));
        assert!(rep.findings.is_empty(), "{:#?}", rep.findings);
        assert_eq!(
            b.get("computations/revenue")
                .unwrap()
                .frontmatter
                .trust_tier(),
            crate::model::TrustTier::HumanReviewed
        );
    }

    #[test]
    fn empty_directory_warns_bundle_empty() {
        let empty = validate(&Bundle::from_files("m", []), Options::at(now()));
        assert!(rules_of(&empty).contains(&r::BUNDLE_EMPTY), "{empty:#?}");
        assert_eq!(empty.warnings, 1);
        let with_index = Bundle::from_files(
            "m",
            [InputFile::text(
                "index.md",
                "---\nokf_version: \"0.3\"\n---\n# Index\n",
            )],
        );
        let rep = validate(&with_index, Options::at(now()));
        assert!(!rules_of(&rep).contains(&r::BUNDLE_EMPTY), "{rep:#?}");
    }

    #[test]
    fn severities_follow_spec_version() {
        let files = |ver: &str| {
            vec![
                InputFile::text(
                    "index.md",
                    format!("---\nokf_version: \"{ver}\"\n---\n# Index\n"),
                ),
                InputFile::text("a.md", "---\ntype: Note\nstatus: active\n---\nbody\n"),
            ]
        };
        let v3 = validate(&Bundle::from_files("m", files("0.3")), Options::at(now()));
        let v2 = validate(&Bundle::from_files("m", files("0.2")), Options::at(now()));
        let sev = |r: &Report| {
            r.findings
                .iter()
                .find(|f| f.rule == r::LIFECYCLE_STATUS_INVALID)
                .unwrap()
                .severity
        };
        assert_eq!(sev(&v3), Severity::Warning);
        assert_eq!(sev(&v2), Severity::Error);
        assert!(v3.is_valid());
        assert!(!v2.is_valid());
    }

    #[test]
    fn broken_and_relative_links() {
        let b = Bundle::from_files(
            "m",
            [
                InputFile::text(
                    "pages/about.md",
                    "---\ntype: Page\n---\n[X](organizations/cloaked) [Y](/nope.md) [[wiki]] [Z](../../out.md) ![i](missing.png)\n",
                ),
                InputFile::text("organizations/cloaked.md", "---\ntype: Org\n---\nx\n"),
            ],
        );
        let rep = validate(&b, Options::at(now()));
        let broken: Vec<_> = rep
            .findings
            .iter()
            .filter(|f| f.rule == r::LINKS_BROKEN)
            .map(|f| f.message.as_str())
            .collect();
        assert_eq!(broken.len(), 3, "{broken:#?}");
        assert!(broken[0].contains("use /organizations/cloaked for an absolute path"));
        assert!(rules_of(&rep).contains(&r::LINKS_WIKILINK));
        assert!(rules_of(&rep).contains(&r::LINKS_OUTSIDE));
        assert!(
            rep.findings
                .iter()
                .all(|f| f.line == Some(4) || f.line.is_none())
        );
    }

    #[test]
    fn reserved_files() {
        let b = Bundle::from_files(
            "m",
            [
                InputFile::text("index.md", "---\nokf_version: 0.3\ntype: X\n---\n"),
                InputFile::text("sub/index.md", "---\nfoo: 1\n---\n"),
                InputFile::text(
                    "log.md",
                    "# Log\n\n## 2026-05-01\n* x\n\n## 2026-06-01\n* y\n\n## May 3\n",
                ),
                InputFile::text("README.md", "# hi\n"),
            ],
        );
        let rep = validate(&b, Options::at(now()));
        let got = rules_of(&rep);
        for want in [
            r::RESERVED_OKF_VERSION_UNQUOTED,
            r::RESERVED_INDEX_FRONTMATTER_KEY,
            r::RESERVED_INDEX_FRONTMATTER,
            r::RESERVED_LOG_ORDER,
            r::RESERVED_LOG_DATE_HEADING,
            r::BUNDLE_NOT_A_CONCEPT,
        ] {
            assert!(got.contains(&want), "missing {want}: {got:?}");
        }
    }

    #[test]
    fn footnotes_and_sources() {
        let b = Bundle::from_files(
            "m",
            [InputFile::text(
                "a.md",
                "---\ntype: R\nsources:\n  - id: s1\n    resource: https://x\n    usage_count: 3\n  - title: no resource\n  - id: s1\n    resource: y\n---\nA.[^s1] B.[^nope] `[^code]`\n\n[^s1]: S\n[^extra]: E\n",
            )],
        );
        let got: Vec<String> = validate(&b, Options::at(now()))
            .findings
            .into_iter()
            .map(|f| f.rule)
            .collect();
        for want in [
            r::SOURCES_RESOURCE_REQUIRED,
            r::SOURCES_ID_DUPLICATE,
            r::SOURCES_USAGE_WINDOW_MISSING,
            r::SOURCES_FOOTNOTE_UNDEFINED,
            r::SOURCES_FOOTNOTE_UNREFERENCED,
            r::SOURCES_FOOTNOTE_UNMATCHED,
        ] {
            assert!(got.iter().any(|g| g == want), "missing {want}: {got:?}");
        }
    }
}
