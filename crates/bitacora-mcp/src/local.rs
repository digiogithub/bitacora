//! In-process access to the MCP tools without HTTP (ADR-037): the CLI query mode calls the read
//! tools against an index-backed [`GraphReader`] through the very functions the MCP handlers use,
//! so a CLI answer and an MCP answer are the same JSON and Markdown. Write tools are not
//! dispatched here: they need the single-writer pipeline of a running session, which the CLI
//! reaches over the MCP endpoint (audit, policy and undo included).

use std::sync::Arc;

use serde::de::DeserializeOwned;

use crate::reader::GraphReader;
use crate::render::{Code, ToolError, ToolOutput};
use crate::status::{DisabledSync, SyncStatusProvider};
use crate::tools;
use crate::write_tools::{DELETE_TOOLS, WRITE_TOOLS};

/// One entry of the tool catalog.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDescriptor {
    /// Tool name (`search`, `tasks`, ...).
    pub name: String,
    /// Description shown to agents.
    pub description: String,
    /// JSON Schema of the arguments.
    pub input_schema: serde_json::Value,
    /// What the tool needs: read, write or delete.
    pub access: Access,
}

/// Scope a tool needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Read-only tool.
    Read,
    /// Needs the `write` scope and writes enabled.
    Write,
    /// Needs the `delete` scope and deletes enabled.
    Delete,
}

impl Access {
    /// `read`, `write` or `delete`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Delete => "delete",
        }
    }
}

/// Scope `name` needs (unknown names count as read; dispatch rejects them).
pub fn access_of(name: &str) -> Access {
    if DELETE_TOOLS.contains(&name) {
        Access::Delete
    } else if WRITE_TOOLS.contains(&name) {
        Access::Write
    } else {
        Access::Read
    }
}

/// Every tool the MCP server declares, sorted by name.
pub fn catalog() -> Vec<ToolDescriptor> {
    let mut out = crate::handler::tool_catalog();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Read tools that need a live service the CLI does not have in-process (semantic search goes
/// through Pando; sync status through the sync engine).
pub const LIVE_ONLY_TOOLS: &[&str] = &["semantic_search", "related_blocks"];

/// Successful result: structured JSON plus the Markdown rendering agents see.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalOutput {
    /// Structured content.
    pub value: serde_json::Value,
    /// Markdown text content.
    pub markdown: String,
}

/// A tool failure with the MCP error code (`NOT_FOUND`, `INVALID_ARGUMENT`, ...).
#[derive(Debug, Clone, PartialEq)]
pub struct LocalError {
    /// Machine-readable code.
    pub code: String,
    /// Human-readable message.
    pub message: String,
    /// Extra structured fields.
    pub extra: Option<serde_json::Value>,
}

impl std::fmt::Display for LocalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for LocalError {}

impl LocalError {
    /// Error with a code and message.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            extra: None,
        }
    }

    /// The structured error body MCP returns (`{code, message, ...extra}`).
    pub fn to_value(&self) -> serde_json::Value {
        let mut body = serde_json::json!({ "code": self.code, "message": self.message });
        if let (Some(obj), Some(serde_json::Value::Object(extra))) =
            (body.as_object_mut(), self.extra.as_ref())
        {
            for (k, v) in extra {
                obj.insert(k.clone(), v.clone());
            }
        }
        body
    }
}

impl From<ToolError> for LocalError {
    fn from(e: ToolError) -> Self {
        Self {
            code: e.code.as_str().to_owned(),
            message: e.message,
            extra: e.extra,
        }
    }
}

impl From<ToolOutput> for LocalOutput {
    fn from(o: ToolOutput) -> Self {
        Self {
            value: o.value,
            markdown: o.markdown,
        }
    }
}

/// Read tools over one graph reader, without a server.
#[derive(Clone)]
pub struct LocalTools {
    reader: Arc<dyn GraphReader>,
    sync: Arc<dyn SyncStatusProvider>,
}

impl std::fmt::Debug for LocalTools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalTools").finish_non_exhaustive()
    }
}

fn args<T: DeserializeOwned>(v: serde_json::Value) -> Result<T, ToolError> {
    let v = if v.is_null() {
        serde_json::Value::Object(serde_json::Map::new())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| ToolError::invalid(format!("invalid arguments: {e}")))
}

impl LocalTools {
    /// Tools over `reader`; `git_sync_status` reports `disabled`.
    pub fn new(reader: Arc<dyn GraphReader>) -> Self {
        Self {
            reader,
            sync: Arc::new(DisabledSync),
        }
    }

    /// Report sync state from `sync` instead.
    #[must_use]
    pub fn with_sync(mut self, sync: Arc<dyn SyncStatusProvider>) -> Self {
        self.sync = sync;
        self
    }

    /// Whether [`LocalTools::call`] can run `name` in-process.
    pub fn supports(name: &str) -> bool {
        access_of(name) == Access::Read
            && !LIVE_ONLY_TOOLS.contains(&name)
            && crate::handler::tool_catalog()
                .iter()
                .any(|t| t.name == name)
    }

    /// Run the read tool `name` with JSON `arguments` (`null` = no arguments).
    pub fn call(
        &self,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<LocalOutput, LocalError> {
        let r: &dyn GraphReader = &*self.reader;
        let out = match name {
            "ping" => Ok(ToolOutput {
                value: serde_json::Value::String("pong".to_owned()),
                markdown: "pong".to_owned(),
            }),
            "get_graph_info" => tools::get_graph_info(r, args(arguments)?),
            "list_graphs" => tools::list_graphs(r),
            "search" => tools::search(r, args(arguments)?),
            "get_page" => tools::get_page(r, args(arguments)?),
            "list_pages" => tools::list_pages(r, args(arguments)?),
            "get_page_blocks_tree" => tools::get_page_blocks_tree(r, args(arguments)?),
            "get_block_tree" => tools::block_tree(r, args(arguments)?),
            "get_block" => tools::get_block(r, args(arguments)?),
            "list_journals" => tools::list_journals(r, args(arguments)?),
            "get_today_journal" => tools::get_today_journal(r, args(arguments)?),
            "backlinks" => tools::backlinks(r, args(arguments)?),
            "tasks" => tools::tasks(r, args(arguments)?),
            "query" => tools::query_tool(r, args(arguments)?),
            "git_sync_status" => tools::sync_status_output(&self.sync.status()),
            other if LIVE_ONLY_TOOLS.contains(&other) => Err(ToolError::new(
                Code::NotSupported,
                format!("`{other}` needs a running Bitacora (semantic search through Pando)"),
            )),
            other if access_of(other) != Access::Read => Err(ToolError::new(
                Code::ReadOnly,
                format!("`{other}` writes to the graph; it runs through a session, not in-process"),
            )),
            other => Err(ToolError::new(
                Code::NotFound,
                format!("unknown tool `{other}`"),
            )),
        };
        Ok(out?.into())
    }
}
