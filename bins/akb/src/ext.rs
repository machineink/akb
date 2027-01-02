// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Extension command definitions (AI-XF, LinkML, RDF, SPARQL, SHACL, ontology, memory, MCP).

use clap::{Args, Subcommand, ValueEnum};

/// AI-XF commands.
#[derive(Debug, Subcommand)]
pub enum AixfCmd {
    /// Report the AI-XF conformance level (0–3) and what blocks the next level.
    Level {
        /// Bundle directory.
        bundle: String,
        /// Record the achieved level as the manifest's `conformance` claim.
        #[arg(long)]
        write_manifest: bool,
    },
    /// Validate AI-XF rules (typed links, ids, manifest, mirroring) together with OKF rules.
    Validate {
        /// Bundle directory.
        bundle: String,
        /// Exit 1 on a warning with this rule ID (repeatable).
        #[arg(long, value_name = "RULE_ID")]
        promote: Vec<String>,
        /// Exit 0 even when findings would fail.
        #[arg(long)]
        exit_zero: bool,
    },
    /// Print the canonical serialisation (AI-XF Appendix D) and content hash of a concept.
    Canon {
        /// Bundle directory.
        bundle: String,
        /// Concept ID or AI-XF id.
        concept: String,
        /// Rewrite the file in canonical form.
        #[arg(long)]
        write: bool,
    },
    /// Content hashes (`sha256:…`) of every concept, or one.
    Hash {
        /// Bundle directory.
        bundle: String,
        /// Concept ID or AI-XF id.
        concept: Option<String>,
    },
    /// Explain how a reference resolves across a federation (AI-XF §9.2); exit 1 when it does
    /// not resolve.
    Resolve {
        /// federation.ai-xf.yaml, a directory to scan for bundles, or an akb-server URL
        /// (`http(s)://host`), which resolves with `/akb/v1/resolve`.
        federation: String,
        /// Namespace of the bundle that contains the reference.
        #[arg(long)]
        from: String,
        /// The reference (`id`, `namespace/id`, `ai-xf://namespace/id` or a path).
        reference: String,
    },
    /// Validate a federation manifest and the bundles it holds: manifest and loading issues,
    /// bundles not held locally, and each held bundle's level (exit 1 on an error issue).
    Federation {
        /// federation.ai-xf.yaml, or a directory to scan for bundles.
        manifest: String,
    },
    /// List contradictions and their state.
    Contradictions {
        /// Bundle directory.
        bundle: String,
        /// Only open contradictions.
        #[arg(long)]
        open: bool,
        /// Treat contradictions resolved only by non-human actors as open.
        #[arg(long)]
        human_only: bool,
    },
    /// Generate AI-XF vocabularies (§9.3) of the bundle's types and rels, with definitions from
    /// ontology mappings, and point the manifest at them.
    Vocab {
        /// Bundle directory.
        bundle: String,
        /// Write vocab/types.json, vocab/rels.json and the manifest `vocabularies` key.
        #[arg(long)]
        write: bool,
        /// With --write: replace `vocabularies` the manifest already declares elsewhere.
        #[arg(long, requires = "write")]
        force: bool,
    },
    /// Curation health: link and contradiction counts, trust and confidence distributions, log ratios.
    Stats {
        /// Bundle directory.
        bundle: String,
    },
}

/// LinkML schema output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SchemaFormat {
    /// LinkML YAML source.
    Yaml,
    /// JSON Schema (2020-12).
    JsonSchema,
    /// SHACL shapes (Turtle).
    Shacl,
    /// OWL ontology (Turtle).
    Owl,
    /// Markdown documentation.
    Markdown,
    /// JSON-LD context (`{"@context": …}`) for the schema's classes and slots.
    JsonldContext,
}

/// LinkML commands.
#[derive(Debug, Subcommand)]
pub enum LinkmlCmd {
    /// Print a schema (`okf`, `aixf`, or a LinkML file) or a generated artifact.
    Schema {
        /// `okf`, `aixf` or a path to a LinkML YAML file.
        #[arg(default_value = "okf")]
        schema: String,
        /// Output format.
        #[arg(long, value_enum, default_value = "yaml")]
        format: SchemaFormat,
        /// Root class for JSON Schema.
        #[arg(long)]
        class: Option<String>,
    },
    /// List classes, slots and enums of a schema.
    Classes {
        /// `okf`, `aixf` or a path.
        #[arg(default_value = "okf")]
        schema: String,
    },
    /// Validate every concept's frontmatter against a LinkML schema.
    Validate {
        /// Bundle directory.
        bundle: String,
        /// `okf`, `aixf` or a path (default: `aixf` when the bundle has a manifest, else `okf`).
        #[arg(long)]
        schema: Option<String>,
    },
}

/// RDF serialisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RdfFormat {
    /// Turtle.
    Turtle,
    /// N-Triples.
    Ntriples,
    /// JSON-LD (`{"@context": …, "@graph": […]}`).
    Jsonld,
}

/// RDF commands.
#[derive(Debug, Subcommand)]
pub enum RdfCmd {
    /// Export the bundle's RDF projection (concepts, frontmatter via LinkML, links, typed edges).
    Export {
        /// Bundle directory.
        bundle: String,
        /// Serialisation.
        #[arg(long, value_enum, default_value = "turtle")]
        format: RdfFormat,
        /// Base IRI for concept IRIs.
        #[arg(long)]
        base: Option<String>,
        /// LinkML schema that maps frontmatter keys to properties: `okf`, `aixf` or a schema file
        /// path (default: `aixf` when the bundle has a manifest, else `okf`).
        #[arg(long, value_name = "SCHEMA")]
        linkml: Option<String>,
    },
}

/// SPARQL engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Engine {
    /// Oxigraph (SPARQL 1.1).
    Oxigraph,
    /// Grafeo (SPARQL 1.1 + SHACL).
    Grafeo,
}

/// `akb sparql`.
#[derive(Debug, Args)]
pub struct SparqlArgs {
    /// Bundle directory.
    pub bundle: String,
    /// SPARQL query text, or @path to read it from a file.
    pub query: String,
    /// Engine.
    #[arg(long, value_enum, default_value = "oxigraph")]
    pub engine: Engine,
    /// Base IRI for concept IRIs.
    #[arg(long)]
    pub base: Option<String>,
    /// LinkML schema that maps frontmatter keys to properties: `okf`, `aixf` or a schema file
    /// path (default: `aixf` when the bundle has a manifest, else `okf`).
    #[arg(long, value_name = "SCHEMA")]
    pub linkml: Option<String>,
    /// Also load the bundle's imported ontologies into the store.
    #[arg(long)]
    pub with_ontologies: bool,
}

/// `akb shacl`.
#[derive(Debug, Args)]
pub struct ShaclArgs {
    /// Bundle directory.
    pub bundle: String,
    /// Shapes in Turtle (default: generated from the LinkML schema).
    #[arg(long)]
    pub shapes: Option<String>,
    /// Base IRI for concept IRIs.
    #[arg(long)]
    pub base: Option<String>,
    /// LinkML schema that maps frontmatter keys to properties: `okf`, `aixf` or a schema file
    /// path (default: `aixf` when the bundle has a manifest, else `okf`).
    #[arg(long, value_name = "SCHEMA")]
    pub linkml: Option<String>,
    /// Exit 0 even when the data does not conform.
    #[arg(long)]
    pub exit_zero: bool,
}

/// Ontology export format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OntologyExport {
    /// SKOS concept scheme of types and tags.
    Skos,
    /// OWL classes for types, aligned to mapped ontology classes.
    Owl,
}

/// Help of `ontology import <source>`, naming every built-in.
fn import_source_help() -> String {
    format!(
        "File path or built-in name: {} (`akb ontology builtins` describes them)",
        akb_ontology::builtin::builtin_names()
    )
}

/// Ontology commands.
#[derive(Debug, Subcommand)]
pub enum OntologyCmd {
    /// List the registered ontologies and the type map.
    List {
        /// Bundle directory.
        bundle: String,
    },
    /// List the built-in ontologies `import` accepts by name, with their namespaces, licences
    /// and sources.
    Builtins,
    /// Register an ontology (Turtle, N-Triples or RDF/XML file, or a built-in name) under a prefix.
    Import {
        /// Bundle directory.
        bundle: String,
        /// File path or built-in name (see `akb ontology builtins`).
        #[arg(help = import_source_help())]
        source: String,
        /// Prefix to register it under.
        #[arg(long)]
        prefix: Option<String>,
        /// Namespace IRI (detected when omitted).
        #[arg(long)]
        iri: Option<String>,
    },
    /// Remove a registered ontology.
    Remove {
        /// Bundle directory.
        bundle: String,
        /// Prefix.
        prefix: String,
    },
    /// Show an ontology's metadata and term counts.
    Show {
        /// Bundle directory.
        bundle: String,
        /// Prefix.
        prefix: String,
    },
    /// List or search terms (classes and properties).
    Terms {
        /// Bundle directory.
        bundle: String,
        /// Restrict to one ontology prefix.
        #[arg(long)]
        prefix: Option<String>,
        /// Case-insensitive search over labels, IRIs and comments.
        #[arg(long)]
        search: Option<String>,
        /// Only classes.
        #[arg(long)]
        classes: bool,
        /// Maximum results.
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Map a concept type to an ontology class (CURIE or IRI).
    Map {
        /// Bundle directory.
        bundle: String,
        /// Concept type, as written in frontmatter.
        type_name: String,
        /// Class CURIE or IRI.
        class: String,
        /// Map even when no registered ontology defines the class, or the term is a property.
        #[arg(long)]
        force: bool,
    },
    /// Remove a type mapping.
    Unmap {
        /// Bundle directory.
        bundle: String,
        /// Concept type.
        type_name: String,
    },
    /// Suggest ontology classes for unmapped types by label similarity.
    Suggest {
        /// Bundle directory.
        bundle: String,
        /// Only this type.
        #[arg(long = "type")]
        type_name: Option<String>,
        /// Suggestions per type.
        #[arg(long, default_value_t = 5)]
        limit: usize,
    },
    /// Check coverage: unmapped types, unknown or deprecated classes, x-okf-class overrides.
    Check {
        /// Bundle directory.
        bundle: String,
    },
    /// Export the bundle's type and tag taxonomy.
    Export {
        /// Bundle directory.
        bundle: String,
        /// Format.
        #[arg(long, value_enum, default_value = "skos")]
        format: OntologyExport,
    },
    /// Compare two ontology files: added, removed, relabelled and deprecated terms.
    Diff {
        /// Old ontology file.
        old: String,
        /// New ontology file.
        new: String,
    },
}

/// `akb memory`: one bundle by path, or the scoped layers with `@` (`@` reads every layer;
/// `@session`, `@agent`, `@user`, `@global` name the layer a write goes to).
#[derive(Debug, Args)]
pub struct MemoryArgs {
    /// Scoped-layer options.
    #[command(flatten)]
    pub scope: ScopeArgs,
    /// Subcommand.
    #[command(subcommand)]
    pub cmd: MemoryCmd,
}

/// Options that locate the scoped memory layers (ADR 0001).
#[derive(Debug, Clone, Default, Args)]
pub struct ScopeArgs {
    /// Memory configuration file (memory.yaml) overlaid on the defaults.
    #[arg(long, global = true, env = "AKB_MEMORY_CONFIG")]
    pub memory_config: Option<String>,
    /// Stable agent name; keys the agent layer.
    #[arg(long, global = true, env = "AKB_AGENT")]
    pub agent: Option<String>,
    /// Session id; keys the session layer.
    #[arg(long, global = true, env = "AKB_SESSION")]
    pub session: Option<String>,
    /// Parent session id (subagents): readable, and a promote target.
    #[arg(long, global = true, env = "AKB_PARENT_SESSION")]
    pub parent_session: Option<String>,
    /// Read a harness hook's JSON payload from stdin: `session_id` (or `sessionId`) sets the
    /// session and `cwd` the working directory (Claude Code SessionStart/SessionEnd hooks).
    #[arg(long, global = true)]
    pub hook_stdin: bool,
}

/// Memory commands.
#[derive(Debug, Subcommand)]
pub enum MemoryCmd {
    /// Create the memory bundle if needed (AI-XF manifest, root index, log).
    Init {
        /// Memory bundle directory.
        bundle: String,
        /// Namespace for the AI-XF manifest.
        #[arg(long)]
        namespace: Option<String>,
    },
    /// Store a memory as a concept with provenance (writes a file and a log entry).
    Remember {
        /// Memory bundle directory.
        bundle: String,
        /// Title, ideally a falsifiable statement.
        #[arg(long)]
        title: String,
        /// Content (markdown). Use - to read stdin.
        #[arg(long)]
        content: String,
        /// Concept type.
        #[arg(long = "type", default_value = "Memory")]
        type_name: String,
        /// Tags (repeatable).
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// One-sentence description.
        #[arg(long)]
        description: Option<String>,
        /// Source URL or path (repeatable).
        #[arg(long = "source")]
        sources: Vec<String>,
        /// Typed link `rel:target` (repeatable), e.g. supports:other-memory.
        #[arg(long = "link")]
        links: Vec<String>,
        /// Stable id (default: derived from the title).
        #[arg(long)]
        id: Option<String>,
        /// Confidence: high, medium or low.
        #[arg(long)]
        confidence: Option<String>,
        /// Freshness deadline (RFC 3339 or YYYY-MM-DD).
        #[arg(long)]
        stale_after: Option<String>,
        /// Where the memory applies (repeatable), e.g. project:github.com/o/r, lang:rust.
        #[arg(long = "applies-to")]
        applies_to: Vec<String>,
        /// Agent scope: readable by agents configured with shared_agents (x-akb-shared).
        #[arg(long)]
        shared: bool,
        /// Actor writing the memory.
        #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb-memory/", env!("CARGO_PKG_VERSION")))]
        actor: String,
    },
    /// Ranked recall of current memories.
    Recall {
        /// Memory bundle directory.
        bundle: String,
        /// Query.
        query: String,
        /// Maximum results.
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Only this tag.
        #[arg(long)]
        tag: Option<String>,
        /// Include deprecated and tombstoned memories.
        #[arg(long)]
        all: bool,
        /// `@` only: these layers (repeatable).
        #[arg(long = "scope")]
        scopes: Vec<String>,
        /// `@` only: the caller's applicability (repeatable; default: the detected project; * for all).
        #[arg(long = "applies-to")]
        applies_to: Vec<String>,
        /// `@` only: also search archived sessions.
        #[arg(long)]
        archived: bool,
    },
    /// Read one memory.
    Get {
        /// Memory bundle directory.
        bundle: String,
        /// Memory id.
        id: String,
        /// With `@`: also look up an unqualified id in archived sessions.
        #[arg(long)]
        archived: bool,
    },
    /// Replace or append content (moves generated.at, so earlier verifications stop counting).
    Update {
        /// Memory bundle directory.
        bundle: String,
        /// Memory id.
        id: String,
        /// New content (replaces the body).
        #[arg(long, conflicts_with = "append")]
        content: Option<String>,
        /// Content to append.
        #[arg(long)]
        append: Option<String>,
        /// New title.
        #[arg(long)]
        title: Option<String>,
        /// Replace tags (repeatable).
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Actor.
        #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb-memory/", env!("CARGO_PKG_VERSION")))]
        actor: String,
        /// Fail with a conflict (exit 5) unless the memory's etag still equals this.
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Record a verification event (use a human:<id> actor for human review).
    Verify {
        /// Memory bundle directory.
        bundle: String,
        /// Memory id.
        id: String,
        /// Verifying actor.
        #[arg(long, env = "AKB_ACTOR")]
        by: String,
        /// Fail with a conflict (exit 5) unless the memory's etag still equals this.
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Add a typed relationship (with its body mirror link).
    Link {
        /// Memory bundle directory.
        bundle: String,
        /// Source memory id.
        from: String,
        /// Relationship (depends-on, supports, references, …).
        rel: String,
        /// Target id.
        to: String,
        /// One-line note.
        #[arg(long)]
        note: Option<String>,
        /// Actor.
        #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb-memory/", env!("CARGO_PKG_VERSION")))]
        actor: String,
        /// Fail with a conflict (exit 5) unless the memory's etag still equals this.
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Record an open contradiction between two memories.
    Contradict {
        /// Memory bundle directory.
        bundle: String,
        /// Memory id.
        a: String,
        /// Conflicting memory id.
        b: String,
        /// Explanation.
        #[arg(long)]
        note: Option<String>,
        /// Actor.
        #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb-memory/", env!("CARGO_PKG_VERSION")))]
        actor: String,
        /// Fail with a conflict (exit 5) unless the memory's etag still equals this.
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Resolve a contradiction.
    Resolve {
        /// Memory bundle directory.
        bundle: String,
        /// Memory id that declared the contradiction.
        a: String,
        /// The other memory id.
        b: String,
        /// superseded, reconciled or both-stand.
        #[arg(long, value_parser = ["superseded", "reconciled", "both-stand"])]
        outcome: String,
        /// Resolving actor.
        #[arg(long, env = "AKB_ACTOR")]
        by: String,
        /// Fail with a conflict (exit 5) unless the memory's etag still equals this.
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Retire a memory as a tombstone (never deletes the file).
    Forget {
        /// Memory bundle directory.
        bundle: String,
        /// Memory id.
        id: String,
        /// Why.
        #[arg(long)]
        reason: Option<String>,
        /// Successor memory id (superseded_by / merged-into).
        #[arg(long)]
        successor: Option<String>,
        /// The successor absorbed this memory (merged-into) rather than replacing it.
        #[arg(long)]
        merged: bool,
        /// Actor.
        #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb-memory/", env!("CARGO_PKG_VERSION")))]
        actor: String,
        /// Fail with a conflict (exit 5) unless the memory's etag still equals this.
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Markdown digest to inject into an agent's context (session start hooks).
    Context {
        /// Memory bundle directory.
        bundle: String,
        /// Focus query.
        #[arg(long)]
        query: Option<String>,
        /// Character budget.
        #[arg(long, default_value_t = 6000)]
        budget: usize,
        /// Print raw markdown instead of JSON.
        #[arg(long)]
        raw: bool,
        /// `@` only: these layers (repeatable).
        #[arg(long = "scope")]
        scopes: Vec<String>,
    },
    /// Memory health statistics.
    Stats {
        /// Memory bundle directory.
        bundle: String,
    },
    /// Move a memory to a broader layer (`@` only): copy with derived-from, tombstone the original.
    Promote {
        /// `@`.
        bundle: String,
        /// Memory ref.
        id: String,
        /// Target: agent, user, global or parent.
        #[arg(long)]
        to: String,
        /// Why.
        #[arg(long)]
        reason: Option<String>,
        /// Actor.
        #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb-memory/", env!("CARGO_PKG_VERSION")))]
        actor: String,
        /// Fail with a conflict (exit 5) unless the memory's etag still equals this.
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Session lifecycle.
    Session {
        /// Subcommand.
        #[command(subcommand)]
        cmd: SessionCmd,
    },
    /// The resolved scoped layers (scope, namespace, path, writable).
    Layers,
    /// Run the per-user memory daemon in the foreground (`akb mcp` starts it on demand).
    Serve {
        /// Exit after this many seconds with no connections.
        #[arg(long, default_value_t = 900)]
        idle_secs: u64,
        /// Archive a session this many seconds after its last connection closes.
        #[arg(long, default_value_t = 600)]
        session_grace_secs: u64,
        /// Never archive sessions automatically.
        #[arg(long)]
        keep_sessions: bool,
        /// How often to check layers for changes, in milliseconds.
        #[arg(long, default_value_t = 1000)]
        poll_ms: u64,
    },
    /// Inspect or stop the memory daemon.
    Daemon {
        /// Subcommand.
        #[command(subcommand)]
        cmd: DaemonCmd,
    },
    /// Check a memory setup (`@` for the scoped layers, or a bundle path): protocol, locks,
    /// git-ignore, leftover temp files, network filesystems, ids and the daemon.
    Doctor {
        /// `@` or a memory bundle directory.
        #[arg(default_value = "@")]
        bundle: String,
    },
    /// Print configuration that wires the memory into an agent harness (`@` for scoped layers).
    Install {
        /// Memory bundle directory.
        bundle: String,
        /// Harness.
        #[arg(long, value_parser = ["claude-code", "codex", "cursor", "gemini-cli", "pi", "generic"])]
        harness: String,
    },
}

/// `akb memory session`.
#[derive(Debug, Subcommand)]
pub enum SessionCmd {
    /// Archive the session layer (moved, never deleted) and list promotion candidates.
    End {
        /// Actor.
        #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb-memory/", env!("CARGO_PKG_VERSION")))]
        actor: String,
    },
}

/// `akb memory daemon`.
#[derive(Debug, Subcommand)]
pub enum DaemonCmd {
    /// Connections, sessions, cache and version of the running daemon.
    Status,
    /// Start the daemon in the background unless one is running, then print its status.
    Start,
    /// Ask the daemon to finish its connections and exit.
    Stop,
}

/// `akb mcp`.
#[derive(Debug, Args)]
pub struct McpArgs {
    /// Default bundle for tools that take no bundle argument.
    #[arg(long, env = "AKB_BUNDLE")]
    pub bundle: Option<String>,
    /// Memory bundle for memory_* tools (default: --bundle).
    #[arg(long, env = "AKB_MEMORY")]
    pub memory: Option<String>,
    /// Disable tools that write files.
    #[arg(long)]
    pub read_only: bool,
    /// Actor recorded by memory writes.
    #[arg(long, env = "AKB_ACTOR", default_value = concat!("akb-mcp/", env!("CARGO_PKG_VERSION")))]
    pub actor: String,
    /// Let tool calls record `human:` actors (verifications, resolutions). Off by default so an
    /// agent cannot mark its own work human-reviewed.
    #[arg(long)]
    pub allow_human_actor: bool,
    /// Allow tool arguments to name bundles and files outside --bundle/--memory.
    #[arg(long)]
    pub unrestricted: bool,
    /// Offer only these tools: comma-separated names, or prefixes ending in `*` (`okf_*`).
    #[arg(long, value_name = "TOOLS", value_delimiter = ',')]
    pub tools: Option<Vec<String>>,
    /// Never offer these tools (same patterns as --tools, and wins over it).
    #[arg(long, value_name = "TOOLS", value_delimiter = ',')]
    pub deny_tools: Vec<String>,
    /// Print the tool catalog as JSON and exit.
    #[arg(long)]
    pub list_tools: bool,
    /// Run one tool in this process and print its JSON result (or error envelope), then exit.
    /// Used by clients without MCP, such as the pi-akb-memory extension's CLI transport.
    #[arg(long, value_name = "TOOL")]
    pub call: Option<String>,
    /// Arguments for --call as a JSON object.
    #[arg(long, value_name = "JSON", default_value = "{}")]
    pub args: String,
    /// Print the resolved server configuration (what a proxy sends the daemon) and exit.
    #[arg(long)]
    pub print_config: bool,
    /// Serve the scoped layers (session, agent, user, global) to memory_* tools. Implied when
    /// neither --memory nor --bundle is given, or with --memory-config.
    #[arg(long)]
    pub scoped: bool,
    /// Scoped-layer options.
    #[command(flatten)]
    pub scope: ScopeArgs,
}

/// Registry flags shared by the OCI commands.
#[derive(Debug, Clone, Args)]
pub struct RegistryArgs {
    /// Default registry for `repository:tag` and `ai-xf://<namespace>` references
    /// (`host[:port]`, or an `http(s)://` URL).
    #[arg(long, env = "AKB_REGISTRY", value_name = "REGISTRY")]
    pub registry: Option<String>,
    /// Repository prefix of `ai-xf://<namespace>` references: `<prefix>/<namespace>`.
    #[arg(
        long,
        env = "AKB_REPO_PREFIX",
        default_value = "kb",
        value_name = "PREFIX"
    )]
    pub repo_prefix: String,
    /// Use plain HTTP (loopback registries always do). Credentials come from
    /// AKB_REGISTRY_TOKEN, or AKB_REGISTRY_USERNAME and AKB_REGISTRY_PASSWORD.
    #[arg(long)]
    pub insecure: bool,
}

/// `akb push`.
#[derive(Debug, Args)]
pub struct PushArgs {
    /// Bundle directory.
    pub bundle: String,
    /// `host[:port]/repository[:tag]`, `repository[:tag]` (with --registry) or
    /// `ai-xf://<namespace>[:tag]`.
    pub reference: String,
    /// Extra manifest annotation `key=value` (repeatable).
    #[arg(long = "annotation", value_name = "KEY=VALUE")]
    pub annotations: Vec<String>,
    /// Source commit recorded as org.opencontainers.image.revision.
    #[arg(long, value_name = "SHA")]
    pub revision: Option<String>,
    /// Source URL recorded as org.opencontainers.image.source.
    #[arg(long, value_name = "URL")]
    pub source: Option<String>,
    /// Digest algorithm of the layer and manifest (the manifest is pushed by digest with the
    /// tag as an OCI-Tag parameter unless sha256). sha256 suits registries that only accept
    /// sha256; the AI-XF content hash stays sha256 either way.
    #[arg(
        long,
        value_name = "ALGORITHM",
        default_value = "sha512",
        value_parser = ["sha256", "sha512"]
    )]
    pub digest_algorithm: String,
    /// After pushing, build the bundle's validation report (OKF, AI-XF, LinkML and SHACL
    /// findings, conformance level) and attach it to the pushed manifest as a referrer
    /// (application/vnd.akb.validation-report.v1+json).
    #[arg(long)]
    pub attach_report: bool,
    /// Registry flags.
    #[command(flatten)]
    pub registry: RegistryArgs,
}

/// `akb attach`.
#[derive(Debug, Args)]
pub struct AttachArgs {
    /// The subject: `host[:port]/repository[:tag][@digest]`, `repository[:tag]` or
    /// `ai-xf://<namespace>[:tag]`.
    pub reference: String,
    /// Files to attach, each one layer: `<file>[:<media type>]` (default media type
    /// application/vnd.oci.image.layer.v1.tar).
    #[arg(value_name = "FILE")]
    pub files: Vec<String>,
    /// The artifact's type, e.g. application/vnd.example.signature.
    #[arg(long, value_name = "TYPE")]
    pub artifact_type: String,
    /// Manifest annotation `key=value` (repeatable).
    #[arg(long = "annotation", value_name = "KEY=VALUE")]
    pub annotations: Vec<String>,
    /// Registry flags.
    #[command(flatten)]
    pub registry: RegistryArgs,
}

/// `akb discover`.
#[derive(Debug, Args)]
pub struct DiscoverArgs {
    /// The subject: `host[:port]/repository[:tag][@digest]`, `repository[:tag]` or
    /// `ai-xf://<namespace>[:tag]`.
    pub reference: String,
    /// Only referrers of this artifact type.
    #[arg(long, value_name = "TYPE")]
    pub artifact_type: Option<String>,
    /// Registry flags.
    #[command(flatten)]
    pub registry: RegistryArgs,
}

/// `akb pull`.
#[derive(Debug, Args)]
pub struct PullArgs {
    /// `host[:port]/repository[:tag][@digest]`, `repository[:tag]` or `ai-xf://<namespace>[:tag]`.
    pub reference: String,
    /// Destination directory (must be empty or missing unless --force).
    pub dir: String,
    /// Make an existing directory mirror the artifact: files are replaced and anything the
    /// artifact does not hold is removed (symlinks are removed, never followed); dot paths
    /// such as .git/ are kept. Refuses a destination that is a symlink or not a directory.
    #[arg(long)]
    pub force: bool,
    /// Registry flags.
    #[command(flatten)]
    pub registry: RegistryArgs,
}

/// `akb federation …`.
#[derive(Debug, Subcommand)]
pub enum FederationCmd {
    /// Pull every `source: oci` bundle of a federation manifest by digest into the pull cache
    /// (`.akb/oci/`), so `akb aixf resolve <manifest>` works offline.
    Pull {
        /// federation.ai-xf.yaml, or an akb-server URL (`http(s)://host/akb/v1/federation`).
        manifest: String,
        /// Directory that holds `.akb/oci/` (default: the manifest's directory; for a URL, the
        /// current directory, where the manifest is saved as federation.ai-xf.yaml).
        #[arg(long, value_name = "DIR")]
        cache: Option<String>,
        /// Refuse bundles without a verified validation report referrer
        /// (application/vnd.akb.validation-report.v1+json) describing their digest.
        #[arg(long)]
        require_report: bool,
        /// With --require-report: refuse bundles whose report has more errors than this.
        #[arg(long, value_name = "N", requires = "require_report")]
        max_errors: Option<usize>,
        /// With --require-report: refuse bundles whose report gives a lower AI-XF conformance
        /// level.
        #[arg(
            long,
            value_name = "LEVEL",
            requires = "require_report",
            value_parser = clap::value_parser!(u8).range(0..=3)
        )]
        min_level: Option<u8>,
        /// Registry flags.
        #[command(flatten)]
        registry: RegistryArgs,
    },
}

/// `akb prime`.
#[derive(Debug, Args)]
pub struct PrimeArgs {
    /// Knowledge bundle to describe (repeatable; default: the bundles found in the working
    /// directory, its subdirectories and the repository root).
    #[arg(long = "bundle")]
    pub bundles: Vec<String>,
    /// The --bundle directories stand in for discovery (a caller that discovers bundles
    /// itself): one that cannot be read is a warning, even when none can.
    #[arg(long, requires = "bundles")]
    pub bundle_optional: bool,
    /// Leave out the knowledge bundles: no discovery and no knowledge section.
    #[arg(long, conflicts_with = "bundles")]
    pub no_knowledge: bool,
    /// Leave this directory, and the bundles under it, out of the knowledge bundles (repeatable;
    /// applies to discovered bundles and to --bundle).
    #[arg(long = "exclude", value_name = "DIR")]
    pub exclude: Vec<String>,
    /// Focus: also list the concepts and memories most relevant to this.
    #[arg(long, short = 'q')]
    pub query: Option<String>,
    /// Character budget for the Markdown briefing.
    #[arg(long, default_value_t = 6000)]
    pub budget: usize,
    /// Items per list.
    #[arg(long, default_value_t = 5)]
    pub limit: usize,
    /// Leave out the scoped memory section.
    #[arg(long)]
    pub no_memory: bool,
    /// Print JSON instead of Markdown.
    #[arg(long)]
    pub json: bool,
    /// Scoped-layer options.
    #[command(flatten)]
    pub scope: ScopeArgs,
}

/// `akb get`.
#[derive(Debug, Args)]
pub struct GetArgs {
    /// `ai-xf://<namespace>/<id>` (or `<namespace>/<id>`).
    pub reference: String,
    /// Registry flags (--registry names the akb-server).
    #[command(flatten)]
    pub registry: RegistryArgs,
}
