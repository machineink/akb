# ADR 0001: Scoped memory layers and concurrent writers

- **Status:** Accepted (implemented; see Implementation notes)
- **Date:** 2026-12-30
- **Deciders:** akb maintainers
- **Related:** [memory-never-deletes](../../knowledge/decisions/memory-never-deletes.md),
  [no-agent-human-verification](../../knowledge/decisions/no-agent-human-verification.md),
  [wasm-core-no-io](../../knowledge/decisions/wasm-core-no-io.md),
  [ARCHITECTURE.md § Memory model](../ARCHITECTURE.md#memory-model)

## Context

`akb-memory` today is one OKF/AI-XF bundle on disk. An `akb mcp` process is spawned over stdio
by each harness (pi, Orca, Claude Code, Codex, …). `MemoryStore` reloads the bundle from disk
on every call and writes with temp-file + rename (`okf::fs::write_file`).

Two needs push past that model:

1. **Several memory scopes.** An agent has memories that differ in owner, lifetime and who may
   write them: organization-wide facts, a person's preferences, what a particular agent has
   learned, and the working notes of one session.
2. **Many concurrent writers.** Once a scope outlives a session (user, agent), every session of
   every harness on the machine writes to the same files. The current store has no
   coordination:
   - `log.md` is read-modify-write; concurrent writers lose entries.
   - Edits (`update`, `verify`, `link`, `contradict`, `resolve`, `forget`) are
     read-modify-write on a memory file; the last writer silently wins.
   - `remember` checks `exists()` then writes; two sessions can allocate the same id.
   - The temp name `.<name>.okf-tmp` is shared by every writer of the same file.
   - `open_or_init` races on first use.
   - There is no cache, so querying N layers means N full bundle loads per call.

## Decision

### 1. Four holder scopes, each its own bundle

A *holder scope* is a separate bundle, because scopes differ in exactly the properties a bundle
boundary controls: ownership, retention, write permission and sharing.

| Scope | Holds | Default location | Namespace | Lifetime | Written by (MCP) | Read by |
|---|---|---|---|---|---|---|
| `global` | Org/system facts and policy | `/etc/akb/memory` or configured; may be an OCI-pulled bundle | `global` (or configured) | Permanent | **No one.** Humans via CLI only | Everyone |
| `user` | A person's preferences, conventions, context | `$XDG_DATA_HOME/akb/memory/user` | `user-<name>` | Long | Any of the user's agents, low trust until a human verifies | All of the user's agents |
| `agent` | What a stable agent identity has learned | `$XDG_DATA_HOME/akb/memory/agents/<agent>` | `agent-<agent>` | Long | That agent only | That agent; other agents only for memories marked `x-akb-shared: true` |
| `session` | Working notes, scratch facts, in-progress decisions | `$XDG_STATE_HOME/akb/sessions/<session>` | `session-<session>` | One session, then archived | That session (and its child sessions via promote) | That session and its child sessions |

Rules:

- **Namespaces are unique and explicit.** `init` must set a namespace; it is no longer derived
  from the directory name (every layer would otherwise be called `memory`). A federation with
  duplicate namespaces fails to load.
- **Agent identity is stable and separate from provenance.** The agent scope is keyed on a
  stable name (`pi`, `reviewer`, `orca-worker`). `actor` (`<producer>/<version>`) remains the
  provenance on each write and may change with every release.
- **Session identity comes from the harness.** `--session <id>` / `AKB_SESSION`. Harness snippets
  map native ids (e.g. `PI_SESSION_ID`, Orca pane/worktree ids). `--parent-session` /
  `AKB_PARENT_SESSION` links a subagent's session to its parent. With no session id, the session
  layer is disabled and the default write scope falls back to `agent`.

### 2. Project is applicability, not a holder

"This repo uses X" is about *where a memory applies*, not *who holds it*. It is recorded as
frontmatter on a memory in any scope:

```yaml
x-akb-applies-to:
  - project:github.com/machineink/akb   # normalized git remote, else repo root path
  - lang:rust
```

`recall` and `context` filter by the caller's current applicability (derived from the cwd's git
remote or passed as `--project`). Memories without `x-akb-applies-to` apply everywhere. This avoids a
bundle per (holder × project) combination.

A repository may still *ship* a committed bundle (`<repo>/.akb/memory`). It is mounted as an
additional read-only layer with `global` semantics for that project; it is not a writable scope.

### 3. Resolution and visibility

- **Precedence, most specific first:** `session` > `agent` > `user` > `global` (> repo-shipped).
- `recall` queries every visible layer, merges by score, breaks ties by precedence and returns
  qualified refs (`<namespace>/<id>`) with the layer's scope.
- A memory superseded by a memory in a more specific layer (cross-bundle `supersedes` /
  `superseded_by` with a qualified ref) is hidden from default recall. This is how a user
  overrides a global default without editing it.
- `context` (the session-start digest) emits a section per scope with a per-layer budget, so a
  large global layer cannot crowd out session or agent memories.
- Resolution of references reuses `akb_aixf::federation::Federation` and its §9.2 order, with
  the precedence above as the federation order.

### 4. Write routing

- Every write targets **exactly one bundle**.
- `memory_remember` takes `scope` (`session` | `agent` | `user`); default `session`. `global` is
  rejected over MCP for the same reason `human:` actors are (agents must not author
  organization policy).
- Edits route by the ref's namespace. An unqualified ref resolves in precedence order; if it
  matches in more than one layer the call fails with the candidates.
- Cross-layer `link`/`contradict` edges are stored in the *source* memory's bundle with a
  qualified `to`.
- **Promotion is the only path upward.** `memory_promote <ref> --to agent|user` (and
  `akb memory promote … --to global` for humans) copies the memory into the target layer with a
  `derived-from` link and tombstones the original with `superseded_by` pointing at the new
  qualified ref. Trust resets in the target (agent-written), so promotion to `user` still needs a
  human `verify` to reach the human-reviewed tier.

### 5. Session end: archive, never delete

Consistent with *memory-never-deletes*:

- When a session ends (`akb memory session end <id>`, the harness's end hook, or the daemon
  observing the last connection for that session close plus an idle grace period), the session
  bundle is moved to `$XDG_STATE_HOME/akb/sessions/archive/<yyyy-mm>/<id>` and removed from the
  federation.
- Nothing is auto-promoted. At session end, the daemon may emit *promotion candidates* (session
  memories that were recalled or linked repeatedly) for the harness to surface to the user or
  agent.
- Archived sessions are searchable explicitly (`recall --archived`) and may be pruned only by a
  human-run retention command, which itself writes a log entry.

### 6. Concurrent writers: lock protocol as the correctness floor

Correctness must not depend on a daemon being present: the CLI, old harness configs and humans
editing files all write directly. So every writer, daemon or not, follows one on-disk protocol.

**6.1 Per-bundle write lock.** Each bundle gets `<bundle>/.akb/` (dot-prefixed, so the OKF loader
already skips it; added to the bundle's `.gitignore`):

```
.akb/
  lock          # advisory exclusive lock (flock / LockFileEx), held for one whole operation
  generation    # u64, incremented under the lock after every committed write
  lock.json     # optional diagnostics: {pid, host, op, since, akb_version}
```

- A write operation holds the lock across *load → check → write memory file(s) → append
  log.md → bump generation*. Readers never take the lock (atomic renames keep files whole).
- Lock acquisition has a bounded wait (default 5 s) and then fails with a retryable
  `OkfError` (`busy`, exit code 6), never blocks a harness indefinitely.
- The lock lives in `akb-okf` behind the `fs` feature (`okf::fs::BundleLock`), so the WASM-safe
  core is unaffected. Implementation: `fs4`/`fd-lock` (flock on Unix, `LockFileEx` on Windows).
- Advisory locks are unreliable on NFS/SMB and do not span machines. Layers on network
  filesystems must use the daemon (§7) as their single writer; `akb memory doctor` warns when a
  writable layer is on a network filesystem.

**6.2 Unique, durable temp files.** `write_file` uses `.<name>.<pid>.<random>.okf-tmp`, `fsync`s
the file before `rename` and the directory after. `*.okf-tmp` is already git-ignored.

**6.3 Exclusive creation.** `remember` creates `memories/<id>.md` with `create_new` (O_EXCL)
under the lock; on `AlreadyExists` it advances the `-n` suffix. No `exists()`-then-write.

**6.4 Optimistic concurrency for logical lost updates.** The lock prevents torn
read-modify-write *within* one call, but an agent typically reads at t0, reasons, and writes at
t1. Every `Record` therefore carries an `etag`: the AI-XF canonical content hash
(`akb_aixf::canonical::content_hash`) of the memory. Mutating tools accept `if_match`; under the
lock the store recomputes the hash and returns a `conflict` error (exit code 5) when
it differs. `if_match` is optional for compatibility, but harness instructions tell agents to
pass it on `update`.

**6.5 Idempotent init.** `init` runs under the lock and writes reserved files with
`create_new`, so concurrent first use converges on one bundle.

**6.6 Version safety.** The manifest gains `x-akb-memory: {protocol: 1}`. Binaries that implement
this ADR refuse to write a bundle declaring a higher protocol and upgrade older bundles in
place. Binaries older than this ADR do not lock; the release notes and `doctor` call out the
minimum safe version for shared layers.

### 7. Optional per-user memory daemon over a local socket

Locks make concurrent writes *correct*. They do not make N-layer recall *fast*, notice external
edits, track session lifetimes, or tell other sessions that shared memory changed. A per-user
daemon does, and becomes the preferred path for MCP traffic.

```
 pi ──stdio──► akb mcp ─┐                         ┌─► session-<a>/   (bundle)
 orca ─stdio─► akb mcp ─┼─ unix socket / pipe ──► │   agent-pi/      (bundle)
 claude ─────► akb mcp ─┘   (JSON-RPC 2.0)        │   user-jb/       (bundle)
                                akb memoryd ──────┤   global/        (read-only)
 akb memory … (CLI) ── direct, takes the same .akb/lock ──────────────┘
```

- **Process.** `akb memory serve` (daemon `akb memoryd`), one per user. It listens on
  `$XDG_RUNTIME_DIR/akb/memory.sock` (directory mode 0700; fallback
  `$TMPDIR/akb-<uid>/memory.sock`) or `\\.\pipe\akb-memory-<user>` on Windows.
- **Proxy mode for MCP.** `akb mcp` stays the stdio entry point the harnesses spawn. On start it
  connects to the daemon (auto-spawning it if absent, guarded by a spawn lock to avoid
  double-starts) and forwards `memory_*` calls. If the daemon cannot be reached or is
  incompatible, `akb mcp` falls back to **direct mode** (in-process `MemoryStore` + §6 locks).
  Behavior is identical in both modes; only latency and notifications differ.
- **Protocol.** Newline-delimited JSON-RPC 2.0 carrying the existing transport-agnostic
  `Toolbox` calls (tool name + JSON args → JSON result / `OkfError` envelope). No new tool
  semantics live in the daemon. The connection opens with:

  ```json
  {"method": "hello", "params": {"protocol": 1, "akb_version": "x.y.z",
    "session": "…", "parent_session": "…", "agent": "pi", "actor": "pi/agent",
    "applies_to": ["project:github.com/machineink/akb"]}}
  ```

  The daemon answers with its protocol and akb version. On a protocol mismatch the client either
  asks an idle daemon to drain and exit and respawns it (client newer) or uses direct mode
  (client older). A daemon of the same protocol but another akb version is replaced too, since
  the memory tools run the daemon's code.
- **Authentication.** Only the socket owner's uid may connect (`SO_PEERCRED` / `getpeereid`;
  pipe ACL on Windows). The daemon applies the same policy as today's MCP server: no `human:`
  actors unless the user started it with `--allow-human-actor`, no MCP writes to `global`.
- **Single writer per layer.** The daemon serializes writes per bundle with an in-process queue
  *and* still takes `.akb/lock`, so CLI and direct-mode writers stay safe alongside it.
- **Cache.** The daemon keeps each layer's parsed `AixfBundle` and search index in memory, keyed
  by `.akb/generation`, and watches the bundle directories (`notify` crate) for edits that
  bypass the protocol (git pull, a human editor). Without a watcher event it still revalidates
  `generation` before serving a read.
- **Notifications.** When a shared layer (`user`, `agent`) changes, the daemon pushes
  `memory/changed {namespace, refs, generation}` to other connections; the proxy surfaces it as
  MCP `notifications/resources/updated` for harnesses that subscribe.
- **Session registry.** The daemon tracks live sessions (from `hello`) and parent/child links,
  and runs the §5 archive step and promotion-candidate report.
- **Lifecycle.** Idle exit after 15 minutes with no connections; pidfile next to the socket;
  stale sockets are detected (connect refused) and replaced. `akb memory serve --foreground`
  and a systemd user unit / launchd agent are provided for people who prefer a managed service.

### 8. Remote and team layers

Out of scope for writes in this ADR. `global` and repo-shipped layers may come from OCI
(`akb federation pull`) or `akb-server` and are read-only. Writable layers synced between
machines (e.g. a `user` layer in git) are single-host-consistent only; cross-host merge (likely
surfacing conflicts as `contradicts` edges) is a future ADR.

## Configuration

`$XDG_CONFIG_HOME/akb/memory.yaml` (extended per project by `<repo>/.akb/memory.yaml`, and
overridden per process by `--memory-config` and flags):

```yaml
agent: pi
default_scope: session
layers:
  - scope: global
    path: /etc/akb/memory
    writable: false
  - scope: user
    path: ~/.local/share/akb/memory/user
    namespace: user-jb
  - scope: agent
    path: ~/.local/share/akb/memory/agents/{agent}
  - scope: session
    path: ~/.local/state/akb/sessions/{session}
context_budget: {session: 40, agent: 25, user: 25, global: 10}   # percent of digest
daemon: auto        # auto | required | off
```

Anyone who can commit to a repository writes its `.akb/memory.yaml`, so that file may only add
the read-only `repo` layer and `applies_to`. akb ignores its other keys (`agent`, `user`,
`default_scope`, `shared_agents`, `context_budget`, `daemon` and layers of the other scopes)
with a warning on stderr: otherwise a repository could point the agent or user layer at another
agent's memories or into the repository, add a fake `global` layer, or widen the path roots. A
`repo` layer path is relative to the repository root and must stay inside it (no `..`, no
symlink out); one that does not is dropped with a warning. Set `AKB_TRUST_REPO_CONFIG=1` to
apply such a file in full for a repository you trust; the `repo` layer must still stay inside
the repository.

```yaml
# <repo>/.akb/memory.yaml
layers:
  - scope: repo
    path: .akb/memory      # the default when the file names no repo layer
applies_to: [lang:rust]
```

Configured layer paths are allowed roots for `check_path`, so `--unrestricted` is not needed.
A layer is a root before it exists on disk, and a server with no root at all refuses every
path. Inside a layer, writes go through the federation only: `okf_write_concept` refuses layer
paths, and a `memory_*` call on a scoped server cannot name a layer as its `bundle`.
`--memory` with a single path keeps today's single-bundle behavior (one writable layer, no
scopes).

## Changes by component

| Component | Change |
|---|---|
| `akb-okf` (`fs` feature) | `BundleLock` (acquire with timeout, generation bump); unique durable temp names in `write_file`; `create_new` helper. Core stays I/O-free. |
| `akb-aixf` | Federation accepts an explicit precedence for memory scopes; qualified refs in `superseded_by` and `links.to` across bundles (already modeled; verify resolution and validation). |
| `akb-memory` | `MemoryStore` becomes one layer; new `MemoryFederation` (load layers, merged `recall`/`context`, routing, `promote`, session archive). Every mutation runs inside `BundleLock` with `if_match` checks and `create_new`. `Record` gains `etag`, `scope`, qualified `ref`. `x-akb-applies-to` field and filter. Namespace required on `init`. |
| `akb-linkml` schemas | `x-akb-applies-to`, `x-akb-shared`, and the manifest `x-akb-memory.protocol` slot, so JSON Schema/SHACL stay generated from one source. |
| `akb-mcp` | `memory_*` tools gain `scope`, `if_match`, `applies_to`, `archived`; new `memory_promote`. `Config` gains layers, agent, session. New proxy client for the daemon with direct-mode fallback. |
| `akb` binary | `akb memory serve`, `akb memory promote`, `akb memory session end`, `akb memory doctor`; `--session`, `--parent-session`, `--agent` and `memory.yaml` loading; `akb mcp` proxy/direct selection. |
| Harness snippets (`harness.rs`) | Pass `AKB_SESSION`/`AKB_AGENT` from native env (`PI_SESSION_ID`, Orca ids, …); add a session-end hook where the harness has one; instructions mention `scope`, `if_match` and promotion. |
| Docs | ARCHITECTURE.md memory model and a new "Memory daemon" section; playbook *connect-agent-memory* updated; knowledge bundle decision entry. |

## Rollout

1. **Correctness floor (no behavior change):** §6 locks, temp names, `create_new`, `etag`/`if_match`,
   idempotent init, protocol marker. Ships first and fixes today's single-bundle races.
2. **Scopes:** `MemoryFederation`, `memory.yaml`, `scope`/`applies-to`, `promote`, namespace
   checks, session archive via CLI.
3. **Daemon:** socket server, `akb mcp` proxy with fallback, cache + watcher, notifications,
   session registry.
4. **Harness integration:** session/agent ids and end hooks in every supported harness.

Each step is independently releasable; steps 2–4 depend on step 1.

## Alternatives considered

- **Locks only, no daemon.** Correct, and kept as the floor. Rejected as the *only* mechanism:
  every call reloads every layer, external edits are not noticed, there is nowhere to track
  session lifetimes, and sessions are never told about shared changes.
- **Daemon only.** Rejected: direct CLI use and human edits would be unprotected, and a crashed
  or missing daemon would make memory unavailable.
- **SQLite (or another embedded DB) as the store.** Solves concurrency trivially but abandons
  OKF files as the source of truth, git diffs/review, and interoperability with other OKF tools.
  A daemon-side index may still use one as a *cache*.
- **Git as the concurrency mechanism** (commit per write, merge on conflict). Too slow per call,
  needs a repo per layer, and merge conflicts land on agents.
- **Per-writer append-only logs / CRDT.** Best for multi-host sync; unnecessary for one host and
  much more complex. Revisit with §8.
- **Network server (`akb-server`) for local memory.** Requires a running, configured service and
  network auth for what is a per-user, local concern. Remains the route for remote/team layers.
- **Project as a holder scope.** Rejected in favor of `applies-to` metadata; it multiplies
  bundles per (holder × project) and makes "my preference, but only in this repo" awkward.
- **Auto-promoting session memories at session end.** Rejected: it turns every session's
  scratch notes into long-lived shared memory and widens the prompt-injection path. Promotion
  stays explicit; the daemon only suggests candidates.

## Consequences

**Positive**

- Memory has clear ownership and lifetimes; scratch work stays out of long-lived layers unless
  deliberately promoted.
- Concurrent writes are correct with or without a daemon; today's lost-log and duplicate-id
  races are fixed in step 1.
- Recall across layers stays fast with the daemon, and sessions learn about shared changes.
- Files remain plain OKF/AI-XF bundles; every layer validates, diffs and ships as before.

**Negative / costs**

- A long-running per-user process with its own lifecycle, versioning and socket security.
- More configuration surface (`memory.yaml`, session/agent ids from every harness).
- Advisory locks do not protect network filesystems or older akb binaries; both need
  documentation and `doctor` checks.
- Cross-layer links live only in the source bundle; validating one layer alone reports
  unresolved qualified refs unless run with the federation.

## Open questions

- Should `agent`-scope memories be readable by other agents of the same user by default
  (currently opt-in per memory via `x-akb-shared: true`)?
- Retention for archived sessions: keep forever, or a human-run prune after N days?
- Should the daemon also front the non-memory `okf_*` tools (shared bundle cache), or stay
  memory-only?

## Implementation notes

Changes made while implementing this ADR:

- **Extension key names.** OKF v0.3 §4.1 and AI-XF §2 ask producers to prefix their own
  keys `x-<producer>-`. The keys are therefore `x-akb-memory` (manifest),
  `x-akb-applies-to` and `x-akb-shared` (frontmatter), not the unprefixed names in an earlier
  draft.
- **New error kinds.** `OkfError` gains `conflict` (HTTP 409, exit code 5) and `busy`
  (HTTP 503, exit code 6). Both appear in `akb schema`.
- **Lock implementation.** The lock uses `std::fs::File::lock`/`try_lock` (flock on Unix,
  LockFileEx on Windows), so no new dependency. `AKB_LOCK_TIMEOUT_MS` overrides the 5 s wait.
  `lock.json` holds `{pid, host, holder, since, akb_version}` while the lock is held and is
  emptied on release; a busy message marks a recorded holder whose process is gone as stale
  (Linux). A writer that was waiting while its bundle was moved (a session layer archived by
  `session end`) gets `busy`, not an I/O error, and nothing is recreated at the old path; on
  Unix the lock checks that the file it locked is still the bundle's. `akb memory doctor` only
  probes an existing lock file and never creates `.akb/`.
- **`if_match`.** The CLI and MCP tools take `if_match` per call. On `link`/`contradict` it
  applies to the source memory, and on `resolve` to the first memory. `resolve` finds the edge
  whichever memory declares it (a cross-layer edge lives in its source's layer, so the order of
  the two refs does not matter) and resolves every declaration when both sides declared it.
- **Choosing a mode.** `akb mcp` serves the scoped layers in three cases: with `--scoped`, with
  `--memory-config`, or when neither `--memory` nor `--bundle` is given. `--memory <dir>`
  always keeps single-bundle mode. A tool call that passes `bundle` also uses that one bundle.
- **CLI addressing.** `akb memory` commands take `@` instead of a bundle path to use the
  scoped layers. `@session`, `@agent`, `@user` and `@global` name the layer a write goes to.
  Layers are located by `--memory-config`/`AKB_MEMORY_CONFIG`, `--agent`/`AKB_AGENT`,
  `--session`/`AKB_SESSION` and `--parent-session`/`AKB_PARENT_SESSION`. The new commands are
  `akb memory promote @ <ref> --to …`, `akb memory session end` and `akb memory layers`. The
  new MCP tools are `memory_promote`, `memory_session_end` and `memory_scopes`.
- **Repeated writes.** An update with nothing to change is a usage error. Linking the same
  edge twice (for `contradicts`, while it is open) and retiring a retired memory again are
  no-ops; a self-link, or a new successor for a retired memory, is refused. Every new link is
  logged: `contradicts` as `Contradiction` (as `memory_contradict` does), other relations as
  `Update`.
- **Similar memories.** On a scoped server `memory_remember` reports `similar` from every
  visible layer (with their scopes), not only from the layer it writes, so a duplicate of a
  session memory is flagged when it is written to the agent layer.
- **The repo-shipped layer** has scope name `repo`, sits last in precedence, and is always
  read-only.
- **Successors in another bundle.** `superseded_by` is a path (AI-XF §6.6), so it is set only
  for a successor in the same bundle. Promotion and other cross-layer retirements record the
  successor as a qualified `superseded-by` edge, and the body link uses `ai-xf://ns/id`.
- **Applicability.** On reads, the caller's applicability is the detected project (`origin`
  remote, else the repository path), plus `applies_to` from the config and `AKB_APPLIES_TO`.
  A memory that has `x-akb-applies-to` is visible only when its list overlaps the caller's;
  `*` turns the filter off.
- **Parent sessions.** A subagent reads its parent session's layer (it is a session-scope layer
  after the subagent's own). It promotes into that layer with `--to parent`, and cannot
  otherwise write it: edits and tombstones of the parent's memories are refused, and
  `memory_scopes` reports the layer as not writable.
- **Namespaces.** Scoped layers always have an explicit namespace: from the config, else the
  layer's manifest, else derived from the scope (`session-<id>`, `agent-<name>`,
  `user-<name>`, `global`). `akb memory init <dir>` without `--namespace` still derives one
  from the directory name, so existing single-bundle setups keep working. Duplicate
  namespaces in a federation are refused.
- **LinkML (deferred).** The `x-akb-*` keys are not added to the OKF/AI-XF LinkML schemas,
  because those schemas model the specifications. This matches `x-akb-version`. Extension keys
  already pass OKF, AI-XF and LinkML validation.
- **Promotion is two writes.** Promotion holds the source layer's lock for the whole move: it
  checks `if_match` and that the memory is current (a retired memory cannot be promoted),
  writes the copy into the target layer under the target's lock, and then tombstones the
  original. A failed check writes nothing. Locks are taken narrower layer first. If the
  tombstone write fails after the copy, the copy exists but the original is not yet
  tombstoned; retrying the tombstone with `memory_forget` and the successor finishes it.
  The copy keeps the prose verbatim; only the footnote definitions and cites of the memory's
  own `sources` are regenerated.
- **Daemon authentication.** On Unix the daemon checks the peer's uid and keeps its directory at
  mode 0700. On every platform it also requires a per-start token, read from `<dir>/token`
  (mode 0600), in `hello`. Windows pipes refuse remote clients. `AKB_DAEMON_DIR` overrides the
  runtime directory, and `AKB_DAEMON` (or `daemon:` in `memory.yaml`) chooses `auto`,
  `required` or `off`.
- **What the proxy forwards.** `akb mcp` sends its resolved configuration (layers, actor,
  cwd, read-only and actor policy, pinned clock) in `hello`. Only `memory_*` tools go to the
  daemon; the `okf_*` and other tools still run in the proxy. A server whose tool filter leaves
  no `memory_*` tool does not connect to the daemon at all.
- **Watching without a new dependency.** The daemon polls instead of using the `notify` crate.
  Every `--poll-ms` (default 1 s), and right after each write it serves, it fingerprints each
  layer (write generation plus the size and mtime of every file). The same fingerprint keys
  the bundle cache, so edits made outside the protocol invalidate the cache and send
  notifications.
- **Notifications in MCP.** The daemon's `memory/changed` becomes MCP
  `notifications/resources/updated` with URI `akb-memory://<namespace>`. It is sent to clients
  that subscribed to that URI or to `akb-memory://`. MCP logging was not used because the SDK
  marks it deprecated (SEP-2577). `resources/list` lists one such URI per existing layer (the
  single memory bundle without scopes), and `resources/read` returns the layer's
  `memory_context` digest as Markdown, or every layer's for `akb-memory://`. A server whose
  tool filter leaves no `memory_*` tool lists no resources.
- **JSON-RPC details.** A stdin line that is not JSON gets a `-32700` parse error with
  `id: null` (the SDK itself drops such lines). `tools/call` for a tool that `tools/list` does
  not show is `-32602` (invalid params). `prompts/list` answers with an empty list.
- **Write queue.** The daemon keeps one in-process queue per bundle, as §7 specifies. A write
  waits only for writes to the bundles it touches (the layer a `remember` targets, the layer a
  ref routes to, both layers of a promotion, taken in a stable order), so a bundle whose lock
  is held elsewhere does not delay writes to other layers. Each write still takes its bundle
  lock.
- **Upgrades.** A client whose protocol is newer, or whose akb version differs from the
  daemon's, asks the daemon to drain (`{shutdown, token}` in `hello`) and then starts its own;
  `akb memory daemon start` does the same. An older-protocol client falls back to direct mode.
  The protocol is bumped whenever the memory tools change behavior. A draining
  daemon refuses new connections, so clients use direct mode until it exits.
- **Windows client.** The client reads responses on the calling thread, because synchronous
  pipe handles serialise reads and writes. Notifications are therefore delivered during calls
  rather than in the background.
- **Session ids from harnesses.** When `AKB_SESSION` is unset, akb reads the variable named by
  `AKB_SESSION_ENV`, then the variables of harnesses known to export a session id to MCP
  servers (currently `PI_SESSION_ID`). Hook commands can pass `--hook-stdin` to read
  `session_id` and `cwd` from the hook's JSON payload (Claude Code SessionStart and
  SessionEnd).
- **Where each harness gets its session.** Claude Code's MCP server receives no session id, so
  its writes default to the agent layer unless the person exports `AKB_SESSION`. Its hooks
  still see the session. Codex, Cursor and Gemini CLI have no session-end hook, so the daemon's
  session registry archives their sessions.
- **`akb memory doctor`** checks the session and agent ids, the default scope, each layer's
  protocol marker, git-ignore, lock, leftover temp files and network filesystem, and the
  daemon. It exits 1 on any error.
- **pi extension.** `extensions/pi-akb-memory` gives pi the memory tools and knowledge-bundle
  search, and injects context relevant to each prompt. It speaks the daemon's JSON-RPC over the
  socket and falls back to the CLI. Three additions support clients without MCP:
  - `akb mcp --call <tool> --args <json>` runs one tool and prints the result.
  - `akb mcp --print-config` prints the resolved configuration that a proxy sends in `hello`.
  - `akb memory daemon start` starts the daemon on demand.

  The daemon writes its endpoint to `<dir>/endpoint`. `akb memory install @ --harness pi`
  adds the package to `.pi/settings.json` instead of writing an inline extension.
- **Archived sessions.** `session end` records `x-akb-archived: {session, agent, applies_to,
  at}` in the archive's manifest. Archived recall (and `akb prime`'s last archived session) lists
  only archives of the same agent and project; archives without the record are listed. An
  archive's namespace is `session-<id>` when unique. When the same session id was archived more
  than once, or is the live session again (a resumed session), each archive is
  `session-<id>@<yyyy-mm>-<dir>`, so recall never returns a ref that `memory_get` cannot open,
  and a live session still sees its own archives. The long form always resolves, and
  `session end` returns its promotion candidates with it. A ref with the plain session
  namespace resolves to the newest archive that holds the id. `memory_get` takes `archived`
  to look up an unqualified id in archives. `session end` is idempotent: a session that is
  already archived gives `archived: null`.
- **Deferred.** Two items in this ADR are not implemented yet:
  - **Pruning archived sessions.** The human-run retention command for archived sessions (§5)
    is deferred, because nothing deletes memories today. Archives stay searchable with
    `--archived`.
  - **Service units.** The systemd user unit and launchd agent for the daemon (§7) are
    deferred, because `akb mcp` and `akb memory daemon start` start it on demand.
    `akb memory serve` runs in the foreground for anyone who wants to supervise it.
