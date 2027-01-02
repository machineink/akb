// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Link and path-field resolution (OKF v0.3 §6).
//!
//! 1. A value with a URI scheme is an absolute URL.
//! 2. A value starting with `/` resolves from the bundle root.
//! 3. Anything else resolves from the directory of the containing file.
//!
//! Values are percent-decoded; a value that escapes the bundle root is external.

use percent_encoding::percent_decode_str;
use serde::Serialize;

/// Where a link target or path value points.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Resolved {
    /// Empty, or a pure `#fragment` within the same document.
    SelfOrEmpty,
    /// An absolute URL (has a scheme).
    External {
        /// The URL.
        url: String,
    },
    /// Resolves above the bundle root; MUST NOT be read (OKF §6).
    Outside,
    /// A bundle-relative path (no leading `/`, normalised, decoded).
    InBundle {
        /// Normalised path.
        path: String,
        /// `#fragment`, without `#`.
        #[serde(skip_serializing_if = "Option::is_none")]
        fragment: Option<String>,
        /// The value started with `/`.
        rooted: bool,
    },
}

/// `true` when `s` starts with an RFC 3986 scheme followed by `:`.
pub fn has_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && scheme.len() > 1 // avoid reading `C:` drive letters as schemes
}

/// Directory part of a bundle-relative path (`a/b/c.md` → `a/b`).
pub fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// Normalise `.` and `..`; `None` when the path climbs above the root.
pub fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// Resolve `target` written in the file at bundle-relative `from_file`.
pub fn resolve(from_file: &str, target: &str) -> Resolved {
    let mut t = target.trim();
    if let Some(inner) = t.strip_prefix('<').and_then(|x| x.strip_suffix('>')) {
        t = inner.trim();
    }
    if t.is_empty() || t.starts_with('#') {
        return Resolved::SelfOrEmpty;
    }
    if has_scheme(t) || t.starts_with("//") {
        return Resolved::External { url: t.to_string() };
    }
    let (no_frag, fragment) = match t.split_once('#') {
        Some((p, f)) => (p, Some(f.to_string())),
        None => (t, None),
    };
    let no_query = no_frag.split('?').next().unwrap_or("");
    if no_query.is_empty() {
        return Resolved::SelfOrEmpty;
    }
    let decoded = percent_decode_str(no_query)
        .decode_utf8_lossy()
        .replace('\\', "/");
    let rooted = decoded.starts_with('/');
    let joined = if rooted {
        decoded.to_string()
    } else {
        format!("{}/{}", dir_of(from_file), decoded)
    };
    match normalize(&joined) {
        Some(path) => Resolved::InBundle {
            path,
            fragment,
            rooted,
        },
        None => Resolved::Outside,
    }
}

/// Resolve from the bundle root regardless of a leading `/` (v0.2 compatibility, OKF §12.1).
pub fn resolve_from_root(target: &str) -> Resolved {
    resolve("", target.trim().trim_start_matches('/'))
}

/// Concept ID of a bundle-relative `.md` path (`tables/users.md` → `tables/users`).
pub fn concept_id(path: &str) -> String {
    path.strip_suffix(".md").unwrap_or(path).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ib(p: &str) -> Resolved {
        Resolved::InBundle {
            path: p.into(),
            fragment: None,
            rooted: false,
        }
    }

    #[test]
    fn rules() {
        assert_eq!(
            resolve("tables/orders.md", "customers.md"),
            ib("tables/customers.md")
        );
        assert_eq!(
            resolve("playbooks/x.md", "../tables/orders.md"),
            ib("tables/orders.md")
        );
        assert!(
            matches!(resolve("a/b.md", "/tables/x.md#s"), Resolved::InBundle { path, fragment: Some(f), rooted: true } if path == "tables/x.md" && f == "s")
        );
        assert!(matches!(
            resolve("a.md", "https://x.y/z"),
            Resolved::External { .. }
        ));
        assert!(matches!(
            resolve("a.md", "mailto:a@b"),
            Resolved::External { .. }
        ));
        assert_eq!(resolve("a.md", "#frag"), Resolved::SelfOrEmpty);
        assert_eq!(resolve("a.md", "../../etc/passwd"), Resolved::Outside);
        assert_eq!(resolve("a.md", "my%20concept.md"), ib("my concept.md"));
        assert_eq!(resolve("a.md", "<my concept.md>"), ib("my concept.md"));
        assert_eq!(resolve_from_root("references/x.md"), ib("references/x.md"));
        assert_eq!(concept_id("tables/users.md"), "tables/users");
    }
}
