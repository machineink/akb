// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Wiring the memory into agent harnesses.
//!
//! Each harness gets an MCP server entry (tools `memory_*` and `okf_*`) and, where the harness
//! supports it, a session-start hook that injects `akb memory context` into the conversation.
//! Nothing is written; the caller decides where the snippets go.
//!
//! With `@` instead of a bundle path, the snippets use the scoped layers (ADR 0001):
//! `akb mcp --scoped` with a stable `AKB_AGENT` per harness. The session id comes from the
//! harness's own variable through `AKB_SESSION_ENV` where the harness has one (pi:
//! `PI_SESSION_ID`), or from hook payloads (Claude Code). Session-end hooks archive the
//! session layer where the harness can run one.

use serde_json::{Value, json};

/// Harnesses with known configuration shapes.
pub const HARNESSES: [&str; 6] = [
    "claude-code",
    "codex",
    "cursor",
    "gemini-cli",
    "pi",
    "generic",
];

/// Curation policy to paste into an agent's instructions (after AI-XF CURATOR.md, non-normative).
pub const AGENT_INSTRUCTIONS: &str = "\
You have a persistent memory stored as an OKF knowledge bundle (tools memory_* and okf_*).
1. Recall before you write: call memory_recall with the topic first; update or link an existing memory instead of duplicating it.
2. Store claims, not topics: titles are falsifiable statements (\"Deploys on Fridays fail more often\"), one claim per memory.
3. Cite sources: pass source URLs/paths so each memory carries provenance.
4. Never silently rewrite a conflicting memory: call memory_contradict and leave both; a person resolves it.
5. Retire, never delete: memory_forget makes a tombstone pointing to a successor.
6. Trust is derived: only human:<id> verifications make a memory human-reviewed, and any later edit resets that. Prefer human-reviewed, fresh memories.
7. Note gaps: when you cannot answer from memory, say so instead of inventing.
8. Edit what you read: pass the etag from memory_get as if_match to memory_update; on a conflict, read again and reapply.";

/// Extra rules for scoped memory (session, agent, user, global layers).
pub const SCOPED_INSTRUCTIONS: &str = "\
Your memory has layers, most specific first: session (this conversation), agent (what you have learned), user (the person's preferences), global (organization policy, read-only to you). Refs are namespace/id.
Lost track (new, resumed or compacted session)? Call akb_prime (or run `akb prime`) for a briefing on the knowledge bundles and memory here.
9. Write narrow: memory_remember defaults to the session layer. Use scope agent for lessons about how you work and scope user for the person's preferences.
10. Promote deliberately: when a session memory has proved true and useful beyond this session, call memory_promote (to agent or user). Never try to write global.
11. Override, do not edit, broader layers: to contradict a user or global memory, remember the narrower one and memory_link it with rel supersedes.
12. Mark where a memory applies with applies_to (for example project:github.com/org/repo) when it only holds for one project.";

/// The harness's own session-id variable, when it exports one to MCP servers.
pub fn native_session_var(harness: &str) -> Option<&'static str> {
    match harness {
        "pi" => Some("PI_SESSION_ID"),
        _ => None,
    }
}

/// The pi extension package in the akb repository (`extensions/pi-akb-memory`): memory and
/// knowledge tools over the daemon socket or the CLI, prompt-based context injection, and
/// session end.
pub const PI_PACKAGE: &str = "extensions/pi-akb-memory";

/// The pi package on npm (and the pi.dev gallery).
pub const PI_NPM_PACKAGE: &str = "@machineink/pi-akb-memory";

/// Where the pi package comes from: `AKB_PI_EXTENSION` (a local path or a pi package source),
/// else `npm:@machineink/pi-akb-memory`.
pub fn pi_package_source() -> String {
    std::env::var("AKB_PI_EXTENSION")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| format!("npm:{PI_NPM_PACKAGE}"))
}

fn instructions(scoped: bool) -> String {
    if scoped {
        format!("{AGENT_INSTRUCTIONS}\n{SCOPED_INSTRUCTIONS}")
    } else {
        AGENT_INSTRUCTIONS.to_string()
    }
}

/// Configuration snippets for one harness. `bundle` is a memory bundle path, or `@` for the
/// scoped layers.
pub fn install(harness: &str, bundle: &str) -> Option<Value> {
    install_with(harness, bundle, None)
}

/// [`install`] with the pi package source given (a local path or `git:`/`npm:` source);
/// `None` uses [`pi_package_source`].
pub fn install_with(harness: &str, bundle: &str, pi_source: Option<String>) -> Option<Value> {
    let pi_source = pi_source.unwrap_or_else(pi_package_source);
    if !HARNESSES.contains(&harness) {
        return None;
    }
    let scoped = bundle.starts_with('@');
    let agent_actor = format!("{harness}/agent");
    let (args, env) = if scoped {
        let mut env = json!({"AKB_ACTOR": agent_actor, "AKB_AGENT": harness});
        if let Some(v) = native_session_var(harness) {
            env["AKB_SESSION_ENV"] = json!(v);
        }
        (json!(["mcp", "--scoped"]), env)
    } else {
        (
            // Not `--bundle` too: that would make the memory bundle a knowledge bundle that
            // okf_write_concept could write, bypassing the memory tools.
            json!(["mcp", "--memory", bundle]),
            json!({"AKB_ACTOR": agent_actor}),
        )
    };
    let server = json!({"command": "akb", "args": args, "env": env});
    let target = if scoped {
        "@".to_string()
    } else {
        shell_quote(bundle)
    };
    let context_cmd = if scoped {
        format!("AKB_AGENT={harness} akb prime")
    } else {
        format!("akb memory context {target} --raw")
    };
    // Only where a session id reaches the command: Claude Code's hook payload, or a harness
    // that exports its own id. Elsewhere there is no session layer to archive, and the daemon's
    // session registry archives what the MCP server wrote.
    let end_cmd = match harness {
        _ if !scoped => None,
        "claude-code" => Some(format!(
            "AKB_AGENT={harness} akb memory session end --hook-stdin"
        )),
        h if native_session_var(h).is_some() => {
            Some(format!("AKB_AGENT={harness} akb memory session end"))
        }
        _ => None,
    };
    let text = instructions(scoped);
    let cli_args = if scoped {
        "akb mcp --scoped".to_string()
    } else {
        format!("akb mcp --memory {}", shell_quote(bundle))
    };
    let mut v = match harness {
        "claude-code" => {
            // Hooks get the session id on stdin; the MCP server has none, so its writes default
            // to the agent layer unless the person exports AKB_SESSION.
            let start = if scoped {
                format!("AKB_AGENT={harness} akb prime --hook-stdin")
            } else {
                context_cmd.clone()
            };
            let mut hooks =
                json!({"SessionStart": [{"hooks": [{"type": "command", "command": start}]}]});
            if scoped {
                hooks["SessionEnd"] = json!([{"hooks": [{"type": "command", "command": format!("AKB_AGENT={harness} akb memory session end --hook-stdin")}]}]);
            }
            json!({
                "harness": harness,
                "files": [
                    {"path": ".mcp.json", "merge": {"mcpServers": {"akb-memory": server}}},
                    {"path": ".claude/settings.json", "merge": {"hooks": hooks}},
                    {"path": "CLAUDE.md", "append": text}
                ],
                "cli": format!("claude mcp add akb-memory -e AKB_ACTOR={agent_actor}{} -- {cli_args}", if scoped { format!(" -e AKB_AGENT={harness}") } else { String::new() }),
            })
        }
        "codex" => {
            let env_toml = env
                .as_object()
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| format!("{k} = {}", toml_str(v.as_str().unwrap_or(""))))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let args_toml = args
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|x| toml_str(x.as_str().unwrap_or("")))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            json!({
                "harness": harness,
                "files": [
                    {"path": "~/.codex/config.toml", "append": format!("[mcp_servers.akb-memory]\ncommand = \"akb\"\nargs = [{args_toml}]\nenv = {{ {env_toml} }}\n")},
                    {"path": "AGENTS.md", "append": text}
                ],
            })
        }
        "cursor" => json!({
            "harness": harness,
            "files": [
                {"path": ".cursor/mcp.json", "merge": {"mcpServers": {"akb-memory": server}}},
                {"path": ".cursor/rules/memory.mdc", "write": format!("---\ndescription: Persistent OKF memory\nalwaysApply: true\n---\n{text}\n")}
            ],
        }),
        "gemini-cli" => json!({
            "harness": harness,
            "files": [
                {"path": "~/.gemini/settings.json", "merge": {"mcpServers": {"akb-memory": server}}},
                {"path": "GEMINI.md", "append": text}
            ],
        }),
        "pi" => {
            let mut files = vec![
                json!({"path": ".pi/mcp.json", "merge": {"mcpServers": {"akb-memory": server}}}),
                json!({"path": "AGENTS.md", "append": text}),
            ];
            if scoped {
                let src = pi_source.clone();
                // Knowledge bundles in the project are discovered; set akbMemory.bundles to
                // choose them instead.
                files.push(json!({"path": ".pi/settings.json", "merge": {
                    "packages": [src],
                    "akbMemory": {"transport": "auto", "inject": true, "budget": 4000}
                }}));
            }
            json!({
                "harness": harness,
                "files": files,
                "note": if scoped {
                    format!("The pi-akb-memory package (`pi install {pi_source}`; {PI_PACKAGE} in the akb repository) adds akb_memory_* and akb_knowledge_* tools over the daemon socket or the CLI, injects memory and knowledge relevant to each prompt (knowledge bundles in the project are found automatically; configure them under akbMemory in .pi/settings.json), and ends the session layer when pi exits. The MCP server entry is optional with it. pi exports PI_SESSION_ID to MCP servers, so session-scope writes land in this session's layer.")
                } else {
                    "Install the MCP server with pi's mcp tool ({action: \"install\"}) or add it to the project MCP configuration.".to_string()
                },
            })
        }
        _ => json!({
            "harness": harness,
            "mcp_server": server,
        }),
    };
    v["session_start_command"] = json!(context_cmd);
    if let Some(e) = end_cmd {
        v["session_end_command"] = json!(e);
    }
    v["instructions"] = json!(text);
    v["scoped"] = json!(scoped);
    Some(v)
}

fn shell_quote(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-~".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn toml_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_harness_has_config() {
        for h in HARNESSES {
            let v = install(h, "/tmp/mem").unwrap();
            assert!(
                v["session_start_command"]
                    .as_str()
                    .unwrap()
                    .contains("akb memory context")
            );
            assert!(v.get("session_end_command").is_none());
            let s = install(h, "@").unwrap();
            assert_eq!(s["scoped"], true);
            // Only harnesses whose end command can know the session id get one.
            match s["session_end_command"].as_str() {
                Some(c) => {
                    assert!(matches!(h, "claude-code" | "pi"), "{h}: {c}");
                    assert!(c.contains("session end"), "{c}");
                }
                None => assert!(!matches!(h, "claude-code" | "pi"), "{h}"),
            }
            assert!(
                s["instructions"]
                    .as_str()
                    .unwrap()
                    .contains("memory_promote")
            );
            assert!(s["instructions"].as_str().unwrap().contains("if_match"));
        }
        assert!(install("nope", "x").is_none());
    }

    #[test]
    fn single_bundle_snippets_do_not_make_memory_a_knowledge_bundle() {
        let v = install("generic", "/tmp/mem").unwrap();
        assert_eq!(
            v["mcp_server"]["args"],
            json!(["mcp", "--memory", "/tmp/mem"])
        );
        let cc = install("claude-code", "/tmp/mem").unwrap();
        let cli = cc["cli"].as_str().unwrap();
        assert!(cli.ends_with("akb mcp --memory /tmp/mem"), "{cli}");
    }

    #[test]
    fn scoped_snippets_map_ids_and_hooks() {
        let pi = install("pi", "@").unwrap();
        let mcp = &pi["files"][0]["merge"]["mcpServers"]["akb-memory"];
        assert_eq!(mcp["args"], json!(["mcp", "--scoped"]));
        assert_eq!(mcp["env"]["AKB_AGENT"], "pi");
        assert_eq!(mcp["env"]["AKB_SESSION_ENV"], "PI_SESSION_ID");
        let files = pi["files"].as_array().unwrap();
        let pkg = files
            .iter()
            .find(|f| f["path"] == ".pi/settings.json")
            .unwrap();
        assert!(
            pkg["merge"]["packages"][0]
                .as_str()
                .unwrap()
                .contains("pi-akb-memory")
        );
        assert_eq!(pkg["merge"]["akbMemory"]["transport"], "auto");
        assert!(pkg["merge"]["akbMemory"].get("bundles").is_none());
        assert!(pi["note"].as_str().unwrap().contains("pi-akb-memory"));

        let cc = install("claude-code", "@").unwrap();
        let hooks = &cc["files"][1]["merge"]["hooks"];
        assert!(
            hooks["SessionStart"][0]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains("--hook-stdin")
        );
        assert!(
            hooks["SessionEnd"][0]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains("session end --hook-stdin")
        );
        let codex = install("codex", "@").unwrap();
        let toml = codex["files"][0]["append"].as_str().unwrap();
        assert!(toml.contains("args = [\"mcp\", \"--scoped\"]"), "{toml}");
        assert!(toml.contains("AKB_AGENT = \"codex\""), "{toml}");
        assert_eq!(native_session_var("codex"), None);
    }
}
