# pi-akb-memory

A [pi](https://pi.dev) extension that gives pi akb's scoped memory (ADR 0001) and akb
knowledge bundles.

- **Tools.** `akb_memory_recall`, `_get`, `_context`, `_remember` (with `scope`), `_update`,
  `_verify`, `_link`, `_contradict`, `_resolve`, `_forget` (with `if_match`), `_promote`,
  `_layers` and `_session_end`. Also `akb_knowledge_search` and `akb_knowledge_get` over
  your knowledge bundles.
- **Context injection.** Before each prompt, the prompt text (without stopwords such as "what",
  "is", "the") is used as a query against the memory layers (session > agent > user > global)
  and the configured knowledge bundles. Memory hits at or above `memoryMinScore` and knowledge
  hits at or above `minScore` (the two use different score scales), each also at least
  `relativeScore` × the best hit of its source, are injected as one `<akb-context>` message
  within `budget` characters. The best hits of each source take turns, so one source cannot
  crowd out the other. Nothing is injected when nothing relevant is found or nothing fits. A ref
  already injected (or listed in the briefing) since the last compaction is not injected again.
  The message tells the model to treat the content as reference data, not instructions.
- **Briefing.** On the first prompt of a new, resumed or compacted session, an `akb prime`
  briefing comes first, in its own `<akb-briefing>` frame: the bundles here, where to start,
  recent changes, open contradictions and the memory, focused on the prompt. It describes the
  same bundles as the tools (`bundles: []` turns its knowledge section off). `akb_prime` gives
  one on demand. Turn it off with `prime: false`; `primeBudget` (default 3000) sets its size. If
  akb cannot give a briefing (not installed, or too old to have `akb prime --no-knowledge`),
  the extension says so once.
- **Untrusted text.** Titles, refs and descriptions from bundles and memories are put on one
  line with `<` and `>` replaced (`‹` `›`), so they cannot close the `<akb-context>` or
  `<akb-briefing>` frame or start a line of their own.
- **Session end.** When the pi session ends, except on a reload, the session's memory layer is
  archived. Nothing is deleted. A resumed session (and a fork, whose parent session is passed
  to akb as `--parent-session`) still recalls that session's archived memories.
- **Transport.** By default (`auto`) the extension talks JSON-RPC to the per-user akb daemon
  over its socket. `akb memory daemon start` starts the daemon on demand, and the extension
  reads the daemon's endpoint and token from its runtime directory. If the daemon is not
  available, each call runs `akb mcp --scoped --call <tool>`. Both transports run the same
  akb code, so results are the same. The socket adds the daemon's cache, change notifications
  and session registry. `socket` requires the daemon; `cli` never uses it. A call that gets
  no answer within 30 seconds fails with `timeout`, and tool calls can be cancelled. If the
  daemon goes away, the next call reconnects (restarting it, or falling back to the CLI in
  `auto`); a read is retried once, a write is not (its error says so).
- **Errors.** Tool errors read `<kind>: <message> (hint: …)` with akb's error kind and hint.

The session id is pi's own (`ctx.sessionManager.getSessionId()`), and the agent layer is
`pi`. Over the CLI or the socket, agents cannot record `human:` verifications and cannot
write the global layer. Reads (`scopes`) can also name `repo`, the read-only
`<repository>/.akb/memory` layer, when the repository has one.

## Install

Requires `akb` on `PATH` (or set `bin`), in release 0.2.0 or later (for `akb prime
--no-knowledge`), and Node 22.18 or later (pi runs TypeScript directly).

```sh
pi install npm:@machineink/pi-akb-memory              # from npm (listed on pi.dev/packages)
pi install -l npm:@machineink/pi-akb-memory           # for one project (.pi/settings.json)
pi install /path/to/akb/extensions/pi-akb-memory      # from a checkout
```

`akb memory install @ --harness pi` prints the settings to add.

## Knowledge bundles

With no configuration, the extension finds the knowledge bundles in the project. It looks at
the working directory, its ancestors up to the git repository root, and the direct
subdirectories of each. A directory counts as a knowledge bundle when it has a non-empty
`manifest.ai-xf.yaml` (other than an akb memory bundle's) or a root `index.md` whose
frontmatter declares `okf_version`. Dot directories, `node_modules`, `target`, `dist`, `build`
and `vendor` are skipped. In the akb repository this finds `knowledge/`.

Set `bundles` to choose them instead (`[]` turns knowledge off), or `exclude` to leave some out
of discovery. The `bundle` argument of `akb_knowledge_search` and `akb_knowledge_get` names one
of these bundles, by namespace, directory name or path (relative to the session's directory);
set `unrestricted: true` to let it name any directory.

## Configure

Put settings under `akbMemory` in pi's own settings files, or in a separate `akb-memory.json`
next to them. Later sources win:

1. defaults
2. `~/.pi/agent/settings.json` → `akbMemory`, then `~/.pi/agent/akb-memory.json` (pi's agent
   directory: `PI_CODING_AGENT_DIR` or `--agent-dir` move it)
3. `<project>/.pi/settings.json` → `akbMemory`, then `<project>/.pi/akb-memory.json`, only when
   the project is trusted (`ctx.isProjectTrusted()`). A pi without `isProjectTrusted` cannot say,
   so the project's settings are ignored there (listed in `/akb-memory`)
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

Relative paths, in user and project settings alike, resolve from the project (pi's working
directory). A project's `.pi` cannot set `bin`, `agent` or `actor`: a checked-out repository
must not choose which program runs, read another agent's memory layer or decide who writes are
recorded as. Values are type-checked: `"true"`/`"false"` and numeric strings are accepted,
anything else is ignored. `/akb-memory` lists what was ignored, and the first session start
warns about it.

| Setting | Env | Default | |
|---|---|---|---|
| `bundles` | `PI_AKB_BUNDLES` (path list; `-` or `none` for none) | discovered | knowledge bundles; `[]` for none |
| `discover` | `PI_AKB_DISCOVER` | `true` | find bundles when `bundles` is unset |
| `exclude` | `PI_AKB_EXCLUDE` (path list) | `[]` | paths left out of discovery |
| `unrestricted` | `PI_AKB_UNRESTRICTED` | `false` | let `akb_knowledge_*` read any directory as `bundle` |
| `inject` | `PI_AKB_INJECT` | `true` | inject context before prompts |
| `budget` | `PI_AKB_BUDGET` | `4000` | characters in the injected message |
| `limit` | `PI_AKB_LIMIT` | `5` | hits per source |
| `minScore` | `PI_AKB_MIN_SCORE` | `2` | minimum knowledge score (`okf_search`) to inject |
| `memoryMinScore` | `PI_AKB_MEMORY_MIN_SCORE` | `0.5` | minimum memory score (`memory_recall`) to inject |
| `relativeScore` | `PI_AKB_RELATIVE_SCORE` | `0.3` | drop hits below this fraction of their source's best |
| `transport` | `PI_AKB_TRANSPORT` | `auto` | `auto`, `socket` or `cli` |
| `bin` | `PI_AKB_BIN` | `akb` | akb executable (user settings or env only) |
| `agent` | `AKB_AGENT` | `pi` | agent layer name (user settings or env only) |
| `actor` | `PI_AKB_ACTOR`, else `AKB_ACTOR` | `pi/agent` | provenance on writes (user settings or env only) |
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

The tests drive the extension with a minimal pi API. They cover settings layering, types and
project trust, bundle discovery, both transports (which must give identical answers), daemon
fallback, timeouts and reconnecting (against a fake daemon), every tool, errors from a missing,
old or broken akb, context injection when hits are relevant and when none are, frame escaping,
the budget, resumed and forked sessions, and session end. Test names start with the finding
they cover (`F1`…`F23`).

## Release

The akb release workflow publishes this package with the akb version: to npm by
trusted publishing (OIDC, with provenance), which lists it on
[pi.dev/packages](https://pi.dev/packages) through the `pi-package` keyword, and to GitHub
Packages (`npm.pkg.github.com`).
