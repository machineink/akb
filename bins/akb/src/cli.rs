// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Command-line definition.

use clap::{Args, Parser, Subcommand, ValueEnum};

/// akb: agentic-first toolkit for the Open Knowledge Format (OKF v0.3), AI-XF,
/// LinkML, SPARQL/SHACL, ontologies and agent memory.
///
/// All output is JSON on stdout; diagnostics go to stderr. Errors are JSON
/// envelopes {"error": {kind, code, reason, message}} with stable exit codes.
#[derive(Debug, Parser)]
#[command(
    name = "akb",
    version,
    propagate_version = true,
    arg_required_else_help = false
)]
pub struct Cli {
    /// Evaluate staleness at this instant instead of the system clock (RFC 3339).
    #[arg(long, global = true, env = "AKB_NOW", value_name = "INSTANT")]
    pub now: Option<String>,
    /// Command.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Output format for validate/lint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ReportFormat {
    /// JSON report.
    Json,
    /// SARIF 2.1.0 for code scanning.
    Sarif,
}

/// Graph output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum GraphFormat {
    /// JSON nodes, edges and stats.
    Json,
    /// Graphviz DOT.
    Dot,
    /// Mermaid flowchart.
    Mermaid,
}

/// Output format of `show`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ShowFormat {
    /// JSON view: frontmatter, trust, lifecycle, provenance, contract and body.
    Json,
    /// JSON-LD node of the concept's RDF projection, typed with its ontology-mapped class.
    Jsonld,
}

/// Spec generation override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SpecArg {
    /// OKF v0.1/v0.2 semantics (okfcli reference severities).
    #[value(name = "0.2")]
    V02,
    /// OKF v0.3.
    #[value(name = "0.3")]
    V03,
}

/// Shared validation flags.
#[derive(Debug, Clone, Args)]
pub struct CheckArgs {
    /// Bundle directory.
    pub bundle: String,
    /// Output format.
    #[arg(long, value_enum, default_value = "json")]
    pub format: ReportFormat,
    /// Exit 1 on a warning with this rule ID without changing the report (repeatable).
    #[arg(long, value_name = "RULE_ID")]
    pub promote: Vec<String>,
    /// Warn when footnotes lack matching sources[].id even if no IDs were declared.
    #[arg(long)]
    pub strict_citations: bool,
    /// Apply this spec generation instead of the declared okf_version.
    #[arg(long, value_enum, value_name = "VERSION")]
    pub okf_version: Option<SpecArg>,
    /// Also run AI-XF checks (typed links, ids, manifest, conformance level).
    #[arg(long)]
    pub aixf: bool,
    /// Also validate frontmatter against a LinkML schema (`okf`, `aixf`, or a schema file path).
    #[arg(long, value_name = "SCHEMA")]
    pub linkml: Option<String>,
    /// Also run SHACL shapes (generated from the LinkML schema, or a Turtle file) via Grafeo. With
    /// a schema file in --linkml, that schema projects the data and generates the shapes.
    #[arg(long, value_name = "SHAPES", num_args = 0..=1, default_missing_value = "generated")]
    pub shacl: Option<String>,
}

/// Commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Print machine-readable CLI metadata: every command, flag, argument, output format, file writes and exit codes.
    ///
    /// Pass a command name for one command, `concept` for OKF authoring fields, or `rules` for the rule catalog.
    Schema {
        /// Command name, `concept` or `rules`.
        topic: Option<String>,
        /// Spec generation for rule severities in `schema rules`.
        #[arg(long, value_enum, value_name = "VERSION")]
        okf_version: Option<SpecArg>,
    },
    /// Count concepts by type, tag, lifecycle status and trust tier.
    Describe {
        /// Bundle directory.
        bundle: String,
    },
    /// Return a draft concept in the JSON `markdown` field without writing files.
    Template {
        /// Open type name. Special layouts for Table, Playbook, Meeting Note, Metric and Attested Computation.
        #[arg(long = "type", default_value = "Reference", value_name = "NAME")]
        type_name: String,
    },
    /// Create a new bundle with a root index.md declaring okf_version "0.3".
    Init {
        /// Bundle directory (must not exist; an existing path is a validation error, exit 1).
        bundle: String,
        /// Bundle title (index.md metadata, OKF §8.1).
        #[arg(long)]
        title: Option<String>,
        /// One sentence on the bundle's scope (index.md metadata).
        #[arg(long)]
        description: Option<String>,
        /// SPDX license expression.
        #[arg(long)]
        license: Option<String>,
        /// Subdirectory to create (repeatable; default tables, datasets, playbooks).
        #[arg(long = "dir", value_name = "NAME")]
        dirs: Vec<String>,
        /// Also write log.md with an Initialization entry.
        #[arg(long)]
        log: bool,
        /// Also write an AI-XF manifest.ai-xf.yaml with this namespace.
        #[arg(long, value_name = "NAMESPACE")]
        aixf: Option<String>,
        /// The bundle's own release version, recorded as `x-akb-version` in the root index.md
        /// (and the AI-XF manifest).
        #[arg(long, value_name = "SEMVER")]
        bundle_version: Option<String>,
    },
    /// Create a concept file from flags (canonical AI-XF form) and validate it (exit 1 when the
    /// written concept has error findings).
    New {
        /// Bundle directory.
        bundle: String,
        /// Bundle-relative path of the new concept, e.g. tables/orders.md (`.md` is added when
        /// missing).
        path: String,
        /// Concept type (OKF §4.1).
        #[arg(long = "type", value_name = "TYPE")]
        type_name: String,
        /// Title (default: from the file name).
        #[arg(long)]
        title: Option<String>,
        /// One-sentence description.
        #[arg(long)]
        description: Option<String>,
        /// Tag (repeatable).
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// AI-XF stable id (default: the file stem, when the bundle has an AI-XF manifest).
        #[arg(long)]
        id: Option<String>,
        /// Lifecycle status.
        #[arg(long, value_parser = ["draft", "stable", "deprecated"])]
        status: Option<String>,
        /// Resource URI of the underlying asset.
        #[arg(long)]
        resource: Option<String>,
        /// Source URL or path (repeatable); cited as footnotes [^sN].
        #[arg(long = "source")]
        sources: Vec<String>,
        /// Typed link `rel:target-id` (repeatable), mirrored as a body link (AI-XF §6.4).
        #[arg(long = "link")]
        links: Vec<String>,
        /// Extra frontmatter `key=<YAML value>` (repeatable), e.g. --set runtime=sparql or
        /// --set 'parameters=[{name: year, type: integer, required: true}]'.
        #[arg(long = "set", value_name = "KEY=YAML")]
        set: Vec<String>,
        /// Markdown body, or - to read stdin (default: the type's template body).
        #[arg(long)]
        body: Option<String>,
        /// Actor recorded in generated.by (OKF §7).
        #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb/", env!("CARGO_PKG_VERSION")))]
        by: String,
        /// Replace an existing file.
        #[arg(long)]
        force: bool,
    },
    /// Validate a bundle against the OKF spec (exit 1 on errors or promoted warnings).
    Validate {
        /// Shared flags.
        #[command(flatten)]
        check: CheckArgs,
        /// Exit 0 even when findings would fail (for upload steps).
        #[arg(long)]
        exit_zero: bool,
    },
    /// Same checks as validate, warnings only (exit 1 on promoted warnings).
    Lint {
        /// Shared flags.
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Generate or preview index.md files (overwrites hand-written index content; root frontmatter is kept).
    Index {
        /// Bundle directory.
        bundle: String,
        /// Preview create, overwrite and unchanged paths without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// List every concept with ID, type, title, status and trust tier.
    List {
        /// Bundle directory.
        bundle: String,
    },
    /// Show one concept: frontmatter (verbatim), trust, lifecycle, provenance, contract and body.
    Show {
        /// Bundle directory.
        bundle: String,
        /// Concept ID (path without .md), AI-XF id, or `namespace/id`.
        concept_id: String,
        /// Output format.
        #[arg(long, value_enum, default_value = "json")]
        format: ShowFormat,
    },
    /// Filter concepts (AND-combined) or rank them with --query.
    Search {
        /// Bundle directory.
        bundle: String,
        /// Tag (case-insensitive).
        #[arg(long)]
        tag: Option<String>,
        /// Frontmatter type (case-insensitive).
        #[arg(long = "type", value_name = "TYPE")]
        type_name: Option<String>,
        /// Substring in title, description or body (case-insensitive).
        #[arg(long)]
        text: Option<String>,
        /// Lifecycle status.
        #[arg(long, value_parser = ["draft", "stable", "deprecated"])]
        status: Option<String>,
        /// Only concepts at or past stale_after (or with a malformed stale_after).
        #[arg(long)]
        stale: bool,
        /// Minimum trust tier.
        #[arg(long, value_parser = ["unverified", "machine-confirmed", "human-reviewed"])]
        trust: Option<String>,
        /// Only current knowledge (stable or draft).
        #[arg(long)]
        current: bool,
        /// Only concepts under this ID prefix, e.g. tables/.
        #[arg(long)]
        prefix: Option<String>,
        /// Ranked BM25 search adjusted by trust and lifecycle.
        #[arg(long, short = 'q')]
        query: Option<String>,
        /// Maximum ranked results.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// List concepts that link to a concept (body links, frontmatter links and path fields).
    Backlinks {
        /// Bundle directory.
        bundle: String,
        /// Concept ID (path without .md), AI-XF id, or `namespace/id`.
        concept_id: String,
    },
    /// Print the cross-link graph with nodes, edges and statistics.
    Graph {
        /// Bundle directory.
        bundle: String,
        /// Output format.
        #[arg(long, value_enum, default_value = "json")]
        format: GraphFormat,
        /// Include AI-XF typed edges and synthesized inverses.
        #[arg(long)]
        typed: bool,
    },
    /// AI-XF extensions: conformance, canonical form, federation resolution, contradictions, stats.
    #[command(subcommand)]
    Aixf(crate::ext::AixfCmd),
    /// LinkML schemas for OKF/AI-XF: print, generate JSON Schema/SHACL/OWL/docs, validate bundles.
    #[command(subcommand)]
    Linkml(crate::ext::LinkmlCmd),
    /// RDF export of a bundle (Turtle or N-Triples).
    #[command(subcommand)]
    Rdf(crate::ext::RdfCmd),
    /// Run a SPARQL query over a bundle's RDF projection.
    Sparql(crate::ext::SparqlArgs),
    /// Validate a bundle's RDF projection with SHACL shapes (Grafeo SHACL Core engine).
    Shacl(crate::ext::ShaclArgs),
    /// Ontology tooling: registry, import, type mapping, coverage checks, SKOS/OWL export, diffs.
    #[command(subcommand)]
    Ontology(crate::ext::OntologyCmd),
    /// Agent memory backed by an OKF/AI-XF bundle: remember, recall, verify, link, contradict, forget.
    Memory(crate::ext::MemoryArgs),
    /// Run the MCP server on stdio.
    Mcp(crate::ext::McpArgs),
    /// Push a bundle to an OCI registry as an AI-XF artifact (deterministic layer, Appendix C).
    Push(crate::ext::PushArgs),
    /// Pull a bundle artifact from an OCI registry into a directory, verifying every digest.
    Pull(crate::ext::PullArgs),
    /// Attach files to a manifest as a referrer artifact (OCI 1.1 `subject`; referrers tag
    /// schema on registries without the referrers API).
    Attach(crate::ext::AttachArgs),
    /// List the referrers of a manifest (referrers API, falling back to the referrers tag schema).
    Discover(crate::ext::DiscoverArgs),
    /// Federations of OCI-distributed bundles: pull a federation manifest's bundles.
    #[command(subcommand)]
    Federation(crate::ext::FederationCmd),
    /// Fetch one concept from an akb-server by `ai-xf://<namespace>/<id>` (AI-XF §9.8).
    Get(crate::ext::GetArgs),
    /// A short briefing for an agent that lost its session: the knowledge bundles here, where
    /// to start, recent changes and open contradictions, and the scoped memory (Markdown).
    Prime(crate::ext::PrimeArgs),
    /// Print version information.
    Version,
}
