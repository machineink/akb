# akb-memory

Agent memory backed by an OKF/AI-XF bundle.

- remember, recall, get, update, verify, link, contradict, resolve, forget (tombstones, never deletion)
- Provenance, derived trust (edits reset human review), AI-XF typed links with body mirrors
- Context digests for session-start hooks and configuration snippets for agent harnesses
- Scoped layers (session, agent, user, global) with merged recall, promotion and session archive (`federation`)
- Safe for concurrent writers: per-bundle lock, exclusive creation, etags with `if_match`, protocol marker; `cache` and `doctor` for the daemon and setup checks

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. Licensed under Apache-2.0.
