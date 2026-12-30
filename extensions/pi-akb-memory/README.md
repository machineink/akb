# pi-akb-memory

A [pi](https://pi.dev) extension that gives pi akb's scoped memory (ADR 0001) and akb
knowledge bundles.

- **Tools.** `akb_memory_recall`, `_get`, `_context`, `_remember` (with `scope`), `_update`,
  `_verify`, `_link`, `_contradict`, `_resolve`, `_forget` (with `if_match`), `_promote`,
  `_layers` and `_session_end`. Also `akb_knowledge_search` and `akb_knowledge_get` over
  your knowledge bundles.
- **Context injection.** Before each prompt, the prompt text is used as a query against the
  memory layers (session > agent > user > global) and the configured knowledge bundles.
  Hits at or above `minScore` are injected as one `<akb-context>` message within `budget`
  characters. Nothing is injected when nothing relevant is found. The message tells the model
  to treat the content as reference data, not instructions.
- **Session end.** When the pi session ends, except on a reload, the session's memory layer is
  archived. Nothing is deleted.
- **Transport.** By default (`auto`) the extension talks JSON-RPC to the per-user akb daemon
  over its socket. `akb memory daemon start` starts the daemon on demand, and the extension
  reads the daemon's endpoint and token from its runtime directory. If the daemon is not
  available, each call runs `akb mcp --scoped --call <tool>`. Both transports run the same
  akb code, so results are the same. The socket adds the daemon's cache, change notifications
  and session registry. `socket` requires the daemon; `cli` never uses it.

The session id is pi's own (`ctx.sessionManager.getSessionId()`), and the agent layer is
`pi`. Over the CLI or the socket, agents cannot record `human:` verifications and cannot
write the global layer.

## Install

Requires `akb` on `PATH` (or set `bin`) and Node 22.18 or later (pi runs TypeScript
directly).

```sh
pi install /path/to/akb/extensions/pi-akb-memory          # or: pi install -l … for one project
akb memory install @ --harness pi                         # prints the settings and config to add
```

## Configure

Settings are merged in this order, later winning: defaults, `~/.pi/agent/akb-memory.json`,
`<project>/.pi/akb-memory.json`, then environment variables.

| Setting | Env | Default | |
|---|---|---|---|
| `bin` | `PI_AKB_BIN` | `akb` | akb executable |
| `transport` | `PI_AKB_TRANSPORT` | `auto` | `auto`, `socket` or `cli` |
| `inject` | `PI_AKB_INJECT` | `true` | inject context before prompts |
| `budget` | `PI_AKB_BUDGET` | `4000` | characters in the injected message |
| `limit` | `PI_AKB_LIMIT` | `5` | hits per source |
| `minScore` | `PI_AKB_MIN_SCORE` | `0.5` | minimum relevance to inject |
| `bundles` | `PI_AKB_BUNDLES` (path-list) | `[]` | knowledge bundles; relative to the project |
| `agent` | `AKB_AGENT` | `pi` | agent layer name |
| `actor` | `PI_AKB_ACTOR` | `pi/agent` | provenance on writes |
| `endSession` | `PI_AKB_END_SESSION` | `true` | archive the session layer on exit |

The memory layers themselves come from akb's `memory.yaml` (`AKB_MEMORY_CONFIG`) and the
XDG directories, as for `akb mcp --scoped`. `/akb-memory` shows the transport, layers and
settings.

## Develop

```sh
cargo build -p akb                 # the tests run the real binary (PI_AKB_TEST_BIN overrides)
cd extensions/pi-akb-memory
npm install
npm run typecheck
npm test
```

The tests drive the extension with a minimal pi API. They cover both transports (which must
give identical answers), daemon fallback, every tool, context injection when hits are
relevant and when none are, the budget, and session end.
