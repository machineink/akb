# Changelog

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
