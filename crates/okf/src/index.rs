// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `index.md` generation for progressive disclosure (OKF v0.3 §8).
//!
//! Planning is pure: [`plan`] returns the files to write and whether each is a
//! create, overwrite or unchanged. The bundle-root `index.md` frontmatter is
//! preserved byte for byte (§8.1: a regenerating producer MUST keep it).

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::bundle::{Bundle, Concept, ReservedKind};
use crate::paths;

/// What writing an index would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    /// No index exists.
    Create,
    /// An index exists with different content (hand-written content is replaced).
    Overwrite,
    /// Identical content exists.
    Unchanged,
}

/// One planned index file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IndexWrite {
    /// Bundle-relative path.
    pub path: String,
    /// Action.
    pub action: Action,
    /// Full file contents.
    #[serde(skip)]
    pub contents: String,
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn escape_link_text(s: &str) -> String {
    s.replace('[', "\\[").replace(']', "\\]")
}

fn encode_path(p: &str) -> String {
    p.split('/')
        .map(|seg| {
            percent_encoding::utf8_percent_encode(seg, percent_encoding::NON_ALPHANUMERIC)
                .to_string()
                .replace("%2E", ".")
                .replace("%2D", "-")
                .replace("%5F", "_")
                .replace("%7E", "~")
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Plan an `index.md` for every directory that contains concepts (recursively).
pub fn plan(b: &Bundle) -> Vec<IndexWrite> {
    // Concepts per directory, and the set of directories holding concepts below them.
    let mut by_dir: BTreeMap<String, Vec<&Concept>> = BTreeMap::new();
    let mut populated: BTreeSet<String> = BTreeSet::new();
    for c in &b.concepts {
        let d = paths::dir_of(&c.path).to_string();
        by_dir.entry(d.clone()).or_default().push(c);
        let mut cur = d.as_str();
        loop {
            populated.insert(cur.to_string());
            if cur.is_empty() {
                break;
            }
            cur = paths::dir_of(cur);
        }
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &b.concepts {
        let mut cur = paths::dir_of(&c.path);
        loop {
            *counts.entry(cur).or_default() += 1;
            if cur.is_empty() {
                break;
            }
            cur = paths::dir_of(cur);
        }
    }
    let mut out = vec![];
    for dir in &populated {
        let mut sb = String::new();
        let index_path = if dir.is_empty() {
            "index.md".to_string()
        } else {
            format!("{dir}/index.md")
        };
        let existing = b
            .reserved
            .iter()
            .find(|r| r.kind == ReservedKind::Index && r.path == index_path);
        if dir.is_empty()
            && let Some(raw) = existing.and_then(|r| r.raw_front.as_ref())
        {
            sb.push_str("---\n");
            sb.push_str(raw);
            sb.push_str("---\n\n");
        }
        if dir.is_empty() {
            if let Some(desc) = &b.metadata.description {
                sb.push_str(&one_line(desc));
                sb.push_str("\n\n");
            }
        } else {
            sb.push_str(&format!("Directory: `{dir}/`\n\n"));
        }
        let mut groups: BTreeMap<String, Vec<&Concept>> = BTreeMap::new();
        for c in by_dir.get(dir).into_iter().flatten() {
            let t = c.type_name();
            groups
                .entry(if t.is_empty() { "Concepts".into() } else { t })
                .or_default()
                .push(c);
        }
        for (ty, mut cs) in groups {
            cs.sort_by_key(|c| (c.display_title().to_lowercase(), c.id.clone()));
            sb.push_str(&format!("# {ty}\n\n"));
            for c in cs {
                let file = c.path.rsplit('/').next().unwrap_or(&c.path);
                let mut line = format!(
                    "* [{}]({})",
                    escape_link_text(&c.display_title()),
                    encode_path(file)
                );
                if let Some(d) = c.frontmatter.description() {
                    line.push_str(" - ");
                    line.push_str(&one_line(&d));
                }
                if c.frontmatter.effective_status() == "deprecated" {
                    line.push_str(" (deprecated)");
                }
                sb.push_str(&line);
                sb.push('\n');
            }
            sb.push('\n');
        }
        let subdirs: Vec<&String> = populated
            .iter()
            .filter(|d| !d.is_empty() && paths::dir_of(d) == dir.as_str())
            .collect();
        if !subdirs.is_empty() {
            sb.push_str("# Directories\n\n");
            for s in subdirs {
                let name = s.rsplit('/').next().unwrap_or(s);
                let n = counts.get(s.as_str()).copied().unwrap_or(0);
                sb.push_str(&format!(
                    "* [{name}/]({}/) - {n} concept{}\n",
                    encode_path(name),
                    if n == 1 { "" } else { "s" }
                ));
            }
            sb.push('\n');
        }
        let contents = format!("{}\n", sb.trim_end());
        let action = match existing {
            None => Action::Create,
            Some(r) if r.source == contents => Action::Unchanged,
            Some(_) => Action::Overwrite,
        };
        out.push(IndexWrite {
            path: index_path,
            action,
            contents,
        });
    }
    out
}

/// Root `index.md` for a new bundle.
pub fn root_index_template(
    title: Option<&str>,
    description: Option<&str>,
    license: Option<&str>,
    subdirs: &[String],
) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""));
    let mut s = format!("---\nokf_version: \"{}\"\n", crate::bundle::LATEST_VERSION);
    if let Some(t) = title {
        s.push_str(&format!("title: {}\n", q(t)));
    }
    if let Some(d) = description {
        s.push_str(&format!("description: {}\n", q(d)));
    }
    if let Some(l) = license {
        s.push_str(&format!("license: {}\n", q(l)));
    }
    s.push_str("---\n\n");
    if !subdirs.is_empty() {
        s.push_str("# Directories\n\n");
        for d in subdirs {
            s.push_str(&format!("* [{d}/]({d}/) - 0 concepts\n"));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::InputFile;

    #[test]
    fn plans_and_preserves_root_frontmatter() {
        let b = Bundle::from_files(
            "m",
            [
                InputFile::text(
                    "index.md",
                    "---\nokf_version: \"0.3\"\n# keep this comment\ntitle: Acme\n---\n\nhand written\n",
                ),
                InputFile::text(
                    "tables/orders.md",
                    "---\ntype: Table\ntitle: Orders\ndescription: One row\n  per order.\n---\n",
                ),
                InputFile::text(
                    "tables/old.md",
                    "---\ntype: Table\nstatus: deprecated\n---\n",
                ),
                InputFile::text("a/b/c.md", "---\ntype: Note\n---\n"),
            ],
        );
        let p = plan(&b);
        let paths: Vec<_> = p.iter().map(|w| (w.path.as_str(), w.action)).collect();
        assert_eq!(
            paths,
            vec![
                ("index.md", Action::Overwrite),
                ("a/index.md", Action::Create),
                ("a/b/index.md", Action::Create),
                ("tables/index.md", Action::Create)
            ]
        );
        assert!(
            p[0].contents.starts_with(
                "---\nokf_version: \"0.3\"\n# keep this comment\ntitle: Acme\n---\n\n"
            )
        );
        assert!(p[0].contents.contains("* [a/](a/) - 1 concept\n"));
        let t = &p[3].contents;
        assert!(t.contains("# Table\n\n* [old](old.md) (deprecated)\n* [Orders](orders.md) - One row per order.\n"), "{t}");
        // Regenerating from the planned output is a fixed point.
        let again = Bundle::from_files(
            "m",
            p.iter()
                .map(|w| InputFile::text(w.path.clone(), w.contents.clone()))
                .chain(b.concepts.iter().map(|c| {
                    InputFile::text(
                        c.path.clone(),
                        format!("---\n{}---\n{}", c.raw_front, c.body),
                    )
                })),
        );
        assert!(plan(&again).iter().all(|w| w.action == Action::Unchanged));
    }
}
