//! Minimal blocking MCP client over Streamable HTTP (JSON or SSE replies), used to run tools on a
//! running Bitacora or on a short-lived local session (ADR-037).

use std::time::Duration;

use anyhow::{Context as _, bail};
use bitacora_mcp::local::{LocalError, LocalOutput};
use serde_json::{Value, json};

/// MCP protocol version announced in `initialize`.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// Why [`McpClient::connect`] failed.
#[derive(Debug)]
pub enum ConnectError {
    /// Nothing answers at the endpoint (no running instance).
    Unreachable(String),
    /// Something answered but the handshake failed (bad token, not an MCP server, ...).
    Failed(anyhow::Error),
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(why) => write!(f, "no Bitacora MCP endpoint reachable: {why}"),
            Self::Failed(e) => write!(f, "{e:#}"),
        }
    }
}

impl std::error::Error for ConnectError {}

/// An initialized MCP session.
#[derive(Debug)]
pub struct McpClient {
    agent: ureq::Agent,
    endpoint: String,
    auth: String,
    session: Option<String>,
    next_id: u64,
}

/// JSON-RPC message in a reply body: plain JSON or the `data:` lines of an SSE stream.
pub fn rpc_message(body: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(body.trim()) {
        return Some(v);
    }
    body.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(|v| v.get("id").is_some())
}

/// Splits a `tools/call` result into the CLI outcome.
pub fn tool_outcome(result: &Value) -> Result<LocalOutput, LocalError> {
    let markdown = result["content"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|c| c["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let structured = result.get("structuredContent").cloned();
    if result["isError"].as_bool() == Some(true) {
        let body = structured.unwrap_or(Value::Null);
        let mut err = LocalError::new(
            body["code"].as_str().unwrap_or("ERROR"),
            body["message"].as_str().unwrap_or(markdown.as_str()),
        );
        if let Value::Object(mut extra) = body {
            extra.remove("code");
            extra.remove("message");
            if !extra.is_empty() {
                err.extra = Some(Value::Object(extra));
            }
        }
        return Err(err);
    }
    let value = structured.unwrap_or_else(|| Value::String(markdown.clone()));
    Ok(LocalOutput { value, markdown })
}

impl McpClient {
    /// Opens a session at `endpoint` (`http://127.0.0.1:<port>/mcp`) with a bearer `token`.
    pub fn connect(endpoint: &str, token: &str) -> Result<Self, ConnectError> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .http_status_as_error(false)
            .user_agent(concat!("bitacora-cli/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        let mut client = Self {
            agent,
            endpoint: endpoint.to_owned(),
            auth: format!("Bearer {}", token.trim()),
            session: None,
            next_id: 1,
        };
        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "bitacora-cli", "version": env!("CARGO_PKG_VERSION")},
        });
        let req = client.request("initialize", init);
        let (status, session, body) = client
            .post(&req)
            .map_err(|e| ConnectError::Unreachable(format!("{e}")))?;
        match status {
            200..=299 => {}
            401 | 403 => {
                return Err(ConnectError::Failed(anyhow::anyhow!(
                    "the MCP endpoint {endpoint} rejected the token (HTTP {status})"
                )));
            }
            _ => {
                return Err(ConnectError::Failed(anyhow::anyhow!(
                    "the MCP endpoint {endpoint} answered HTTP {status}: {}",
                    body.chars().take(200).collect::<String>()
                )));
            }
        }
        client.session = session;
        let reply = rpc_message(&body)
            .ok_or_else(|| ConnectError::Failed(anyhow::anyhow!("no initialize reply")))?;
        if let Some(e) = reply.get("error") {
            return Err(ConnectError::Failed(anyhow::anyhow!(
                "initialize failed: {e}"
            )));
        }
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        client
            .post(&note)
            .map_err(|e| ConnectError::Failed(e.context("notifications/initialized")))?;
        Ok(client)
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
    }

    fn post(&self, body: &Value) -> anyhow::Result<(u16, Option<String>, String)> {
        let mut req = self
            .agent
            .post(&self.endpoint)
            .header("Authorization", &self.auth)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json");
        if let Some(s) = &self.session {
            req = req.header("Mcp-Session-Id", s);
        }
        let mut resp = req.send(body.to_string())?;
        let status = resp.status().as_u16();
        let session = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        Ok((status, session, text))
    }

    /// Runs a JSON-RPC request and returns its `result`.
    fn rpc(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        let req = self.request(method, params);
        let (status, _, body) = self
            .post(&req)
            .with_context(|| format!("{method} request"))?;
        if !(200..300).contains(&status) {
            bail!(
                "{method}: HTTP {status}: {}",
                body.chars().take(200).collect::<String>()
            );
        }
        let msg = rpc_message(&body).with_context(|| format!("{method}: no JSON-RPC reply"))?;
        if let Some(e) = msg.get("error") {
            bail!("{method}: {}", e["message"].as_str().unwrap_or("error"));
        }
        Ok(msg.get("result").cloned().unwrap_or(Value::Null))
    }

    /// `tools/call`: transport failures are `Err`, tool failures the inner `Err`.
    pub fn call(
        &mut self,
        name: &str,
        arguments: Value,
    ) -> anyhow::Result<Result<LocalOutput, LocalError>> {
        let arguments = if arguments.is_null() {
            json!({})
        } else {
            arguments
        };
        let result = self.rpc("tools/call", json!({"name": name, "arguments": arguments}))?;
        Ok(tool_outcome(&result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_json_and_sse_replies() {
        let v = rpc_message(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#).expect("json");
        assert_eq!(v["id"], 1);
        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{}}\n\n";
        assert_eq!(rpc_message(sse).expect("sse")["id"], 2);
        assert!(rpc_message("garbage").is_none());
    }

    #[test]
    fn splits_success_and_error_results() {
        let ok = json!({"content": [{"type": "text", "text": "2 task(s)"}],
                        "structuredContent": {"tasks": []}});
        let out = tool_outcome(&ok).expect("ok");
        assert_eq!(out.markdown, "2 task(s)");
        assert!(out.value["tasks"].is_array());
        let err = json!({"isError": true, "content": [{"type": "text", "text": "x"}],
                         "structuredContent": {"code": "NOT_FOUND", "message": "page x not found",
                                               "current": "v1"}});
        let e = tool_outcome(&err).expect_err("error");
        assert_eq!(e.code, "NOT_FOUND");
        assert_eq!(e.extra.expect("extra")["current"], "v1");
    }
}
