# Architecture

```
                 ┌──────────────────────── okf (crates/cli) ────────────────────────┐
                 │  clap commands · JSON envelopes · `okf schema` from clap          │
                 └───────┬───────────┬────────────┬────────────┬───────────┬────────┘
                         │           │            │            │           │
                 ┌───────▼──┐ ┌──────▼─────┐ ┌────▼─────┐ ┌────▼─────┐ ┌───▼────────┐
                 │ mcp      │ │ memory     │ │ ontology │ │ rdf      │ │ wasm       │
                 │ toolbox  │ │ store +    │ │ registry │ │ project  │ │ bindings   │
                 │ + rmcp   │ │ harnesses  │ │ map/diff │ │ sparql   │ │ (js)       │
                 └───┬──────┘ └────┬───────┘ └────┬─────┘ │ shacl    │ └──┬─────────┘
                     │             │              │       └────┬─────┘    │
                     │             │              └──────┬─────┘          │
                     │             │                ┌────▼─────┐          │
                     │             │                │ linkml   │◄─────────┤   WASM-safe
                     │             │                │ schemas  │          │   ───────────
                     │             │                └────┬─────┘          │
                     │             │   ┌──────────┐      │                │
                     └─────────────┴──►│  aixf    │◄─────┼────────────────┤
                                       └────┬─────┘      │                │
                                       ┌────▼────────────▼────────────────▼┐
                                       │            okf (core)             │
                                       │ yaml · bundle · paths · model ·   │
                                       │ validate/rules · graph · search · │
                                       │ index · edit · authoring · sarif  │
                                       └───────────────────────────────────┘
```

## Layering rules

- **`rusalka-okf` is the only crate that knows OKF.** Everything else consumes its `Bundle`, `Concept`, `Frontmatter`, `Report` and `Finding` types.
- **WASM-safe crates do no I/O.** These are `rusalka-okf`, `rusalka-aixf` and `rusalka-linkml`. Filesystem access sits behind the `fs` feature, and the clock is always passed in as `Instant`. CI builds them for `wasm32-unknown-unknown`.
- **Extensions register rules into the core catalog.** They do this with `rules::register_extension_rules`, under rule-ID families such as `aixf/…`, `okf/linkml/…`, `okf/shacl/…` and `okf/ontology/…`. The result:
  - `okf schema rules` lists every rule.
  - `--promote` accepts any of them.
  - Every finding uses the same `Finding` shape and SARIF mapping.
- **Severities depend on the spec version.** Each `RuleDef` carries a v0.2 severity (the okfcli reference) and a v0.3 severity, and the bundle's declared `okf_version` selects which applies.
- **LinkML is the single source of truth for the frontmatter model.** These all come from `schemas/okf.linkml.yaml` and `schemas/aixf.linkml.yaml`:
  - JSON Schema
  - SHACL shapes
  - OWL
  - Markdown docs
  - the RDF projection of frontmatter

  The SHACL shapes therefore always match the projected data.
- **The MCP toolbox is transport-agnostic.** Each tool is JSON in, JSON out, and errors are `OkfError` envelopes. `rmcp` is just one adapter; the CLI tests drive it over real stdio.

## Data flow: `okf validate --aixf --linkml okf --shacl`

1. `fs::load` walks the bundle. It skips dot-paths and stops at symlinks that leave the root; with AI-XF it also stops at nested bundles.
2. `validate::validate` runs the OKF rules under the bundle's spec version.
3. `aixf::validate::validate` adds the `aixf/*` findings.
4. `linkml::validate_bundle` checks each concept's frontmatter against the schema class chosen by `type`.
5. `rdf::project_bundle` turns the bundle into RDF triples, and `ontology::enrich_projection` adds the mapped classes. `rdf::shacl::validate` then runs Grafeo with the shapes generated from LinkML. Results are mapped back to concept IDs through blank nodes.
6. Findings are merged and sorted. The output is a JSON report or SARIF, and the exit code follows the `--promote` and `--exit-zero` policy.

## Memory model

A memory is an OKF concept stored in `memories/<id>.md`:

| Frontmatter | Meaning |
|---|---|
| `type` (default `Memory`), `id`, `title`, `tags` | identity and classification (AI-XF §5.2) |
| `generated: {by: <agent actor>, at}` | provenance; moved on every content change |
| `verified: [{by, at}]` | appended by `verify`; only events after `generated.at` count |
| `sources` + `[^sN]` footnotes | per-claim attribution (OKF §5.1) |
| `provenance: {confidence, source}` | AI-XF §7.2 asserted signals |
| `links: [{rel, to, by, at, note, state?, resolved?}]` | typed edges with a body mirror under `## Related` (AI-XF §6.4) |
| `status`, `superseded_by`, `stale_after` | lifecycle; `forget` writes a tombstone and never deletes |

Writes are atomic: the store writes a temp file, then renames it. Edits to existing files are minimal-diff (`okf::edit`). Every move is logged in `log.md` with the AI-XF leading-word vocabulary, newest date first.
