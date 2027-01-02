// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! rmcp (official MCP Rust SDK) adapter: serves the [`Toolbox`] over stdio.

use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse,
    ReadResourceResult, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

use crate::tools::Toolbox;

/// MCP server state.
#[derive(Clone)]
pub struct OkfServer {
    toolbox: Arc<Toolbox>,
    /// Resource URIs the client subscribed to (`akb-memory://<namespace>`, or
    /// `akb-memory://` for every layer).
    subscriptions: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

impl OkfServer {
    /// Wrap a toolbox.
    pub fn new(toolbox: Toolbox) -> Self {
        Self {
            toolbox: Arc::new(toolbox),
            subscriptions: Arc::default(),
        }
    }

    /// The tool catalog in MCP wire form.
    pub fn tools(&self) -> Vec<Tool> {
        self.toolbox
            .list()
            .into_iter()
            .filter_map(|t| {
                serde_json::from_value(json!({
                    "name": t.name,
                    "title": t.title,
                    "description": t.description,
                    "inputSchema": t.input_schema,
                    "annotations": {"title": t.title, "readOnlyHint": t.read_only, "destructiveHint": false, "idempotentHint": t.read_only, "openWorldHint": false}
                }))
                .ok()
            })
            .collect()
    }
}

const INSTRUCTIONS: &str = "Tools for Open Knowledge Format (OKF v0.3) bundles: markdown concepts with YAML frontmatter. \
Start with okf_describe, find concepts with okf_search or okf_list, read them with okf_get (refs are namespace/id). \
Trust tiers (unverified < machine-confirmed < human-reviewed) and freshness are derived; prefer current, human-reviewed concepts. \
For agent memory use memory_recall before memory_remember, record disagreements with memory_contradict rather than rewriting, \
and retire with memory_forget (tombstones, never deletion). Validate after writing with okf_validate.";

impl ServerHandler for OkfServer {
    fn get_info(&self) -> ServerConfig {
        let mut info = Implementation::default();
        info.name = "akb".into();
        info.title = Some("akb: OKF knowledge bundles".into());
        info.version = env!("CARGO_PKG_VERSION").into();
        info.description = Some(
            "Open Knowledge Format, AI-XF, LinkML, SPARQL/SHACL, ontology and agent-memory tools"
                .into(),
        );
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_resources_subscribe()
                // No prompts; advertised so that `prompts/list` answers with an empty list.
                .enable_prompts()
                .build(),
        )
        .with_server_info(info)
        .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools()))
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let tb = Arc::clone(&self.toolbox);
        let items = tokio::task::spawn_blocking(move || tb.resources())
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        serde_json::from_value(json!({ "resources": items }))
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let tb = Arc::clone(&self.toolbox);
        let uri = request.uri.clone();
        let text = tokio::task::spawn_blocking(move || tb.read_resource(&uri))
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
            .map_err(|e| ErrorData::resource_not_found(e.message.clone(), Some(e.envelope())))?;
        let r: ReadResourceResult = serde_json::from_value(json!({
            "contents": [{"uri": request.uri, "mimeType": "text/markdown", "text": text}]
        }))
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Ok(r.into())
    }

    async fn subscribe(
        &self,
        request: rmcp::model::SubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.subscriptions.lock().unwrap().insert(request.uri);
        Ok(())
    }

    async fn unsubscribe(
        &self,
        request: rmcp::model::UnsubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.subscriptions.lock().unwrap().remove(&request.uri);
        Ok(())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args: Map<String, Value> = request.arguments.unwrap_or_default();
        let tb = Arc::clone(&self.toolbox);
        let name = request.name.to_string();
        // A tool that is not in tools/list is a protocol error, not a failed tool call.
        if !tb.offers(&name) {
            return Err(ErrorData::invalid_params(
                format!("unknown tool {name:?} (see tools/list)"),
                None,
            ));
        }
        let result = tokio::task::spawn_blocking(move || tb.call(&name, &args))
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Ok(match result {
            Ok(v) => CallToolResult::structured(v),
            Err(e) => CallToolResult::structured_error(e.envelope()),
        }
        .into())
    }
}

/// Serve on stdin/stdout until the client disconnects.
///
/// In proxy mode, `memory/changed` notifications from the memory daemon become MCP
/// `notifications/resources/updated` for `akb-memory://<namespace>`, sent when the client
/// subscribed to that URI or to `akb-memory://`.
pub async fn serve_stdio(toolbox: Toolbox) -> anyhow::Result<()> {
    let notes = toolbox.remote.as_ref().and_then(|r| r.notifications());
    let server = OkfServer::new(toolbox);
    let subs = Arc::clone(&server.subscriptions);
    let (read, write, stdio) = FilteredStdio::start();
    let service = server.serve((read, write)).await?;
    if let Some(notes) = notes {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        std::thread::spawn(move || {
            for n in notes {
                if tx.send(n).is_err() {
                    break;
                }
            }
        });
        let peer = service.peer().clone();
        tokio::spawn(async move {
            while let Some(n) = rx.recv().await {
                let ns = n["params"]["namespace"].as_str().unwrap_or_default();
                let uri = format!("akb-memory://{ns}");
                let wanted = {
                    let s = subs.lock().unwrap();
                    s.contains(&uri) || s.contains("akb-memory://")
                };
                if wanted {
                    let _ = peer
                        .notify_resource_updated(
                            rmcp::model::ResourceUpdatedNotificationParam::new(uri),
                        )
                        .await;
                }
            }
        });
    }
    let quit = service.waiting().await;
    stdio.finish().await;
    quit?;
    Ok(())
}

/// JSON-RPC 2.0 parse error for a line that is not JSON (the id cannot be known).
const PARSE_ERROR: &str =
    r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}"#;

/// stdin/stdout for rmcp with a line filter in front. rmcp drops input that is not JSON without
/// a reply; JSON-RPC 2.0 asks for a parse error (`-32700`, `id: null`), so the filter answers
/// such lines itself and passes every other line through. Output from rmcp and from the filter
/// goes through one writer, so lines never interleave.
struct FilteredStdio {
    input: tokio::task::JoinHandle<()>,
    output: tokio::task::JoinHandle<()>,
}

impl FilteredStdio {
    /// The reader and writer to give rmcp, and the handle that finishes the filter.
    fn start() -> (tokio::io::DuplexStream, tokio::io::DuplexStream, Self) {
        let (read, mut feed) = tokio::io::duplex(1 << 16);
        let (write, from_rmcp) = tokio::io::duplex(1 << 16);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let errors = tx.clone();
        let input = tokio::spawn(async move {
            let mut stdin = tokio::io::BufReader::new(tokio::io::stdin());
            let mut line = vec![];
            loop {
                line.clear();
                match stdin.read_until(b'\n', &mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let text = line.trim_ascii();
                if !text.is_empty()
                    && serde_json::from_slice::<serde::de::IgnoredAny>(text).is_err()
                {
                    let _ = errors.send(PARSE_ERROR.as_bytes().to_vec());
                    continue;
                }
                if feed.write_all(&line).await.is_err() {
                    break;
                }
                if !line.ends_with(b"\n") && feed.write_all(b"\n").await.is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            let mut from_rmcp = tokio::io::BufReader::new(from_rmcp);
            loop {
                let mut line = vec![];
                match from_rmcp.read_until(b'\n', &mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if line.ends_with(b"\n") {
                    line.pop();
                }
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let output = tokio::spawn(async move {
            let mut stdout = tokio::io::stdout();
            while let Some(mut line) = rx.recv().await {
                line.push(b'\n');
                if stdout.write_all(&line).await.is_err() || stdout.flush().await.is_err() {
                    break;
                }
            }
        });
        (read, write, Self { input, output })
    }

    /// Stop reading and flush what rmcp wrote.
    async fn finish(self) {
        self.input.abort();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), self.output).await;
    }
}
