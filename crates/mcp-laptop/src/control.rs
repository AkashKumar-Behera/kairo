//! The line back to Kairo. Tools use it to ask the owner (delete, admin, overwrite …), to report what they did
//! (undo log, learning diary, activity), and to honour the emergency stop word.
//!
//! Inside the Kairo app the handler is set in-process; in the MCP server (a child of agy) it is Kairo's named pipe,
//! whose name arrives in `KAIRO_CONTROL`. Without Kairo every question is answered "no", so nothing risky can run.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

type Handler = Box<dyn Fn(Value) -> Value + Send + Sync>;
static LOCAL: OnceLock<Handler> = OnceLock::new();
static STOP: AtomicBool = AtomicBool::new(false);

/// Kairo itself installs this so in-process tools reach the same policy code as the MCP server does.
pub fn set_local_handler(f: impl Fn(Value) -> Value + Send + Sync + 'static) {
    let _ = LOCAL.set(Box::new(f));
}

/// In-process stop flag (Kairo sets it when the owner says the stop word, clears it a moment later).
pub fn set_stop(on: bool) {
    STOP.store(on, Ordering::SeqCst);
}

fn stop_event_set() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{OpenEventW, WaitForSingleObject};
        const SYNCHRONIZE: u32 = 0x0010_0000;
        let Ok(name) = std::env::var("KAIRO_STOP_EVENT") else { return false };
        let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: opens a named event read-only and closes it again.
        unsafe {
            let h = OpenEventW(SYNCHRONIZE, 0, w.as_ptr());
            if h.is_null() {
                return false;
            }
            let set = WaitForSingleObject(h, 0) == WAIT_OBJECT_0;
            CloseHandle(h);
            set
        }
    }
    #[cfg(not(windows))]
    false
}

/// Err when the owner just said the stop word: every action checks this before touching the laptop.
pub fn check_stop() -> Result<(), String> {
    if STOP.load(Ordering::SeqCst) || stop_event_set() {
        Err("STOPPED: the owner said the stop word. Do nothing more until they ask again.".into())
    } else {
        Ok(())
    }
}

fn round_trip(msg: Value) -> Result<Value, String> {
    if let Some(h) = LOCAL.get() {
        return Ok(h(msg));
    }
    let name = std::env::var("KAIRO_CONTROL").map_err(|_| "Kairo is not running, so the owner cannot be asked".to_string())?;
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&name)
        .map_err(|e| format!("cannot reach Kairo ({e})"))?;
    let line = format!("{msg}\n");
    f.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(f).read_line(&mut reply).map_err(|e| e.to_string())?;
    serde_json::from_str(reply.trim()).map_err(|e| format!("bad reply from Kairo: {e}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The owner said yes (or the target is on an allow list the owner built).
    Yes,
    No(String),
}

/// Ask the owner. `kind` decides the policy Kairo applies (e.g. "delete" needs the Settings switch on).
/// `say` is the exact sentence shown and spoken, e.g. "Delete 12 files in C:\Users\me\Temp (to the Recycle Bin)?"
pub fn ask(kind: &str, say: &str, details: Value) -> Answer {
    match round_trip(json!({ "type": "ask", "kind": kind, "say": say, "details": details })) {
        Ok(v) => match v.get("answer").and_then(Value::as_str) {
            Some("yes") => Answer::Yes,
            _ => Answer::No(v.get("reason").and_then(Value::as_str).unwrap_or("the owner said no").to_string()),
        },
        Err(e) => Answer::No(e),
    }
}

/// Tell Kairo what was done (fire and forget). `undo` describes how to reverse it, if it can be reversed.
pub fn report(tool: &str, args: &Value, ok: bool, text: &str, undo: Option<Value>) {
    let _ = round_trip(json!({ "type": "did", "tool": tool, "args": args, "ok": ok, "text": text, "undo": undo }));
}

/// Read a value Kairo keeps (e.g. the numbered screen elements), or Null.
pub fn query(what: &str) -> Value {
    round_trip(json!({ "type": "query", "what": what })).unwrap_or(Value::Null)
}

/// Hands an operation to Kairo (numbered elements, coding tasks, undo, admin work, …). None when Kairo is not
/// reachable at all, so the caller can fall back to doing it locally where that is safe.
pub fn call(op: &str, args: Value) -> Option<Result<Value, String>> {
    if LOCAL.get().is_none() && std::env::var("KAIRO_CONTROL").is_err() {
        return None;
    }
    Some(match round_trip(json!({ "type": "call", "op": op, "args": args })) {
        Ok(v) => match v.get("error").and_then(Value::as_str) {
            Some(e) => Err(e.to_string()),
            None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
        },
        Err(e) => Err(e),
    })
}
