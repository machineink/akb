// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Minimal-diff frontmatter editing and a small block-style YAML emitter.
//!
//! OKF v0.3 §4: "A producer that modifies an existing file SHOULD NOT
//! re-serialize values that it did not change." [`set_key`] replaces only the
//! lines of one top-level key (or appends it), leaving comments, quoting and
//! ordering of every other key untouched.

use serde_json::{Map, Value};

use crate::bundle::{Split, split_frontmatter};
use crate::yaml::{self, YamlError};

/// Errors from editing.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EditError {
    /// The document has no frontmatter block.
    #[error("document has no frontmatter block")]
    NoFrontmatter,
    /// The frontmatter does not parse.
    #[error(transparent)]
    Yaml(#[from] YamlError),
}

/// `true` when `s` can be written as a plain YAML scalar and reads back as the same string
/// under both YAML 1.2 core and YAML 1.1 resolvers.
pub fn plain_safe(s: &str) -> bool {
    if s.is_empty()
        || s != s.trim()
        || s.contains(['#', '\n', '\r', '\t', '"', '\'', '\\'])
        || s.contains(": ")
        || s.ends_with(':')
    {
        return false;
    }
    let first = s.chars().next().unwrap_or(' ');
    if !(first.is_alphabetic()
        || first == '_'
        || first == '/'
        || s.starts_with("./")
        || s.starts_with("../"))
    {
        return false;
    }
    if s.chars().any(|c| (c as u32) < 0x20) {
        return false;
    }
    !matches!(
        s.to_ascii_lowercase().as_str(),
        "null" | "true" | "false" | "yes" | "no" | "y" | "n" | "on" | "off" | "~"
    )
}

fn is_timestamp_like(s: &str) -> bool {
    crate::time::Instant::parse_okf(s).is_ok()
}

/// Render a scalar.
pub fn scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) if plain_safe(s) => s.clone(),
        // Quote timestamps so YAML 1.1 readers do not retype them (OKF §5).
        Value::String(s) if is_timestamp_like(s) => format!("\"{s}\""),
        Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()),
        Value::Array(a) if a.is_empty() => "[]".into(),
        Value::Object(m) if m.is_empty() => "{}".into(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn is_scalar(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => true,
    }
}

/// Emit `key: value` in block style at `indent` spaces, with a trailing newline.
pub fn emit_entry(key: &str, v: &Value, indent: usize) -> String {
    let pad = " ".repeat(indent);
    let k = if plain_safe(key)
        || key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        key.to_string()
    } else {
        serde_json::to_string(key).unwrap_or_default()
    };
    if is_scalar(v) {
        return format!("{pad}{k}: {}\n", scalar(v));
    }
    let mut out = format!("{pad}{k}:\n");
    out.push_str(&emit_value(v, indent + 2));
    out
}

/// Emit a non-scalar value's lines at `indent`.
pub fn emit_value(v: &Value, indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::new();
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.push_str(&emit_entry(k, x, indent));
            }
        }
        Value::Array(a) => {
            for item in a {
                match item {
                    Value::Object(m) if !m.is_empty() => {
                        let mut first = true;
                        for (k, x) in m {
                            let line = emit_entry(k, x, indent + 2);
                            if first {
                                out.push_str(&format!("{pad}- {}", &line[indent + 2..]));
                                first = false;
                            } else {
                                out.push_str(&line);
                            }
                        }
                    }
                    Value::Array(inner) if !inner.is_empty() => {
                        out.push_str(&format!("{pad}-\n"));
                        out.push_str(&emit_value(item, indent + 2));
                    }
                    other => out.push_str(&format!("{pad}- {}\n", scalar(other))),
                }
            }
        }
        other => out.push_str(&format!("{pad}{}\n", scalar(other))),
    }
    out
}

/// Emit a whole mapping as frontmatter text (no delimiters).
pub fn emit_mapping(m: &Map<String, Value>) -> String {
    m.iter().map(|(k, v)| emit_entry(k, v, 0)).collect()
}

/// Assemble a document from frontmatter text and body.
pub fn render(front: &str, body: &str) -> String {
    let mut s = String::from("---\n");
    s.push_str(front);
    if !front.is_empty() && !front.ends_with('\n') {
        s.push('\n');
    }
    s.push_str("---\n");
    let b = body.trim_start_matches(['\n', '\r']);
    if !b.is_empty() {
        s.push('\n');
        s.push_str(b);
        if !b.ends_with('\n') {
            s.push('\n');
        }
    }
    s
}

/// Line ranges `[start, end)` (0-indexed) of each top-level key in frontmatter text.
fn key_spans(front: &str) -> Result<Vec<(String, usize, usize)>, YamlError> {
    let doc = yaml::parse(front)?;
    // With repeated keys, line spans are ambiguous; refuse rather than corrupt the file.
    if let Some(n) = doc
        .notes
        .iter()
        .find(|n| n.kind == yaml::YamlNoteKind::DuplicateKey)
    {
        return Err(YamlError {
            message: format!(
                "frontmatter repeats key '{}'; fix it before editing",
                n.detail
            ),
            line: n.line,
            column: 1,
        });
    }
    let n = front.lines().count();
    let starts: Vec<(String, usize)> = doc
        .key_lines
        .iter()
        .map(|(k, l)| (k.clone(), l - 1))
        .collect();
    let mut spans = vec![];
    for (i, (k, s)) in starts.iter().enumerate() {
        let e = starts.get(i + 1).map_or(n, |(_, ns)| *ns);
        spans.push((k.clone(), *s, e));
    }
    Ok(spans)
}

/// Set (replace or append) one top-level key in frontmatter text.
pub fn set_in_front(front: &str, key: &str, v: &Value) -> Result<String, YamlError> {
    let spans = key_spans(front)?;
    let lines: Vec<&str> = front.lines().collect();
    let entry = emit_entry(key, v, 0);
    let mut out = String::new();
    match spans.iter().find(|(k, _, _)| k == key) {
        Some((_, s, e)) => {
            // Keep trailing comment/blank lines that belong between keys.
            let mut end = *e;
            while end > *s + 1
                && (lines[end - 1].trim().is_empty()
                    || lines[end - 1].trim_start().starts_with('#'))
            {
                end -= 1;
            }
            for l in &lines[..*s] {
                out.push_str(l);
                out.push('\n');
            }
            out.push_str(&entry);
            for l in &lines[end..] {
                out.push_str(l);
                out.push('\n');
            }
        }
        None => {
            out.push_str(front);
            if !front.is_empty() && !front.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&entry);
        }
    }
    Ok(out)
}

/// Remove one top-level key from frontmatter text.
pub fn remove_in_front(front: &str, key: &str) -> Result<String, YamlError> {
    let spans = key_spans(front)?;
    let Some((_, s, e)) = spans.iter().find(|(k, _, _)| k == key) else {
        return Ok(front.to_string());
    };
    Ok(front
        .lines()
        .enumerate()
        .filter(|(i, _)| i < s || i >= e)
        .map(|(_, l)| format!("{l}\n"))
        .collect())
}

/// Set a top-level key in a whole document, preserving everything else.
pub fn set_key(doc: &str, key: &str, v: &Value) -> Result<String, EditError> {
    match split_frontmatter(doc) {
        Split::Parts { front, body, .. } => Ok(render(&set_in_front(&front, key, v)?, &body)),
        _ => Err(EditError::NoFrontmatter),
    }
}

/// Remove a top-level key from a whole document.
pub fn remove_key(doc: &str, key: &str) -> Result<String, EditError> {
    match split_frontmatter(doc) {
        Split::Parts { front, body, .. } => Ok(render(&remove_in_front(&front, key)?, &body)),
        _ => Err(EditError::NoFrontmatter),
    }
}

/// Replace the body of a document, keeping the frontmatter text byte for byte.
pub fn set_body(doc: &str, body: &str) -> Result<String, EditError> {
    match split_frontmatter(doc) {
        Split::Parts { front, .. } => Ok(render(&front, body)),
        _ => Err(EditError::NoFrontmatter),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DOC: &str = "---\ntype: Note\n# a comment that must survive\ntitle: 'Quoted'\ntags: [a, b]\n\ngenerated:\n  by: x/1\n  at: \"2026-01-01T00:00:00Z\"\n---\n\nBody.\n";

    #[test]
    fn replaces_only_one_key() {
        let out = set_key(DOC, "tags", &json!(["a", "b", "c"])).unwrap();
        assert!(out.contains("# a comment that must survive\ntitle: 'Quoted'\ntags:\n  - a\n  - b\n  - c\n\ngenerated:\n  by: x/1\n"), "{out}");
        assert!(out.ends_with("---\n\nBody.\n"));
        let out = set_key(
            DOC,
            "generated",
            &json!({"by": "y/2", "at": "2026-02-02T00:00:00Z"}),
        )
        .unwrap();
        assert!(
            out.contains("generated:\n  by: y/2\n  at: \"2026-02-02T00:00:00Z\"\n---\n"),
            "{out}"
        );
        let out = set_key(DOC, "status", &json!("draft")).unwrap();
        assert!(
            out.contains("  at: \"2026-01-01T00:00:00Z\"\nstatus: draft\n---"),
            "{out}"
        );
    }

    #[test]
    fn emitted_yaml_round_trips() {
        let v = json!({"type": "Memory", "title": "Sub-200 ms: needs on-device", "tags": ["x", "yes"], "verified": [{"by": "human:j", "at": "2026-06-25T09:00:00Z"}], "links": [{"rel": "supports", "to": "other"}], "n": 3, "empty": [], "nested": [[1, 2]]});
        let text = emit_mapping(v.as_object().unwrap());
        assert_eq!(yaml::parse_value(&text).unwrap(), v, "{text}");
    }

    #[test]
    fn refuses_duplicate_keys() {
        assert!(set_in_front("a: 1\nb: 2\na: 3\n", "b", &json!(9)).is_err());
    }

    #[test]
    fn remove_and_body() {
        let out = remove_key(DOC, "generated").unwrap();
        assert!(!out.contains("generated"));
        let out = set_body(DOC, "New body").unwrap();
        assert!(out.starts_with("---\ntype: Note\n# a comment"));
        assert!(out.ends_with("---\n\nNew body\n"));
    }
}
