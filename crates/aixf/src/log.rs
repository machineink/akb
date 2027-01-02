// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `log.md` and the AI-XF log vocabulary (§10.2).
//!
//! The log is date-grouped (`## YYYY-MM-DD`, newest first) and **read-then-add, never
//! regenerate**: [`append_entry`] only inserts lines, so every existing entry, heading and
//! byte of prose is carried forward.

use akb_okf::time::{Instant, is_iso_date};
use serde::Serialize;

/// The leading words AI-XF fixes for log entries (§10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum LogWord {
    /// The bundle or directory was created.
    Initialization,
    /// A new concept.
    Creation,
    /// New material changed an existing concept.
    Update,
    /// One concept was absorbed into another (§6.6).
    Merge,
    /// One concept was carved out of another (§6.6).
    Split,
    /// A concept was retired or superseded.
    Deprecation,
    /// A `contradicts` edge was opened (§6.5).
    Contradiction,
    /// A contradiction was resolved.
    Resolution,
    /// A question the bundle could not answer.
    Gap,
}

impl LogWord {
    /// Every word, in the §10.2 table order.
    pub const ALL: [LogWord; 9] = [
        LogWord::Initialization,
        LogWord::Creation,
        LogWord::Update,
        LogWord::Merge,
        LogWord::Split,
        LogWord::Deprecation,
        LogWord::Contradiction,
        LogWord::Resolution,
        LogWord::Gap,
    ];

    /// Parse a leading word (case-sensitive, as written in bold).
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.as_str() == s)
    }

    /// The word.
    pub fn as_str(self) -> &'static str {
        match self {
            LogWord::Initialization => "Initialization",
            LogWord::Creation => "Creation",
            LogWord::Update => "Update",
            LogWord::Merge => "Merge",
            LogWord::Split => "Split",
            LogWord::Deprecation => "Deprecation",
            LogWord::Contradiction => "Contradiction",
            LogWord::Resolution => "Resolution",
            LogWord::Gap => "Gap",
        }
    }
}

/// One list entry of the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    /// The `## ` heading the entry sits under, when it is a `YYYY-MM-DD` date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// The bold leading word as written (`**Word**`), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word: Option<String>,
    /// The word when it is in the AI-XF vocabulary; unknown words are valid and uncounted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<LogWord>,
    /// The entry text after the leading word and its separator.
    pub text: String,
    /// 1-indexed line in the file.
    pub line: usize,
}

/// A parsed `log.md`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Log {
    /// Entries in file order.
    pub entries: Vec<LogEntry>,
    /// `## ` headings with their lines, in file order (dates and anything else).
    pub headings: Vec<(String, usize)>,
}

impl Log {
    /// Entries whose leading word is `w`.
    pub fn count(&self, w: LogWord) -> usize {
        self.entries.iter().filter(|e| e.kind == Some(w)).count()
    }

    /// `Update` entries per `Creation` entry, rounded to two decimals; `None` without creations.
    pub fn update_to_creation(&self) -> Option<f64> {
        let c = self.count(LogWord::Creation);
        (c > 0).then(|| (self.count(LogWord::Update) as f64 / c as f64 * 100.0).round() / 100.0)
    }

    /// `true` when some entry with one of `words` mentions `id` (as text, e.g. a backticked id).
    pub fn mentions(&self, words: &[LogWord], id: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.kind.is_some_and(|k| words.contains(&k)) && e.text.contains(id))
    }
}

fn bullet_body(line: &str) -> Option<(char, &str)> {
    let t = line.trim_start();
    let mut chars = t.chars();
    let b = chars.next()?;
    if !matches!(b, '-' | '*' | '+') {
        return None;
    }
    let rest = chars.as_str();
    rest.starts_with([' ', '\t'])
        .then(|| (b, rest.trim_start()))
}

/// `(word, separator, text)` of an entry body starting `**Word**`.
fn leading_word(body: &str) -> Option<(&str, &str, &str)> {
    let rest = body.strip_prefix("**")?;
    let end = rest.find("**")?;
    let word = &rest[..end];
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let after = &rest[end + 2..];
    let text = after.trim_start_matches([':', '—', '–', '-', ' ', '\t']);
    Some((word, &after[..after.len() - text.len()], text))
}

/// Parse a log.
pub fn parse(text: &str) -> Log {
    let mut log = Log::default();
    let mut date: Option<String> = None;
    for (i, line) in text.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            let h = h.trim().to_string();
            date = is_iso_date(&h).then(|| h.clone());
            log.headings.push((h, i + 1));
            continue;
        }
        if let Some((_, body)) = bullet_body(line) {
            let (word, text) = match leading_word(body) {
                Some((w, _, t)) => (Some(w.to_string()), t.to_string()),
                None => (None, body.to_string()),
            };
            let kind = word.as_deref().and_then(LogWord::parse);
            log.entries.push(LogEntry {
                date: date.clone(),
                word,
                kind,
                text,
                line: i + 1,
            });
        } else if line.starts_with([' ', '\t'])
            && !line.trim().is_empty()
            && let Some(last) = log.entries.last_mut()
        {
            last.text.push(' ');
            last.text.push_str(line.trim());
        }
    }
    log
}

/// Why an entry could not be appended.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LogError {
    /// The date is not `YYYY-MM-DD`.
    #[error("log dates must be YYYY-MM-DD, got {0:?}")]
    BadDate(String),
    /// The leading word is not one ASCII word.
    #[error("the leading word must be letters only, got {0:?}")]
    BadWord(String),
    /// The text is empty or spans lines.
    #[error("the entry text must be one non-empty line")]
    BadText,
}

/// Append an entry under `today`'s date heading (UTC), creating the heading in newest-first
/// position if needed. Existing text is never rewritten, only added to.
pub fn append_entry(
    existing: &str,
    today: Instant,
    word: LogWord,
    text: &str,
) -> Result<String, LogError> {
    append_entry_dated(existing, &today.to_date_string(), word.as_str(), text)
}

/// [`append_entry`] with an explicit `YYYY-MM-DD` date and any leading word. The entry follows
/// the bullet and separator style of the file's first worded entry (default `- **Word** — text`).
pub fn append_entry_dated(
    existing: &str,
    date: &str,
    word: &str,
    text: &str,
) -> Result<String, LogError> {
    if !is_iso_date(date) {
        return Err(LogError::BadDate(date.to_string()));
    }
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err(LogError::BadWord(word.to_string()));
    }
    let text = text.trim();
    if text.is_empty() || text.contains('\n') {
        return Err(LogError::BadText);
    }
    let style = existing.lines().find_map(|l| {
        let (b, body) = bullet_body(l)?;
        let (_, sep, _) = leading_word(body)?;
        Some((b, sep.to_string()))
    });
    let (bullet, sep) = style.unwrap_or(('-', " — ".to_string()));
    let entry = format!("{bullet} **{word}**{sep}{text}");
    if existing.trim().is_empty() {
        return Ok(format!("# Log\n\n## {date}\n\n{entry}\n"));
    }
    let mut lines: Vec<String> = existing.lines().map(str::to_string).collect();
    let is_heading = |l: &str| l.starts_with("## ") || l.starts_with("# ");
    let blank_after_heading = lines
        .iter()
        .position(|l| l.starts_with("## "))
        .is_none_or(|i| lines.get(i + 1).is_some_and(|n| n.trim().is_empty()));
    if let Some(h) = lines
        .iter()
        .position(|l| l.strip_prefix("## ").is_some_and(|d| d.trim() == date))
    {
        let end = lines[h + 1..]
            .iter()
            .position(|l| is_heading(l))
            .map_or(lines.len(), |p| h + 1 + p);
        match lines[h + 1..end].iter().rposition(|l| !l.trim().is_empty()) {
            Some(p) => lines.insert(h + 1 + p + 1, entry),
            None => {
                let mut at = h + 1;
                if blank_after_heading {
                    lines.insert(at, String::new());
                    at += 1;
                }
                lines.insert(at, entry);
                if at + 1 < lines.len() && !lines[at + 1].trim().is_empty() {
                    lines.insert(at + 1, String::new());
                }
            }
        }
    } else {
        let mut block = vec![format!("## {date}")];
        if blank_after_heading {
            block.push(String::new());
        }
        block.push(entry);
        let older = lines.iter().position(|l| {
            l.strip_prefix("## ")
                .is_some_and(|d| is_iso_date(d.trim()) && d.trim() < date)
        });
        match older {
            Some(at) => {
                block.push(String::new());
                lines.splice(at..at, block);
            }
            None => {
                while lines.last().is_some_and(|l| l.trim().is_empty()) {
                    lines.pop();
                }
                lines.push(String::new());
                lines.extend(block);
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "# Changelog\n\n## 2026-09-21\n\n- **Creation** — `a`, from a test.\n- **Merge** — `b` merged into `a`.\n  Tombstone kept.\n- **Weird** — unknown word.\n\n## 2026-08-20\n\n- **Update** — `a` changed.\n";

    #[test]
    fn parses_entries() {
        let l = parse(LOG);
        assert_eq!(l.entries.len(), 4);
        assert_eq!(l.entries[0].kind, Some(LogWord::Creation));
        assert_eq!(l.entries[0].text, "`a`, from a test.");
        assert_eq!(l.entries[1].text, "`b` merged into `a`. Tombstone kept.");
        assert_eq!(l.entries[2].kind, None);
        assert_eq!(l.entries[3].date.as_deref(), Some("2026-08-20"));
        assert_eq!(l.update_to_creation(), Some(1.0));
        assert!(l.mentions(&[LogWord::Merge], "b"));
    }

    #[test]
    fn appends_without_regenerating() {
        let same_day = append_entry_dated(LOG, "2026-09-21", "Update", "`c` changed.").unwrap();
        assert!(
            same_day.contains(
                "- **Weird** — unknown word.\n- **Update** — `c` changed.\n\n## 2026-08-20"
            )
        );
        let new_day = append_entry_dated(LOG, "2026-10-01", "Gap", "No concept covers X.").unwrap();
        assert!(new_day.starts_with(
            "# Changelog\n\n## 2026-10-01\n\n- **Gap** — No concept covers X.\n\n## 2026-09-21\n"
        ));
        for out in [&same_day, &new_day] {
            let mut it = out.lines();
            assert!(
                LOG.lines().all(|l| it.any(|o| o == l)),
                "every original line is kept in order"
            );
        }
        let star = append_entry_dated(
            "# Log\n\n## 2026-05-01\n* **Initialization**: Created.\n",
            "2026-05-02",
            "Creation",
            "x",
        )
        .unwrap();
        assert_eq!(
            star,
            "# Log\n\n## 2026-05-02\n* **Creation**: x\n\n## 2026-05-01\n* **Initialization**: Created.\n"
        );
        assert_eq!(
            append_entry(
                "",
                Instant::from_secs(0),
                LogWord::Initialization,
                "Initial bundle."
            )
            .unwrap(),
            "# Log\n\n## 1970-01-01\n\n- **Initialization** — Initial bundle.\n"
        );
        assert!(append_entry_dated(LOG, "21/09/2026", "Update", "x").is_err());
    }
}
