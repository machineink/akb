// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Filtering and ranked full-text search over concepts.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::bundle::{Bundle, Concept};
use crate::model::TrustTier;
use crate::time::Instant;

/// Filters, AND-combined. Empty filters match everything.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Filters {
    /// Concept has this tag (case-insensitive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Concept type equals this (case-insensitive).
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// Substring in title, description or body (case-insensitive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Effective status equals this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Only concepts that are not fresh (stale or malformed `stale_after`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    /// Minimum trust tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_trust: Option<TrustTier>,
    /// Only current knowledge (stable or draft; OKF §5.4).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub current: bool,
    /// ID prefix (directory scope), e.g. `tables/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
}

impl Filters {
    /// `true` when `c` passes every filter at `now`.
    pub fn matches(&self, c: &Concept, now: Instant) -> bool {
        let fm = &c.frontmatter;
        if let Some(s) = &self.status
            && fm.effective_status() != *s
        {
            return false;
        }
        if self.stale && !fm.is_stale(now) {
            return false;
        }
        if self.current && !fm.is_current() {
            return false;
        }
        if let Some(t) = &self.tag
            && !fm.tags().iter().any(|x| x.eq_ignore_ascii_case(t))
        {
            return false;
        }
        if let Some(t) = &self.type_name
            && !c.type_name().eq_ignore_ascii_case(t)
        {
            return false;
        }
        if let Some(p) = &self.prefix
            && !c.id.starts_with(p.trim_start_matches('/'))
        {
            return false;
        }
        if let Some(min) = self.min_trust
            && fm.trust_tier() < min
        {
            return false;
        }
        if let Some(q) = &self.text {
            let q = q.to_lowercase();
            let hay = [
                fm.title().unwrap_or_default(),
                fm.description().unwrap_or_default(),
                c.body.clone(),
            ];
            if !hay.iter().any(|h| h.to_lowercase().contains(&q)) {
                return false;
            }
        }
        true
    }
}

/// Concepts matching all filters, in ID order.
pub fn search<'a>(b: &'a Bundle, f: &Filters, now: Instant) -> Vec<&'a Concept> {
    b.concepts.iter().filter(|c| f.matches(c, now)).collect()
}

/// A ranked hit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    /// Concept ID.
    pub id: String,
    /// BM25 score (higher is better), after trust/lifecycle adjustment.
    pub score: f64,
}

fn tokenize(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() > 1)
        .map(str::to_lowercase)
        .collect()
}

/// English function words left out of queries: they match almost every concept, so a question
/// like "what is the weather in paris" would otherwise rank concepts by its stopwords. Words that
/// are also common terms (`it`/IT, `us`/US, `can`/CAN bus, `will`, `no`, `am`, `me`, `he`) are
/// not stopwords, so a query of them still matches. pi-akb-memory drops the same words.
const STOPWORDS: &[&str] = &[
    "about", "after", "all", "also", "an", "and", "any", "are", "as", "at", "be", "been", "before",
    "but", "by", "could", "did", "do", "does", "for", "from", "had", "has", "have", "her", "here",
    "his", "how", "if", "in", "into", "is", "its", "just", "my", "not", "of", "on", "or", "our",
    "out", "please", "she", "should", "so", "some", "than", "that", "the", "their", "them", "then",
    "there", "these", "they", "this", "those", "to", "too", "was", "we", "were", "what", "when",
    "where", "which", "while", "who", "why", "with", "would", "you", "your",
];

/// Query terms: the tokens of `query` without [`STOPWORDS`].
fn query_terms(query: &str) -> Vec<String> {
    tokenize(query)
        .into_iter()
        .filter(|t| !STOPWORDS.contains(&t.as_str()))
        .collect()
}

/// BM25 over title (×3), tags (×2), description (×2), type and body, filtered by `f`.
///
/// Results are adjusted by derived signals, as AI-XF §7.2 recommends: human-reviewed
/// concepts rank above unverified ones, deprecated and stale concepts rank lower. Stopwords in
/// the query are ignored; a query of only stopwords matches nothing. At most `limit` hits are
/// returned (none for `0`).
pub fn rank(b: &Bundle, query: &str, f: &Filters, now: Instant, limit: usize) -> Vec<Hit> {
    let q = query_terms(query);
    if q.is_empty() {
        return vec![];
    }
    let docs: Vec<(&Concept, HashMap<String, f64>, f64)> = b
        .concepts
        .iter()
        .filter(|c| f.matches(c, now))
        .map(|c| {
            let fm = &c.frontmatter;
            let mut tf: HashMap<String, f64> = HashMap::new();
            let mut len = 0.0;
            let mut add = |text: &str, w: f64| {
                for t in tokenize(text) {
                    *tf.entry(t).or_default() += w;
                    len += w;
                }
            };
            add(&fm.title().unwrap_or_default(), 3.0);
            add(&fm.tags().join(" "), 2.0);
            add(&fm.description().unwrap_or_default(), 2.0);
            add(&c.type_name(), 1.0);
            add(&c.id.replace(['/', '-', '_'], " "), 1.5);
            add(&c.body, 1.0);
            for a in fm
                .get("aliases")
                .map(|v| crate::model::list_items(Some(v)))
                .unwrap_or_default()
            {
                if let Some(s) = crate::model::scalar_str(a) {
                    add(&s, 3.0);
                }
            }
            (c, tf, len)
        })
        .collect();
    let n = docs.len() as f64;
    if n == 0.0 {
        return vec![];
    }
    let avg = docs.iter().map(|d| d.2).sum::<f64>() / n;
    let (k1, bb) = (1.2, 0.75);
    let mut hits: Vec<Hit> = docs
        .iter()
        .filter_map(|(c, tf, len)| {
            let mut score = 0.0;
            for t in &q {
                let df = docs.iter().filter(|d| d.1.contains_key(t)).count() as f64;
                let Some(&f) = tf.get(t) else { continue };
                let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                score += idf * (f * (k1 + 1.0)) / (f + k1 * (1.0 - bb + bb * len / avg.max(1.0)));
            }
            if score <= 0.0 {
                return None;
            }
            let fm = &c.frontmatter;
            score *= match fm.trust_tier() {
                TrustTier::HumanReviewed => 1.25,
                TrustTier::MachineConfirmed => 1.1,
                TrustTier::Unverified => 1.0,
            };
            if !fm.is_current() {
                score *= 0.5;
            }
            if fm.is_stale(now) {
                score *= 0.8;
            }
            Some(Hit {
                id: c.id.clone(),
                score: (score * 1000.0).round() / 1000.0,
            })
        })
        .collect();
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::InputFile;

    fn b() -> Bundle {
        Bundle::from_files(
            "m",
            [
                InputFile::text(
                    "tables/orders.md",
                    "---\ntype: Table\ntitle: Customer Orders\ntags: [sales]\n---\nOne row per order.\n",
                ),
                InputFile::text(
                    "tables/users.md",
                    "---\ntype: Table\ntitle: Users\ntags: [auth]\nstatus: deprecated\n---\nUsers and orders.\n",
                ),
                InputFile::text(
                    "playbooks/fresh.md",
                    "---\ntype: Playbook\nstale_after: 2020-01-01\n---\nFreshness of orders.\n",
                ),
            ],
        )
    }

    #[test]
    fn filters() {
        let now = Instant::from_secs(1_800_000_000);
        let b = b();
        let ids = |f: Filters| {
            search(&b, &f, now)
                .into_iter()
                .map(|c| c.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(Filters {
                tag: Some("SALES".into()),
                ..Default::default()
            }),
            vec!["tables/orders"]
        );
        assert_eq!(
            ids(Filters {
                type_name: Some("table".into()),
                current: true,
                ..Default::default()
            }),
            vec!["tables/orders"]
        );
        assert_eq!(
            ids(Filters {
                stale: true,
                ..Default::default()
            }),
            vec!["playbooks/fresh"]
        );
        assert_eq!(
            ids(Filters {
                status: Some("deprecated".into()),
                ..Default::default()
            }),
            vec!["tables/users"]
        );
        assert_eq!(
            ids(Filters {
                text: Some("FRESHNESS".into()),
                ..Default::default()
            }),
            vec!["playbooks/fresh"]
        );
    }

    #[test]
    fn ranking_prefers_title_and_current() {
        let hits = rank(
            &b(),
            "orders",
            &Filters::default(),
            Instant::from_secs(1_800_000_000),
            10,
        );
        assert_eq!(hits[0].id, "tables/orders");
        assert_eq!(hits.len(), 3);
    }

    #[test]
    fn limit_zero_returns_no_hits() {
        // I3: `limit.max(1)` turned `limit=0` into one hit.
        let now = Instant::from_secs(1_800_000_000);
        assert!(rank(&b(), "orders", &Filters::default(), now, 0).is_empty());
        assert_eq!(rank(&b(), "orders", &Filters::default(), now, 1).len(), 1);
    }

    #[test]
    fn stopwords_do_not_match() {
        let now = Instant::from_secs(1_800_000_000);
        let b = b();
        assert!(rank(&b, "what is the", &Filters::default(), now, 10).is_empty());
        let with = rank(&b, "what are the orders", &Filters::default(), now, 10);
        let without = rank(&b, "orders", &Filters::default(), now, 10);
        assert_eq!(with, without, "stopwords change nothing");
    }

    #[test]
    fn short_terms_are_not_stopwords() {
        // "IT", "US", "CAN bus", a will, "no": words with a meaning of their own are searched.
        for w in ["it", "us", "can", "will", "no", "am", "me", "he"] {
            assert_eq!(query_terms(&w.to_uppercase()), [w], "{w}");
        }
        assert_eq!(query_terms("the CAN bus"), ["can", "bus"]);
    }
}
