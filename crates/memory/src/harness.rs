//! Wiring the memory into agent harnesses.
//!
//! Each harness gets two things: an MCP server entry (tools `memory_*` and
//! `okf_*`) and, where the harness supports it, a session-start hook that
//! injects `okf memory context` into the conversation. Nothing is written;
//! the caller decides where the snippets go.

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
7. Note gaps: when you cannot answer from memory, say so instead of inventing.";

/// Configuration snippets for one harness.
pub fn install(harness: &str, bundle: &str) -> Option<Value> {
    let args = json!(["mcp", "--memory", bundle, "--bundle", bundle]);
    let server =
        json!({"command": "okf", "args": args, "env": {"OKF_ACTOR": format!("{harness}/agent")}});
    let context_cmd = format!("okf memory context {} --raw", shell_quote(bundle));
    let v = match harness {
        "claude-code" => json!({
            "harness": harness,
            "files": [
                {"path": ".mcp.json", "merge": {"mcpServers": {"okf-memory": server}}},
                {"path": ".claude/settings.json", "merge": {"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": context_cmd}]}]}}},
                {"path": "CLAUDE.md", "append": AGENT_INSTRUCTIONS}
            ],
            "cli": format!("claude mcp add okf-memory -- okf mcp --memory {} --bundle {}", shell_quote(bundle), shell_quote(bundle)),
        }),
        "codex" => json!({
            "harness": harness,
            "files": [
                {"path": "~/.codex/config.toml", "append": format!("[mcp_servers.okf-memory]\ncommand = \"okf\"\nargs = [\"mcp\", \"--memory\", {b}, \"--bundle\", {b}]\nenv = {{ OKF_ACTOR = \"codex/agent\" }}\n", b = toml_str(bundle))},
                {"path": "AGENTS.md", "append": AGENT_INSTRUCTIONS}
            ],
        }),
        "cursor" => json!({
            "harness": harness,
            "files": [
                {"path": ".cursor/mcp.json", "merge": {"mcpServers": {"okf-memory": server}}},
                {"path": ".cursor/rules/memory.mdc", "write": format!("---\ndescription: Persistent OKF memory\nalwaysApply: true\n---\n{AGENT_INSTRUCTIONS}\n")}
            ],
        }),
        "gemini-cli" => json!({
            "harness": harness,
            "files": [
                {"path": "~/.gemini/settings.json", "merge": {"mcpServers": {"okf-memory": server}}},
                {"path": "GEMINI.md", "append": AGENT_INSTRUCTIONS}
            ],
        }),
        "pi" => json!({
            "harness": harness,
            "files": [
                {"path": ".pi/mcp.json", "merge": {"mcpServers": {"okf-memory": server}}},
                {"path": "AGENTS.md", "append": AGENT_INSTRUCTIONS}
            ],
            "note": "Install the MCP server with pi's mcp tool ({action: \"install\"}) or add it to the project MCP configuration.",
        }),
        "generic" => json!({
            "harness": harness,
            "mcp_server": server,
            "session_start_command": context_cmd,
            "instructions": AGENT_INSTRUCTIONS,
        }),
        _ => return None,
    };
    let mut v = v;
    v["session_start_command"] = json!(context_cmd);
    v["instructions"] = json!(AGENT_INSTRUCTIONS);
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
                    .contains("okf memory context")
            );
        }
        assert!(install("nope", "x").is_none());
    }
}
