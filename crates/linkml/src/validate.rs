// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Instance validation against a [`SchemaView`].
//!
//! The rules follow LinkML semantics with the OKF consumer rules of OKF v0.3
//! §11.2 layered on top:
//!
//! - a null value, an empty string and an empty list are the same as an
//!   absent key (rule 1);
//! - a single value for a multivalued slot is a one-item list (rule 2);
//! - a value outside an open vocabulary (annotation `open_vocabulary: true`
//!   on the slot or enum, used for `status`) is kept and warned about (rule 4);
//! - unknown keys are allowed at every level (OKF v0.3 §4.1), unless the class
//!   has annotation `closed: true`, in which case each one is a warning.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::model::{SlotDefinition, scalar_to_string};
use crate::view::{BaseType, RangeKind, SchemaView};

/// How serious an [`Issue`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The value violates the schema.
    Error,
    /// The value is accepted but questionable (recommended key missing,
    /// open-vocabulary value, deprecated key, unquoted scalar…).
    Warning,
    /// Informational.
    Info,
}

/// One validation finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// JSON pointer (RFC 6901) to the value, `""` for the root.
    pub path: String,
    /// Severity.
    pub severity: Severity,
    /// Human-readable message.
    pub message: String,
    /// The class the containing object was validated as.
    pub class: String,
    /// The slot involved, if any.
    pub slot: Option<String>,
}

/// Whether `v` counts as absent: null, an empty string or an empty list (OKF v0.3 §11.2 rule 1).
pub fn is_absent(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// Validate `value` as an instance of class `class_name`.
pub fn validate_instance(view: &SchemaView, class_name: &str, value: &Value) -> Vec<Issue> {
    let mut out = Vec::new();
    check_object(view, class_name, value, "", &mut out);
    out
}

/// Validate OKF / AI-XF concept frontmatter. The class is chosen from the
/// `type` value with [`SchemaView::class_for_okf_type`] (the tree root when
/// `type` is missing). Returns the class name and the issues.
pub fn validate_okf_frontmatter(
    view: &SchemaView,
    frontmatter: &Map<String, Value>,
) -> (String, Vec<Issue>) {
    let type_value = frontmatter
        .get("type")
        .and_then(scalar_to_string)
        .unwrap_or_default();
    let Some(class) = view.class_for_okf_type(&type_value) else {
        let issue = Issue {
            path: String::new(),
            severity: Severity::Error,
            message: "the schema declares no class for concept frontmatter (no okf_type or tree_root class)".into(),
            class: String::new(),
            slot: None,
        };
        return (String::new(), vec![issue]);
    };
    let mut out = Vec::new();
    check_map(view, &class, frontmatter, "", &mut out);
    (class, out)
}

/// Escape one JSON-pointer reference token.
pub(crate) fn pointer_token(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}

fn push(
    out: &mut Vec<Issue>,
    path: &str,
    severity: Severity,
    class: &str,
    slot: Option<&str>,
    message: String,
) {
    out.push(Issue {
        path: path.to_string(),
        severity,
        message,
        class: class.to_string(),
        slot: slot.map(str::to_string),
    });
}

fn json_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "a mapping",
    }
}

fn check_object(view: &SchemaView, class: &str, value: &Value, path: &str, out: &mut Vec<Issue>) {
    match value {
        Value::Object(map) => check_map(view, class, map, path, out),
        other => push(
            out,
            path,
            Severity::Error,
            class,
            None,
            format!("expected a mapping ({class}), found {}", json_kind(other)),
        ),
    }
}

fn check_map(
    view: &SchemaView,
    class: &str,
    map: &Map<String, Value>,
    path: &str,
    out: &mut Vec<Issue>,
) {
    let Some(class_def) = view.class(class) else {
        push(
            out,
            path,
            Severity::Error,
            class,
            None,
            format!("unknown class `{class}`"),
        );
        return;
    };
    let slots = view.induced_slots(class);
    for slot in &slots {
        let key = slot.key();
        let spath = format!("{path}/{}", pointer_token(key));
        let value = map.get(key).filter(|v| !is_absent(v));
        let Some(value) = value else {
            if slot.is_required() {
                push(
                    out,
                    &spath,
                    Severity::Error,
                    class,
                    Some(&slot.name),
                    format!("missing required key `{key}`"),
                );
            } else if slot.is_recommended() {
                push(
                    out,
                    &spath,
                    Severity::Warning,
                    class,
                    Some(&slot.name),
                    format!("missing recommended key `{key}`"),
                );
            }
            continue;
        };
        if let Some(note) = &slot.deprecated {
            push(
                out,
                &spath,
                Severity::Warning,
                class,
                Some(&slot.name),
                format!("`{key}` is deprecated: {note}"),
            );
        }
        check_slot_value(view, class, slot, value, &spath, out);
    }
    if class_def.is_closed() {
        for key in map.keys() {
            if !slots.iter().any(|s| s.key() == key) {
                let kpath = format!("{path}/{}", pointer_token(key));
                push(
                    out,
                    &kpath,
                    Severity::Warning,
                    class,
                    None,
                    format!("unknown key `{key}` in closed class `{class}`"),
                );
            }
        }
    }
}

fn check_slot_value(
    view: &SchemaView,
    class: &str,
    slot: &SlotDefinition,
    value: &Value,
    path: &str,
    out: &mut Vec<Issue>,
) {
    match value {
        Value::Array(items) if slot.is_multivalued() => {
            for (i, item) in items.iter().enumerate() {
                if !is_absent(item) {
                    check_range(view, class, slot, item, &format!("{path}/{i}"), out);
                }
            }
        }
        Value::Array(_) => push(
            out,
            path,
            Severity::Error,
            class,
            Some(&slot.name),
            format!("`{}` takes a single value, found a list", slot.key()),
        ),
        // OKF v0.3 §11.2 rule 2: one item is a list with one item.
        single => check_range(view, class, slot, single, path, out),
    }
}

/// `slot` restricted to one `any_of` alternative.
fn alternative_slot(slot: &SlotDefinition, index: usize) -> SlotDefinition {
    let alt = &slot.any_of[index];
    let mut s = slot.clone();
    s.any_of.clear();
    s.range = alt.range.clone().or_else(|| slot.range.clone());
    s.pattern = alt.pattern.clone().or_else(|| slot.pattern.clone());
    s.equals_string = alt
        .equals_string
        .clone()
        .or_else(|| slot.equals_string.clone());
    s.minimum_value = alt.minimum_value.or(slot.minimum_value);
    s.maximum_value = alt.maximum_value.or(slot.maximum_value);
    s
}

/// How many keys of `value` (a mapping) a class-ranged alternative declares.
fn known_key_count(view: &SchemaView, alt: &SlotDefinition, value: &Value) -> usize {
    let (Value::Object(map), RangeKind::Class(c)) = (value, view.slot_range_kind(alt)) else {
        return 0;
    };
    let slots = view.induced_slots(&c);
    map.keys()
        .filter(|k| slots.iter().any(|s| s.key() == k.as_str()))
        .count()
}

/// For a slot with `any_of`, the alternative `value` satisfies (the first
/// without errors), or else the closest one with its issues: the one that
/// declares most of the value's keys, then the one with fewest errors.
/// `None` when the slot has no `any_of`.
pub(crate) fn choose_any_of(
    view: &SchemaView,
    class: &str,
    slot: &SlotDefinition,
    value: &Value,
    path: &str,
) -> Option<(SlotDefinition, Vec<Issue>, bool)> {
    let mut best: Option<(SlotDefinition, Vec<Issue>, (usize, usize))> = None;
    for i in 0..slot.any_of.len() {
        let alt = alternative_slot(slot, i);
        let mut issues = Vec::new();
        check_range(view, class, &alt, value, path, &mut issues);
        let errors = issues
            .iter()
            .filter(|x| x.severity == Severity::Error)
            .count();
        if errors == 0 {
            return Some((alt, issues, true));
        }
        // Higher known-key count is closer; then fewer errors.
        let rank = (usize::MAX - known_key_count(view, &alt, value), errors);
        if best.as_ref().is_none_or(|(_, _, r)| rank < *r) {
            best = Some((alt, issues, rank));
        }
    }
    best.map(|(alt, issues, _)| (alt, issues, false))
}

fn check_range(
    view: &SchemaView,
    class: &str,
    slot: &SlotDefinition,
    value: &Value,
    path: &str,
    out: &mut Vec<Issue>,
) {
    if !slot.any_of.is_empty() {
        if let Some((alt, mut issues, matched)) = choose_any_of(view, class, slot, value, path) {
            if !matched && slot.any_of.len() > 1 {
                let name = alt.range.as_deref().unwrap_or("?");
                for issue in issues.iter_mut().filter(|i| i.severity == Severity::Error) {
                    issue
                        .message
                        .push_str(&format!(" (closest any_of alternative: {name})"));
                }
            }
            out.extend(issues);
        }
        return;
    }
    let key = slot.key();
    match view.slot_range_kind(slot) {
        RangeKind::Class(range_class) => match value {
            Value::Object(_) => check_object(view, &range_class, value, path, out),
            Value::String(_) if slot.inlined == Some(false) => {}
            other => push(
                out,
                path,
                Severity::Error,
                class,
                Some(&slot.name),
                format!(
                    "`{key}` expects a mapping ({range_class}), found {}",
                    json_kind(other)
                ),
            ),
        },
        RangeKind::Enum(enum_name) => {
            let Some(text) = scalar_to_string(value) else {
                push(
                    out,
                    path,
                    Severity::Error,
                    class,
                    Some(&slot.name),
                    format!(
                        "`{key}` expects a value of {enum_name}, found {}",
                        json_kind(value)
                    ),
                );
                return;
            };
            if !value.is_string() {
                push(
                    out,
                    path,
                    Severity::Warning,
                    class,
                    Some(&slot.name),
                    format!(
                        "`{key}` expects a string, found {} (quote it)",
                        json_kind(value)
                    ),
                );
            }
            if view.permissible_value(&enum_name, &text).is_none() {
                let allowed = view.permissible_values(&enum_name).join(", ");
                if view.is_open_vocabulary(slot) {
                    push(
                        out,
                        path,
                        Severity::Warning,
                        class,
                        Some(&slot.name),
                        format!(
                            "`{key}` value `{text}` is not a known {enum_name} value ({allowed}); kept as is"
                        ),
                    );
                } else {
                    push(
                        out,
                        path,
                        Severity::Error,
                        class,
                        Some(&slot.name),
                        format!("`{key}` value `{text}` is not one of {enum_name}: {allowed}"),
                    );
                }
            }
            check_text_constraints(view, class, slot, &[], &text, path, out);
        }
        RangeKind::Type { name, base } => {
            check_type(view, class, slot, &name, base, value, path, out)
        }
        RangeKind::Unknown(r) => push(
            out,
            path,
            Severity::Info,
            class,
            Some(&slot.name),
            format!("`{key}` has an unresolved range `{r}`; value not checked"),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn check_type(
    view: &SchemaView,
    class: &str,
    slot: &SlotDefinition,
    type_name: &str,
    base: BaseType,
    value: &Value,
    path: &str,
    out: &mut Vec<Issue>,
) {
    let key = slot.key();
    let parsed: Result<Option<String>, String> = match base {
        BaseType::Integer => {
            if value.as_i64().is_some() || value.as_u64().is_some() {
                Ok(None)
            } else {
                Err(format!(
                    "`{key}` expects an integer, found {}",
                    json_kind(value)
                ))
            }
        }
        BaseType::Float | BaseType::Double | BaseType::Decimal => {
            if value.is_number() {
                Ok(None)
            } else {
                Err(format!(
                    "`{key}` expects a number, found {}",
                    json_kind(value)
                ))
            }
        }
        BaseType::Boolean => {
            if value.is_boolean() {
                Ok(None)
            } else {
                Err(format!(
                    "`{key}` expects a boolean, found {}",
                    json_kind(value)
                ))
            }
        }
        BaseType::Date | BaseType::Datetime | BaseType::DateOrDatetime | BaseType::Time => {
            match value.as_str() {
                None => Err(format!(
                    "`{key}` expects a {} string, found {}",
                    base.name(),
                    json_kind(value)
                )),
                Some(s) => {
                    let ok = match base {
                        BaseType::Date => is_full_date(s),
                        BaseType::Time => is_time(s),
                        _ => is_okf_timestamp(s),
                    };
                    if ok {
                        Ok(Some(s.to_string()))
                    } else {
                        Err(format!(
                            "`{key}` value `{s}` is not a valid {}",
                            base.name()
                        ))
                    }
                }
            }
        }
        _ => match value {
            Value::String(s) if matches!(base, BaseType::Uri) && !has_uri_scheme(s) => {
                Err(format!("`{key}` value `{s}` is not an absolute URI"))
            }
            Value::String(s) => Ok(Some(s.clone())),
            Value::Number(_) | Value::Bool(_) => {
                let s = scalar_to_string(value).unwrap_or_default();
                push(
                    out,
                    path,
                    Severity::Warning,
                    class,
                    Some(&slot.name),
                    format!(
                        "`{key}` expects a string, found {} `{s}` (quote it)",
                        json_kind(value)
                    ),
                );
                Ok(Some(s))
            }
            other => Err(format!(
                "`{key}` expects a string ({type_name}), found {}",
                json_kind(other)
            )),
        },
    };
    let text = match parsed {
        Ok(text) => text,
        Err(message) => {
            push(out, path, Severity::Error, class, Some(&slot.name), message);
            return;
        }
    };
    if let Some(n) = value.as_f64().filter(|_| value.is_number()) {
        let mut bounds: Vec<(Option<f64>, Option<f64>)> =
            vec![(slot.minimum_value, slot.maximum_value)];
        bounds.extend(
            view.type_chain(type_name)
                .iter()
                .map(|t| (t.minimum_value, t.maximum_value)),
        );
        for (min, max) in bounds {
            if let Some(min) = min.filter(|m| n < *m) {
                push(
                    out,
                    path,
                    Severity::Error,
                    class,
                    Some(&slot.name),
                    format!("`{key}` value {n} is below the minimum {min}"),
                );
            }
            if let Some(max) = max.filter(|m| n > *m) {
                push(
                    out,
                    path,
                    Severity::Error,
                    class,
                    Some(&slot.name),
                    format!("`{key}` value {n} is above the maximum {max}"),
                );
            }
        }
    }
    if let Some(text) = text {
        let type_patterns = view.type_patterns(type_name);
        check_text_constraints(view, class, slot, &type_patterns, &text, path, out);
    }
}

fn check_text_constraints(
    view: &SchemaView,
    class: &str,
    slot: &SlotDefinition,
    type_patterns: &[String],
    text: &str,
    path: &str,
    out: &mut Vec<Issue>,
) {
    let key = slot.key();
    let range = slot.range.as_deref().unwrap_or("string");
    for pattern in slot.pattern.iter().chain(type_patterns.iter()) {
        let matched = match view.regex(pattern) {
            Some(re) => re.is_match(text),
            None => regex::Regex::new(pattern)
                .map(|re| re.is_match(text))
                .unwrap_or(true),
        };
        if !matched {
            let what = if slot.pattern.as_deref() == Some(pattern.as_str()) {
                format!("the pattern of `{key}`")
            } else {
                format!("type {range}")
            };
            push(
                out,
                path,
                Severity::Error,
                class,
                Some(&slot.name),
                format!("`{key}` value `{text}` does not match {what} ({pattern})"),
            );
        }
    }
    if let Some(expected) = &slot.equals_string
        && text != expected
    {
        push(
            out,
            path,
            Severity::Error,
            class,
            Some(&slot.name),
            format!("`{key}` must be `{expected}`, found `{text}`"),
        );
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn num(s: &str) -> u32 {
    s.parse().unwrap_or(u32::MAX)
}

/// Whether `s` is an RFC 3339 `full-date` (`YYYY-MM-DD`).
pub fn is_full_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let (y, m, d) = (&s[0..4], &s[5..7], &s[8..10]);
    digits(y) && digits(m) && digits(d) && (1..=12).contains(&num(m)) && (1..=31).contains(&num(d))
}

/// Whether `s` is an RFC 3339 `partial-time` with optional offset (`HH:MM:SS[.frac][offset]`).
pub fn is_time(s: &str) -> bool {
    if !s.is_char_boundary(s.len().min(8)) {
        return false;
    }
    let (clock, rest) = s.split_at(s.len().min(8));
    let b = clock.as_bytes();
    if b.len() != 8 || b[2] != b':' || b[5] != b':' {
        return false;
    }
    let (h, m, sec) = (&clock[0..2], &clock[3..5], &clock[6..8]);
    if !(digits(h) && digits(m) && digits(sec) && num(h) <= 23 && num(m) <= 59 && num(sec) <= 60) {
        return false;
    }
    let rest = match rest.strip_prefix('.') {
        Some(frac) => {
            let n = frac.bytes().take_while(u8::is_ascii_digit).count();
            if n == 0 {
                return false;
            }
            &frac[n..]
        }
        None => rest,
    };
    rest.is_empty() || is_offset(rest)
}

fn is_offset(s: &str) -> bool {
    if s == "Z" || s == "z" {
        return true;
    }
    let b = s.as_bytes();
    let (Some(h), Some(m)) = (s.get(1..3), s.get(4..6)) else {
        return false;
    };
    b.len() == 6
        && (b[0] == b'+' || b[0] == b'-')
        && b[3] == b':'
        && digits(h)
        && digits(m)
        && num(h) <= 23
        && num(m) <= 59
}

/// Whether `s` is an OKF timestamp (OKF v0.3 §5): an RFC 3339 `date-time`
/// with an explicit offset, or a `full-date`.
pub fn is_okf_timestamp(s: &str) -> bool {
    if s.len() == 10 {
        return is_full_date(s);
    }
    if s.len() < 11 || !s.is_char_boundary(10) || !s.is_char_boundary(11) {
        return false;
    }
    let (date, rest) = s.split_at(10);
    let (sep, time) = rest.split_at(1);
    if !is_full_date(date) || !(sep == "T" || sep == "t") {
        return false;
    }
    // A date-time needs an explicit offset.
    is_time(time)
        && (time.ends_with(['Z', 'z'])
            || time.len() > 8 && time.get(time.len() - 6..).is_some_and(is_offset))
}

fn has_uri_scheme(s: &str) -> bool {
    match s.split_once(':') {
        Some((scheme, _)) => {
            let mut chars = scheme.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps() {
        for ok in [
            "2026-06-30",
            "2026-06-30T14:00:00Z",
            "2026-06-30T14:00:00.5+02:00",
            "2026-06-30t14:00:00z",
        ] {
            assert!(is_okf_timestamp(ok), "{ok}");
        }
        for bad in [
            "2026-06-30T14:00:00",
            "2026-13-01",
            "2026-06-30 14:00:00Z",
            "yesterday",
            "2026-06-30T14:00Z",
            "",
        ] {
            assert!(!is_okf_timestamp(bad), "{bad}");
        }
    }

    #[test]
    fn absence() {
        assert!(is_absent(&Value::Null));
        assert!(is_absent(&Value::String(String::new())));
        assert!(is_absent(&Value::Array(vec![])));
        assert!(!is_absent(&Value::Bool(false)));
    }

    #[test]
    fn pointer_escaping() {
        assert_eq!(pointer_token("a/b~c"), "a~1b~0c");
    }
}
