# Changelog

## [Unreleased]

- Needs an akb release after 0.1.0: the briefing passes `akb prime --no-knowledge` / `--bundle`,
  so `bundles: []`, `discover: false` and `exclude` apply to it too. Discovered bundles are
  passed with `--bundle-optional`, so one unreadable bundle does not drop the briefing.
- Security: bundle and memory text is put on one line with `<`/`>` replaced, and the briefing
  has its own `<akb-briefing>` frame. An untrusted project's `.pi` settings are ignored (also
  on a pi without `isProjectTrusted`, which cannot say), and no project can set `bin`, `agent`
  or `actor`. `akb_knowledge_*` only read the knowledge bundles
  (by namespace, name or path) unless `unrestricted` is set.
- `AKB_ACTOR` sets the actor (`PI_AKB_ACTOR` still wins); pi's agent directory
  (`PI_CODING_AGENT_DIR`) is honoured; relative user-level bundle paths resolve from the
  project.
- Daemon protocol 2, matching akb's: `akb memory daemon start` replaces a daemon of another
  akb build, so memory tools never run an older akb's code.
- The socket transport reconnects after the daemon dies, times out after 30 s, and honours the
  tool's abort signal.
- Errors: a missing or too old akb is named (and the automatic briefing warns once); non-JSON
  output is an error; one unreadable bundle no longer fails the others; tool errors include
  akb's kind and hint.
- Injection: stopwords (pure function words; not `it`, `us`, `can`, `will` or `no`) are dropped
  from the query; `memoryMinScore` (0.5) and `minScore`
  (knowledge, now 2) are separate, with a `relativeScore` cutoff; refs already in the
  conversation are not injected again; the budget is exact and no empty frame is injected.
- A resumed session recalls its own archived memories; a fork reads its parent's.
- Settings are type-checked and coerced (`"false"`, `"5"`); ignored values are listed in
  `/akb-memory`, which prints to stderr without a UI. `PI_AKB_BUNDLES=-` means none;
  `PI_AKB_EXCLUDE`.
- Schemas: integer `limit`/`budget` with akb's minimums, `scopes` (including `repo`) on
  `akb_memory_context`, `id` on `akb_memory_remember`.

## [0.1.0]

- `akb_memory_*` tools for akb's scoped memory (session, agent, user, global): recall, get,
  context, remember, update, verify, link, contradict, resolve, forget, promote, layers and
  session end, with `if_match` on edits.
- `akb_knowledge_search` and `akb_knowledge_get`. Knowledge bundles in the project (the
  working directory, its subdirectories and the repository root) are found automatically;
  `akbMemory.bundles` in `.pi/settings.json` chooses them instead.
- Context injection: before each prompt, relevant memory and knowledge are injected within a
  budget, and nothing is injected when nothing is relevant.
- Transport: the per-user akb daemon's socket, with the `akb` CLI as fallback.
- `akb_prime` and an automatic briefing on the first prompt of a new, resumed or compacted
  session.
- The session's memory layer is archived when pi exits.
