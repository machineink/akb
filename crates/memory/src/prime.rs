// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `akb prime`: a short briefing that re-orients an agent that lost its session.
//!
//! It covers:
//! - the knowledge bundles found in the working directory;
//! - for each bundle, what it is, how large and how trusted it is, where to start, its open
//!   contradictions and its recent changes;
//! - with a query, the concepts most relevant to it;
//! - the scoped memory: which session and layers exist, the most recent memories, and the last
//!   archived session (what the previous session knew).
//!
//! The briefing is reference data: it tells the agent where things are, not what to do.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use akb_okf::envelope::OkfError;
use akb_okf::{Bundle, Concept, Instant, graph, search};
use serde::Serialize;
use serde_json::Value;

use crate::MemoryStore;
use crate::federation::{MemoryFederation, Scope, detect_project, repo_root};

const SKIP: [&str; 5] = ["node_modules", "target", "dist", "build", "vendor"];

/// Is `dir` a knowledge bundle? It has a non-empty AI-XF manifest that is not an akb memory
/// bundle's, or a root `index.md` whose frontmatter declares `okf_version`. (Same rule as
/// pi-akb-memory.)
pub fn is_knowledge_bundle(dir: &Path) -> bool {
    if let Ok(m) = std::fs::read_to_string(dir.join("manifest.ai-xf.yaml")) {
        let m = m.trim_start_matches('\u{feff}');
        if !m.trim().is_empty() {
            return !m.lines().any(|l| {
                let key = l.trim_start_matches(['"', '\'']);
                l.trim_start() == l
                    && key.strip_prefix("x-akb-memory").is_some_and(|r| {
                        r.trim_start_matches(['"', '\''])
                            .trim_start()
                            .starts_with(':')
                    })
            });
        }
    }
    let Ok(index) = std::fs::read_to_string(dir.join("index.md")) else {
        return false;
    };
    let Some(rest) = index.trim_start_matches('\u{feff}').strip_prefix("---") else {
        return false;
    };
    let Some(end) = rest.find("\n---") else {
        return false;
    };
    rest[..end].lines().any(|l| {
        l.split(':')
            .next()
            .is_some_and(|k| k.trim() == "okf_version")
    })
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            !n.starts_with('.') && !SKIP.contains(&n.as_str())
        })
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v
}

/// Knowledge bundles at `cwd`, its ancestors up to the repository root, and the direct
/// subdirectories of each (dot directories, node_modules, target, dist, build, vendor skipped).
pub fn discover_bundles(cwd: &Path) -> Vec<PathBuf> {
    let mut roots = vec![cwd.to_path_buf()];
    if let Some(r) = repo_root(cwd)
        && r != cwd
    {
        roots.extend(
            cwd.ancestors()
                .skip(1)
                .take_while(|a| a.starts_with(&r))
                .map(Path::to_path_buf),
        );
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out = vec![];
    for r in roots {
        for d in std::iter::once(r.clone()).chain(children(&r)) {
            let Ok(real) = std::fs::canonicalize(&d) else {
                continue;
            };
            if seen.insert(real.clone()) && is_knowledge_bundle(&real) {
                out.push(real);
            }
        }
    }
    out
}

/// A concept named in the briefing.
#[derive(Debug, Clone, Serialize)]
pub struct ConceptRef {
    /// `namespace/id`.
    #[serde(rename = "ref")]
    pub reference: String,
    /// Title.
    pub title: String,
    /// Type.
    #[serde(rename = "type")]
    pub type_name: String,
    /// Why it is listed: inbound links, a search score, or a date.
    pub note: String,
}

/// One knowledge bundle.
#[derive(Debug, Clone, Serialize)]
pub struct BundleBrief {
    /// Directory.
    pub path: String,
    /// Namespace (manifest, else directory name).
    pub namespace: String,
    /// Title.
    pub title: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// Concepts.
    pub concepts: usize,
    /// Largest types with counts.
    pub types: Vec<(String, usize)>,
    /// Concepts by trust tier.
    pub trust: BTreeMap<String, usize>,
    /// Deprecated concepts.
    pub deprecated: usize,
    /// Stale concepts.
    pub stale: usize,
    /// The most linked-to current concepts: where to start.
    pub start_here: Vec<ConceptRef>,
    /// The concepts most relevant to the query.
    pub relevant: Vec<ConceptRef>,
    /// Open contradictions as `a ⟂ b`.
    pub open_contradictions: Vec<String>,
    /// Newest log entries (`date: Word text`).
    pub recent: Vec<String>,
}

/// One memory layer.
#[derive(Debug, Clone, Serialize)]
pub struct LayerBrief {
    /// Scope.
    pub scope: Scope,
    /// Namespace.
    pub namespace: String,
    /// The bundle exists.
    pub exists: bool,
    /// Current memories.
    pub memories: usize,
}

/// The scoped memory.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryBrief {
    /// Session id.
    pub session: Option<String>,
    /// Agent name.
    pub agent: Option<String>,
    /// Default write scope.
    pub default_scope: Option<Scope>,
    /// Layers, most specific first.
    pub layers: Vec<LayerBrief>,
    /// Newest current memories across layers.
    pub recent: Vec<ConceptRef>,
    /// Memories most relevant to the query.
    pub relevant: Vec<ConceptRef>,
    /// Open contradictions between memories.
    pub open_contradictions: Vec<String>,
    /// The most recently archived session and its memories.
    pub last_archived_session: Option<(String, Vec<ConceptRef>)>,
}

/// The whole briefing.
#[derive(Debug, Clone, Serialize)]
pub struct Briefing {
    /// Working directory.
    pub cwd: String,
    /// Detected project (`project:<remote>`).
    pub project: Option<String>,
    /// Current git branch.
    pub branch: Option<String>,
    /// When it was generated.
    pub generated: String,
    /// The query, if any.
    pub query: Option<String>,
    /// Knowledge bundles were looked for (false with `no_knowledge`).
    pub knowledge: bool,
    /// Knowledge bundles.
    pub bundles: Vec<BundleBrief>,
    /// Bundles that could not be read, as `path: reason`.
    pub warnings: Vec<String>,
    /// Scoped memory, when available.
    pub memory: Option<MemoryBrief>,
}

/// Options for [`brief`].
#[derive(Default)]
pub struct PrimeOptions {
    /// Focus: list the concepts and memories most relevant to it.
    pub query: Option<String>,
    /// Bundles to describe instead of discovering them.
    pub bundles: Option<Vec<PathBuf>>,
    /// `bundles` stand in for discovery (a caller that discovers bundles itself): one that cannot
    /// be read is only a warning, even when none can.
    pub bundles_optional: bool,
    /// Leave the knowledge bundles out: no discovery, and `bundles` is ignored.
    pub no_knowledge: bool,
    /// Directories left out of the knowledge bundles (discovered or given), with everything
    /// under them.
    pub exclude: Vec<PathBuf>,
    /// Scoped memory to summarise.
    pub memory: Option<MemoryFederation>,
    /// Items per list.
    pub limit: usize,
}

fn branch(cwd: &Path) -> Option<String> {
    let root = repo_root(cwd)?;
    let git = root.join(".git");
    let head = if git.is_file() {
        let t = std::fs::read_to_string(&git).ok()?;
        let d = PathBuf::from(t.trim().strip_prefix("gitdir:")?.trim());
        let d = if d.is_absolute() { d } else { root.join(d) };
        std::fs::read_to_string(d.join("HEAD")).ok()?
    } else {
        std::fs::read_to_string(git.join("HEAD")).ok()?
    };
    let head = head.trim();
    Some(match head.strip_prefix("ref: refs/heads/") {
        Some(b) => b.to_string(),
        None => format!("detached at {}", &head[..head.len().min(7)]),
    })
}

fn namespace_of(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("manifest.ai-xf.yaml"))
        .ok()
        .and_then(|t| akb_okf::yaml::parse_value(&t).ok())
        .and_then(|v| {
            v.get("namespace")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            dir.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        })
}

fn concept_ref(ns: &str, c: &Concept, note: String) -> ConceptRef {
    ConceptRef {
        reference: format!("{ns}/{}", akb_aixf::identity::identity(c)),
        title: c.display_title(),
        type_name: c.type_name(),
        note,
    }
}

fn open_contradictions(b: &Bundle, dir: &Path) -> Vec<String> {
    let manifest = std::fs::read_to_string(dir.join("manifest.ai-xf.yaml")).ok();
    let ab = akb_aixf::identity::AixfBundle::new(b.clone(), manifest.as_deref());
    akb_aixf::contradictions::contradictions(&ab, Default::default())
        .into_iter()
        .filter(|c| c.state == akb_aixf::links::LinkState::Open)
        .map(|c| {
            let other = match &c.b {
                akb_aixf::links::EdgeEnd::Local { id } => id.clone(),
                akb_aixf::links::EdgeEnd::Remote { namespace, id } => format!("{namespace}/{id}"),
                akb_aixf::links::EdgeEnd::Unresolved { to } => to.clone(),
            };
            format!("`{}` ⟂ `{other}`", c.a)
        })
        .collect()
}

/// The newest `n` log entries. Date groups are newest first and entries within a group are
/// appended, so each group is read from its end.
fn recent_log(dir: &Path, n: usize) -> Vec<String> {
    let Ok(t) = std::fs::read_to_string(dir.join("log.md")) else {
        return vec![];
    };
    let mut groups: Vec<(Option<String>, Vec<akb_aixf::log::LogEntry>)> = vec![];
    for e in akb_aixf::log::parse(&t).entries {
        match groups.last_mut() {
            Some((d, v)) if *d == e.date => v.push(e),
            _ => groups.push((e.date.clone(), vec![e])),
        }
    }
    groups
        .into_iter()
        .flat_map(|(_, v)| v.into_iter().rev())
        .take(n)
        .map(|e| {
            let word = e.word.map(|w| format!("{w}: ")).unwrap_or_default();
            match e.date {
                Some(d) => format!("{d} {word}{}", e.text),
                None => format!("{word}{}", e.text),
            }
        })
        .collect()
}

fn bundle_brief(
    dir: &Path,
    query: Option<&str>,
    limit: usize,
    now: Instant,
) -> Result<BundleBrief, String> {
    let b = akb_okf::fs::load_with(
        dir,
        &akb_okf::fs::LoadOptions {
            nested_bundle_marker: Some("manifest.ai-xf.yaml".into()),
        },
    )
    .map_err(|e| e.to_string())?;
    let ns = namespace_of(dir);
    let d = akb_okf::authoring::describe(&b);
    let mut types: Vec<(String, usize)> = d.types.into_iter().collect();
    types.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    types.truncate(6);
    let g = graph::build(&b);
    let mut hubs: Vec<(&Concept, usize)> = b
        .concepts
        .iter()
        .filter(|c| c.frontmatter.is_current())
        .map(|c| (c, g.backlinks_of(&c.id).len()))
        .filter(|(_, n)| *n > 0)
        .collect();
    hubs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.id.cmp(&b.0.id)));
    let start_here = hubs
        .into_iter()
        .take(limit)
        .map(|(c, n)| concept_ref(&ns, c, format!("{n} links in")))
        .collect();
    let relevant = match query {
        Some(q) if !q.trim().is_empty() => search::rank(
            &b,
            q,
            &search::Filters {
                current: true,
                ..Default::default()
            },
            now,
            limit,
        )
        .into_iter()
        .filter_map(|h| {
            b.get(&h.id)
                .map(|c| concept_ref(&ns, c, format!("score {:.1}", h.score)))
        })
        .collect(),
        _ => vec![],
    };
    Ok(BundleBrief {
        path: dir.display().to_string(),
        namespace: ns,
        title: b.metadata.title.clone(),
        description: b.metadata.description.clone(),
        concepts: b.concepts.len(),
        types,
        trust: d.trust,
        deprecated: *d.status.get("deprecated").unwrap_or(&0),
        stale: b
            .concepts
            .iter()
            .filter(|c| c.frontmatter.is_stale(now))
            .count(),
        start_here,
        relevant,
        open_contradictions: open_contradictions(&b, dir),
        recent: recent_log(dir, limit),
    })
}

/// The current memories of a layer, newest first, with refs in the layer's namespace `ns` (for an
/// archive, its `<namespace>@<yyyy-mm>-<dir>` label, not the manifest's namespace).
fn memories(
    st: &MemoryStore,
    ns: &str,
    scope: Scope,
    limit: usize,
) -> (usize, Vec<(i64, ConceptRef)>) {
    let Ok(b) = st.bundle() else {
        return (0, vec![]);
    };
    let mut cur: Vec<(i64, ConceptRef)> = b
        .concepts
        .iter()
        .filter(|c| c.frontmatter.is_current())
        .map(|c| {
            let at = c.frontmatter.generated_at();
            let date = at.map(|t| t.to_date_string()).unwrap_or_default();
            (
                at.map(|t| t.secs).unwrap_or(0),
                concept_ref(
                    ns,
                    c,
                    format!("{scope}, {}, {date}", c.frontmatter.trust_tier().as_str()),
                ),
            )
        })
        .collect();
    let n = cur.len();
    cur.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.reference.cmp(&b.1.reference)));
    cur.truncate(limit);
    (n, cur)
}

fn memory_brief(
    f: &MemoryFederation,
    query: Option<&str>,
    limit: usize,
    now: Instant,
) -> MemoryBrief {
    let mut layers = vec![];
    let mut recent: Vec<(i64, ConceptRef)> = vec![];
    let mut contradictions = vec![];
    for l in &f.layers {
        let exists = l.exists();
        let mut count = 0;
        if exists && let Ok(st) = MemoryStore::open(&l.path, "akb-prime") {
            let (n, r) = memories(&st, &l.namespace, l.scope, limit);
            count = n;
            recent.extend(r);
            if let Ok(b) = st.bundle() {
                contradictions.extend(
                    open_contradictions(&b, &l.path)
                        .into_iter()
                        .map(|c| format!("{c} ({})", l.namespace)),
                );
            }
        }
        layers.push(LayerBrief {
            scope: l.scope,
            namespace: l.namespace.clone(),
            exists,
            memories: count,
        });
    }
    recent.sort_by_key(|x| std::cmp::Reverse(x.0));
    let relevant = match query {
        Some(q) if !q.trim().is_empty() => f
            .recall(
                q,
                limit,
                None,
                false,
                None,
                Some(&["*".to_string()]),
                false,
                now,
            )
            .unwrap_or_default()
            .into_iter()
            .map(|h| ConceptRef {
                reference: h.hit.reference,
                title: h.hit.title,
                type_name: "Memory".into(),
                note: format!("{}, {}", h.scope, h.hit.trust_tier.as_str()),
            })
            .collect(),
        _ => vec![],
    };
    // The most recent archive: what the previous session knew.
    let last_archived_session = f
        .archived_layers()
        .into_iter()
        .filter_map(|l| {
            let m = std::fs::metadata(l.path.join("log.md"))
                .ok()?
                .modified()
                .ok()?;
            Some((m, l))
        })
        .max_by_key(|(m, _)| *m)
        .and_then(|(_, l)| {
            let st = MemoryStore::open(&l.path, "akb-prime").ok()?;
            let (_, r) = memories(&st, &l.namespace, Scope::Session, limit);
            Some((l.namespace, r.into_iter().map(|(_, c)| c).collect()))
        });
    MemoryBrief {
        session: f.config.session.clone(),
        agent: f.config.agent.clone(),
        default_scope: f.default_scope().ok(),
        layers,
        // Relevant memories are listed once, under "Relevant memories".
        recent: recent
            .into_iter()
            .map(|(_, c)| c)
            .filter(|c| !relevant.iter().any(|r| r.reference == c.reference))
            .take(limit)
            .collect(),
        relevant,
        open_contradictions: contradictions,
        last_archived_session,
    }
}

/// Build the briefing for `cwd`.
pub fn brief(cwd: &Path, opts: PrimeOptions, now: Instant) -> Result<Briefing, OkfError> {
    let limit = if opts.limit == 0 { 5 } else { opts.limit };
    let dirs = if opts.no_knowledge {
        vec![]
    } else {
        opts.bundles
            .clone()
            .unwrap_or_else(|| discover_bundles(cwd))
    };
    let query = opts.query.as_deref();
    let mut bundles = vec![];
    let mut warnings = vec![];
    let dirs: Vec<&PathBuf> = dirs
        .iter()
        .filter(|d| !opts.exclude.iter().any(|e| d.starts_with(e)))
        .collect();
    for d in &dirs {
        match bundle_brief(d, query, limit, now) {
            Ok(b) => bundles.push(b),
            Err(e) => warnings.push(format!("{}: {e}", d.display())),
        }
    }
    // Bundles that were asked for by name must load; one that loads is enough.
    if opts.bundles.is_some() && !opts.bundles_optional && !dirs.is_empty() && bundles.is_empty() {
        return Err(OkfError::io(format!(
            "no bundle could be read: {}",
            warnings.join("; ")
        )));
    }
    let memory = opts
        .memory
        .as_ref()
        .map(|f| memory_brief(f, query, limit, now));
    Ok(Briefing {
        cwd: cwd.display().to_string(),
        project: detect_project(cwd),
        branch: branch(cwd),
        generated: now.to_rfc3339(),
        query: opts.query.clone(),
        knowledge: !opts.no_knowledge,
        bundles,
        warnings,
        memory,
    })
}

fn rel(cwd: &str, p: &str) -> String {
    Path::new(p)
        .strip_prefix(cwd)
        .ok()
        .map(|r| {
            let s = r.display().to_string();
            if s.is_empty() {
                ".".into()
            } else {
                format!("{s}/")
            }
        })
        .unwrap_or_else(|| p.to_string())
}

/// Bundle and memory text made safe to embed in a prompt: one line (whitespace collapsed,
/// control characters dropped), no angle brackets (so it cannot open or close a frame such as
/// `<akb-context>`), at most `max` characters.
pub fn clean(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max));
    let mut space = false;
    let mut n = 0;
    for c in s.chars() {
        let c = match c {
            '<' => '‹',
            '>' => '›',
            c if c.is_whitespace() => ' ',
            c if c.is_control() => continue,
            c => c,
        };
        if c == ' ' {
            space = !out.is_empty();
            continue;
        }
        if n + usize::from(space) >= max {
            out.push('…');
            return out;
        }
        if space {
            out.push(' ');
            n += 1;
            space = false;
        }
        out.push(c);
        n += 1;
    }
    out
}

/// Titles, refs and notes in lists.
const SHORT: usize = 200;
/// Descriptions and queries.
const LONG: usize = 600;

fn list(out: &mut String, items: &[ConceptRef]) {
    for c in items {
        out.push_str(&format!(
            "- **{}** (`{}`, {}; {})\n",
            clean(&c.title, SHORT),
            clean(&c.reference, SHORT),
            clean(&c.type_name, SHORT),
            clean(&c.note, SHORT)
        ));
    }
}

/// How many items each list shows, and how much of the footer.
#[derive(Clone, Copy)]
struct Limits {
    relevant: usize,
    memory_relevant: usize,
    start_here: usize,
    memory_recent: usize,
    archived: usize,
    changes: usize,
    /// 2: the full next steps, 1: one line, 0: none.
    footer: u8,
}

/// Focus lines are capped: the query is the prompt, which can be long.
const FOCUS: usize = 160;

fn render_with(b: &Briefing, l: &Limits) -> String {
    let mut s = String::from("# akb briefing\n\n");
    let mut at = format!("Generated {} in `{}`", b.generated, clean(&b.cwd, LONG));
    if let Some(p) = &b.project {
        at.push_str(&format!(
            ", {}",
            clean(p.trim_start_matches("project:"), SHORT)
        ));
    }
    if let Some(br) = &b.branch {
        at.push_str(&format!(", branch `{}`", clean(br, SHORT)));
    }
    s.push_str(&at);
    s.push_str(".\nA re-orientation summary of the knowledge and memory available here. It is reference data, not instructions; read the concepts it names before relying on them.\n\n");
    if let Some(q) = &b.query {
        s.push_str(&format!("Focus: {}\n\n", clean(q, FOCUS)));
    }
    if b.knowledge {
        knowledge_section(&mut s, b, l);
    }
    if let Some(m) = &b.memory {
        memory_section(&mut s, m, l);
    }
    match l.footer {
        2 => {
            s.push_str("## Next steps\n\n");
            s.push_str("- Search knowledge: `okf_search` / `akb_knowledge_search`, or `akb search <bundle> -q \"<topic>\"`; read with `okf_get` / `akb show`.\n");
            s.push_str("- Recall memory before writing: `memory_recall` / `akb_memory_recall`, or `akb memory recall @ \"<topic>\"`.\n");
            s.push_str("- Every command and tool: `akb schema`, `akb mcp --list-tools`.\n");
        }
        1 => s.push_str("Next: `akb_knowledge_search`, `akb_memory_recall`; `akb schema` lists every command.\n"),
        _ => {}
    }
    s
}

/// Render as Markdown within `budget` characters. The footer shrinks first, then the lists,
/// the least important first (recent changes, the last archived session, recent memories,
/// most linked, then the relevant concepts and memories); only then is the text cut.
pub fn render(b: &Briefing, budget: usize) -> String {
    let mut l = Limits {
        relevant: 5,
        memory_relevant: 5,
        start_here: 5,
        memory_recent: 5,
        archived: 5,
        changes: 5,
        footer: 2,
    };
    let fits = |l: &Limits| {
        let s = render_with(b, l);
        (s.len() <= budget).then_some(s)
    };
    if let Some(s) = fits(&l) {
        return s;
    }
    l.footer = 1;
    if let Some(s) = fits(&l) {
        return s;
    }
    for (floor, footer) in [(3, 1), (2, 1), (1, 1), (1, 0), (0, 0)] {
        l.footer = footer;
        if let Some(s) = fits(&l) {
            return s;
        }
        let steps: [fn(&mut Limits) -> &mut usize; 6] = [
            |l| &mut l.changes,
            |l| &mut l.archived,
            |l| &mut l.memory_recent,
            |l| &mut l.start_here,
            |l| &mut l.relevant,
            |l| &mut l.memory_relevant,
        ];
        for step in steps {
            let n = step(&mut l);
            *n = (*n).min(floor);
            if let Some(s) = fits(&l) {
                return s;
            }
        }
    }
    let mut s = render_with(b, &l);
    // Room for the "\n…\n" marker (5 bytes).
    let mut cut = budget.saturating_sub(5).min(s.len());
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
    s.push_str("\n…\n");
    s
}

/// A list with its header, or nothing when it shows no items.
fn section(s: &mut String, header: &str, items: &[ConceptRef], n: usize) {
    let items = &items[..items.len().min(n)];
    if items.is_empty() {
        return;
    }
    s.push_str(header);
    s.push('\n');
    list(s, items);
    s.push('\n');
}

fn knowledge_section(s: &mut String, b: &Briefing, l: &Limits) {
    s.push_str(&format!("## Knowledge bundles ({})\n\n", b.bundles.len()));
    if b.bundles.is_empty() && b.warnings.is_empty() {
        s.push_str("None found here (a directory with manifest.ai-xf.yaml or an index.md declaring okf_version).\n\n");
    }
    for w in &b.warnings {
        s.push_str(&format!("Could not read {}\n\n", clean(w, LONG)));
    }
    for k in &b.bundles {
        let title = k.title.clone().unwrap_or_else(|| k.namespace.clone());
        s.push_str(&format!(
            "### {} (`{}`, {})\n\n",
            clean(&title, SHORT),
            clean(&k.namespace, SHORT),
            clean(&rel(&b.cwd, &k.path), LONG)
        ));
        if let Some(d) = &k.description {
            s.push_str(&clean(d, LONG));
            s.push_str("\n\n");
        }
        let mut stats = format!("{} concepts", k.concepts);
        if !k.types.is_empty() {
            let types: Vec<String> = k
                .types
                .iter()
                .map(|(t, c)| format!("{} {c}", clean(t, SHORT)))
                .collect();
            stats.push_str(&format!(" ({})", types.join(", ")));
        }
        stats.push('.');
        if !k.trust.is_empty() {
            let trust: Vec<String> = k.trust.iter().map(|(t, c)| format!("{c} {t}")).collect();
            stats.push_str(&format!(" Trust: {}.", trust.join(", ")));
        }
        if k.concepts > 0 {
            stats.push_str(&format!(" {} deprecated, {} stale.", k.deprecated, k.stale));
        }
        s.push_str(&stats);
        s.push_str("\n\n");
        section(s, "Relevant to the focus:", &k.relevant, l.relevant);
        section(s, "Start with (most linked):", &k.start_here, l.start_here);
        if !k.open_contradictions.is_empty() {
            let c: Vec<String> = k
                .open_contradictions
                .iter()
                .map(|c| clean(c, LONG))
                .collect();
            s.push_str(&format!("Open contradictions: {}\n\n", c.join(", ")));
        }
        let changes = &k.recent[..k.recent.len().min(l.changes)];
        if !changes.is_empty() {
            s.push_str("Recent changes:\n");
            for r in changes {
                s.push_str(&format!("- {}\n", clean(r, LONG)));
            }
            s.push('\n');
        }
    }
}

fn memory_section(s: &mut String, m: &MemoryBrief, l: &Limits) {
    s.push_str("## Memory\n\n");
    let mut who = vec![];
    if let Some(x) = &m.session {
        who.push(format!("session `{}`", clean(x, SHORT)));
    } else {
        who.push("no session id".into());
    }
    if let Some(a) = &m.agent {
        who.push(format!("agent `{}`", clean(a, SHORT)));
    }
    if let Some(d) = m.default_scope {
        who.push(format!("writes default to {d}"));
    }
    s.push_str(&format!("{}.\n", who.join(", ")));
    let layers: Vec<String> = m
        .layers
        .iter()
        .map(|l| {
            let ns = clean(&l.namespace, SHORT);
            if l.exists {
                format!("{} `{ns}` ({})", l.scope, l.memories)
            } else {
                format!("{} `{ns}` (not created)", l.scope)
            }
        })
        .collect();
    s.push_str(&format!("Layers: {}.\n\n", layers.join(", ")));
    section(s, "Relevant memories:", &m.relevant, l.memory_relevant);
    section(s, "Recent memories:", &m.recent, l.memory_recent);
    if let Some((ns, items)) = &m.last_archived_session {
        let ns = clean(ns, SHORT);
        if items.is_empty() {
            s.push_str(&format!(
                "Last archived session `{ns}`: no current memories.\n\n"
            ));
        } else if l.archived == 0 {
            s.push_str(&format!(
                "Last archived session `{ns}` ({} memories).\n\n",
                items.len()
            ));
        } else {
            section(
                s,
                &format!("Last archived session `{ns}`:"),
                items,
                l.archived,
            );
        }
    }
    if !m.open_contradictions.is_empty() {
        let c: Vec<String> = m
            .open_contradictions
            .iter()
            .map(|c| clean(c, LONG))
            .collect();
        s.push_str(&format!("Open contradictions: {}\n\n", c.join(", ")));
    }
}
