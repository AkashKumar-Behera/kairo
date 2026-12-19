//! kairo-mcp-laptop: the local laptop MCP server (stdio, newline-delimited JSON-RPC 2.0).
//!
//! Phase 1 is only the protocol shell plus one `laptop_health` tool, so `.mcp.json` and `.agents/mcp_config.json`
//! point at something real that answers. Phase 3 adds the input, app, window, file, volume and screen-state tools
//! (ported from the old laptop-control `screen.rs` / `ui.rs` SendInput and UI Automation code).

use serde_json::{Value, json};

pub const SERVER_NAME: &str = "kairo-laptop";

/// Protocol versions this server speaks, newest first.
const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Kairo's local laptop tools. Use these before any other way of controlling the laptop: they are fast and local.";

fn tools() -> Value {
    json!([{
        "name": "laptop_health",
        "description": "Check that the local Kairo laptop MCP is running. Returns its version and platform.",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
        "annotations": { "readOnlyHint": true }
    }])
}

fn ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

fn text_result(text: String, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn call_tool(params: &Value) -> Value {
    match params.get("name").and_then(Value::as_str) {
        Some("laptop_health") => text_result(
            format!("{SERVER_NAME} {} running on {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS),
            false,
        ),
        Some(other) => text_result(format!("unknown tool: {other}"), true),
        None => text_result("tools/call needs a tool name".into(), true),
    }
}

/// Answers one JSON-RPC message. Notifications (no `id`) get no reply.
pub fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let reply = match msg.get("method").and_then(Value::as_str) {
        Some("initialize") => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = PROTOCOL_VERSIONS.iter().find(|v| **v == asked).unwrap_or(&PROTOCOL_VERSIONS[0]);
            ok(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS
                }),
            )
        }
        Some("ping") => ok(id, json!({})),
        Some("tools/list") => ok(id, json!({ "tools": tools() })),
        Some("tools/call") => ok(id, call_tool(&params)),
        Some(m) => err(id, -32601, format!("method not found: {m}")),
        None => err(id, -32600, "invalid request: no method"),
    };
    Some(reply)
}

/// Answers one raw input line. Bad JSON gets a parse error with a null id, as JSON-RPC asks.
pub fn handle_line(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let reply = match serde_json::from_str::<Value>(line) {
        Ok(msg) => handle(&msg)?,
        Err(e) => err(Value::Null, -32700, format!("parse error: {e}")),
    };
    Some(reply.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(line: &str) -> Value {
        serde_json::from_str(&handle_line(line).expect("a reply")).unwrap()
    }

    #[test]
    fn initialize_echoes_a_known_version() {
        let r = call(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#);
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], SERVER_NAME);
    }

    #[test]
    fn initialize_with_unknown_version_offers_newest() {
        let r = call(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#);
        assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
    }

    #[test]
    fn notifications_get_no_reply() {
        assert!(handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    }

    #[test]
    fn lists_and_calls_health() {
        let r = call(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        assert_eq!(r["result"]["tools"][0]["name"], "laptop_health");
        let r = call(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"laptop_health","arguments":{}}}"#);
        assert_eq!(r["result"]["isError"], false);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().starts_with(SERVER_NAME));
    }

    #[test]
    fn unknown_method_and_bad_json_are_errors() {
        assert_eq!(call(r#"{"jsonrpc":"2.0","id":4,"method":"nope"}"#)["error"]["code"], -32601);
        assert_eq!(call("{not json")["error"]["code"], -32700);
    }
}
