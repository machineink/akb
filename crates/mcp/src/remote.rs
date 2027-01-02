// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Client of the per-user memory daemon (ADR 0001 §7) and the pieces both ends share: the
//! runtime directory, the endpoint name, the access token and the wire protocol.
//!
//! The protocol is newline-delimited JSON-RPC 2.0. A connection opens with `hello`
//! (`protocol`, `akb_version`, `token`, the caller's [`Config`] and its session/agent), then
//! sends `call` requests (`{tool, args}` → the tool's JSON, or an error whose `data` is the
//! `OkfError` envelope). The daemon pushes `memory/changed` notifications.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akb_okf::envelope::{Kind, OkfError};
use serde_json::{Value, json};

use crate::tools::Config;

/// Wire protocol version. Bump it whenever the daemon's memory tools change behavior, so that
/// an upgraded client does not keep using a daemon that runs the old code. 2: the path guards,
/// strict arguments and `Config.now`.
pub const PROTOCOL: u64 = 2;

/// Whether a daemon's hello reply comes from another akb build than this one. Its `memory_*`
/// tools run that build's code, so `akb mcp` and `akb memory daemon start` replace it.
pub fn is_other_build(info: &Value) -> bool {
    info["akb_version"].as_str() != Some(env!("CARGO_PKG_VERSION"))
}

/// Ask the daemon in `dir` to drain and exit (it stops accepting connections at once), and wait
/// up to `wait` for its last connection to close.
pub fn replace_daemon(dir: &Path, wait: Duration) {
    if let Some(token) = read_token(dir) {
        let _ = RemoteClient::connect_raw(dir, json!({"shutdown": true, "token": token}));
    }
    let start = std::time::Instant::now();
    while is_running(dir) && start.elapsed() < wait {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// JSON-RPC error code: protocol versions differ (`data.protocol` is the daemon's).
pub const ERR_PROTOCOL: i64 = -32001;
/// JSON-RPC error code: authentication failed.
pub const ERR_AUTH: i64 = -32002;
/// JSON-RPC error code: a tool returned an `OkfError` (`data` is its envelope).
pub const ERR_TOOL: i64 = -32000;

fn user_name() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "user".into())
}

/// The daemon's runtime directory: `AKB_DAEMON_DIR`, else `$XDG_RUNTIME_DIR/akb`, else
/// `<tmp>/akb-<user>`. It holds the socket, the token, the pidfile and the spawn lock.
pub fn runtime_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("AKB_DAEMON_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(d).join("akb");
    }
    std::env::temp_dir().join(format!("akb-{}", user_name()))
}

/// The endpoint for a runtime directory: `<dir>/memory.sock` on Unix, a named pipe derived from
/// the directory on Windows.
pub fn endpoint(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        dir.hash(&mut h);
        PathBuf::from(format!(
            r"\\.\pipe\akb-memory-{}-{:x}",
            user_name(),
            h.finish()
        ))
    } else {
        dir.join("memory.sock")
    }
}

/// A random hex string (per-process randomly seeded SipHash keys, the clock and the pid).
pub fn random_hex() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..4u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// Read the daemon's access token (`<dir>/token`, readable only by the user).
pub fn read_token(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("token"))
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// Why a connection failed.
#[derive(Debug)]
pub enum ConnectError {
    /// No daemon is listening (or the runtime directory is unusable).
    Unavailable(String),
    /// The daemon speaks another protocol version.
    Incompatible {
        /// The daemon's protocol.
        protocol: u64,
        /// The daemon's akb version.
        akb_version: String,
    },
    /// The daemon refused the hello (bad token, wrong user).
    Rejected(String),
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectError::Unavailable(m) => write!(f, "memory daemon unavailable: {m}"),
            ConnectError::Incompatible {
                protocol,
                akb_version,
            } => write!(
                f,
                "memory daemon speaks protocol {protocol} (akb {akb_version}); this client speaks {PROTOCOL}"
            ),
            ConnectError::Rejected(m) => write!(f, "memory daemon refused the connection: {m}"),
        }
    }
}

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Stream = std::fs::File;

fn open_stream(dir: &Path) -> std::io::Result<Stream> {
    #[cfg(unix)]
    {
        std::os::unix::net::UnixStream::connect(endpoint(dir))
    }
    #[cfg(windows)]
    {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(endpoint(dir))
    }
}

/// Is a daemon accepting connections in `dir`?
pub fn is_running(dir: &Path) -> bool {
    open_stream(dir).is_ok()
}

type Pending = Arc<Mutex<HashMap<u64, Sender<Value>>>>;

/// A connection to the daemon.
pub struct RemoteClient {
    writer: Mutex<Stream>,
    /// Unix: responses are routed by a reader thread. Windows: the caller reads (synchronous
    /// pipe handles serialise reads and writes, so a reader thread would block writers).
    reader: Mutex<Option<BufReader<Stream>>>,
    pending: Pending,
    next: AtomicU64,
    notes_tx: Sender<Value>,
    notes_rx: Mutex<Option<Receiver<Value>>>,
    /// The daemon's hello reply (`protocol`, `akb_version`, `pid`).
    pub info: Value,
}

fn rpc_err(v: &Value) -> OkfError {
    let e = &v["error"];
    if let Some(env) = e.get("data").and_then(|d| d.get("error")) {
        let kind = match env["kind"].as_str() {
            Some("validation") => Kind::Validation,
            Some("io") => Kind::Io,
            Some("usage") => Kind::Usage,
            Some("conflict") => Kind::Conflict,
            Some("busy") => Kind::Busy,
            _ => Kind::Internal,
        };
        return OkfError {
            kind,
            message: env["message"].as_str().unwrap_or_default().to_string(),
            hint: env["hint"].as_str().map(str::to_string),
        };
    }
    OkfError::internal(format!(
        "memory daemon: {}",
        e["message"].as_str().unwrap_or("error")
    ))
}

impl RemoteClient {
    /// Connect and say hello for a toolbox configuration.
    pub fn connect(dir: &Path, config: &Config) -> Result<Self, ConnectError> {
        let token = read_token(dir).ok_or_else(|| ConnectError::Unavailable("no token".into()))?;
        let session = config.scopes.as_ref().and_then(|s| s.session.clone());
        let agent = config.scopes.as_ref().and_then(|s| s.agent.clone());
        Self::connect_raw(
            dir,
            json!({
                "protocol": PROTOCOL, "akb_version": env!("CARGO_PKG_VERSION"), "token": token,
                "config": config, "session": session, "agent": agent, "actor": config.actor,
            }),
        )
    }

    /// Connect with explicit hello parameters.
    pub fn connect_raw(dir: &Path, hello: Value) -> Result<Self, ConnectError> {
        let s = open_stream(dir).map_err(|e| ConnectError::Unavailable(e.to_string()))?;
        let r = s
            .try_clone()
            .map_err(|e| ConnectError::Unavailable(e.to_string()))?;
        let mut reader = BufReader::new(r);
        let mut w = s;
        let msg = json!({"jsonrpc": "2.0", "id": 0, "method": "hello", "params": hello});
        writeln!(w, "{msg}").map_err(|e| ConnectError::Unavailable(e.to_string()))?;
        w.flush().ok();
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|e| ConnectError::Unavailable(e.to_string()))?;
        let v: Value = serde_json::from_str(&line)
            .map_err(|e| ConnectError::Unavailable(format!("bad hello reply: {e}")))?;
        if let Some(e) = v.get("error") {
            return Err(match e["code"].as_i64() {
                Some(ERR_PROTOCOL) => ConnectError::Incompatible {
                    protocol: e["data"]["protocol"].as_u64().unwrap_or(0),
                    akb_version: e["data"]["akb_version"].as_str().unwrap_or("").into(),
                },
                _ => ConnectError::Rejected(e["message"].as_str().unwrap_or("").into()),
            });
        }
        let (notes_tx, notes_rx) = channel();
        let client = Self {
            writer: Mutex::new(w),
            reader: Mutex::new(None),
            pending: Arc::default(),
            next: AtomicU64::new(1),
            notes_tx,
            notes_rx: Mutex::new(Some(notes_rx)),
            info: v["result"].clone(),
        };
        if cfg!(windows) {
            *client.reader.lock().unwrap() = Some(reader);
        } else {
            let pending = Arc::clone(&client.pending);
            let notes = client.notes_tx.clone();
            std::thread::spawn(move || {
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    let Ok(v) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    route(&pending, &notes, v);
                }
                // Daemon gone: fail every waiter.
                pending.lock().unwrap().clear();
            });
        }
        Ok(client)
    }

    /// Notifications pushed by the daemon (`memory/changed`); can be taken once.
    pub fn notifications(&self) -> Option<Receiver<Value>> {
        self.notes_rx.lock().ok()?.take()
    }

    /// Call a toolbox tool in the daemon.
    pub fn call(
        &self,
        tool: &str,
        args: &serde_json::Map<String, Value>,
    ) -> Result<Value, OkfError> {
        self.request("call", json!({"tool": tool, "args": args}))
    }

    /// Send a request (`call`, `status`, `shutdown`) and wait for its response.
    pub fn request(&self, method: &str, params: Value) -> Result<Value, OkfError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(id, tx);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        {
            let mut w = self.writer.lock().unwrap();
            writeln!(w, "{msg}")
                .and_then(|_| w.flush())
                .map_err(|e| OkfError::io(format!("memory daemon: {e}")))?;
        }
        let mut reader = self.reader.lock().unwrap();
        let v = if let Some(r) = reader.as_mut() {
            // Synchronous mode: read until our response arrives.
            loop {
                if let Ok(v) = rx.try_recv() {
                    break v;
                }
                let mut line = String::new();
                if r.read_line(&mut line)
                    .map_err(|e| OkfError::io(e.to_string()))?
                    == 0
                {
                    return Err(OkfError::io("memory daemon closed the connection"));
                }
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    route(&self.pending, &self.notes_tx, v);
                }
            }
        } else {
            drop(reader);
            rx.recv_timeout(Duration::from_secs(120))
                .map_err(|_| OkfError::io("memory daemon did not answer"))?
        };
        if v.get("error").is_some() {
            return Err(rpc_err(&v));
        }
        Ok(v["result"].clone())
    }
}

impl Drop for RemoteClient {
    fn drop(&mut self) {
        // The reader thread holds a clone of the stream; shut the socket down so the daemon
        // sees the connection close (and the thread ends).
        #[cfg(unix)]
        if let Ok(w) = self.writer.lock() {
            let _ = w.shutdown(std::net::Shutdown::Both);
        }
    }
}

fn route(pending: &Pending, notes: &Sender<Value>, v: Value) {
    match v.get("id").and_then(Value::as_u64) {
        Some(id) if v.get("method").is_none() => {
            if let Some(tx) = pending.lock().unwrap().remove(&id) {
                let _ = tx.send(v);
            }
        }
        _ => {
            let _ = notes.send(v);
        }
    }
}

/// Start a detached daemon (`<exe> memory serve`) for `dir` unless one is running, holding
/// `<dir>/spawn.lock` so concurrent clients start only one. Waits up to `wait` for it to accept.
pub fn spawn_daemon(exe: &Path, dir: &Path, wait: Duration) -> std::io::Result<()> {
    create_private_dir(dir)?;
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("spawn.lock"))?;
    let start = std::time::Instant::now();
    while lock.try_lock().is_err() {
        if start.elapsed() > wait {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "another client is starting the daemon",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if is_running(dir) {
        return Ok(());
    }
    // No daemon runs, so a token file left by a stopped or replaced one is stale. Remove it
    // before spawning, or the wait below could see the new socket with the old token and the
    // caller's hello would be refused ("bad token").
    match std::fs::remove_file(dir.join("token")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["memory", "serve"])
        .env("AKB_DAEMON_DIR", dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own process group: a Ctrl-C in the harness's terminal must not stop it.
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()?;
    while start.elapsed() < wait {
        if is_running(dir) && read_token(dir).is_some() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        "memory daemon did not start",
    ))
}

/// Create `dir` readable only by the user (0700 on Unix) and check that the user owns it.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        if !dir.exists() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
        }
        let md = std::fs::symlink_metadata(dir)?;
        if md.file_type().is_symlink() || !md.is_dir() {
            return Err(std::io::Error::other(format!(
                "{} is not a directory",
                dir.display()
            )));
        }
        if md.uid() != my_uid(dir)? {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("{} is owned by another user", dir.display()),
            ));
        }
        if md.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

/// This process's effective uid, read from a file it creates (std exposes no `geteuid`).
#[cfg(unix)]
pub fn my_uid(dir: &Path) -> std::io::Result<u32> {
    use std::os::unix::fs::MetadataExt;
    let probe =
        std::env::temp_dir().join(format!(".akb-uid-{}-{}", std::process::id(), random_hex()));
    let _ = dir;
    std::fs::write(&probe, b"")?;
    let uid = std::fs::metadata(&probe)?.uid();
    let _ = std::fs::remove_file(&probe);
    Ok(uid)
}

/// Write a file readable only by the user.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}
