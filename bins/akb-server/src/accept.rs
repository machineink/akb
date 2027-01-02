// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `Accept` negotiation (RFC 9110 §12.5.1), shared by `/v2/` manifests and `/akb/v1/`.
//!
//! Every `Accept` header value is split into media ranges with their `q` (the parameter name
//! is case-insensitive; a missing or unparsable `q` is 1). A media type's quality is the `q`
//! of the most specific range that matches it (`type/subtype` over `type/*` over `*/*`), so
//! `application/json;q=0, */*` excludes JSON although `*/*` follows.

use axum::http::{HeaderMap, header};

/// One media range of an `Accept` header.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaRange {
    /// `type/subtype`, `type/*` or `*/*`, lowercase, without parameters.
    pub range: String,
    /// Quality, 0 to 1.
    pub q: f32,
    /// Position in the request's `Accept` values, from 0.
    pub position: usize,
}

/// The media ranges of every `Accept` header, in order.
pub fn media_ranges(headers: &HeaderMap) -> Vec<MediaRange> {
    let mut out = vec![];
    for value in headers.get_all(header::ACCEPT) {
        let Ok(value) = value.to_str() else { continue };
        for item in value.split(',') {
            let mut params = item.split(';');
            let range = params.next().unwrap_or("").trim().to_ascii_lowercase();
            if range.is_empty() {
                continue;
            }
            let q = params
                .filter_map(|p| {
                    let (k, v) = p.split_once('=')?;
                    k.trim().eq_ignore_ascii_case("q").then_some(v)
                })
                .find_map(|v| v.trim().parse::<f32>().ok())
                .map_or(1.0, |q| q.clamp(0.0, 1.0));
            out.push(MediaRange {
                range,
                q,
                position: out.len(),
            });
        }
    }
    out
}

/// How specifically `range` matches `media_type`: 3 exact, 2 `type/*`, 1 `*/*`.
fn specificity(range: &str, media_type: &str) -> Option<u8> {
    if range == "*/*" {
        return Some(1);
    }
    if range.eq_ignore_ascii_case(media_type) {
        return Some(3);
    }
    let t = range.strip_suffix("/*")?;
    media_type
        .split_once('/')
        .is_some_and(|(mt, _)| mt.eq_ignore_ascii_case(t))
        .then_some(2)
}

/// The quality of `media_type`: the `q` of the most specific matching range (the first of
/// equally specific ones); `None` when no range matches.
pub fn quality(ranges: &[MediaRange], media_type: &str) -> Option<f32> {
    let mut best: Option<(u8, f32)> = None;
    for r in ranges {
        if let Some(s) = specificity(&r.range, media_type)
            && best.is_none_or(|(b, _)| s > b)
        {
            best = Some((s, r.q));
        }
    }
    best.map(|(_, q)| q)
}

/// `true` when the request admits `media_type`: no `Accept` (or no media range in it), or a
/// non-zero quality.
pub fn admits(headers: &HeaderMap, media_type: &str) -> bool {
    let ranges = media_ranges(headers);
    ranges.is_empty() || quality(&ranges, media_type).is_some_and(|q| q > 0.0)
}

/// The best `(q, position)` among the exact ranges for any of `types`.
fn best_exact(ranges: &[MediaRange], types: &[&str]) -> Option<(f32, usize)> {
    let mut best: Option<(f32, usize)> = None;
    for r in ranges.iter().filter(|r| types.contains(&r.range.as_str())) {
        if best.is_none_or(|(b, _)| r.q > b) {
            best = Some((r.q, r.position));
        }
    }
    best
}

/// `true` when the request prefers `want` over every type of `over`: an exact `want` range
/// with `q > 0` whose `q` is above theirs (or equal, and listed first). Wildcard ranges count
/// for neither, so they keep the server's default representation.
pub fn prefers(headers: &HeaderMap, want: &str, over: &[&str]) -> bool {
    let ranges = media_ranges(headers);
    match (best_exact(&ranges, &[want]), best_exact(&ranges, over)) {
        (Some((wq, _)), _) if wq <= 0.0 => false,
        (Some(_), None) => true,
        (Some((wq, wp)), Some((oq, op))) => wq > oq || (wq == oq && wp < op),
        (None, _) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(values: &[&str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for v in values {
            h.append(header::ACCEPT, v.parse().unwrap());
        }
        h
    }

    const M: &str = "application/vnd.oci.image.manifest.v1+json";

    #[test]
    fn admits_uses_the_most_specific_range() {
        assert!(admits(&h(&[]), M));
        assert!(admits(&h(&[M]), M));
        assert!(admits(&h(&["application/*"]), M));
        assert!(admits(&h(&["*/*"]), M));
        assert!(!admits(&h(&["text/plain"]), M));
        // I4: an exact type with q=0 stays excluded when a wildcard follows …
        assert!(!admits(&h(&[&format!("{M};q=0, */*")]), M));
        assert!(!admits(&h(&[&format!("{M};q=0"), "application/*"]), M));
        // … and the parameter name is case-insensitive.
        assert!(!admits(&h(&[&format!("{M};Q=0")]), M));
        assert!(!admits(&h(&["*/*;Q=0"]), M));
        assert!(admits(&h(&[&format!("{M};q=0.5, */*;q=0")]), M));
    }

    #[test]
    fn prefers_honours_q_and_order() {
        let json = "application/json";
        let yaml = ["application/yaml"];
        assert!(prefers(&h(&[json]), json, &yaml));
        // F6: `application/json;q=0` is a refusal, not a request.
        assert!(!prefers(
            &h(&["application/json;q=0, application/yaml"]),
            json,
            &yaml
        ));
        assert!(!prefers(&h(&["application/json;Q=0"]), json, &yaml));
        assert!(!prefers(
            &h(&["application/yaml, application/json"]),
            json,
            &yaml
        ));
        assert!(prefers(
            &h(&["application/json, application/yaml"]),
            json,
            &yaml
        ));
        assert!(prefers(
            &h(&["application/yaml;q=0.5, application/json"]),
            json,
            &yaml
        ));
        assert!(!prefers(&h(&["*/*"]), json, &yaml));
        assert!(!prefers(&h(&[]), json, &yaml));
    }
}
