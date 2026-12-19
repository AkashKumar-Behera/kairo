//! kairo-mcp-laptop: the local laptop MCP server (stdio, newline-delimited JSON-RPC 2.0).
//!
//! Phase 2 tools: `laptop_health`, `app_open`, `app_list`, `site_open`. Phase 3 adds input, window, file, volume and
//! screen-state tools (ported from the old laptop-control `screen.rs` / `ui.rs` SendInput and UI Automation code).

pub mod apps;

use apps::{AppIndex, Resolve};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::OnceLock;

pub const SERVER_NAME: &str = "kairo-laptop";

/// Protocol versions this server speaks, newest first.
const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Kairo's local laptop tools. Use these before any other way of controlling the laptop: they are fast and local.";

fn tools() -> Value {
    json!([
        {
            "name": "laptop_health",
            "description": "Check that the local Kairo laptop MCP is running. Returns its version and platform.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "app_open",
            "description": "Open an installed app (or a known site) by the name the owner said, e.g. \"chrome\", \"notepad\", \"spotify\". Fastest way to open anything.",
            "inputSchema": { "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"], "additionalProperties": false }
        },
        {
            "name": "app_list",
            "description": "List installed apps whose name contains the query (all apps if empty). Use when app_open says a name is unknown or ambiguous.",
            "inputSchema": { "type": "object", "properties": { "query": { "type": "string" } }, "additionalProperties": false },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "site_open",
            "description": "Open a web address (https://...) or a known site name (\"youtube\", \"gmail\") in the default browser.",
            "inputSchema": { "type": "object", "properties": { "target": { "type": "string" } }, "required": ["target"], "additionalProperties": false }
        }
    ])
}

/// The Kairo folder: `KAIRO_HOME`, else the first parent of this exe that holds AGENTS.md, else the working directory.
pub fn workspace_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("KAIRO_HOME") {
        return PathBuf::from(h);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.ancestors().find(|d| d.join("AGENTS.md").is_file()) {
            return d.to_path_buf();
        }
    std::env::current_dir().unwrap_or_default()
}

/// The app index with the owner's memory files, loaded once on first use.
pub fn load_index(dir: &std::path::Path) -> Result<AppIndex, String> {
    let mut idx = AppIndex::load_installed()?;
    let read = |f: &str| std::fs::read_to_string(dir.join("memory").join(f)).unwrap_or_default();
    idx.add_memory(&read("apps.md"), &read("sites.md"));
    Ok(idx)
}

fn cache_file(dir: &std::path::Path) -> PathBuf {
    dir.join("memory").join("session").join("apps-index.json")
}

/// The last saved app list (instant), with the owner's memory files. None if there is no cache yet.
pub fn load_index_cached(dir: &std::path::Path) -> Option<AppIndex> {
    let apps: Vec<apps::App> = serde_json::from_str(&std::fs::read_to_string(cache_file(dir)).ok()?).ok()?;
    let mut idx = AppIndex::new(apps);
    let read = |f: &str| std::fs::read_to_string(dir.join("memory").join(f)).unwrap_or_default();
    idx.add_memory(&read("apps.md"), &read("sites.md"));
    Some(idx)
}

/// Saves the installed-app list so the next session has it at once (git-ignored runtime file).
pub fn save_index_cache(dir: &std::path::Path, idx: &AppIndex) {
    let f = cache_file(dir);
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(json) = serde_json::to_string(&idx.apps) {
        let _ = std::fs::write(f, json);
    }
}

fn index() -> Result<&'static AppIndex, String> {
    static INDEX: OnceLock<Result<AppIndex, String>> = OnceLock::new();
    INDEX.get_or_init(|| load_index(&workspace_dir())).as_ref().map_err(Clone::clone)
}

fn arg<'a>(params: &'a Value, k: &str) -> &'a str {
    params.get("arguments").and_then(|a| a.get(k)).and_then(Value::as_str).unwrap_or("").trim()
}

fn open_by_name(idx: &AppIndex, name: &str) -> (String, bool) {
    match idx.resolve(name) {
        Resolve::App { app, .. } => match apps::launch(&app) {
            Ok(()) => (format!("Opened {}.", app.name), false),
            Err(e) => (e, true),
        },
        Resolve::Site { name, url } => match apps::open_url(&url) {
            Ok(()) => (format!("Opened {name} ({url}) in the browser."), false),
            Err(e) => (e, true),
        },
        Resolve::Ambiguous(v) => (format!("\"{name}\" matches several apps: {}. Ask which one.", v.join(", ")), true),
        Resolve::None => (format!("No installed app or known site called \"{name}\". Try app_list."), true),
    }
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
        Some("app_open") => match index() {
            Ok(idx) => {
                let (t, e) = open_by_name(idx, arg(params, "name"));
                text_result(t, e)
            }
            Err(e) => text_result(e, true),
        },
        Some("app_list") => match index() {
            Ok(idx) => {
                let q = arg(params, "query").to_lowercase();
                let names: Vec<&str> =
                    idx.apps.iter().filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q)).map(|a| a.name.as_str()).collect();
                text_result(if names.is_empty() { "no matching apps".into() } else { names.join("\n") }, false)
            }
            Err(e) => text_result(e, true),
        },
        Some("site_open") => {
            let t = arg(params, "target");
            if t.starts_with("https://") || t.starts_with("http://") {
                match apps::open_url(t) {
                    Ok(()) => text_result(format!("Opened {t}."), false),
                    Err(e) => text_result(e, true),
                }
            } else {
                let fallback;
                let idx = match index() {
                    Ok(i) => i,
                    Err(_) => {
                        fallback = AppIndex::new(Vec::new());
                        &fallback
                    }
                };
                match idx.resolve(t) {
                    Resolve::Site { url, .. } => match apps::open_url(&url) {
                        Ok(()) => text_result(format!("Opened {url}."), false),
                        Err(e) => text_result(e, true),
                    },
                    _ => text_result(format!("unknown site \"{t}\"; give a full https:// address"), true),
                }
            }
        }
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
        assert_eq!(r["result"]["tools"].as_array().unwrap().len(), 4);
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
