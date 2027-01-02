// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Appendix D canonical serialisation and content hash (§5.7).
//!
//! [`canonicalize`] writes one exact byte sequence for a concept's data (frontmatter mapping
//! and body); [`content_hash`] is `sha256:` plus the lower-case hex SHA-256 of it. The output is
//! byte-identical to the reference `tools/ai-xf-canon.py` on every fixture in
//! `tests/fixtures/canonical-hashes.json`.
//!
//! Limits, all inherited from the data model of [`akb_okf::yaml`] (frontmatter keys are
//! strings and values are JSON values):
//!
//! - a non-string mapping key (`1: x`, `true: x`) is held as its text and written as a string
//!   (`"1": x`), where the reference keeps the integer or boolean key;
//! - unquoted `.inf`, `-.inf` and `.nan` are held as the strings `"+.inf"`, `"-.inf"`, `".nan"`
//!   and written quoted, where the reference writes `.inf`, `-.inf`, `.nan`;
//! - an integer beyond the `u64`/`i64` range is held as the nearest double and written as
//!   that double's integer digits (Appendix D.5 asks producers not to write such integers).
//!
//! Strings with unpaired surrogates cannot occur in Rust strings, so that error case of D.5
//! does not arise.

use std::sync::LazyLock;

use akb_okf::bundle::Concept;
use regex::Regex;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

/// Why text could not be canonicalised.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CanonError {
    /// The text does not start with a frontmatter block closed by a `---` line.
    #[error("no frontmatter")]
    NoFrontmatter,
    /// The frontmatter is not valid YAML.
    #[error(transparent)]
    Yaml(#[from] akb_okf::yaml::YamlError),
    /// The frontmatter is not a mapping.
    #[error("frontmatter is not a mapping")]
    NotAMapping,
}

const TOP: &[&str] = &[
    "type",
    "id",
    "title",
    "description",
    "resource",
    "tags",
    "aliases",
    "generated",
    "verified",
    "status",
    "stale_after",
    "sources",
    "usage_window",
    "provenance",
    "links",
    "media",
];
const MAP_ROLES: &[&str] = &["generated", "usage_window", "provenance", "resolved"];
const ITEM_ROLES: &[&str] = &["verified", "sources", "links", "media"];

/// Listed keys of D.3 for a mapping role (`"top"`, `"generated"`, `"links[]"`, …).
fn listed(role: Option<&str>) -> &'static [&'static str] {
    match role {
        Some("top") => TOP,
        Some("generated" | "verified[]") => &["by", "at"],
        Some("sources[]") => &[
            "id",
            "resource",
            "title",
            "author",
            "last_modified",
            "usage_count",
            "usage_window",
            "withheld",
        ],
        Some("usage_window") => &["from", "to"],
        Some("provenance") => &["confidence", "source"],
        Some("links[]") => &[
            "rel", "to", "note", "by", "at", "state", "resolved", "verified",
        ],
        Some("resolved") => &["by", "at", "outcome"],
        Some("media[]") => &["uri", "hash", "type", "describes"],
        _ => &[],
    }
}

fn ordered_keys<'a>(m: &'a Map<String, Value>, role: Option<&str>) -> Vec<&'a str> {
    let list = listed(role);
    let mut out: Vec<&str> = list
        .iter()
        .filter_map(|k| m.get_key_value(*k).map(|(k, _)| k.as_str()))
        .collect();
    let mut rest: Vec<&str> = m
        .keys()
        .map(String::as_str)
        .filter(|k| !list.contains(k))
        .collect();
    rest.sort_unstable();
    out.extend(rest);
    out
}

static TS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$")
        .expect("valid regex")
});
static DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").expect("valid regex"));
const RESERVED: [&str; 9] = ["null", "true", "false", "yes", "no", "y", "n", "on", "off"];

/// Outside YAML's printable set, or a character YAML 1.1 reads as a line break or BOM (D.5, E13c).
fn needs_escape(c: char) -> bool {
    let c = c as u32;
    let printable = matches!(c, 0x09 | 0x0A | 0x0D)
        || (0x20..=0x7E).contains(&c)
        || (0xA0..=0xD7FF).contains(&c)
        || (0xE000..=0xFFFD).contains(&c)
        || c >= 0x10000;
    !printable || matches!(c, 0x85 | 0x2028 | 0x2029 | 0xFEFF)
}

/// The D.5 plain-safe test.
pub fn plain_safe(s: &str) -> bool {
    let (Some(first), Some(last)) = (s.chars().next(), s.chars().last()) else {
        return false;
    };
    if matches!(first, ' ' | '\t') || matches!(last, ' ' | '\t') {
        return false;
    }
    let b = s.as_bytes();
    let ok_first = first.is_ascii_alphabetic()
        || first == '_'
        || first == '/'
        || (s.starts_with("./") && b.len() > 2 && b[2] != b'.')
        || (s.starts_with("../") && b.len() > 3 && b[3] != b'.');
    if !ok_first {
        return false;
    }
    if s.chars().any(|c| (c as u32) < 0x20 || needs_escape(c))
        || s.contains('#')
        || s.contains(": ")
        || s.ends_with(':')
    {
        return false;
    }
    !RESERVED.contains(&s.to_lowercase().as_str())
}

/// D.5 double quoting.
pub fn double_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if needs_escape(c) => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// ECMAScript `Number.prototype.toString` for a finite, non-integral double.
fn js_number(f: f64) -> String {
    let sign = if f < 0.0 { "-" } else { "" };
    // `{:e}` is the shortest round-trip representation: d[.ddd]e<exp>.
    let e = format!("{:e}", f.abs());
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i64 = exp.parse().unwrap_or(0);
    let mut ds: String = mant.chars().filter(char::is_ascii_digit).collect();
    while ds.len() > 1 && ds.ends_with('0') {
        ds.pop();
    }
    let k = ds.len() as i64;
    let n = exp + 1; // value = 0.ds × 10^n
    if k <= n && n <= 21 {
        return format!("{sign}{ds}{}", "0".repeat((n - k) as usize));
    }
    if 0 < n && n <= 21 {
        return format!("{sign}{}.{}", &ds[..n as usize], &ds[n as usize..]);
    }
    if -6 < n && n <= 0 {
        return format!("{sign}0.{}{ds}", "0".repeat((-n) as usize));
    }
    let e = n - 1;
    let mant = if k > 1 {
        format!("{}.{}", &ds[..1], &ds[1..])
    } else {
        ds.clone()
    };
    format!("{sign}{mant}e{}{}", if e >= 0 { "+" } else { "-" }, e.abs())
}

/// D.5 number rendering.
pub fn number_text(n: &Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().unwrap_or(0.0);
    if f.is_nan() {
        return ".nan".into();
    }
    if f.is_infinite() {
        return if f < 0.0 {
            "-.inf".into()
        } else {
            ".inf".into()
        };
    }
    if f == 0.0 {
        return "0".into();
    }
    if f.fract() == 0.0 {
        // Integer digits at any magnitude (E13d); fixed precision formatting is exact.
        return format!("{f:.0}");
    }
    let r = js_number(f);
    match r.split_once('e') {
        Some((mant, exp)) if !mant.contains('.') => format!("{mant}.0e{exp}"),
        _ => r,
    }
}

/// D.5 scalar rendering (strings, numbers, booleans, null).
pub fn scalar_text(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_text(n),
        Value::String(s) => {
            if TS_RE.is_match(s) || DATE_RE.is_match(s) || plain_safe(s) {
                s.clone()
            } else {
                double_quote(s)
            }
        }
        Value::Array(_) => "[]".into(),
        Value::Object(_) => "{}".into(),
    }
}

fn key_text(k: &str) -> String {
    if plain_safe(k) {
        k.to_string()
    } else {
        double_quote(k)
    }
}

fn is_leaf(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => true,
    }
}

fn emit_map(m: &Map<String, Value>, indent: usize, role: Option<&str>, out: &mut Vec<String>) {
    let pad = " ".repeat(indent);
    for k in ordered_keys(m, role) {
        let v = &m[k];
        let kt = key_text(k);
        if is_leaf(v) {
            out.push(format!("{pad}{kt}: {}", scalar_text(v)));
        } else if let Value::Object(sub) = v {
            out.push(format!("{pad}{kt}:"));
            emit_map(sub, indent + 2, MAP_ROLES.contains(&k).then_some(k), out);
        } else if let Value::Array(items) = v {
            out.push(format!("{pad}{kt}:"));
            emit_list(items, indent + 2, Some(k), out);
        }
    }
}

fn emit_list(items: &[Value], indent: usize, key: Option<&str>, out: &mut Vec<String>) {
    let pad = " ".repeat(indent);
    let role = key
        .filter(|k| ITEM_ROLES.contains(k))
        .map(|k| format!("{k}[]"));
    for item in items {
        if is_leaf(item) {
            out.push(format!("{pad}- {}", scalar_text(item)));
        } else if let Value::Object(m) = item {
            let mut sub = Vec::new();
            emit_map(m, indent + 2, role.as_deref(), &mut sub);
            if let Some(first) = sub.first_mut() {
                *first = format!("{pad}- {}", &first[indent + 2..]);
            }
            out.extend(sub);
        } else if let Value::Array(inner) = item {
            out.push(format!("{pad}-"));
            emit_list(inner, indent + 2, None, out);
        }
    }
}

/// The canonical file for a frontmatter mapping and a body (D.2–D.5).
pub fn canonicalize(front: &Map<String, Value>, body: &str) -> String {
    let mut lines = Vec::new();
    emit_map(front, 0, Some("top"), &mut lines);
    let mut out = String::from("---\n");
    for l in lines {
        out.push_str(&l);
        out.push('\n');
    }
    out.push_str("---\n");
    let b = body.replace("\r\n", "\n").replace('\r', "\n");
    let b = b.trim_matches('\n');
    if !b.is_empty() {
        out.push('\n');
        out.push_str(b);
        out.push('\n');
    }
    out
}

/// `sha256:` + lower-case hex SHA-256 of `bytes`.
pub fn sha256_ref(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(7 + 64);
    out.push_str("sha256:");
    for byte in digest.iter() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The content hash of a concept's data (D.6).
pub fn content_hash(front: &Map<String, Value>, body: &str) -> String {
    sha256_ref(canonicalize(front, body).as_bytes())
}

/// The content hash of a loaded concept.
pub fn concept_hash(c: &Concept) -> String {
    content_hash(&c.frontmatter.raw, &c.body)
}

/// Split a file into frontmatter text (including the line break before the closing `---`,
/// D.1) and body, as the reference does: an opening `---` line and the next `---` line, each
/// allowing trailing spaces or tabs, after an optional byte-order mark.
pub fn split(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first_nl = text.find('\n')?;
    let opening = text[..first_nl]
        .strip_suffix('\r')
        .unwrap_or(&text[..first_nl]);
    if !opening
        .strip_prefix("---")?
        .chars()
        .all(|c| c == ' ' || c == '\t')
    {
        return None;
    }
    let start = first_nl + 1;
    let mut pos = start;
    for line in text[start..].split_inclusive('\n') {
        let content = match line.strip_suffix('\n') {
            Some(l) => l.strip_suffix('\r').unwrap_or(l),
            None => line,
        };
        if content
            .strip_prefix("---")
            .is_some_and(|rest| rest.chars().all(|c| c == ' ' || c == '\t'))
        {
            return Some((&text[start..pos], &text[pos + line.len()..]));
        }
        pos += line.len();
    }
    None
}

/// Parse a file into its frontmatter mapping and body under the D.1 data model.
pub fn parse(text: &str) -> Result<(Map<String, Value>, String), CanonError> {
    let (front, body) = split(text).ok_or(CanonError::NoFrontmatter)?;
    if front.trim().is_empty() {
        return Ok((Map::new(), body.to_string()));
    }
    let doc = akb_okf::yaml::parse(&front.replace("\r\n", "\n"))?;
    match doc.value {
        Value::Object(m) => Ok((m, body.to_string())),
        Value::Null => Ok((Map::new(), body.to_string())),
        _ => Err(CanonError::NotAMapping),
    }
}

/// Canonicalise a whole file.
pub fn canonicalize_text(text: &str) -> Result<String, CanonError> {
    let (front, body) = parse(text)?;
    Ok(canonicalize(&front, &body))
}

/// The content hash of a whole file.
pub fn content_hash_text(text: &str) -> Result<String, CanonError> {
    canonicalize_text(text).map(|c| sha256_ref(c.as_bytes()))
}

/// `true` when the file is already in canonical form.
pub fn is_canonical(text: &str) -> bool {
    canonicalize_text(text).is_ok_and(|c| c == text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn num(v: Value) -> String {
        scalar_text(&v)
    }

    #[test]
    fn numbers() {
        assert_eq!(num(json!(0.5)), "0.5");
        assert_eq!(num(json!(1.0)), "1");
        assert_eq!(num(json!(1e21)), "1000000000000000000000");
        assert_eq!(num(json!(1e-7)), "1.0e-7");
        assert_eq!(num(json!(1.5e-7)), "1.5e-7");
        assert_eq!(num(json!(0.000001)), "0.000001");
        assert_eq!(num(json!(-2.5)), "-2.5");
        assert_eq!(num(json!(123456.789)), "123456.789");
        assert_eq!(num(json!(-0.0)), "0");
        assert_eq!(num(json!(0.1 + 0.2)), "0.30000000000000004");
        assert_eq!(num(json!(-7)), "-7");
    }

    #[test]
    fn strings() {
        assert_eq!(num(json!("yes")), "\"yes\"");
        assert_eq!(num(json!("2026-09-21T08:00:00Z")), "2026-09-21T08:00:00Z");
        assert_eq!(num(json!("2026-09-21")), "2026-09-21");
        assert_eq!(num(json!("./a.md")), "./a.md");
        assert_eq!(num(json!("../..")), "\"../..\"");
        assert_eq!(num(json!("a: b")), "\"a: b\"");
        assert_eq!(num(json!("x\u{2028}y")), "\"x\\u2028y\"");
        assert_eq!(num(json!("tab\there")), "\"tab\\there\"");
        assert_eq!(num(json!("Ünïcödé")), "\"Ünïcödé\"");
        assert_eq!(
            num(json!("plain, with [brackets]")),
            "plain, with [brackets]"
        );
    }

    #[test]
    fn layout() {
        let front = json!({"links": [{"to": "b", "rel": "depends-on", "resolved": {"outcome": "x", "by": "human:j"}}], "type": "Note", "zeta": [], "alpha": {}, "matrix": [[1, 2], []]});
        let out = canonicalize(front.as_object().unwrap(), "\r\n\r\nBody\r\n\r\n");
        assert_eq!(
            out,
            "---\ntype: Note\nlinks:\n  - rel: depends-on\n    to: b\n    resolved:\n      by: human:j\n      outcome: x\nalpha: {}\nmatrix:\n  -\n    - 1\n    - 2\n  - []\nzeta: []\n---\n\nBody\n"
        );
        assert_eq!(canonicalize(&Map::new(), ""), "---\n---\n");
        assert_eq!(content_hash(&Map::new(), ""), sha256_ref(b"---\n---\n"));
    }

    #[test]
    fn splitting() {
        assert_eq!(split("---\na: 1\n---\nbody"), Some(("a: 1\n", "body")));
        assert_eq!(split("--- \n---\t\n"), Some(("", "")));
        assert_eq!(
            split("---\nnote: |\n  one\n---"),
            Some(("note: |\n  one\n", ""))
        );
        assert_eq!(split("no"), None);
        assert_eq!(
            canonicalize_text("---\nnote: |\n  one\n  two\n---\n").unwrap(),
            "---\nnote: \"one\\ntwo\\n\"\n---\n"
        );
    }
}
