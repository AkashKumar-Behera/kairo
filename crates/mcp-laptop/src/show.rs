//! Show mode and the work display. Show mode: before Kairo presses or clicks something, its own animated cursor
//! glides there first (drawn by the Kairo app; the real mouse is not moved). Work display: apps and sites Kairo
//! opens go to a chosen second monitor (e.g. a virtual one), so the owner keeps the laptop screen.

use std::path::PathBuf;
use std::sync::OnceLock;

type Hook = Box<dyn Fn(i32, i32) + Send + Sync>;
static HOOK: OnceLock<Hook> = OnceLock::new();

/// Set by the Kairo app: shows its cursor at (x, y) (physical screen pixels) and returns when it has arrived.
pub fn set_point_hook(f: impl Fn(i32, i32) + Send + Sync + 'static) {
    let _ = HOOK.set(Box::new(f));
}

/// Called right before a press or click at (x, y). Does nothing outside the Kairo app or with Show mode off.
pub fn point(x: i32, y: i32) {
    if let Some(h) = HOOK.get() {
        h(x, y);
    }
}

fn display_file() -> PathBuf {
    crate::workspace_dir().join("memory").join("session").join("display.json")
}

/// The monitor Kairo works on, if one was chosen and is present: [left, top, right, bottom].
pub fn work_monitor() -> Option<[i32; 4]> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(display_file()).ok()?).ok()?;
    let r: [i32; 4] = serde_json::from_value(v["rect"].clone()).ok()?;
    #[cfg(windows)]
    {
        // only while that monitor still exists
        monitors().into_iter().any(|m| m == r).then_some(r)
    }
    #[cfg(not(windows))]
    {
        Some(r)
    }
}

/// Writes (Some) or clears (None) the chosen work monitor; the MCP server process reads the same file.
pub fn set_work_monitor(rect: Option<[i32; 4]>) {
    let f = display_file();
    match rect {
        Some(r) => {
            if let Some(d) = f.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(&f, serde_json::json!({ "rect": r }).to_string());
        }
        None => {
            let _ = std::fs::remove_file(&f);
        }
    }
}

/// All monitors, primary first: [left, top, right, bottom] in physical pixels.
#[cfg(not(windows))]
pub fn monitors() -> Vec<[i32; 4]> {
    Vec::new()
}

#[cfg(windows)]
pub fn monitors() -> Vec<[i32; 4]> {
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
    use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
        // SAFETY: `data` is the &mut Vec passed below; `info` is a properly sized MONITORINFO.
        unsafe {
            let out = &mut *(data as *mut Vec<([i32; 4], bool)>);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(m, &mut info) != 0 {
                let r = info.rcMonitor;
                out.push(([r.left, r.top, r.right, r.bottom], info.dwFlags & MONITORINFOF_PRIMARY != 0));
            }
        }
        1
    }
    let mut v: Vec<([i32; 4], bool)> = vec![];
    // SAFETY: the callback only writes into `v`, which outlives the call.
    unsafe {
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(each), &mut v as *mut _ as LPARAM);
    }
    v.sort_by_key(|(_, primary)| !primary);
    v.into_iter().map(|(r, _)| r).collect()
}

/// Moves a window Kairo just opened onto the work monitor (maximised there). No work monitor: nothing happens.
#[cfg(windows)]
pub fn place(hwnd: isize) {
    let Some(r) = work_monitor() else { return };
    crate::win::move_to(hwnd, r);
}
