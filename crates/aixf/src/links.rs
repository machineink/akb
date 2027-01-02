// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Typed relationships (§6): the rel vocabulary, link objects, `to` classification, edge
//! trust tiers and the typed graph with synthesized inverses.

use std::collections::{BTreeSet, HashSet};

use akb_okf::bundle::Concept;
use akb_okf::markdown::{self, LinkKind};
use akb_okf::model::{
    ActorKind, FrontLink, Frontmatter, TrustAssessment, TrustTier, Verification, is_absent,
    list_items, scalar_str,
};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::federation::{self, ResolutionStep};
use crate::identity::{self, AixfBundle};

macro_rules! rels {
    ($( $var:ident = $name:literal ),* $(,)?) => {
        /// A relationship type (§6.2). Unknown values are kept as [`Rel::Custom`] and read as
        /// `relates-to` by [`Rel::effective`].
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rel {
            $( #[doc = concat!("`", $name, "`")] $var, )*
            /// Any other value, as written.
            Custom(String),
        }

        impl Rel {
            /// Parse a rel value; unknown values become [`Rel::Custom`].
            pub fn parse(s: &str) -> Rel {
                match s.trim() {
                    $( $name => Rel::$var, )*
                    other => Rel::Custom(other.to_string()),
                }
            }

            /// Wire name.
            pub fn as_str(&self) -> &str {
                match self {
                    $( Rel::$var => $name, )*
                    Rel::Custom(s) => s,
                }
            }
        }
    };
}

rels! {
    RelatesTo = "relates-to",
    PartOf = "part-of",
    HasPart = "has-part",
    DependsOn = "depends-on",
    DependedOnBy = "depended-on-by",
    References = "references",
    ReferencedBy = "referenced-by",
    DerivedFrom = "derived-from",
    SourceOf = "source-of",
    Supersedes = "supersedes",
    SupersededBy = "superseded-by",
    Contradicts = "contradicts",
    Supports = "supports",
    SupportedBy = "supported-by",
    MergedInto = "merged-into",
    MergedFrom = "merged-from",
    SplitFrom = "split-from",
    SplitInto = "split-into",
    Imported = "imported",
    ExportedTo = "exported-to",
    AuthoredBy = "authored-by",
    AuthorOf = "author-of",
    Describes = "describes",
    DescribedBy = "described-by",
    Depicts = "depicts",
    DepictedIn = "depicted-in",
    Remediates = "remediates",
    RemediatedBy = "remediated-by",
    Discusses = "discusses",
    DiscussedIn = "discussed-in",
}

impl Serialize for Rel {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl std::fmt::Display for Rel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Rel {
    /// The inverse from the §6.2 table (registered extension rels included). A custom rel has
    /// no defined inverse and is read as `relates-to`, so its inverse is `relates-to`.
    pub fn inverse(&self) -> Rel {
        use Rel::*;
        match self {
            RelatesTo => RelatesTo,
            PartOf => HasPart,
            HasPart => PartOf,
            DependsOn => DependedOnBy,
            DependedOnBy => DependsOn,
            References => ReferencedBy,
            ReferencedBy => References,
            DerivedFrom => SourceOf,
            SourceOf => DerivedFrom,
            Supersedes => SupersededBy,
            SupersededBy => Supersedes,
            Contradicts => Contradicts,
            Supports => SupportedBy,
            SupportedBy => Supports,
            MergedInto => MergedFrom,
            MergedFrom => MergedInto,
            SplitFrom => SplitInto,
            SplitInto => SplitFrom,
            Imported => ExportedTo,
            ExportedTo => Imported,
            AuthoredBy => AuthorOf,
            AuthorOf => AuthoredBy,
            Describes => DescribedBy,
            DescribedBy => Describes,
            Depicts => DepictedIn,
            DepictedIn => Depicts,
            Remediates => RemediatedBy,
            RemediatedBy => Remediates,
            Discusses => DiscussedIn,
            DiscussedIn => Discusses,
            Custom(_) => RelatesTo,
        }
    }

    /// `relates-to` and `contradicts` are their own inverse.
    pub fn is_symmetric(&self) -> bool {
        matches!(self, Rel::RelatesTo | Rel::Contradicts)
    }

    /// A core value (§6.2 table, either direction).
    pub fn is_core(&self) -> bool {
        !self.is_registered_extension() && !matches!(self, Rel::Custom(_))
    }

    /// A registered extension rel: `depicts`, `remediates`, `discusses` and their inverses.
    pub fn is_registered_extension(&self) -> bool {
        matches!(
            self,
            Rel::Depicts
                | Rel::DepictedIn
                | Rel::Remediates
                | Rel::RemediatedBy
                | Rel::Discusses
                | Rel::DiscussedIn
        )
    }

    /// How a consumer without special handling reads the rel: custom and registered extension
    /// rels are generic `relates-to` edges (§6.2).
    pub fn effective(&self) -> Rel {
        if self.is_core() {
            self.clone()
        } else {
            Rel::RelatesTo
        }
    }

    /// `superseded-by` or `merged-into`: the edge names a successor (§6.6).
    pub fn is_successor(&self) -> bool {
        matches!(self, Rel::SupersededBy | Rel::MergedInto)
    }
}

/// Lifecycle of a `contradicts` edge (§6.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkState {
    /// Unsettled. The default when no `state` is written.
    Open,
    /// Settled; see the `resolved` map.
    Resolved,
}

impl LinkState {
    /// Parse `open` / `resolved`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "open" => Some(LinkState::Open),
            "resolved" => Some(LinkState::Resolved),
            _ => None,
        }
    }

    /// Wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            LinkState::Open => "open",
            LinkState::Resolved => "resolved",
        }
    }
}

/// The values `resolved.outcome` may take (§6.5).
pub const OUTCOMES: [&str; 3] = ["superseded", "reconciled", "both-stand"];

/// A `resolved` map: who settled a contradiction, when, and how (§6.5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ContradictionResolution {
    /// Actor that ruled (REQUIRED).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// When.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// `superseded`, `reconciled` or `both-stand`, as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
}

impl ContradictionResolution {
    /// `true` when `by` is a `human:` actor.
    pub fn by_human(&self) -> bool {
        self.by
            .as_deref()
            .is_some_and(|b| ActorKind::of(b).is_human())
    }

    /// `true` when `outcome` is absent or one of [`OUTCOMES`].
    pub fn outcome_is_known(&self) -> bool {
        self.outcome
            .as_deref()
            .is_none_or(|o| OUTCOMES.contains(&o))
    }
}

/// An AI-XF link object (§6.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TypedLink {
    /// Position in the `links` list.
    pub index: usize,
    /// `rel` as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rel: Option<String>,
    /// `to` as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// One-line explanation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Actor that asserted the edge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// When the edge was asserted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// `state` as written (meaningful on `contradicts` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The `resolved` map, when it is a mapping.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<ContradictionResolution>,
    /// `resolved` is present but not a mapping.
    #[serde(skip)]
    pub resolved_malformed: bool,
    /// Verification events for the edge; a bare mapping is a list of one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub verified: Vec<Verification>,
    /// The entry as written (unknown keys preserved).
    #[serde(skip)]
    pub raw: Map<String, Value>,
}

impl TypedLink {
    /// Read a link object from its mapping.
    pub fn from_raw(index: usize, raw: &Map<String, Value>) -> Self {
        let (resolved, resolved_malformed) = match raw.get("resolved") {
            None | Some(Value::Null) => (None, false),
            Some(Value::Object(m)) => (
                Some(ContradictionResolution {
                    by: m.get("by").and_then(scalar_str),
                    at: m.get("at").and_then(scalar_str),
                    outcome: m.get("outcome").and_then(scalar_str),
                }),
                false,
            ),
            Some(_) => (None, true),
        };
        TypedLink {
            index,
            rel: raw.get("rel").and_then(scalar_str),
            to: raw.get("to").and_then(scalar_str),
            note: raw.get("note").and_then(scalar_str),
            by: raw.get("by").and_then(scalar_str),
            at: raw.get("at").and_then(scalar_str),
            state: raw.get("state").and_then(scalar_str),
            resolved,
            resolved_malformed,
            verified: edge_frontmatter(raw).verified(),
            raw: raw.clone(),
        }
    }

    /// Read a link object from an OKF [`FrontLink::Typed`]; `None` for other entries.
    pub fn from_front_link(fl: &FrontLink) -> Option<Self> {
        match fl {
            FrontLink::Typed { index, raw, .. } => Some(Self::from_raw(*index, raw)),
            _ => None,
        }
    }

    /// The parsed rel, if written.
    pub fn rel_kind(&self) -> Option<Rel> {
        self.rel.as_deref().map(Rel::parse)
    }

    /// `true` for a `contradicts` edge.
    pub fn is_contradiction(&self) -> bool {
        self.rel_kind() == Some(Rel::Contradicts)
    }

    /// The `state` as written, when it is `open` or `resolved`.
    pub fn declared_state(&self) -> Option<LinkState> {
        self.state.as_deref().and_then(LinkState::parse)
    }

    /// The state a consumer reads (§6.5, §11.1): `None` on any rel but `contradicts` (state is
    /// ignored there); on `contradicts`, the declared state, with an absent or invalid one read
    /// as open.
    pub fn effective_state(&self) -> Option<LinkState> {
        if !self.is_contradiction() {
            return None;
        }
        Some(self.declared_state().unwrap_or(LinkState::Open))
    }

    /// Classify `to` by its text (§6.1).
    pub fn to_kind(&self) -> Option<ToKind> {
        self.to.as_deref().map(classify_to)
    }

    /// The edge's trust, derived as a concept's with the edge `at` in place of `generated.at`
    /// (§6.1, v0.6.1): no `at` counts every complete event; an `at` that is not a valid
    /// timestamp leaves no event current.
    pub fn trust(&self) -> TrustAssessment {
        edge_frontmatter(&self.raw).trust()
    }

    /// Shortcut for `trust().tier`.
    pub fn trust_tier(&self) -> TrustTier {
        self.trust().tier
    }
}

/// A frontmatter view of an edge so OKF's trust derivation applies unchanged: the edge `at`
/// plays `generated.at`.
fn edge_frontmatter(raw: &Map<String, Value>) -> Frontmatter {
    let mut m = Map::new();
    if let Some(at) = raw.get("at")
        && !is_absent(Some(at))
    {
        let mut g = Map::new();
        g.insert("by".into(), Value::String("edge/assertion".into()));
        g.insert("at".into(), at.clone());
        m.insert("generated".into(), Value::Object(g));
    }
    if let Some(v) = raw.get("verified") {
        m.insert("verified".into(), v.clone());
    }
    Frontmatter::from_map(m)
}

/// One entry of a concept's `links` list.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum LinkEntry {
    /// A link object.
    Typed(Box<TypedLink>),
    /// A withheld marker (§6.1).
    Withheld {
        /// Position in the list.
        index: usize,
        /// The count, when it is a positive integer.
        count: Option<u64>,
        /// `withheld` is the sole key and a positive integer.
        valid: bool,
    },
    /// An entry that is not a mapping.
    NotAMapping {
        /// Position in the list.
        index: usize,
    },
}

/// A concept's `links` entries.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ConceptLinks {
    /// Entries in order.
    pub entries: Vec<LinkEntry>,
    /// `links` was present but was not a list (a single mapping is read as a list of one).
    pub not_a_list: bool,
}

impl ConceptLinks {
    /// The link objects only.
    pub fn typed(&self) -> impl Iterator<Item = &TypedLink> {
        self.entries.iter().filter_map(|e| match e {
            LinkEntry::Typed(t) => Some(t.as_ref()),
            _ => None,
        })
    }

    /// Total count of links withheld by valid markers.
    pub fn withheld(&self) -> u64 {
        self.entries
            .iter()
            .filter_map(|e| match e {
                LinkEntry::Withheld { count: Some(n), .. } => Some(*n),
                _ => None,
            })
            .sum()
    }
}

/// Read a concept's `links` list (§6.1).
pub fn concept_links(c: &Concept) -> ConceptLinks {
    let raw = c.frontmatter.get("links");
    let not_a_list = !matches!(raw, None | Some(Value::Null) | Some(Value::Array(_)));
    let entries = list_items(raw)
        .into_iter()
        .enumerate()
        .map(|(index, v)| match v {
            Value::Object(m) if m.contains_key("withheld") => {
                let count = match m.get("withheld") {
                    Some(Value::Number(n)) => n.as_u64().filter(|n| *n >= 1),
                    _ => None,
                };
                LinkEntry::Withheld {
                    index,
                    count,
                    valid: count.is_some() && m.len() == 1,
                }
            }
            Value::Object(m) => LinkEntry::Typed(Box::new(TypedLink::from_raw(index, m))),
            _ => LinkEntry::NotAMapping { index },
        })
        .collect();
    ConceptLinks {
        entries,
        not_a_list,
    }
}

/// Earlier spellings of `ai-xf://`, read with a warning.
pub const LEGACY_SCHEMES: [&str; 2] = ["ai-x://", "aix://"];

/// How a `to` value reads (§6.1 "Reading a `to` value").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ToKind {
    /// `namespace/id` or `ai-xf://namespace/id` (§9.2).
    Qualified {
        /// Namespace.
        namespace: String,
        /// Id within that namespace.
        id: String,
        /// Written `ai-xf://…` (or a legacy spelling).
        explicit: bool,
        /// Written `ai-x://` or `aix://`.
        legacy_scheme: bool,
    },
    /// An explicit `ai-xf://` value that is not `namespace/id`: a broken qualified reference.
    MalformedQualified {
        /// Written `ai-x://` or `aix://`.
        legacy_scheme: bool,
    },
    /// A bundle path: ends in `.md`, or starts `/`, `./` or `../`.
    Path(String),
    /// Anything else: an id (or alias).
    Id(String),
}

fn qualified_parts(s: &str) -> Option<(String, String)> {
    let (ns, id) = s.split_once('/')?;
    let ok = |p: &str| {
        let mut ch = p.chars();
        ch.next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && ch.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    (ok(ns) && ok(id)).then(|| (ns.to_string(), id.to_string()))
}

/// Classify a `to` value by its text alone (§6.1, §9.2), in the reference validator's order:
/// explicit `ai-xf://`, then path, then `namespace/id`, else id.
pub fn classify_to(to: &str) -> ToKind {
    let mut legacy_scheme = false;
    let mut explicit = None;
    if let Some(rest) = to.strip_prefix("ai-xf://") {
        explicit = Some(rest);
    } else {
        for old in LEGACY_SCHEMES {
            if let Some(rest) = to.strip_prefix(old) {
                explicit = Some(rest);
                legacy_scheme = true;
            }
        }
    }
    if let Some(rest) = explicit {
        return match qualified_parts(rest) {
            Some((namespace, id)) => ToKind::Qualified {
                namespace,
                id,
                explicit: true,
                legacy_scheme,
            },
            None => ToKind::MalformedQualified { legacy_scheme },
        };
    }
    if to.ends_with(".md") || to.starts_with('/') || to.starts_with("./") || to.starts_with("../") {
        return ToKind::Path(to.to_string());
    }
    match qualified_parts(to) {
        Some((namespace, id)) => ToKind::Qualified {
            namespace,
            id,
            explicit: false,
            legacy_scheme: false,
        },
        None => ToKind::Id(to.to_string()),
    }
}

/// `true` when a `to` value contains `/` but is neither a path nor a well-formed qualified
/// reference; Level 3 requires cross-bundle references to be qualified (§11).
pub fn is_malformed_qualified(to: &str) -> bool {
    to.contains('/')
        && !to.ends_with(".md")
        && !to.starts_with('.')
        && !to.starts_with('/')
        && !matches!(classify_to(to), ToKind::Qualified { .. })
}

/// What produced a [`TypedEdge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EdgeOrigin {
    /// A `links` entry.
    Declared,
    /// Synthesized from a declared edge with the inverse rel (§6.3).
    Inverse,
    /// A body link with no matching `links` entry: an untyped `relates-to` edge (§6.4).
    BodyLink,
}

/// The far end of an edge.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum EdgeEnd {
    /// A concept in this bundle, by identity.
    Local {
        /// Identity (`id`, or path fallback).
        id: String,
    },
    /// A qualified reference to another bundle.
    Remote {
        /// Namespace.
        namespace: String,
        /// Id.
        id: String,
    },
    /// A `to` that resolves nowhere (tolerated, §11.1).
    Unresolved {
        /// The value as written.
        to: String,
    },
}

impl EdgeEnd {
    /// Local identity, if local.
    pub fn local_id(&self) -> Option<&str> {
        match self {
            EdgeEnd::Local { id } => Some(id),
            _ => None,
        }
    }
}

/// An edge of the typed graph.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TypedEdge {
    /// Source concept identity (always local).
    pub from: String,
    /// Target.
    pub to: EdgeEnd,
    /// Relationship (for inverses, the inverse rel).
    pub rel: Rel,
    /// What produced the edge.
    pub origin: EdgeOrigin,
    /// Identity of the concept whose `links` entry declared the edge (for declared and inverse edges).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared_by: Option<String>,
    /// Index of the declaring `links` entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_index: Option<usize>,
    /// Edge trust tier (declared and inverse edges).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<TrustTier>,
    /// Effective contradiction state (on `contradicts` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<LinkState>,
}

/// The typed graph of one bundle.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TypedGraph {
    /// Edges: declared, then synthesized inverses, then body links, each in concept order.
    pub edges: Vec<TypedEdge>,
}

impl TypedGraph {
    /// Edges leaving `id`.
    pub fn outgoing<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a TypedEdge> + 'a {
        self.edges.iter().filter(move |e| e.from == id)
    }

    /// Edges arriving at local concept `id`.
    pub fn incoming<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a TypedEdge> + 'a {
        self.edges
            .iter()
            .filter(move |e| e.to.local_id() == Some(id))
    }
}

/// Resolve a `to` written in `from` to an edge end (single-bundle §9.2 order).
pub fn edge_end(b: &AixfBundle, from: &Concept, to: &str) -> EdgeEnd {
    let r = federation::resolve_in_bundle(b, &from.path, to);
    match (&r.target, r.step) {
        (Some((_, id)), _) => EdgeEnd::Local { id: id.clone() },
        (None, ResolutionStep::QualifiedUnheld) => match classify_to(to) {
            ToKind::Qualified { namespace, id, .. } => EdgeEnd::Remote { namespace, id },
            _ => EdgeEnd::Unresolved { to: to.to_string() },
        },
        _ => EdgeEnd::Unresolved { to: to.to_string() },
    }
}

/// Body links of a concept that resolve to other concepts in the bundle (identities), and
/// explicit `ai-xf://` body links as `namespace/id` strings.
pub fn body_link_targets(b: &AixfBundle, c: &Concept) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut local = BTreeSet::new();
    let mut remote = BTreeSet::new();
    for l in markdown::analyse(&c.body).links {
        if l.kind == LinkKind::Image {
            continue;
        }
        if let ToKind::Qualified {
            namespace,
            id,
            explicit: true,
            ..
        } = classify_to(&l.target)
        {
            remote.insert(format!("{namespace}/{id}"));
            continue;
        }
        if l.kind == LinkKind::Autolink {
            continue;
        }
        if let Some(target) = b
            .okf
            .resolve_ref(&c.path, &l.target, false)
            .concept_id()
            .and_then(|cid| b.concept_by_path_id(cid))
        {
            local.insert(identity::identity(target));
        }
    }
    (local, remote)
}

/// Build the typed graph: declared edges, synthesized inverses for local targets (§6.3), and
/// body links without a matching `links` entry as `relates-to` (§6.4).
pub fn typed_graph(b: &AixfBundle) -> TypedGraph {
    let mut declared = Vec::new();
    let mut inverse = Vec::new();
    let mut body = Vec::new();
    for c in &b.okf.concepts {
        let me = identity::identity(c);
        let mut typed_targets: HashSet<EdgeEnd> = HashSet::new();
        for l in concept_links(c).typed() {
            let (Some(rel), Some(to)) = (l.rel_kind(), l.to.as_deref()) else {
                continue;
            };
            let end = edge_end(b, c, to);
            typed_targets.insert(end.clone());
            let tier = Some(l.trust_tier());
            let state = l.effective_state();
            if let EdgeEnd::Local { id } = &end {
                inverse.push(TypedEdge {
                    from: id.clone(),
                    to: EdgeEnd::Local { id: me.clone() },
                    rel: rel.inverse(),
                    origin: EdgeOrigin::Inverse,
                    declared_by: Some(me.clone()),
                    link_index: Some(l.index),
                    tier,
                    state,
                });
            }
            declared.push(TypedEdge {
                from: me.clone(),
                to: end,
                rel,
                origin: EdgeOrigin::Declared,
                declared_by: Some(me.clone()),
                link_index: Some(l.index),
                tier,
                state,
            });
        }
        let (local, remote) = body_link_targets(b, c);
        let ends = local
            .into_iter()
            .filter(|id| *id != me)
            .map(|id| EdgeEnd::Local { id })
            .chain(remote.into_iter().filter_map(|q| {
                q.split_once('/').map(|(n, i)| EdgeEnd::Remote {
                    namespace: n.to_string(),
                    id: i.to_string(),
                })
            }));
        for end in ends {
            if !typed_targets.contains(&end) {
                body.push(TypedEdge {
                    from: me.clone(),
                    to: end,
                    rel: Rel::RelatesTo,
                    origin: EdgeOrigin::BodyLink,
                    declared_by: None,
                    link_index: None,
                    tier: None,
                    state: None,
                });
            }
        }
    }
    declared.extend(inverse);
    declared.extend(body);
    TypedGraph { edges: declared }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocabulary() {
        assert_eq!(Rel::parse("part-of").inverse(), Rel::HasPart);
        assert_eq!(Rel::parse("has-part").inverse(), Rel::PartOf);
        assert!(Rel::Contradicts.is_symmetric());
        assert_eq!(Rel::parse("owns"), Rel::Custom("owns".into()));
        assert_eq!(Rel::parse("owns").effective(), Rel::RelatesTo);
        assert_eq!(Rel::Depicts.effective(), Rel::RelatesTo);
        assert_eq!(Rel::Depicts.inverse(), Rel::DepictedIn);
        assert!(Rel::DependedOnBy.is_core());
    }

    #[test]
    fn classification() {
        let q = |ns: &str, id: &str, explicit: bool| ToKind::Qualified {
            namespace: ns.into(),
            id: id.into(),
            explicit,
            legacy_scheme: false,
        };
        assert_eq!(classify_to("glossary"), ToKind::Id("glossary".into()));
        assert_eq!(classify_to("concepts/home"), q("concepts", "home", false));
        assert_eq!(
            classify_to("concepts/home.md"),
            ToKind::Path("concepts/home.md".into())
        );
        assert_eq!(classify_to("./home"), ToKind::Path("./home".into()));
        assert_eq!(classify_to("/a/b"), ToKind::Path("/a/b".into()));
        assert_eq!(
            classify_to("ai-xf://data-eng/orders"),
            q("data-eng", "orders", true)
        );
        assert_eq!(
            classify_to("ai-xf://glossary"),
            ToKind::MalformedQualified {
                legacy_scheme: false
            }
        );
        assert!(matches!(
            classify_to("aix://a/b"),
            ToKind::Qualified {
                legacy_scheme: true,
                ..
            }
        ));
        assert_eq!(classify_to("Data/Eng"), ToKind::Id("Data/Eng".into()));
        assert!(is_malformed_qualified("Data/Eng"));
        assert!(!is_malformed_qualified("data-eng/x"));
    }

    #[test]
    fn edge_trust_and_state() {
        let l = |yaml: &str| {
            let v = akb_okf::yaml::parse_value(yaml).unwrap();
            TypedLink::from_raw(0, v.as_object().unwrap())
        };
        let a = l(
            "rel: depends-on\nto: x\nat: 2026-09-01T00:00:00Z\nverified:\n  - by: human:j\n    at: 2026-08-01T00:00:00Z\n  - by: process:p\n    at: 2026-09-02T00:00:00Z\n",
        );
        assert_eq!(a.trust_tier(), TrustTier::MachineConfirmed);
        assert_eq!(a.trust().superseded, vec![0]);
        let undated =
            l("rel: depends-on\nto: x\nverified: { by: human:j, at: 2026-08-01T00:00:00Z }\n");
        assert_eq!(undated.trust_tier(), TrustTier::HumanReviewed);
        let bad_at = l(
            "rel: depends-on\nto: x\nat: yesterday\nverified: { by: human:j, at: 2026-08-01T00:00:00Z }\n",
        );
        assert_eq!(bad_at.trust_tier(), TrustTier::Unverified);
        assert_eq!(
            l("rel: contradicts\nto: x\n").effective_state(),
            Some(LinkState::Open)
        );
        assert_eq!(
            l("rel: contradicts\nto: x\nstate: resolved\n").effective_state(),
            Some(LinkState::Resolved)
        );
        assert_eq!(
            l("rel: depends-on\nto: x\nstate: resolved\n").effective_state(),
            None
        );
    }
}
