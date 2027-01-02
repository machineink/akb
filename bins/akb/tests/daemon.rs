// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! The per-user memory daemon and the `akb mcp` proxy (ADR 0001 §7).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use akb_mcp::Config;
use akb_mcp::remote::{ConnectError, PROTOCOL, RemoteClient, is_running, read_token};
use akb_memory::federation::{LayerConfig, MemoryConfig, Scope};
use serde_json::{Map, Value, json};

fn akb() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_akb"));
    c.env_remove("AKB_SESSION")
        .env_remove("AKB_AGENT")
        .env_remove("AKB_MEMORY_CONFIG")
        .env_remove("PI_SESSION_ID");
    c
}

struct Daemon {
    child: Child,
    dir: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_for(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(secs),
            "timed out: {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn start(dir: &Path, extra: &[&str]) -> Daemon {
    let mut args = vec!["memory", "serve", "--poll-ms", "50"];
    if !extra.contains(&"--idle-secs") {
        args.extend_from_slice(&["--idle-secs", "60"]);
    }
    args.extend_from_slice(extra);
    let child = akb()
        .args(&args)
        .env("AKB_DAEMON_DIR", dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for("daemon start", 10, || {
        is_running(dir) && read_token(dir).is_some()
    });
    Daemon {
        child,
        dir: dir.to_path_buf(),
    }
}

fn layers(root: &Path, session: &str) -> MemoryConfig {
    let l = |scope, p: &str| LayerConfig {
        scope,
        path: root.join(p).display().to_string(),
        namespace: None,
        writable: None,
    };
    MemoryConfig {
        agent: Some("pi".into()),
        session: Some(session.into()),
        user: Some("jb".into()),
        layers: vec![
            l(Scope::Session, "sessions/{session}"),
            l(Scope::Agent, "agents/{agent}"),
            l(Scope::User, "user"),
            l(Scope::Global, "global"),
        ],
        ..Default::default()
    }
}

fn config(root: &Path, session: &str) -> Config {
    Config {
        actor: "pi/agent".into(),
        scopes: Some(layers(root, session)),
        cwd: Some(root.to_path_buf()),
        ..Default::default()
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

#[test]
fn handshake_version_and_auth() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    let dm = start(&run, &[]);
    let token = read_token(&dm.dir).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&run).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let tmode = std::fs::metadata(run.join("token"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(tmode, 0o600);
    }
    let e = RemoteClient::connect_raw(&run, json!({"protocol": PROTOCOL, "token": "wrong"}))
        .err()
        .unwrap();
    assert!(matches!(e, ConnectError::Rejected(_)), "{e}");
    let e = RemoteClient::connect_raw(&run, json!({"protocol": 999, "token": token}))
        .err()
        .unwrap();
    assert!(
        matches!(
            e,
            ConnectError::Incompatible {
                protocol: PROTOCOL,
                ..
            }
        ),
        "{e}"
    );
    let c = RemoteClient::connect(&run, &config(d.path(), "s1")).unwrap();
    assert_eq!(c.info["protocol"], PROTOCOL);
    let st = c.request("status", json!({})).unwrap();
    assert_eq!(st["connections"], 1);
    assert_eq!(st["sessions"][0]["session"], "s1");
    // Only memory tools are served.
    let e = c.call("okf_describe", &Map::new()).unwrap_err();
    assert!(e.message.contains("memory_"), "{}", e.message);
    // A second daemon in the same directory exits at once.
    let out = akb()
        .args(["memory", "serve"])
        .env("AKB_DAEMON_DIR", &run)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already running"));
}

/// The proxy refuses tools outside its list, and so does the daemon if asked directly.
#[test]
fn tool_list_applies_through_the_daemon() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    let _dm = start(&run, &[]);
    let mut cfg = config(d.path(), "s1");
    cfg.deny_tools = vec!["memory_remember".into()];
    let mut tb = akb_mcp::Toolbox::new(cfg);
    let remote = std::sync::Arc::new(RemoteClient::connect(&run, &tb.config).unwrap());
    tb.remote = Some(std::sync::Arc::clone(&remote));
    let note = args(json!({"title": "t", "content": "c"}));
    let refused = "not enabled on this server";
    let e = tb.call("memory_remember", &note).unwrap_err();
    assert!(e.message.contains(refused), "{}", e.message);
    let e = remote.call("memory_remember", &note).unwrap_err();
    assert!(e.message.contains(refused), "{}", e.message);
    tb.call("memory_scopes", &Map::new()).unwrap();

    // A client that predates the tool lists sends neither field; the rest still applies.
    let mut old = config(d.path(), "s1");
    old.read_only = true;
    let mut old = serde_json::to_value(&old).unwrap();
    old.as_object_mut().unwrap().remove("tools");
    old.as_object_mut().unwrap().remove("deny_tools");
    let c = RemoteClient::connect_raw(
        &run,
        json!({"protocol": PROTOCOL, "token": read_token(&run).unwrap(), "config": old}),
    )
    .unwrap();
    let e = c.call("memory_remember", &note).unwrap_err();
    assert!(e.message.contains("read-only"), "{}", e.message);
}

/// `s` without the hash after each `sha256:`. Etags hash the write timestamp, so they differ
/// between two stores written in different seconds.
fn mask_etags(s: &str) -> String {
    let mut parts = s.split("sha256:");
    let mut out = parts.next().unwrap_or_default().to_string();
    for p in parts {
        out.push_str("sha256:…");
        out.push_str(p.trim_start_matches(|c: char| c.is_ascii_hexdigit()));
    }
    out
}

/// The same calls in direct mode and through the daemon give the same answers.
#[test]
fn proxy_and_direct_agree() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    let _dm = start(&run, &[]);
    let direct = akb_mcp::Toolbox::new(config(&d.path().join("a"), "s1"));
    let mut proxied = akb_mcp::Toolbox::new(config(&d.path().join("b"), "s1"));
    proxied.remote = Some(std::sync::Arc::new(
        RemoteClient::connect(&run, &proxied.config).unwrap(),
    ));
    let script: Vec<(&str, Value)> = vec![
        (
            "memory_remember",
            json!({"title": "Deploys use canaries", "content": "c", "tags": ["ops"]}),
        ),
        (
            "memory_remember",
            json!({"title": "Deploys use canaries", "content": "c", "scope": "user"}),
        ),
        (
            "memory_remember",
            json!({"title": "Org rule", "content": "c", "scope": "global"}),
        ),
        ("memory_recall", json!({"query": "canaries"})),
        ("memory_get", json!({"id": "deploys-use-canaries"})),
        (
            "memory_update",
            json!({"id": "session-s1/deploys-use-canaries", "append": "x", "if_match": "stale"}),
        ),
        (
            "memory_verify",
            json!({"id": "user-jb/deploys-use-canaries", "by": "human:x"}),
        ),
        (
            "memory_link",
            json!({"from": "session-s1/deploys-use-canaries", "rel": "supersedes", "to": "user-jb/deploys-use-canaries"}),
        ),
        (
            "memory_promote",
            json!({"id": "session-s1/deploys-use-canaries", "to": "agent"}),
        ),
        ("memory_recall", json!({"query": "canaries", "all": true})),
        ("memory_scopes", json!({})),
    ];
    // Paths, etags and timestamps differ between the two roots; compare the rest.
    fn norm(v: &Value) -> Value {
        match v {
            Value::Object(m) => Value::Object(
                m.iter()
                    .filter(|(k, _)| {
                        !matches!(k.as_str(), "etag" | "path" | "at" | "generated" | "score")
                    })
                    .map(|(k, v)| (k.clone(), norm(v)))
                    .collect(),
            ),
            Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
            Value::String(s) if s.contains("/tmp") || s.contains("Retired") => json!("…"),
            o => o.clone(),
        }
    }
    for (tool, a) in script {
        let x = direct.call(tool, &args(a.clone()));
        let y = proxied.call(tool, &args(a));
        match (x, y) {
            (Ok(x), Ok(y)) => assert_eq!(norm(&x), norm(&y), "{tool}"),
            (Err(x), Err(y)) => assert_eq!(
                (x.kind, mask_etags(&x.message)),
                (y.kind, mask_etags(&y.message)),
                "{tool}"
            ),
            (x, y) => panic!("{tool}: direct {x:?} vs proxied {y:?}"),
        }
    }
}

#[test]
fn cache_invalidation_and_notifications() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    let _dm = start(&run, &[]);
    let cfg = config(d.path(), "s1");
    let a = RemoteClient::connect(&run, &cfg).unwrap();
    let b = RemoteClient::connect(&run, &cfg).unwrap();
    let notes = b.notifications().unwrap();
    a.call(
        "memory_remember",
        &args(json!({"title": "Cached claim", "content": "v1", "scope": "user"})),
    )
    .unwrap();
    let n = notes.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(n["method"], "memory/changed");
    assert_eq!(n["params"]["namespace"], "user-jb");
    let recall = |q: &str| a.call("memory_recall", &args(json!({"query": q}))).unwrap();
    assert_eq!(recall("cached")["count"], 1);
    assert_eq!(recall("cached")["count"], 1);
    let st = a.request("status", json!({})).unwrap();
    assert!(st["cache"]["hits"].as_u64().unwrap() > 0, "{st}");
    // An edit that bypasses the daemon (an editor, git pull) is seen and announced.
    let f = d.path().join("user/memories/cached-claim.md");
    let text = std::fs::read_to_string(&f)
        .unwrap()
        .replace("v1", "edited outside");
    std::fs::write(&f, text).unwrap();
    std::fs::write(
        d.path().join("user/memories/outside.md"),
        "---\ntype: Memory\nid: outside\ntitle: Written outside cached\nstatus: stable\n---\nby hand\n",
    )
    .unwrap();
    let n = notes.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(n["params"]["namespace"], "user-jb");
    let r = recall("cached");
    assert_eq!(r["count"], 2, "{r}");
    let got = a
        .call("memory_get", &args(json!({"id": "user-jb/cached-claim"})))
        .unwrap();
    assert!(got["body"].as_str().unwrap().contains("edited outside"));
}

#[test]
fn idle_exit_and_stale_socket() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    #[cfg(unix)]
    {
        // A daemon killed without cleanup leaves a socket file nobody answers on.
        let killed = start(&run, &[]);
        drop(killed);
        assert!(run.join("memory.sock").exists(), "stale socket file");
        assert!(!is_running(&run), "nothing answers");
    }
    let mut dm = start(&run, &["--idle-secs", "1"]);
    let start_t = Instant::now();
    let status = loop {
        if let Some(s) = dm.child.try_wait().unwrap() {
            break s;
        }
        assert!(
            start_t.elapsed() < Duration::from_secs(10),
            "daemon did not exit when idle"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success());
    assert!(!is_running(&run));
    #[cfg(unix)]
    assert!(!run.join("memory.sock").exists());
}

#[test]
fn session_ends_after_last_connection() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    let _dm = start(&run, &["--session-grace-secs", "0"]);
    let c = RemoteClient::connect(&run, &config(d.path(), "s9")).unwrap();
    c.call(
        "memory_remember",
        &args(json!({"title": "Scratch", "content": "x"})),
    )
    .unwrap();
    assert!(d.path().join("sessions/s9").exists());
    drop(c);
    wait_for("session archive", 10, || {
        !d.path().join("sessions/s9").exists()
    });
    let archived: Vec<_> = std::fs::read_dir(d.path().join("sessions/archive"))
        .unwrap()
        .flatten()
        .flat_map(|m| std::fs::read_dir(m.path()).unwrap().flatten())
        .collect();
    assert_eq!(archived.len(), 1);
    assert!(archived[0].path().join("memories/scratch.md").exists());
}

fn mcp_session(
    env: &[(&str, String)],
    dir: &Path,
) -> (
    Child,
    std::process::ChildStdin,
    std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
) {
    use std::io::{BufRead, BufReader, Write};
    let cfg = dir.join("memory.yaml");
    let p = |s: &str| dir.join(s).display().to_string();
    std::fs::write(
        &cfg,
        format!(
            "user: jb\nlayers:\n  - {{scope: session, path: '{}'}}\n  - {{scope: user, path: '{}'}}\n  - {{scope: global, path: '{}'}}\n",
            p("sessions/{session}"),
            p("user"),
            p("global")
        ),
    )
    .unwrap();
    let mut child = akb()
        .args(["mcp", "--memory-config", &cfg.display().to_string()])
        .env("AKB_SESSION", "s1")
        .env("XDG_CONFIG_HOME", dir.join("xdg"))
        .envs(env.iter().map(|(k, v)| (k, v.as_str())))
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let init = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    writeln!(stdin, "{init}").unwrap();
    let _ = lines.next();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .unwrap();
    (child, stdin, lines)
}

fn mcp_call(
    stdin: &mut std::process::ChildStdin,
    lines: &mut std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
    id: u64,
    name: &str,
    a: Value,
) -> Value {
    use std::io::Write;
    let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": a}});
    writeln!(stdin, "{msg}").unwrap();
    stdin.flush().unwrap();
    loop {
        let v: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        if v["id"] == id {
            return v["result"].clone();
        }
    }
}

#[test]
fn mcp_spawns_daemon_and_falls_back() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    // required: `akb mcp` starts the daemon and proxies through it.
    let (mut child, mut stdin, mut lines) = mcp_session(
        &[
            ("AKB_DAEMON", "required".into()),
            ("AKB_DAEMON_DIR", run.display().to_string()),
        ],
        d.path(),
    );
    let r = mcp_call(
        &mut stdin,
        &mut lines,
        1,
        "memory_remember",
        json!({"title": "Via daemon", "content": "x"}),
    );
    assert_eq!(r["structuredContent"]["memory"]["scope"], "session", "{r}");
    assert!(is_running(&run));
    // Subscribed clients hear about changes made by other sessions.
    {
        use std::io::Write;
        writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": 50, "method": "resources/subscribe", "params": {"uri": "akb-memory://"}})).unwrap();
        stdin.flush().unwrap();
        let _ = lines.next();
        let mut other = config(d.path(), "s1");
        if let Some(sc) = other.scopes.as_mut() {
            sc.layers.retain(|l| l.scope != Scope::Agent);
        }
        let c = RemoteClient::connect(&run, &other).unwrap();
        c.call(
            "memory_remember",
            &args(json!({"title": "From elsewhere", "content": "x", "scope": "user"})),
        )
        .unwrap();
        let note: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(note["method"], "notifications/resources/updated", "{note}");
        assert_eq!(note["params"]["uri"], "akb-memory://user-jb");
    }
    let st = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args(["memory", "daemon", "status"])
        .env("AKB_DAEMON_DIR", &run)
        .output()
        .unwrap();
    let st: Value = serde_json::from_slice(&st.stdout).unwrap();
    assert_eq!(st["running"], true, "{st}");
    assert!(st["connections"].as_u64().unwrap() >= 1, "{st}");
    drop(stdin);
    let _ = child.wait();
    let stop = Command::new(env!("CARGO_BIN_EXE_akb"))
        .args(["memory", "daemon", "stop"])
        .env("AKB_DAEMON_DIR", &run)
        .output()
        .unwrap();
    assert!(stop.status.success());
    wait_for("daemon stop", 10, || !is_running(&run));

    // auto with an unusable runtime directory: direct mode, same answers.
    let bad = d.path().join("not-a-dir");
    std::fs::write(&bad, "x").unwrap();
    let (child, mut stdin, mut lines) = mcp_session(
        &[
            ("AKB_DAEMON", "auto".into()),
            ("AKB_DAEMON_DIR", bad.display().to_string()),
        ],
        d.path(),
    );
    let r = mcp_call(
        &mut stdin,
        &mut lines,
        1,
        "memory_recall",
        json!({"query": "daemon"}),
    );
    assert_eq!(r["structuredContent"]["count"], 1, "{r}");
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("using direct mode"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // required with an unusable runtime directory fails.
    let out = akb()
        .args(["mcp", "--memory", &d.path().join("m").display().to_string()])
        .env("AKB_DAEMON", "required")
        .env("AKB_DAEMON_DIR", &bad)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
}

/// A daemon of another akb build that answers `hello` and exits when asked to drain. Returns
/// a flag set when it received the shutdown request.
#[cfg(unix)]
fn fake_old_daemon(dir: &Path) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::DirBuilderExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .unwrap();
    std::fs::write(dir.join("token"), "old-token\n").unwrap();
    let sock = dir.join("memory.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let asked = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&asked);
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            let mut line = String::new();
            let _ = BufReader::new(s.try_clone().unwrap()).read_line(&mut line);
            let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            let p = &v["params"];
            if p["shutdown"] == true && p["token"] == "old-token" {
                flag.store(true, Ordering::SeqCst);
                let _ = writeln!(
                    s,
                    "{}",
                    json!({"jsonrpc": "2.0", "id": v["id"], "result": {"draining": true}})
                );
                let _ = std::fs::remove_file(&sock);
                return;
            }
            let _ = writeln!(
                s,
                "{}",
                json!({"jsonrpc": "2.0", "id": v["id"], "result": {"protocol": PROTOCOL, "akb_version": "0.0.0-old", "pid": 1}})
            );
        }
    });
    asked
}

/// An upgraded client replaces a daemon of another akb build, even one that speaks the same
/// protocol: its memory tools would run the old code.
#[cfg(unix)]
#[test]
fn clients_replace_a_daemon_of_another_build() {
    use std::sync::atomic::Ordering;
    let d = tempfile::tempdir().unwrap();
    let stop = |run: &Path| {
        let _ = akb()
            .args(["memory", "daemon", "stop"])
            .env("AKB_DAEMON_DIR", run)
            .output();
        wait_for("daemon stop", 10, || !is_running(run));
    };

    // `akb memory daemon start` (what pi-akb-memory runs first).
    let run = d.path().join("run1");
    let asked = fake_old_daemon(&run);
    let out = akb()
        .args(["memory", "daemon", "start"])
        .env("AKB_DAEMON_DIR", &run)
        .output()
        .unwrap();
    let st: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(asked.load(Ordering::SeqCst), "{st}");
    assert_eq!(
        (&st["running"], st["akb_version"].as_str()),
        (&json!(true), Some(env!("CARGO_PKG_VERSION"))),
        "{st}"
    );
    stop(&run);

    // `akb mcp` with AKB_DAEMON=required.
    let run = d.path().join("run2");
    let asked = fake_old_daemon(&run);
    let (mut child, mut stdin, mut lines) = mcp_session(
        &[
            ("AKB_DAEMON", "required".into()),
            ("AKB_DAEMON_DIR", run.display().to_string()),
        ],
        d.path(),
    );
    let r = mcp_call(
        &mut stdin,
        &mut lines,
        1,
        "memory_recall",
        json!({"query": "anything"}),
    );
    assert!(r["isError"] != true, "{r}");
    assert!(asked.load(Ordering::SeqCst));
    let c = RemoteClient::connect_raw(
        &run,
        json!({"protocol": PROTOCOL, "token": read_token(&run).unwrap()}),
    )
    .unwrap();
    assert_eq!(c.info["akb_version"], env!("CARGO_PKG_VERSION"));
    drop(c);
    drop(stdin);
    let _ = child.wait();
    stop(&run);
}
