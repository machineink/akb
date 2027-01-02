// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! YAML 1.2 (core schema) reader producing ordered JSON values.
//!
//! OKF v0.3 §4 requires frontmatter to parse as a YAML 1.2 mapping with the
//! core schema. This module builds on the `saphyr-parser` event stream so it
//! can:
//!
//! - resolve plain scalars with the **core schema** only (`yes`/`on` stay
//!   strings, timestamps stay strings, as AI-XF Appendix D.1 requires);
//! - preserve key order (round-tripping, canonical form);
//! - detect duplicate keys, custom tags, anchors and aliases, reporting each
//!   with its line number instead of failing the whole parse.
//!
//! It has no I/O and compiles for `wasm32-unknown-unknown`.

use std::collections::HashMap;

use saphyr_parser::{Event, Parser, ScalarStyle, Span, Tag};
use serde_json::{Map, Number, Value};

/// A non-fatal observation made while reading YAML.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct YamlNote {
    /// What was observed.
    pub kind: YamlNoteKind,
    /// 1-indexed line within the YAML text.
    pub line: usize,
    /// Human-readable detail (the key, tag, or anchor involved).
    pub detail: String,
}

/// Kinds of [`YamlNote`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum YamlNoteKind {
    /// A mapping repeated a key; the later value wins in the returned data.
    DuplicateKey,
    /// A non-core tag (`!foo`) was used (OKF §4: SHOULD NOT).
    CustomTag,
    /// An anchor or alias was used (not data in AI-XF canonical form).
    AnchorOrAlias,
    /// A mapping key was not a scalar; it was stringified.
    ComplexKey,
    /// More than one YAML document appeared; only the first is used.
    MultipleDocuments,
}

/// A fatal YAML syntax error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, serde::Serialize)]
#[error("YAML error at line {line}, column {column}: {message}")]
pub struct YamlError {
    /// Description from the scanner.
    pub message: String,
    /// 1-indexed line.
    pub line: usize,
    /// 1-indexed column.
    pub column: usize,
}

/// The result of reading a YAML stream.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct YamlDoc {
    /// The first document's root value (`Value::Null` for an empty stream).
    pub value: Value,
    /// Non-fatal observations, in source order.
    pub notes: Vec<YamlNote>,
    /// Line (1-indexed) of each top-level mapping key, when the root is a mapping.
    pub key_lines: Vec<(String, usize)>,
}

/// Parse YAML text with the core schema.
pub fn parse(src: &str) -> Result<YamlDoc, YamlError> {
    let mut b = Builder::default();
    let parser = Parser::new_from_str(src);
    let mut docs = 0usize;
    for item in parser {
        let (ev, span) = item.map_err(|e| YamlError {
            message: e.info().to_string(),
            line: e.marker().line(),
            column: e.marker().col() + 1,
        })?;
        match ev {
            Event::DocumentStart(_) => {
                docs += 1;
                if docs > 1 {
                    b.notes.push(YamlNote {
                        kind: YamlNoteKind::MultipleDocuments,
                        line: span.start.line(),
                        detail: "only the first document is read".into(),
                    });
                }
            }
            _ if docs > 1 => {}
            ev => b.on_event(ev, span),
        }
        if let Some(line) = b.overflow {
            return Err(YamlError {
                message: format!("alias expansion exceeds {MAX_ALIAS_NODES} nodes"),
                line,
                column: 1,
            });
        }
    }
    let value = b.root.take().unwrap_or(Value::Null);
    Ok(YamlDoc {
        value,
        notes: b.notes,
        key_lines: b.key_lines,
    })
}

/// Parse YAML and require the root to be a mapping (an empty stream is an empty mapping).
pub fn parse_mapping(src: &str) -> Result<(Map<String, Value>, YamlDoc), YamlError> {
    let doc = parse(src)?;
    match &doc.value {
        Value::Object(m) => Ok((m.clone(), doc)),
        Value::Null => Ok((Map::new(), doc)),
        other => Err(YamlError {
            message: format!(
                "frontmatter must be a YAML mapping, found {}",
                kind_name(other)
            ),
            line: 1,
            column: 1,
        }),
    }
}

/// Parse YAML into a plain [`Value`], discarding notes. Convenience for schema files.
pub fn parse_value(src: &str) -> Result<Value, YamlError> {
    parse(src).map(|d| d.value)
}

fn kind_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a sequence",
        Value::Object(_) => "a mapping",
    }
}

enum Frame {
    Seq {
        items: Vec<Value>,
        anchor: usize,
    },
    Map {
        map: Map<String, Value>,
        pending_key: Option<(String, usize)>,
        anchor: usize,
        depth: usize,
    },
}

/// Upper bound on nodes produced by alias expansion ("billion laughs" guard).
pub const MAX_ALIAS_NODES: usize = 100_000;

fn node_count(v: &Value) -> usize {
    match v {
        Value::Array(a) => 1 + a.iter().map(node_count).sum::<usize>(),
        Value::Object(m) => 1 + m.values().map(node_count).sum::<usize>(),
        _ => 1,
    }
}

#[derive(Default)]
struct Builder {
    expanded: usize,
    overflow: Option<usize>,
    stack: Vec<Frame>,
    root: Option<Value>,
    anchors: HashMap<usize, Value>,
    notes: Vec<YamlNote>,
    key_lines: Vec<(String, usize)>,
}

impl Builder {
    fn on_event(&mut self, ev: Event<'_>, span: Span) {
        let line = span.start.line();
        match ev {
            Event::Scalar(text, style, anchor, tag) => {
                if anchor > 0 {
                    self.note(
                        YamlNoteKind::AnchorOrAlias,
                        line,
                        format!("anchor #{anchor}"),
                    );
                }
                if let Some(t) = &tag {
                    self.check_tag(t, line);
                }
                let v = resolve_scalar(&text, style, tag.as_deref());
                if anchor > 0 {
                    self.anchors.insert(anchor, v.clone());
                }
                self.push_value(v, line, Some(text.to_string()));
            }
            Event::Alias(id) => {
                self.note(YamlNoteKind::AnchorOrAlias, line, format!("alias *{id}"));
                let v = self.anchors.get(&id).cloned().unwrap_or(Value::Null);
                self.expanded += node_count(&v);
                if self.expanded > MAX_ALIAS_NODES {
                    self.overflow = Some(line);
                    return;
                }
                self.push_value(v, line, None);
            }
            Event::SequenceStart(anchor, tag) => {
                if let Some(t) = &tag {
                    self.check_tag(t, line);
                }
                self.stack.push(Frame::Seq {
                    items: Vec::new(),
                    anchor,
                });
            }
            Event::MappingStart(anchor, tag) => {
                if let Some(t) = &tag {
                    self.check_tag(t, line);
                }
                let depth = self.stack.len();
                self.stack.push(Frame::Map {
                    map: Map::new(),
                    pending_key: None,
                    anchor,
                    depth,
                });
            }
            Event::SequenceEnd => {
                if let Some(Frame::Seq { items, anchor }) = self.stack.pop() {
                    let v = Value::Array(items);
                    if anchor > 0 {
                        self.anchors.insert(anchor, v.clone());
                    }
                    self.push_value(v, line, None);
                }
            }
            Event::MappingEnd => {
                if let Some(Frame::Map { map, anchor, .. }) = self.stack.pop() {
                    let v = Value::Object(map);
                    if anchor > 0 {
                        self.anchors.insert(anchor, v.clone());
                    }
                    self.push_value(v, line, None);
                }
            }
            _ => {}
        }
    }

    fn note(&mut self, kind: YamlNoteKind, line: usize, detail: String) {
        self.notes.push(YamlNote { kind, line, detail });
    }

    fn check_tag(&mut self, tag: &Tag, line: usize) {
        let core = tag.handle == "tag:yaml.org,2002:"
            || (tag.handle == "!!")
            || tag.suffix.starts_with("tag:yaml.org,2002:");
        if !core {
            self.note(
                YamlNoteKind::CustomTag,
                line,
                format!("{}{}", tag.handle, tag.suffix),
            );
        }
    }

    fn push_value(&mut self, v: Value, line: usize, raw_scalar: Option<String>) {
        match self.stack.last_mut() {
            None => {
                if self.root.is_none() {
                    self.root = Some(v);
                }
            }
            Some(Frame::Seq { items, .. }) => items.push(v),
            Some(Frame::Map {
                map,
                pending_key,
                depth,
                ..
            }) => match pending_key.take() {
                None => {
                    let key = match (&v, raw_scalar) {
                        (Value::String(s), _) => s.clone(),
                        (Value::Null, Some(raw)) if raw.is_empty() => String::new(),
                        (Value::Null, Some(raw)) => raw,
                        (Value::Bool(_) | Value::Number(_), Some(raw)) => raw,
                        (other, _) => {
                            let k = other.to_string();
                            self.notes.push(YamlNote {
                                kind: YamlNoteKind::ComplexKey,
                                line,
                                detail: k.clone(),
                            });
                            k
                        }
                    };
                    *pending_key = Some((key, line));
                }
                Some((key, key_line)) => {
                    let top = *depth == 0;
                    if map.contains_key(&key) {
                        self.notes.push(YamlNote {
                            kind: YamlNoteKind::DuplicateKey,
                            line: key_line,
                            detail: key.clone(),
                        });
                        map.shift_remove(&key);
                    } else if top {
                        self.key_lines.push((key.clone(), key_line));
                    }
                    map.insert(key, v);
                }
            },
        }
    }
}

/// Resolve a scalar with the YAML 1.2 core schema. Quoted and block scalars are
/// always strings; explicit core tags are honoured.
fn resolve_scalar(text: &str, style: ScalarStyle, tag: Option<&Tag>) -> Value {
    if let Some(t) = tag {
        let suffix = t.suffix.trim_start_matches("tag:yaml.org,2002:");
        let is_core = t.handle == "!!"
            || t.handle == "tag:yaml.org,2002:"
            || t.suffix.starts_with("tag:yaml.org,2002:");
        if is_core {
            match suffix {
                "str" => return Value::String(text.to_string()),
                "null" => return Value::Null,
                "bool" => {
                    return parse_bool(text)
                        .map(Value::Bool)
                        .unwrap_or_else(|| Value::String(text.into()));
                }
                "int" => return parse_int(text).unwrap_or_else(|| Value::String(text.into())),
                "float" => return parse_float(text).unwrap_or_else(|| Value::String(text.into())),
                _ => {}
            }
        }
        return Value::String(text.to_string());
    }
    if style != ScalarStyle::Plain {
        return Value::String(text.to_string());
    }
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        _ => {}
    }
    if let Some(b) = parse_bool(text) {
        return Value::Bool(b);
    }
    if let Some(n) = parse_int(text) {
        return n;
    }
    if let Some(f) = parse_float(text) {
        return f;
    }
    Value::String(text.to_string())
}

fn parse_bool(s: &str) -> Option<bool> {
    match s {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

fn parse_int(s: &str) -> Option<Value> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    if let Some(hex) = s.strip_prefix("0x") {
        if !hex.is_empty() && hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return i64::from_str_radix(hex, 16)
                .ok()
                .map(|n| Value::Number(n.into()));
        }
        return None;
    }
    if let Some(oct) = s.strip_prefix("0o") {
        if !oct.is_empty() && oct.bytes().all(|c| (b'0'..=b'7').contains(&c)) {
            return i64::from_str_radix(oct, 8)
                .ok()
                .map(|n| Value::Number(n.into()));
        }
        return None;
    }
    let digits = s.strip_prefix(['-', '+']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let clean = s.strip_prefix('+').unwrap_or(s);
    if let Ok(n) = clean.parse::<i64>() {
        return Some(Value::Number(n.into()));
    }
    if let Ok(n) = clean.parse::<u64>() {
        return Some(Value::Number(n.into()));
    }
    clean
        .parse::<f64>()
        .ok()
        .and_then(Number::from_f64)
        .map(Value::Number)
}

fn parse_float(s: &str) -> Option<Value> {
    match s {
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => {
            return Some(Value::String("+.inf".into()));
        }
        "-.inf" | "-.Inf" | "-.INF" => return Some(Value::String("-.inf".into())),
        ".nan" | ".NaN" | ".NAN" => return Some(Value::String(".nan".into())),
        _ => {}
    }
    // Core schema float: [-+]? ( \. [0-9]+ | [0-9]+ ( \. [0-9]* )? ) ( [eE] [-+]? [0-9]+ )?
    let re_ok = {
        let b = s.strip_prefix(['-', '+']).unwrap_or(s);
        let (mant, exp) = match b.find(['e', 'E']) {
            Some(i) => (&b[..i], Some(&b[i + 1..])),
            None => (b, None),
        };
        let mant_ok = if let Some(frac) = mant.strip_prefix('.') {
            !frac.is_empty() && frac.bytes().all(|c| c.is_ascii_digit())
        } else {
            let mut parts = mant.splitn(2, '.');
            let int = parts.next().unwrap_or("");
            let frac = parts.next();
            !int.is_empty()
                && int.bytes().all(|c| c.is_ascii_digit())
                && frac.is_none_or(|f| f.bytes().all(|c| c.is_ascii_digit()))
        };
        let exp_ok = exp.is_none_or(|e| {
            let e = e.strip_prefix(['-', '+']).unwrap_or(e);
            !e.is_empty() && e.bytes().all(|c| c.is_ascii_digit())
        });
        mant_ok && exp_ok
    };
    if !re_ok {
        return None;
    }
    s.parse::<f64>()
        .ok()
        .and_then(Number::from_f64)
        .map(Value::Number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn core_schema_scalars() {
        let d = parse("a: yes\nb: on\nc: true\nd: 010\ne: 1:20\nf: 2026-09-21T08:00:00Z\ng: 1.5\nh: ~\ni: '0.3'\nj: 0x1F\n").unwrap();
        assert_eq!(
            d.value,
            json!({"a":"yes","b":"on","c":true,"d":10,"e":"1:20","f":"2026-09-21T08:00:00Z","g":1.5,"h":null,"i":"0.3","j":31})
        );
    }

    #[test]
    fn duplicate_keys_are_noted() {
        let d = parse("a: 1\nb: 2\na: 3\n").unwrap();
        assert_eq!(d.value, json!({"b":2,"a":3}));
        assert_eq!(d.notes[0].kind, YamlNoteKind::DuplicateKey);
        assert_eq!(d.notes[0].line, 3);
    }

    #[test]
    fn nested_and_flow() {
        let d = parse("generated: { by: agent/1, at: \"2026-01-01T00:00:00Z\" }\ntags: [a, b]\n")
            .unwrap();
        assert_eq!(
            d.value,
            json!({"generated":{"by":"agent/1","at":"2026-01-01T00:00:00Z"},"tags":["a","b"]})
        );
        assert_eq!(
            d.key_lines,
            vec![("generated".into(), 1), ("tags".into(), 2)]
        );
    }

    #[test]
    fn custom_tags_and_aliases() {
        let d = parse("a: &x hello\nb: *x\nc: !custom thing\n").unwrap();
        assert_eq!(d.value, json!({"a":"hello","b":"hello","c":"thing"}));
        assert!(d.notes.iter().any(|n| n.kind == YamlNoteKind::CustomTag));
        assert!(
            d.notes
                .iter()
                .any(|n| n.kind == YamlNoteKind::AnchorOrAlias)
        );
    }

    #[test]
    fn alias_bomb_is_rejected() {
        let mut src = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
        for i in 1..9 {
            let refs = vec![format!("*a{}", i - 1); 10].join(", ");
            src.push_str(&format!("a{i}: &a{i} [{refs}]\n"));
        }
        let e = parse(&src).unwrap_err();
        assert!(e.message.contains("alias expansion"), "{e}");
    }

    #[test]
    fn mapping_required() {
        assert!(parse_mapping("- a\n- b\n").is_err());
        assert!(parse_mapping("").unwrap().0.is_empty());
        assert!(parse("a: [unclosed\n").is_err());
    }
}
