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
- **Briefing.** On the first prompt of a new, resumed or compacted session, an `akb prime`
  briefing comes first: the bundles here, where to start, recent changes, open contradictions
  and the memory, focused on the prompt. `akb_prime` gives one on demand. Turn it off with
  `prime: false`; `primeBudget` (default 3000) sets its size.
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
pi install npm:@machineink/pi-akb-memory              # from npm (listed on pi.dev/packages)
pi install -l npm:@machineink/pi-akb-memory           # for one project (.pi/settings.json)
pi install /path/to/akb/extensions/pi-akb-memory      # from a checkout
```

`akb memory install @ --harness pi` prints the settings to add.

## Knowledge bundles

With no configuration, the extension finds the knowledge bundles in the project. It looks at
the working directory, its direct subdirectories, the git repository root and the root's
direct subdirectories. A directory counts as a knowledge bundle when it has a
`manifest.ai-xf.yaml` (other than an akb memory bundle's) or a root `index.md` whose
frontmatter declares `okf_version`. Dot directories, `node_modules`, `target`, `dist`, `build`
and `vendor` are skipped. In the akb repository this finds `knowledge/`.

Set `bundles` to choose them instead (`[]` turns knowledge off), or `exclude` to leave some out
of discovery.

## Configure

Put settings under `akbMemory` in pi's own settings files, or in a separate `akb-memory.json`
next to them. Later sources win:

1. defaults
2. `~/.pi/agent/settings.json` → `akbMemory`, then `~/.pi/agent/akb-memory.json`
3. `<project>/.pi/settings.json` → `akbMemory`, then `<project>/.pi/akb-memory.json`
4. environment variables

```json
{
  "packages": ["npm:@machineink/pi-akb-memory"],
  "akbMemory": {
    "bundles": ["knowledge", "../shared-kb"],
    "budget": 3000,
    "minScore": 1
  }
}
```

Relative paths resolve from the project (the directory that holds `.pi/`). A project's `.pi`
cannot set `bin`: a checked-out repository must not choose which program runs.

| Setting | Env | Default | |
|---|---|---|---|
| `bundles` | `PI_AKB_BUNDLES` (path list) | discovered | knowledge bundles; `[]` for none |
| `discover` | `PI_AKB_DISCOVER` | `true` | find bundles when `bundles` is unset |
| `exclude` | | `[]` | paths left out of discovery |
| `inject` | `PI_AKB_INJECT` | `true` | inject context before prompts |
| `budget` | `PI_AKB_BUDGET` | `4000` | characters in the injected message |
| `limit` | `PI_AKB_LIMIT` | `5` | hits per source |
| `minScore` | `PI_AKB_MIN_SCORE` | `0.5` | minimum relevance to inject |
| `transport` | `PI_AKB_TRANSPORT` | `auto` | `auto`, `socket` or `cli` |
| `bin` | `PI_AKB_BIN` | `akb` | akb executable (user settings or env only) |
| `agent` | `AKB_AGENT` | `pi` | agent layer name |
| `actor` | `PI_AKB_ACTOR` | `pi/agent` | provenance on writes |
| `prime` | `PI_AKB_PRIME` | `true` | briefing on new, resumed or compacted sessions |
| `primeBudget` | `PI_AKB_PRIME_BUDGET` | `3000` | characters in the briefing |
| `endSession` | `PI_AKB_END_SESSION` | `true` | archive the session layer on exit |

The memory layers themselves come from akb's `memory.yaml` (`AKB_MEMORY_CONFIG`) and the
XDG directories, as for `akb mcp --scoped`. `/akb-memory` shows the transport, layers,
settings and where the bundles came from.

## Develop

```sh
cargo build -p akb                 # the tests run the real binary (PI_AKB_TEST_BIN overrides)
cd extensions/pi-akb-memory
npm install
npm run typecheck
npm test
```

The tests drive the extension with a minimal pi API. They cover settings layering and
bundle discovery, both transports (which must
give identical answers), daemon fallback, every tool, context injection when hits are
relevant and when none are, the budget, and session end.

## Release

The akb release workflow publishes this package with the akb version: to npm by
trusted publishing (OIDC, with provenance), which lists it on
[pi.dev/packages](https://pi.dev/packages) through the `pi-package` keyword, and to GitHub
Packages (`npm.pkg.github.com`).
