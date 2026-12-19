//! stdio entry point: one JSON-RPC message per line in, one reply per line out. Logs go to stderr only.
//! `--kairo-launch …` turns this exe into the breakaway launcher instead (see launch.rs).
use std::io::{self, BufRead, Write};

fn main() {
    // Kairo runs agy with its own profile folder as USERPROFILE/HOME (so agy loads only Kairo's MCP servers). Put the
    // owner's real profile back before anything else: apps and files opened from here must see the owner's own.
    for (var, real) in [("USERPROFILE", "KAIRO_REAL_USERPROFILE"), ("HOME", "KAIRO_REAL_HOME")] {
        match std::env::var_os(real) {
            // SAFETY: single-threaded at this point (nothing else started yet).
            Some(v) if !v.is_empty() => unsafe { std::env::set_var(var, v) },
            Some(_) => unsafe { std::env::remove_var(var) },
            None => {}
        }
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(kairo_mcp_laptop::launch::FLAG) {
        std::process::exit(kairo_mcp_laptop::launch::child_main(&args[1..]));
    }
    #[cfg(windows)]
    // SAFETY: process-wide DPI setting, before any window or coordinate call.
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if let Some(reply) = kairo_mcp_laptop::handle_line(&line)
            && writeln!(out, "{reply}").and_then(|_| out.flush()).is_err()
        {
            break;
        }
    }
}
