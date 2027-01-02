// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Markdown body analysis (OKF v0.3 §4.2: CommonMark + GFM tables + `[^label]` footnotes).
//!
//! Links, headings and code blocks come from `pulldown-cmark`, so link syntax
//! inside code is never mistaken for a link. Footnote markers are scanned on a
//! code-masked copy of the body, matching the okfcli reference semantics.

use std::sync::LazyLock;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};
use regex::Regex;
use serde::Serialize;

/// How a link was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkKind {
    /// `[text](target)`.
    Inline,
    /// `[text][ref]` / `[ref]` with a definition.
    Reference,
    /// `<https://…>`.
    Autolink,
    /// `![alt](asset)` — an embed, not a link (OKF §3.2).
    Image,
}

/// A link found in a body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MdLink {
    /// Link text (inline content flattened).
    pub text: String,
    /// Destination as written.
    pub target: String,
    /// Syntax used.
    pub kind: LinkKind,
    /// 1-indexed line within the body.
    pub line: usize,
}

/// A heading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Heading {
    /// 1–6.
    pub level: u8,
    /// Flattened text.
    pub text: String,
    /// 1-indexed line within the body.
    pub line: usize,
    /// ATX (`#`) rather than setext.
    pub atx: bool,
    /// Byte offset of the heading start.
    #[serde(skip)]
    pub offset: usize,
}

/// A code block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CodeBlock {
    /// Fenced (```) rather than indented.
    pub fenced: bool,
    /// Info string language, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Content.
    pub code: String,
    /// 1-indexed line within the body.
    pub line: usize,
    /// Byte offset of the block start.
    #[serde(skip)]
    pub offset: usize,
}

/// Structural analysis of a body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BodyAnalysis {
    /// Links and image embeds.
    pub links: Vec<MdLink>,
    /// Headings in order.
    pub headings: Vec<Heading>,
    /// Code blocks in order.
    pub code_blocks: Vec<CodeBlock>,
    /// Body with inline code and code blocks blanked (offsets preserved).
    pub masked: String,
}

fn line_starts(s: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(s.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

fn line_at(starts: &[usize], offset: usize) -> usize {
    match starts.binary_search(&offset) {
        Ok(i) => i + 1,
        Err(i) => i,
    }
}

fn blank(out: &mut [u8], from: usize, to: usize) {
    let to = to.min(out.len());
    for b in out.iter_mut().take(to).skip(from) {
        if *b != b'\n' && *b != b'\r' {
            *b = b' ';
        }
    }
}

/// Analyse a body.
pub fn analyse(body: &str) -> BodyAnalysis {
    let starts = line_starts(body);
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut out = BodyAnalysis::default();
    let mut masked = body.as_bytes().to_vec();

    let mut link_stack: Vec<Open> = Vec::new();
    let mut heading: Option<(u8, String, usize)> = None;
    let mut code: Option<(bool, Option<String>, String, usize)> = None;

    for (ev, range) in Parser::new_ext(body, opts).into_offset_iter() {
        match ev {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                let kind = match link_type {
                    LinkType::Autolink | LinkType::Email => LinkKind::Autolink,
                    LinkType::Inline => LinkKind::Inline,
                    _ => LinkKind::Reference,
                };
                link_stack.push(Open {
                    kind,
                    target: dest_url.to_string(),
                    text: String::new(),
                    offset: range.start,
                });
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                link_stack.push(Open {
                    kind: LinkKind::Image,
                    target: dest_url.to_string(),
                    text: String::new(),
                    offset: range.start,
                });
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some(o) = link_stack.pop() {
                    if let Some(parent) = link_stack.last_mut() {
                        parent.text.push_str(&o.text);
                    }
                    if let Some(h) = heading.as_mut() {
                        h.1.push_str(&o.text);
                    }
                    out.links.push(MdLink {
                        text: o.text,
                        target: o.target,
                        kind: o.kind,
                        line: line_at(&starts, o.offset),
                    });
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some((heading_level(level), String::new(), range.start));
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, text, offset)) = heading.take() {
                    let atx = body[offset..].trim_start().starts_with('#');
                    out.headings.push(Heading {
                        level,
                        text: text.trim().to_string(),
                        line: line_at(&starts, offset),
                        atx,
                        offset,
                    });
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let (fenced, lang) = match kind {
                    CodeBlockKind::Fenced(info) => {
                        let l = info.split_whitespace().next().map(str::to_string);
                        (true, l.filter(|s| !s.is_empty()))
                    }
                    CodeBlockKind::Indented => (false, None),
                };
                code = Some((fenced, lang, String::new(), range.start));
                blank(&mut masked, range.start, range.end);
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((fenced, lang, text, offset)) = code.take() {
                    out.code_blocks.push(CodeBlock {
                        fenced,
                        lang,
                        code: text,
                        line: line_at(&starts, offset),
                        offset,
                    });
                }
            }
            Event::Code(t) => {
                blank(&mut masked, range.start, range.end);
                push_text(&mut link_stack, &mut heading, &t);
            }
            Event::Text(t) => {
                if let Some(c) = code.as_mut() {
                    c.2.push_str(&t);
                } else {
                    push_text(&mut link_stack, &mut heading, &t);
                }
            }
            Event::SoftBreak | Event::HardBreak => push_text(&mut link_stack, &mut heading, " "),
            _ => {}
        }
    }
    out.masked = String::from_utf8(masked).unwrap_or_default();
    out
}

struct Open {
    kind: LinkKind,
    target: String,
    text: String,
    offset: usize,
}

fn push_text(links: &mut [Open], heading: &mut Option<(u8, String, usize)>, t: &str) {
    if let Some(l) = links.last_mut() {
        l.text.push_str(t);
    } else if let Some(h) = heading.as_mut() {
        h.1.push_str(t);
    }
}

fn heading_level(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

static FOOTNOTE_MARK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\^([^\]\s]+)\]").expect("valid regex"));
static WIKILINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[([^\[\]\n]+)\]\]").expect("valid regex"));

/// Footnote labels split into references and definitions, deduplicated in
/// first-occurrence order, plus labels defined more than once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Footnotes {
    /// Referenced labels.
    pub refs: Vec<String>,
    /// Defined labels.
    pub defs: Vec<String>,
    /// Labels defined more than once.
    pub dup_defs: Vec<String>,
    /// First line (1-indexed) where each label occurs.
    pub lines: Vec<(String, usize)>,
}

/// Scan a code-masked body for footnote markers. A definition is `[^label]:`
/// at the start of a line (up to three spaces of indent); every other marker is a reference.
pub fn footnotes(masked: &str) -> Footnotes {
    let starts = line_starts(masked);
    let mut f = Footnotes::default();
    for m in FOOTNOTE_MARK.captures_iter(masked) {
        let whole = m.get(0).expect("match");
        let label = m[1].to_string();
        let line_start = starts[line_at(&starts, whole.start()) - 1];
        let prefix = &masked[line_start..whole.start()];
        let at_line_start = prefix.len() <= 3 && prefix.chars().all(|c| c == ' ');
        let colon = masked[whole.end()..].starts_with(':');
        if !f.lines.iter().any(|(l, _)| *l == label) {
            f.lines
                .push((label.clone(), line_at(&starts, whole.start())));
        }
        if at_line_start && colon {
            if !f.defs.contains(&label) {
                f.defs.push(label);
            } else if !f.dup_defs.contains(&label) {
                f.dup_defs.push(label);
            }
        } else if !f.refs.contains(&label) {
            f.refs.push(label);
        }
    }
    f
}

/// `[[wikilinks]]` in a masked body with their lines; these are not OKF links (§6.1).
pub fn wikilinks(masked: &str) -> Vec<(String, usize)> {
    let starts = line_starts(masked);
    WIKILINK
        .captures_iter(masked)
        .map(|m| {
            (
                m[1].to_string(),
                line_at(&starts, m.get(0).map_or(0, |x| x.start())),
            )
        })
        .collect()
}

/// The `Computation` section of a body (OKF v0.3 §10.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComputationSection {
    /// Line of the heading.
    pub heading_line: usize,
    /// Code blocks in the section, in order.
    pub blocks: Vec<CodeBlock>,
}

impl ComputationSection {
    /// The computation: the first fenced block (v0.3), or an indented block for legacy bundles.
    pub fn computation(&self, allow_indented: bool) -> Option<&CodeBlock> {
        self.blocks.iter().find(|b| b.fenced).or_else(|| {
            if allow_indented {
                self.blocks.first()
            } else {
                None
            }
        })
    }
}

/// Locate the first ATX heading named `Computation` and the code blocks in its section.
pub fn computation_section(a: &BodyAnalysis) -> Option<ComputationSection> {
    let (i, h) = a
        .headings
        .iter()
        .enumerate()
        .find(|(_, h)| h.atx && h.text.eq_ignore_ascii_case("computation"))?;
    let end = a.headings[i + 1..]
        .iter()
        .find(|n| n.level <= h.level)
        .map_or(usize::MAX, |n| n.offset);
    let blocks = a
        .code_blocks
        .iter()
        .filter(|b| b.offset > h.offset && b.offset < end)
        .cloned()
        .collect();
    Some(ComputationSection {
        heading_line: h.line,
        blocks,
    })
}

/// Line of a legacy v0.1 `# Citations` heading, if any.
pub fn citations_heading(a: &BodyAnalysis) -> Option<usize> {
    a.headings
        .iter()
        .find(|h| h.text.eq_ignore_ascii_case("citations"))
        .map(|h| h.line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_skip_code() {
        let a = analyse(
            "See [A](/a.md) and `[B](/b.md)`.\n\n```\n[C](/c.md)\n```\n\n[D][d]\n\n[d]: ./d.md\n![img](x.png)\n",
        );
        let t: Vec<_> = a
            .links
            .iter()
            .map(|l| (l.target.as_str(), l.kind))
            .collect();
        assert_eq!(
            t,
            vec![
                ("/a.md", LinkKind::Inline),
                ("./d.md", LinkKind::Reference),
                ("x.png", LinkKind::Image)
            ]
        );
        assert_eq!(a.links[0].text, "A");
        assert_eq!(a.links[1].line, 7);
    }

    #[test]
    fn footnote_scan() {
        let a = analyse(
            "Claim.[^a] Other.[^b]\n\n`[^code]`\n\n[^a]: Source A\n[^c]: Unused\n[^a]: Dup\n",
        );
        let f = footnotes(&a.masked);
        assert_eq!(f.refs, vec!["a", "b"]);
        assert_eq!(f.defs, vec!["a", "c"]);
        assert_eq!(f.dup_defs, vec!["a"]);
    }

    #[test]
    fn computation_locator() {
        let body = "# Definition\n\ntext\n\n## Computation\n\n```sql\nSELECT 1\n```\n\n```sql\nSELECT 2\n```\n\n## Next\n\n```\nnot it\n```\n";
        let a = analyse(body);
        let c = computation_section(&a).unwrap();
        assert_eq!(c.blocks.len(), 2);
        assert_eq!(c.computation(false).unwrap().code, "SELECT 1\n");
        assert_eq!(c.computation(false).unwrap().lang.as_deref(), Some("sql"));
        let legacy = analyse("# Computation\n\n    SELECT 1\n");
        let c = computation_section(&legacy).unwrap();
        assert!(c.computation(false).is_none());
        assert!(c.computation(true).is_some());
    }

    #[test]
    fn wikilinks_found() {
        let a = analyse("See [[orders]] and `[[not]]`.\n");
        assert_eq!(wikilinks(&a.masked), vec![("orders".to_string(), 1)]);
    }
}
