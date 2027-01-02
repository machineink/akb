// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The per-user memory daemon (ADR 0001 §7): `akb memory serve`.
//!
//! It serves `memory_*` tool calls to `akb mcp` proxies over a same-user local socket (named pipe
//! on Windows) and adds what direct mode cannot:
//!
//! - **Cache.** Parsed bundles are cached per layer and revalidated by fingerprint
//!   ([`akb_memory::cache`]), so recall across several layers does not reparse every call.
//! - **Watching.** A poller fingerprints every layer the connections use. A change, whether
//!   made through the daemon or not (git pull, an editor), sends a `memory/changed`
//!   notification to the other connections.
//! - **Session registry.** It records the sessions of live connections. When a session's last
//!   connection closes, it archives that session after a grace period (`--session-grace-secs`).
//! - **Lifecycle.** It exits after `--idle-secs` with no connections, replaces stale sockets,
//!   and exits at once if another daemon already answers.
//!
//! Correctness never depends on the daemon. Writes are serialised in process and still take
//! the bundle lock, so CLI and direct-mode writers stay safe alongside it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::remote::{
    ERR_AUTH, ERR_PROTOCOL, ERR_TOOL, PROTOCOL, create_private_dir, endpoint, is_running,
    random_hex, write_private,
};
use crate::tools::{Config, Toolbox};

/// Daemon options.
#[derive(Debug, Clone)]
pub struct ServeOptions {
    /// Runtime directory (socket, token, pidfile).
    pub dir: PathBuf,
    /// Exit after this long with no connections.
    pub idle: Duration,
    /// Archive a session this long after its last connection closes; `None` never.
    pub session_grace: Option<Duration>,
    /// How often to poll layers for changes.
    pub poll: Duration,
}

struct Conn {
    tx: UnboundedSender<String>,
    session: Option<String>,
}

struct Session {
    conns: usize,
    closed_at: Option<Instant>,
    config: Config,
}

#[derive(Default)]
struct State {
    conns: Mutex<HashMap<u64, Conn>>,
    sessions: Mutex<HashMap<String, Session>>,
    /// Layer path → (fingerprint, generation).
    watched: Mutex<HashMap<PathBuf, (u64, u64)>>,
    last_active: Mutex<Option<Instant>>,
    draining: std::sync::atomic::AtomicBool,
    next_id: AtomicU64,
    /// In-process write queues, one per bundle (ADR 0001 §7): writes to one bundle run one at a
    /// time (each also takes the bundle lock), and never wait for writes to other bundles.
    queues: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

impl State {
    /// The write queue of each bundle in `paths`, in a stable order (so that writes touching two
    /// bundles, such as a promotion, cannot deadlock).
    fn queues_for(&self, mut paths: Vec<PathBuf>) -> Vec<Arc<Mutex<()>>> {
        paths.sort();
        paths.dedup();
        let mut q = self.queues.lock().unwrap();
        paths
            .into_iter()
            .map(|p| Arc::clone(q.entry(p).or_default()))
            .collect()
    }

    fn touch(&self) {
        *self.last_active.lock().unwrap() = Some(Instant::now());
    }

    fn broadcast(&self, except: Option<u64>, msg: &Value) {
        let line = msg.to_string();
        for (id, c) in self.conns.lock().unwrap().iter() {
            if Some(*id) != except {
                let _ = c.tx.send(line.clone());
            }
        }
    }

    fn watch(&self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut w = self.watched.lock().unwrap();
        for p in paths {
            w.entry(p.clone()).or_insert_with(|| {
                (
                    akb_memory::cache::fingerprint(&p),
                    akb_okf::fs::generation(&p),
                )
            });
        }
    }

    /// Re-fingerprint watched layers; notify every connection but `except` of changes.
    fn poll_changes(&self, except: Option<u64>) {
        let paths: Vec<PathBuf> = self.watched.lock().unwrap().keys().cloned().collect();
        for p in paths {
            // A directory without `index.md` is a layer still being created. Leave its recorded
            // fingerprint alone, so the poll after it is complete announces it.
            if p.is_dir() && !p.join("index.md").exists() {
                continue;
            }
            let fp = akb_memory::cache::fingerprint(&p);
            let g = akb_okf::fs::generation(&p);
            let changed = {
                let mut w = self.watched.lock().unwrap();
                match w.get(&p) {
                    Some((old, _)) if *old == fp => false,
                    _ => {
                        w.insert(p.clone(), (fp, g));
                        true
                    }
                }
            };
            if changed {
                let ns = akb_memory::MemoryStore::open(&p, "akb-daemon")
                    .ok()
                    .filter(|s| s.root().join("index.md").exists())
                    .map(|s| s.namespace());
                self.broadcast(
                    except,
                    &json!({"jsonrpc": "2.0", "method": "memory/changed", "params": {
                        "path": p.display().to_string(), "namespace": ns, "generation": g}}),
                );
            }
        }
    }
}

/// Layer paths a connection's configuration uses.
fn layer_paths(cfg: &Config) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [&cfg.memory, &cfg.bundle]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    if let Some(sc) = &cfg.scopes {
        let cwd = cfg.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
        if let Ok(f) =
            akb_memory::federation::MemoryFederation::open(sc.clone(), "akb-daemon", &cwd)
        {
            v.extend(f.layers.into_iter().map(|l| l.path));
        }
    }
    v
}

/// Our uid (Unix), to compare with peers.
#[cfg(unix)]
fn uid(dir: &Path) -> std::io::Result<u32> {
    crate::remote::my_uid(dir)
}

enum Listener {
    #[cfg(unix)]
    Unix(tokio::net::UnixListener, u32),
    #[cfg(windows)]
    Pipe(String, tokio::net::windows::named_pipe::NamedPipeServer),
}

type Io = (
    Box<dyn tokio::io::AsyncRead + Unpin + Send>,
    Box<dyn tokio::io::AsyncWrite + Unpin + Send>,
);

impl Listener {
    fn bind(dir: &Path) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            let l = tokio::net::UnixListener::bind(endpoint(dir))?;
            Ok(Listener::Unix(l, uid(dir)?))
        }
        #[cfg(windows)]
        {
            let name = endpoint(dir).display().to_string();
            let first = tokio::net::windows::named_pipe::ServerOptions::new()
                .first_pipe_instance(true)
                .reject_remote_clients(true)
                .create(&name)?;
            Ok(Listener::Pipe(name, first))
        }
    }

    /// Accept a connection; `Err` for peers owned by another user (Unix).
    async fn accept(&mut self) -> std::io::Result<Io> {
        match self {
            #[cfg(unix)]
            Listener::Unix(l, me) => {
                let (s, _) = l.accept().await?;
                let peer = s.peer_cred()?.uid();
                if peer != *me {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!("peer uid {peer} is not the daemon's user"),
                    ));
                }
                let (r, w) = s.into_split();
                Ok((Box::new(r), Box::new(w)))
            }
            #[cfg(windows)]
            Listener::Pipe(name, next) => {
                next.connect().await?;
                let fresh = tokio::net::windows::named_pipe::ServerOptions::new()
                    .reject_remote_clients(true)
                    .create(name.as_str())?;
                let conn = std::mem::replace(next, fresh);
                let (r, w) = tokio::io::split(conn);
                Ok((Box::new(r), Box::new(w)))
            }
        }
    }
}

/// Run the daemon until idle, drained, or the socket is taken over.
pub async fn serve(opts: ServeOptions) -> anyhow::Result<()> {
    create_private_dir(&opts.dir)?;
    if is_running(&opts.dir) {
        eprintln!(
            "akb memory daemon already running in {}",
            opts.dir.display()
        );
        return Ok(());
    }
    #[cfg(unix)]
    {
        // Stale socket: nothing answered, so remove it.
        let _ = std::fs::remove_file(endpoint(&opts.dir));
    }
    akb_memory::cache::enable(true);
    let token = random_hex();
    let mut listener = Listener::bind(&opts.dir)?;
    write_private(&opts.dir.join("token"), &format!("{token}\n"))?;
    // Clients in other languages read the endpoint instead of deriving it.
    write_private(
        &opts.dir.join("endpoint"),
        &format!("{}\n", endpoint(&opts.dir).display()),
    )?;
    write_private(
        &opts.dir.join("daemon.pid"),
        &format!("{}\n", std::process::id()),
    )?;
    let token = Arc::new(token);
    let state = Arc::new(State::default());
    state.touch();
    let mut tick = tokio::time::interval(opts.poll);
    loop {
        tokio::select! {
            r = listener.accept() => {
                match r {
                    Ok((rd, wr)) => {
                        if state.draining.load(Ordering::SeqCst) {
                            continue;
                        }
                        let (st, tk) = (Arc::clone(&state), Arc::clone(&token));
                        tokio::spawn(async move { handle(st, tk, rd, wr).await });
                    }
                    Err(e) => eprintln!("akb memory daemon: {e}"),
                }
            }
            _ = tick.tick() => {
                let st = Arc::clone(&state);
                let grace = opts.session_grace;
                let _ = tokio::task::spawn_blocking(move || {
                    st.poll_changes(None);
                    if let Some(g) = grace {
                        end_idle_sessions(&st, g);
                    }
                }).await;
                let n = state.conns.lock().unwrap().len();
                let idle_for = state.last_active.lock().unwrap().map(|t| t.elapsed()).unwrap_or_default();
                if n == 0 && (state.draining.load(Ordering::SeqCst) || idle_for >= opts.idle) {
                    break;
                }
            }
        }
    }
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(endpoint(&opts.dir));
    }
    let _ = std::fs::remove_file(opts.dir.join("daemon.pid"));
    Ok(())
}

fn end_idle_sessions(st: &State, grace: Duration) {
    let due: Vec<(String, Config)> = {
        let mut s = st.sessions.lock().unwrap();
        let ids: Vec<String> = s
            .iter()
            .filter(|(_, x)| x.conns == 0 && x.closed_at.is_some_and(|t| t.elapsed() >= grace))
            .map(|(k, _)| k.clone())
            .collect();
        ids.into_iter()
            .filter_map(|k| s.remove(&k).map(|x| (k, x.config)))
            .collect()
    };
    for (id, cfg) in due {
        let Some(sc) = cfg.scopes.clone() else {
            continue;
        };
        let cwd = cfg.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
        let tb = Toolbox::new(cfg.clone());
        let queues = st.queues_for(write_targets(&tb, "memory_session_end", &Map::new()));
        let _g: Vec<_> = queues.iter().map(|q| q.lock().unwrap()).collect();
        match akb_memory::federation::MemoryFederation::open(sc, cfg.actor.clone(), &cwd)
            .and_then(|f| f.end_session(cfg.now.unwrap_or_else(akb_okf::Instant::now)))
        {
            Ok(v) => eprintln!("akb memory daemon: session {id} ended: {v}"),
            Err(e) => eprintln!("akb memory daemon: session {id}: {e}"),
        }
    }
}

async fn handle(
    st: Arc<State>,
    token: Arc<String>,
    rd: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
    mut wr: Box<dyn tokio::io::AsyncWrite + Unpin + Send>,
) {
    let mut lines = BufReader::new(rd).lines();
    let reply = |id: &Value, r: Result<Value, (i64, String, Value)>| -> String {
        match r {
            Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}).to_string(),
            Err((code, msg, data)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg, "data": data}}).to_string(),
        }
    };
    // Hello.
    let Ok(Some(first)) = lines.next_line().await else {
        return;
    };
    let hello: Value = serde_json::from_str(&first).unwrap_or(Value::Null);
    let hid = hello["id"].clone();
    let p = &hello["params"];
    // A newer client replacing this daemon: `{shutdown: true, token}` drains it without a
    // protocol match.
    if p["shutdown"] == true && p["token"].as_str() == Some(token.as_str()) {
        st.draining.store(true, Ordering::SeqCst);
        let _ = wr
            .write_all(format!("{}\n", reply(&hid, Ok(json!({"draining": true})))).as_bytes())
            .await;
        return;
    }
    let fail = if hello["method"] != "hello" {
        Some((ERR_AUTH, "expected hello".to_string(), Value::Null))
    } else if p["token"].as_str() != Some(token.as_str()) {
        Some((ERR_AUTH, "bad token".to_string(), Value::Null))
    } else if p["protocol"].as_u64() != Some(PROTOCOL) {
        Some((
            ERR_PROTOCOL,
            "protocol mismatch".to_string(),
            json!({"protocol": PROTOCOL, "akb_version": env!("CARGO_PKG_VERSION")}),
        ))
    } else {
        None
    };
    if let Some(f) = fail {
        let _ = wr
            .write_all(format!("{}\n", reply(&hid, Err(f))).as_bytes())
            .await;
        return;
    }
    let cfg: Config = serde_json::from_value(p["config"].clone()).unwrap_or_default();
    let session = cfg.scopes.as_ref().and_then(|s| s.session.clone());
    let paths = layer_paths(&cfg);
    st.watch(paths);
    let tb = Arc::new(Toolbox::new(cfg.clone()));
    let id = st.next_id.fetch_add(1, Ordering::SeqCst);
    let (tx, mut rx) = unbounded_channel::<String>();
    st.conns.lock().unwrap().insert(
        id,
        Conn {
            tx: tx.clone(),
            session: session.clone(),
        },
    );
    if let Some(s) = &session {
        let mut ss = st.sessions.lock().unwrap();
        let e = ss.entry(s.clone()).or_insert_with(|| Session {
            conns: 0,
            closed_at: None,
            config: cfg.clone(),
        });
        e.conns += 1;
        e.closed_at = None;
    }
    st.touch();
    let _ = tx.send(reply(
        &hid,
        Ok(json!({"protocol": PROTOCOL, "akb_version": env!("CARGO_PKG_VERSION"), "pid": std::process::id()})),
    ));
    let writer = tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            if wr.write_all(format!("{line}\n").as_bytes()).await.is_err() {
                break;
            }
            let _ = wr.flush().await;
        }
    });
    while let Ok(Some(line)) = lines.next_line().await {
        st.touch();
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => {
                let _ = tx.send(reply(
                    &Value::Null,
                    Err((-32700, "parse error".into(), Value::Null)),
                ));
                continue;
            }
        };
        let rid = msg["id"].clone();
        let params = msg["params"].clone();
        let r = match msg["method"].as_str() {
            Some("call") => {
                let (tb, st2) = (Arc::clone(&tb), Arc::clone(&st));
                tokio::task::spawn_blocking(move || call(&st2, &tb, id, &params))
                    .await
                    .unwrap_or_else(|e| Err((ERR_TOOL, e.to_string(), Value::Null)))
            }
            Some("status") => Ok(status(&st)),
            Some("shutdown") => {
                st.draining.store(true, Ordering::SeqCst);
                Ok(json!({"draining": true}))
            }
            _ => Err((-32601, "method not found".into(), Value::Null)),
        };
        let _ = tx.send(reply(&rid, r));
    }
    st.conns.lock().unwrap().remove(&id);
    if let Some(s) = &session
        && let Some(e) = st.sessions.lock().unwrap().get_mut(s)
    {
        e.conns = e.conns.saturating_sub(1);
        if e.conns == 0 {
            e.closed_at = Some(Instant::now());
        }
    }
    st.touch();
    drop(tx);
    let _ = writer.await;
}

fn call(
    st: &State,
    tb: &Toolbox,
    conn: u64,
    params: &Value,
) -> Result<Value, (i64, String, Value)> {
    let tool = params["tool"].as_str().unwrap_or_default().to_string();
    if !tool.starts_with("memory_") {
        return Err((
            ERR_TOOL,
            format!("{tool}: the daemon serves memory_* tools"),
            Value::Null,
        ));
    }
    let args: Map<String, Value> = params["args"].as_object().cloned().unwrap_or_default();
    let writes = tb
        .list()
        .iter()
        .find(|t| t.name == tool)
        .is_some_and(|t| !t.read_only);
    let r = if writes {
        let queues = st.queues_for(write_targets(tb, &tool, &args));
        let _g: Vec<_> = queues.iter().map(|q| q.lock().unwrap()).collect();
        tb.call_local(&tool, &args)
    } else {
        tb.call_local(&tool, &args)
    };
    if writes {
        // Re-watch (a write may create a layer) and tell the other connections.
        st.watch(layer_paths(&tb.config));
        st.poll_changes(Some(conn));
    }
    r.map_err(|e| (ERR_TOOL, e.message.clone(), e.envelope()))
}

/// The bundles a write tool call will write, as queue keys: the one `bundle` argument, else the
/// layers it routes to. Empty when the call cannot be routed (it then fails without writing).
fn write_targets(tb: &Toolbox, tool: &str, args: &Map<String, Value>) -> Vec<PathBuf> {
    use akb_memory::federation::Scope;
    let key = |p: &Path| {
        crate::tools::canonical_lenient(p)
            .ok()
            .flatten()
            .unwrap_or_else(|| p.to_path_buf())
    };
    let arg = |k: &str| crate::tools::s(args, k);
    let f = match tb.federation("akb-daemon") {
        Ok(Some(f)) if arg("bundle").is_none() => f,
        _ => {
            return tb
                .memory_path(args)
                .map(|p| vec![key(&p)])
                .unwrap_or_default();
        }
    };
    let routed = |k: &str| {
        arg(k)
            .and_then(|r| f.route(&r).ok())
            .map(|(l, _)| key(&l.path))
    };
    let layer = |scope: Option<Scope>, parent: bool| {
        let scope = scope.or_else(|| f.default_scope().ok())?;
        f.layers
            .iter()
            .find(|l| {
                if parent {
                    l.parent
                } else {
                    l.scope == scope && !l.parent && !l.shared_only
                }
            })
            .map(|l| key(&l.path))
    };
    let v = match tool {
        "memory_remember" => vec![layer(arg("scope").as_deref().and_then(Scope::parse), false)],
        "memory_update" | "memory_verify" | "memory_forget" => vec![routed("id")],
        "memory_link" => vec![routed("from")],
        "memory_contradict" => vec![routed("a")],
        "memory_resolve" => vec![routed("a"), routed("b")],
        "memory_promote" => {
            let to = arg("to").unwrap_or_default();
            vec![
                routed("id"),
                layer(Scope::parse(&to), to.trim() == "parent"),
            ]
        }
        "memory_session_end" => vec![layer(Some(Scope::Session), false)],
        // A write tool this list does not know: queue it behind every layer.
        _ => f.layers.iter().map(|l| Some(key(&l.path))).collect(),
    };
    v.into_iter().flatten().collect()
}

fn status(st: &State) -> Value {
    let (hits, misses) = akb_memory::cache::stats();
    let sessions: Vec<Value> = st
        .sessions
        .lock()
        .unwrap()
        .iter()
        .map(
            |(k, s)| json!({"session": k, "connections": s.conns, "closed": s.closed_at.is_some()}),
        )
        .collect();
    let anonymous = st
        .conns
        .lock()
        .unwrap()
        .values()
        .filter(|c| c.session.is_none())
        .count();
    json!({
        "pid": std::process::id(), "protocol": PROTOCOL, "akb_version": env!("CARGO_PKG_VERSION"),
        "connections": st.conns.lock().unwrap().len(),
        "sessions": sessions,
        "connections_without_session": anonymous,
        "watched": st.watched.lock().unwrap().len(),
        "cache": {"hits": hits, "misses": misses},
        "draining": st.draining.load(Ordering::SeqCst),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_bundle_does_not_delay_writes_to_another() {
        let d = tempfile::tempdir().unwrap();
        let st = Arc::new(State::default());
        let tb = |name: &str| {
            let p = d.path().join(name);
            akb_memory::MemoryStore::init(&p, Some(name), akb_okf::Instant::now()).unwrap();
            Arc::new(Toolbox::new(Config {
                memory: Some(p),
                actor: "t/1".into(),
                ..Config::default()
            }))
        };
        let (a, b) = (tb("a"), tb("b"));
        let remember = |title: &str| json!({"tool": "memory_remember", "args": {"title": title, "content": "x"}});
        // Someone outside the daemon holds bundle a's lock; a daemon write to a queues behind it.
        let held = akb_okf::fs::BundleLock::acquire(
            d.path().join("a"),
            "other writer",
            Duration::from_secs(5),
        )
        .unwrap();
        let waiting = {
            let (st, a, p) = (Arc::clone(&st), Arc::clone(&a), remember("Into a"));
            std::thread::spawn(move || call(&st, &a, 1, &p))
        };
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        call(&st, &b, 2, &remember("Into b")).unwrap();
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "a write to b waited {:?} for a's queue",
            start.elapsed()
        );
        drop(held);
        waiting.join().unwrap().unwrap();
    }

    #[test]
    fn a_new_layer_is_announced_once_complete_and_under_its_namespace() {
        let d = tempfile::tempdir().unwrap();
        let layer = d.path().join("user");
        let st = State::default();
        let (tx, mut rx) = unbounded_channel();
        st.conns
            .lock()
            .unwrap()
            .insert(1, Conn { tx, session: None });
        st.watch([layer.clone()]);

        // Half created: nothing to announce yet.
        std::fs::create_dir_all(layer.join("memories")).unwrap();
        st.poll_changes(None);
        std::fs::write(
            layer.join("manifest.ai-xf.yaml"),
            "ai-xf: \"0.6\"\nname: user-jb\nnamespace: user-jb\n",
        )
        .unwrap();
        st.poll_changes(None);
        assert!(rx.try_recv().is_err());

        std::fs::write(layer.join("index.md"), "# Memory\n").unwrap();
        st.poll_changes(None);
        let n: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(n["params"]["namespace"], "user-jb");

        // A removed layer is still announced.
        std::fs::remove_dir_all(&layer).unwrap();
        st.poll_changes(None);
        assert!(rx.try_recv().is_ok());
    }
}
