// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Typed, tolerant views over OKF frontmatter.
//!
//! The raw YAML mapping is always kept (`Frontmatter::raw`) so unknown keys
//! round-trip (OKF §4.1). Accessors apply the consumer rules of OKF v0.3
//! §11.2: null, `""` and `[]` read as absent; a single item stands for a
//! list of one; a scalar `tags` value is one tag and is never split at commas.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::time::{Instant, TimestampError, TimestampForm};
use crate::yaml::YamlNote;

/// The concept type that carries a sanctioned computation (OKF §10).
pub const TYPE_ATTESTED_COMPUTATION: &str = "Attested Computation";

/// Lifecycle states of OKF §5.4.
pub const STATUSES: [&str; 3] = ["draft", "stable", "deprecated"];

/// Parsed frontmatter: the raw mapping plus parse notes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frontmatter {
    /// Every key as written, in order.
    pub raw: Map<String, Value>,
    /// Duplicate keys, custom tags and similar observations.
    pub notes: Vec<YamlNote>,
    /// 1-indexed line (within the file) of each top-level key.
    pub key_lines: Vec<(String, usize)>,
}

/// Render a scalar value as a string; `None` for null, empty strings, lists and maps.
pub fn scalar_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// `true` when a value counts as absent (OKF §11.2 rule 1).
pub fn is_absent(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        _ => false,
    }
}

/// Items of a list-valued field: a sequence as-is, a single non-absent item as a list of one.
pub fn list_items(v: Option<&Value>) -> Vec<&Value> {
    match v {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::String(s)) if s.trim().is_empty() => vec![],
        Some(other) => vec![other],
    }
}

/// One `sources` entry (OKF §5.1).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Source {
    /// Position in the list.
    #[serde(skip)]
    pub index: usize,
    /// Footnote join key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// REQUIRED: URL, bundle path, or scope descriptor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// Display label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Actor that produced the source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// How often the resource was exercised over the usage window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_count: Option<Value>,
    /// When the source itself last changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    /// Per-entry override of the shared window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_window: Option<UsageWindow>,
    /// AI-XF §7.5 withheld marker: count of removed entries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub withheld: Option<u64>,
    /// The entry was not a mapping.
    #[serde(skip)]
    pub malformed: bool,
}

/// `{ from, to }` usage window (OKF §5.1).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UsageWindow {
    /// Start instant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// End instant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// `generated` (OKF §5.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Generated {
    /// REQUIRED actor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Last meaningful change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// One `verified` event (OKF §5.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Verification {
    /// Position in the list.
    #[serde(skip)]
    pub index: usize,
    /// Actor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Timestamp.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// One Attested Computation parameter (OKF §10.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Parameter {
    /// REQUIRED name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// REQUIRED type.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// Defaults to false.
    pub required: bool,
    /// `required` was present but not a boolean.
    #[serde(skip)]
    pub required_malformed: bool,
}

/// `executor` (OKF §10.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Executor {
    /// Run instructions or code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// Fields a run must return.
    pub receipt: Vec<String>,
}

/// `attester` (OKF §10.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Attester {
    /// Deterministic check code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
}

/// An entry of the frontmatter `links` key. OKF does not define `links`; two
/// conventions exist: a list of target strings (okfcli) and AI-XF typed link
/// objects (AI-XF §6.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FrontLink {
    /// A bare target (path or concept id).
    Target {
        /// Target as written.
        to: String,
    },
    /// An AI-XF typed link.
    Typed {
        /// Position in the list.
        index: usize,
        /// Relationship type.
        rel: Option<String>,
        /// Target as written.
        to: Option<String>,
        /// The full entry.
        raw: Map<String, Value>,
    },
    /// AI-XF withheld marker.
    Withheld {
        /// Number of links removed.
        count: u64,
    },
}

/// Actor classification (OKF v0.3 §7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActorKind {
    /// `human:<id>`.
    Human,
    /// `team:<id>`.
    Team,
    /// `process:<id>`.
    Process,
    /// `<producer>/<version>`.
    Agent,
    /// Another `<scheme>:<id>`; non-human.
    OtherScheme(String),
    /// Neither form.
    Unknown,
}

impl ActorKind {
    /// Classify an actor string.
    pub fn of(actor: &str) -> Self {
        let a = actor.trim();
        if a.is_empty() || a.contains(char::is_whitespace) {
            return ActorKind::Unknown;
        }
        if let Some((scheme, id)) = a.split_once(':') {
            let valid_scheme = scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.' | '_'))
                && !scheme.contains('/');
            if valid_scheme && !id.is_empty() {
                return match scheme {
                    "human" => ActorKind::Human,
                    "team" => ActorKind::Team,
                    "process" => ActorKind::Process,
                    other => ActorKind::OtherScheme(other.to_string()),
                };
            }
        }
        match a.split_once('/') {
            Some((p, v)) if !p.is_empty() && !v.is_empty() => ActorKind::Agent,
            _ => ActorKind::Unknown,
        }
    }

    /// Only `human:` gives the human-reviewed tier.
    pub fn is_human(&self) -> bool {
        matches!(self, ActorKind::Human)
    }
}

/// Trust tiers of OKF §5.3, lowest to highest.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum TrustTier {
    /// No current verification event.
    Unverified,
    /// Current events from non-`human:` actors only.
    MachineConfirmed,
    /// A current event from a `human:` actor.
    HumanReviewed,
}

impl TrustTier {
    /// Wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            TrustTier::Unverified => "unverified",
            TrustTier::MachineConfirmed => "machine-confirmed",
            TrustTier::HumanReviewed => "human-reviewed",
        }
    }

    /// Parse a wire name.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "unverified" => Some(TrustTier::Unverified),
            "machine-confirmed" => Some(TrustTier::MachineConfirmed),
            "human-reviewed" => Some(TrustTier::HumanReviewed),
            _ => None,
        }
    }
}

/// How the trust tier was derived.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrustAssessment {
    /// The derived tier.
    pub tier: TrustTier,
    /// Indexes of `verified` events that count.
    pub current: Vec<usize>,
    /// Indexes of complete events made before the last change (history only).
    pub superseded: Vec<usize>,
    /// Indexes of events ignored for missing `by` or `at`.
    pub ignored: Vec<usize>,
    /// Latest current verification instant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_verified_at: Option<String>,
}

/// Freshness per OKF §5.5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Freshness {
    /// No `stale_after`, or now is before it.
    Fresh,
    /// `now >= stale_after`: check again.
    Stale,
    /// `stale_after` does not parse; never fresh.
    Malformed,
}

impl Frontmatter {
    /// Build from a raw mapping.
    pub fn from_map(raw: Map<String, Value>) -> Self {
        Self {
            raw,
            notes: vec![],
            key_lines: vec![],
        }
    }

    /// Raw value for a key.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.raw.get(key)
    }

    /// Non-empty scalar value of a key, rendered as a string.
    pub fn str(&self, key: &str) -> Option<String> {
        self.raw.get(key).and_then(scalar_str)
    }

    /// Line of a top-level key, if recorded.
    pub fn line_of(&self, key: &str) -> Option<usize> {
        self.key_lines
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, l)| *l)
    }

    /// `type` (REQUIRED for a concept).
    pub fn type_name(&self) -> Option<String> {
        self.str("type").map(|s| s.trim().to_string())
    }
    /// `title`.
    pub fn title(&self) -> Option<String> {
        self.str("title")
    }
    /// `description`.
    pub fn description(&self) -> Option<String> {
        self.str("description")
    }
    /// `resource`.
    pub fn resource(&self) -> Option<String> {
        self.str("resource")
    }

    /// `tags`: a list of scalars; a single scalar is one tag (never split).
    pub fn tags(&self) -> Vec<String> {
        list_items(self.raw.get("tags"))
            .into_iter()
            .filter_map(scalar_str)
            .collect()
    }

    /// `sources` entries. A mapping is read as a list of one.
    pub fn sources(&self) -> Vec<Source> {
        let items = match self.raw.get("sources") {
            Some(Value::Object(_)) => list_items(self.raw.get("sources")),
            other => list_items(other),
        };
        items
            .into_iter()
            .enumerate()
            .map(|(index, v)| match v {
                Value::Object(m) => Source {
                    index,
                    id: m.get("id").and_then(scalar_str),
                    resource: m.get("resource").and_then(scalar_str),
                    title: m.get("title").and_then(scalar_str),
                    author: m.get("author").and_then(scalar_str),
                    usage_count: m.get("usage_count").filter(|v| !v.is_null()).cloned(),
                    last_modified: m.get("last_modified").and_then(scalar_str),
                    usage_window: m.get("usage_window").and_then(usage_window),
                    withheld: m.get("withheld").and_then(Value::as_u64),
                    malformed: false,
                },
                _ => Source {
                    index,
                    malformed: true,
                    ..Default::default()
                },
            })
            .collect()
    }

    /// Shared `usage_window`.
    pub fn usage_window(&self) -> Option<UsageWindow> {
        self.raw.get("usage_window").and_then(usage_window)
    }

    /// `generated`, when it is a mapping.
    pub fn generated(&self) -> Option<Generated> {
        match self.raw.get("generated") {
            Some(Value::Object(m)) => Some(Generated {
                by: m.get("by").and_then(scalar_str),
                at: m.get("at").and_then(scalar_str),
            }),
            _ => None,
        }
    }

    /// `verified` events; a bare mapping is a one-element list (OKF §5.2).
    pub fn verified(&self) -> Vec<Verification> {
        list_items(self.raw.get("verified"))
            .into_iter()
            .enumerate()
            .map(|(index, v)| match v {
                Value::Object(m) => Verification {
                    index,
                    by: m.get("by").and_then(scalar_str),
                    at: m.get("at").and_then(scalar_str),
                },
                _ => Verification {
                    index,
                    ..Default::default()
                },
            })
            .collect()
    }

    /// Raw `status` value, if present.
    pub fn status(&self) -> Option<String> {
        match self.raw.get("status") {
            v if is_absent(v) => None,
            Some(v) => Some(
                scalar_str(v)
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| v.to_string()),
            ),
            None => None,
        }
    }

    /// Effective status: absent means `stable` (OKF §5.4). Unknown values are returned as written.
    pub fn effective_status(&self) -> String {
        self.status().unwrap_or_else(|| "stable".to_string())
    }

    /// `true` when the status is one of the three defined values.
    pub fn status_is_known(&self) -> bool {
        STATUSES.contains(&self.effective_status().as_str())
    }

    /// Current knowledge: `stable` or `draft`. Deprecated and unknown statuses are not current (OKF §5.4).
    pub fn is_current(&self) -> bool {
        matches!(self.effective_status().as_str(), "stable" | "draft")
    }

    /// `superseded_by` path.
    pub fn superseded_by(&self) -> Option<String> {
        self.str("superseded_by")
    }

    /// `stale_after` raw value.
    /// A present non-scalar value (a list or mapping) is returned as its JSON text, so it
    /// fails to parse and is never fresh (OKF §5.5).
    pub fn stale_after(&self) -> Option<String> {
        match self.raw.get("stale_after") {
            v if is_absent(v) => None,
            Some(v) => Some(scalar_str(v).unwrap_or_else(|| v.to_string())),
            None => None,
        }
    }

    /// Legacy v0.1 `timestamp`.
    pub fn legacy_timestamp(&self) -> Option<String> {
        self.str("timestamp")
    }

    /// Freshness at `now` (OKF §5.5). Unparseable values are never fresh.
    pub fn freshness(&self, now: Instant) -> Freshness {
        match self.stale_after() {
            None => Freshness::Fresh,
            Some(s) => match Instant::parse_okf(&s) {
                Ok((t, _)) if now >= t => Freshness::Stale,
                Ok(_) => Freshness::Fresh,
                Err(_) => Freshness::Malformed,
            },
        }
    }

    /// `true` unless fresh.
    pub fn is_stale(&self, now: Instant) -> bool {
        self.freshness(now) != Freshness::Fresh
    }

    /// Last meaningful change: `generated.at`, falling back to legacy `timestamp` (OKF Appendix B).
    pub fn generated_at(&self) -> Option<Instant> {
        self.generated()
            .and_then(|g| g.at)
            .and_then(|a| Instant::parse_okf(&a).ok().map(|(t, _)| t))
            .or_else(|| {
                self.legacy_timestamp()
                    .and_then(|t| Instant::parse_lenient(&t))
            })
    }

    /// Derive the trust tier from current events only (OKF v0.3 §5.3; AI-XF §7.1).
    ///
    /// An event is current when `generated` is absent or its `at` is at or after
    /// `generated.at`. When `generated` is present without a valid `at`, no event is current.
    pub fn trust(&self) -> TrustAssessment {
        // A `generated` without its REQUIRED `by` is ignored (OKF §11.2 rule 3).
        let generated = self.generated().filter(|g| g.by.is_some());
        let gen_at: Option<Option<Instant>> = generated.map(|g| {
            g.at.and_then(|a| Instant::parse_okf(&a).ok().map(|(t, _)| t))
        });
        let mut out = TrustAssessment {
            tier: TrustTier::Unverified,
            current: vec![],
            superseded: vec![],
            ignored: vec![],
            last_verified_at: None,
        };
        let mut latest: Option<Instant> = None;
        let mut human = false;
        for v in self.verified() {
            let (Some(by), Some(at)) = (&v.by, &v.at) else {
                out.ignored.push(v.index);
                continue;
            };
            let Ok((at_t, _)) = Instant::parse_okf(at) else {
                out.ignored.push(v.index);
                continue;
            };
            let current = match gen_at {
                None => true,
                Some(None) => false,
                Some(Some(g)) => at_t >= g,
            };
            if !current {
                out.superseded.push(v.index);
                continue;
            }
            out.current.push(v.index);
            human |= ActorKind::of(by).is_human();
            if latest.is_none_or(|l| at_t > l) {
                latest = Some(at_t);
                out.last_verified_at = Some(at.clone());
            }
        }
        out.tier = if out.current.is_empty() {
            TrustTier::Unverified
        } else if human {
            TrustTier::HumanReviewed
        } else {
            TrustTier::MachineConfirmed
        };
        out
    }

    /// Shortcut for `trust().tier`.
    pub fn trust_tier(&self) -> TrustTier {
        self.trust().tier
    }

    /// `runtime` (REQUIRED for Attested Computation).
    pub fn runtime(&self) -> Option<String> {
        self.str("runtime")
    }

    /// `parameters`; a single mapping is a list of one.
    pub fn parameters(&self) -> Vec<Parameter> {
        list_items(self.raw.get("parameters"))
            .into_iter()
            .map(|v| match v {
                Value::Object(m) => {
                    let (required, required_malformed) = match m.get("required") {
                        None | Some(Value::Null) => (false, false),
                        Some(Value::Bool(b)) => (*b, false),
                        Some(_) => (false, true),
                    };
                    Parameter {
                        name: m.get("name").and_then(scalar_str),
                        type_name: m.get("type").and_then(scalar_str),
                        required,
                        required_malformed,
                    }
                }
                _ => Parameter::default(),
            })
            .collect()
    }

    /// `computation` path.
    pub fn computation(&self) -> Option<String> {
        self.str("computation")
    }

    /// `executor`.
    pub fn executor(&self) -> Option<Executor> {
        match self.raw.get("executor") {
            Some(Value::Object(m)) => Some(Executor {
                resource: m.get("resource").and_then(scalar_str),
                receipt: list_items(m.get("receipt"))
                    .into_iter()
                    .filter_map(scalar_str)
                    .collect(),
            }),
            Some(Value::String(s)) if !s.trim().is_empty() => Some(Executor {
                resource: Some(s.clone()),
                receipt: vec![],
            }),
            _ => None,
        }
    }

    /// `attester`.
    pub fn attester(&self) -> Option<Attester> {
        match self.raw.get("attester") {
            Some(Value::Object(m)) => Some(Attester {
                resource: m.get("resource").and_then(scalar_str),
            }),
            Some(Value::String(s)) if !s.trim().is_empty() => Some(Attester {
                resource: Some(s.clone()),
            }),
            _ => None,
        }
    }

    /// `true` when this is an Attested Computation concept.
    pub fn is_attested_computation(&self) -> bool {
        self.type_name().as_deref() == Some(TYPE_ATTESTED_COMPUTATION)
    }

    /// Entries of the frontmatter `links` key (okfcli strings and AI-XF objects).
    pub fn links(&self) -> Vec<FrontLink> {
        list_items(self.raw.get("links"))
            .into_iter()
            .enumerate()
            .filter_map(|(index, v)| match v {
                Value::Object(m) => {
                    if let Some(n) = m.get("withheld").and_then(Value::as_u64)
                        && !m.contains_key("to")
                    {
                        return Some(FrontLink::Withheld { count: n });
                    }
                    Some(FrontLink::Typed {
                        index,
                        rel: m.get("rel").and_then(scalar_str),
                        to: m.get("to").and_then(scalar_str),
                        raw: m.clone(),
                    })
                }
                other => scalar_str(other).map(|to| FrontLink::Target { to }),
            })
            .collect()
    }

    /// Path-valued fields (OKF §6.2) with their field names, in a stable order.
    /// `sources[].resource` values are included; scope descriptors simply fail to resolve.
    pub fn path_fields(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Some(r) = self.resource() {
            out.push(("resource".into(), r));
        }
        for s in self.sources() {
            if let Some(r) = s.resource {
                out.push((format!("sources[{}].resource", s.index), r));
            }
        }
        if let Some(c) = self.computation() {
            out.push(("computation".into(), c));
        }
        if let Some(r) = self.executor().and_then(|e| e.resource) {
            out.push(("executor.resource".into(), r));
        }
        if let Some(r) = self.attester().and_then(|a| a.resource) {
            out.push(("attester.resource".into(), r));
        }
        if let Some(s) = self.superseded_by() {
            out.push(("superseded_by".into(), s));
        }
        out
    }
}

fn usage_window(v: &Value) -> Option<UsageWindow> {
    match v {
        Value::Object(m) => Some(UsageWindow {
            from: m.get("from").and_then(scalar_str),
            to: m.get("to").and_then(scalar_str),
        }),
        _ => None,
    }
}

/// Check a timestamp-valued field, returning `None` when valid.
pub fn timestamp_problem(s: &str) -> Option<&'static str> {
    match Instant::parse_okf(s) {
        Ok((_, TimestampForm::DateTime | TimestampForm::DateOnly)) => None,
        Err(TimestampError::NoOffset) => {
            Some("a date-time needs an explicit UTC offset such as Z or +02:00")
        }
        Err(_) => Some("not an RFC 3339 date-time or YYYY-MM-DD date"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fm(v: Value) -> Frontmatter {
        Frontmatter::from_map(v.as_object().cloned().unwrap())
    }

    #[test]
    fn tags_are_never_split() {
        assert_eq!(fm(json!({"tags": "a, b"})).tags(), vec!["a, b"]);
        assert_eq!(fm(json!({"tags": ["a", 1]})).tags(), vec!["a", "1"]);
        assert!(fm(json!({"tags": null})).tags().is_empty());
    }

    #[test]
    fn actors() {
        assert_eq!(ActorKind::of("human:ahormati"), ActorKind::Human);
        assert_eq!(ActorKind::of("team:fpa"), ActorKind::Team);
        assert_eq!(ActorKind::of("process:nightly"), ActorKind::Process);
        assert_eq!(
            ActorKind::of("reference_agent/gemini-2.5-pro"),
            ActorKind::Agent
        );
        assert_eq!(
            ActorKind::of("agent:x"),
            ActorKind::OtherScheme("agent".into())
        );
        assert_eq!(ActorKind::of("Jane Doe"), ActorKind::Unknown);
        assert_eq!(ActorKind::of("human:"), ActorKind::Unknown);
    }

    #[test]
    fn trust_counts_only_current_events() {
        let f = fm(json!({
            "generated": {"by": "a/1", "at": "2026-06-20T14:00:00Z"},
            "verified": [
                {"by": "human:x", "at": "2026-06-01T00:00:00Z"},
                {"by": "process:n", "at": "2026-06-26T02:00:00Z"}
            ]
        }));
        let t = f.trust();
        assert_eq!(t.tier, TrustTier::MachineConfirmed);
        assert_eq!(t.superseded, vec![0]);
        let bare = fm(json!({"verified": {"by": "human:x", "at": "2026-06-25T09:00:00Z"}}));
        assert_eq!(bare.trust_tier(), TrustTier::HumanReviewed);
        let no_at = fm(
            json!({"generated": {"by": "a/1"}, "verified": {"by": "human:x", "at": "2026-06-25T09:00:00Z"}}),
        );
        assert_eq!(no_at.trust_tier(), TrustTier::Unverified);
        assert_eq!(
            fm(json!({"verified": {"by": "human:x"}})).trust().ignored,
            vec![0]
        );
    }

    #[test]
    fn freshness_and_status() {
        let now = Instant::parse_okf("2026-07-01T00:00:00Z").unwrap().0;
        assert_eq!(
            fm(json!({"stale_after": "2026-06-30"})).freshness(now),
            Freshness::Stale
        );
        assert_eq!(
            fm(json!({"stale_after": "2027-01-01T00:00:00Z"})).freshness(now),
            Freshness::Fresh
        );
        assert_eq!(
            fm(json!({"stale_after": "2027-01-01T00:00:00"})).freshness(now),
            Freshness::Malformed
        );
        assert_eq!(
            fm(json!({"stale_after": null})).freshness(now),
            Freshness::Fresh
        );
        assert_eq!(fm(json!({})).effective_status(), "stable");
        assert!(!fm(json!({"status": "active"})).is_current());
        // Non-scalar values are never fresh / never current (OKF §5.4, §5.5, §11.2).
        assert_eq!(
            fm(json!({"stale_after": ["2020-01-01"]})).freshness(now),
            Freshness::Malformed
        );
        assert_eq!(
            fm(json!({"stale_after": {"a": 1}})).freshness(now),
            Freshness::Malformed
        );
        assert!(!fm(json!({"status": ["draft"]})).is_current());
        // `generated` without `by` is ignored, so every complete event is current.
        let g = fm(
            json!({"generated": {"at": "2026-06-20T00:00:00Z"}, "verified": {"by": "human:x", "at": "2026-06-01T00:00:00Z"}}),
        );
        assert_eq!(g.trust_tier(), TrustTier::HumanReviewed);
    }

    #[test]
    fn links_both_conventions() {
        let f = fm(json!({"links": ["/b.md", {"rel": "depends-on", "to": "x"}, {"withheld": 2}]}));
        let l = f.links();
        assert!(matches!(&l[0], FrontLink::Target { to } if to == "/b.md"));
        assert!(matches!(&l[1], FrontLink::Typed { rel: Some(r), .. } if r == "depends-on"));
        assert!(matches!(l[2], FrontLink::Withheld { count: 2 }));
    }
}
