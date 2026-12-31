//! rmcp (official MCP Rust SDK) adapter: serves the [`Toolbox`] over stdio.

use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Map, Value, json};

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
    let service = server.serve(rmcp::transport::stdio()).await?;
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
    service.waiting().await?;
    Ok(())
}
