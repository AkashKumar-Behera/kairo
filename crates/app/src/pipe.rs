//! Kairo's control pipe (`\\.\pipe\kairo-control-<pid>`): one JSON line in, one JSON line out per connection.
//! The MCP server inside agy uses it to ask the owner, report actions and reach the numbered screen elements.
//! Plus the stop event that every tool checks (`Local\kairo-stop-<pid>`).

use serde_json::Value;
use std::sync::Arc;

pub type Handler = Arc<dyn Fn(Value) -> Value + Send + Sync>;

pub fn pipe_name() -> String {
    format!(r"\\.\pipe\kairo-control-{}", std::process::id())
}

pub fn stop_event_name() -> String {
    format!(r"Local\kairo-stop-{}", std::process::id())
}

#[cfg(windows)]
pub fn serve(handler: Handler) {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    let name: Vec<u16> = pipe_name().encode_utf16().chain([0]).collect();
    std::thread::spawn(move || loop {
        // SAFETY: a new pipe instance per client; the handle moves into the client thread, which closes it.
        let h = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                std::ptr::null(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }
        // SAFETY: blocks until a client connects (or one already did: ERROR_PIPE_CONNECTED counts as connected).
        let ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0 || std::io::Error::last_os_error().raw_os_error() == Some(535);
        if !ok {
            unsafe { CloseHandle(h) };
            continue;
        }
        let handler = handler.clone();
        let hv = h as usize;
        std::thread::spawn(move || {
            let h = hv as windows_sys::Win32::Foundation::HANDLE;
            let mut buf = vec![];
            let mut chunk = [0u8; 8192];
            // SAFETY: reads/writes on our pipe handle with valid buffers; closed at the end of this thread.
            unsafe {
                loop {
                    let mut n = 0u32;
                    if ReadFile(h, chunk.as_mut_ptr(), chunk.len() as u32, &mut n, std::ptr::null_mut()) == 0 || n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n as usize]);
                    if buf.contains(&b'\n') || buf.len() > 4 << 20 {
                        break;
                    }
                }
                let line = String::from_utf8_lossy(&buf).trim().to_string();
                let reply = match serde_json::from_str::<Value>(&line) {
                    Ok(v) => handler(v),
                    Err(e) => serde_json::json!({ "error": format!("bad request: {e}") }),
                };
                let out = format!("{reply}\n");
                let mut w = 0u32;
                WriteFile(h, out.as_ptr(), out.len() as u32, &mut w, std::ptr::null_mut());
                FlushFileBuffers(h);
                DisconnectNamedPipe(h);
                CloseHandle(h);
            }
        });
    });
}

#[cfg(not(windows))]
pub fn serve(_handler: Handler) {}

/// The emergency stop: a named event every tool process checks, plus the in-process flag.
pub struct StopSwitch {
    #[cfg(windows)]
    event: usize,
}

impl StopSwitch {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            let name: Vec<u16> = stop_event_name().encode_utf16().chain([0]).collect();
            // SAFETY: creates a manual-reset, initially clear named event owned by this process for its lifetime.
            let h = unsafe { windows_sys::Win32::System::Threading::CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
            Self { event: h as usize }
        }
        #[cfg(not(windows))]
        Self {}
    }

    /// Every tool everywhere refuses to act until [`StopSwitch::clear`].
    pub fn set(&self) {
        kairo_mcp_laptop::control::set_stop(true);
        #[cfg(windows)]
        // SAFETY: event handle owned by this struct for the life of the process.
        unsafe {
            windows_sys::Win32::System::Threading::SetEvent(self.event as _);
        }
    }

    pub fn clear(&self) {
        kairo_mcp_laptop::control::set_stop(false);
        #[cfg(windows)]
        // SAFETY: as above.
        unsafe {
            windows_sys::Win32::System::Threading::ResetEvent(self.event as _);
        }
    }
}
