//! Top-level windows: list, find, focus (and check it really is in front), close, minimise, maximise, restore.

use serde::Serialize;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub pid: u32,
    /// Full path of the process image, "" if Windows would not say (e.g. an administrator process).
    pub exe: String,
    pub class: String,
    pub minimized: bool,
    pub maximized: bool,
    pub rect: [i32; 4],
}

impl Win {
    /// "chrome" for C:\...\chrome.exe
    pub fn exe_stem(&self) -> String {
        std::path::Path::new(&self.exe).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
    }
}

fn h(x: isize) -> HWND {
    x as HWND
}

pub fn exe_of_pid(pid: u32) -> String {
    // SAFETY: handle is checked and closed; the buffer outlives the call.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut n);
        CloseHandle(p);
        if ok == 0 { String::new() } else { String::from_utf16_lossy(&buf[..n as usize]) }
    }
}

fn text_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: buffer length passed matches.
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: buffer length passed matches.
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn info(hwnd: isize) -> Option<Win> {
    let w = h(hwnd);
    // SAFETY: plain queries on a window handle; a stale handle just fails.
    unsafe {
        if IsWindow(w) == 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetWindowRect(w, &mut r);
        Some(Win {
            hwnd,
            title: text_of(w),
            pid,
            exe: exe_of_pid(pid),
            class: class_of(w),
            minimized: IsIconic(w) != 0,
            maximized: IsZoomed(w) != 0,
            rect: [r.left, r.top, r.right, r.bottom],
        })
    }
}

/// A window a person would call "a window": visible, titled, not a tool window, not owned, not cloaked.
fn is_app_window(w: HWND) -> bool {
    // SAFETY: plain queries.
    unsafe {
        if IsWindowVisible(w) == 0 || !GetWindow(w, GW_OWNER).is_null() {
            return false;
        }
        let ex = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, &mut cloaked as *mut _ as _, 4);
        if cloaked != 0 {
            return false;
        }
        GetWindowTextLengthW(w) > 0
    }
}

/// All app windows, front to back (z-order).
pub fn list() -> Vec<Win> {
    unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> i32 {
        // SAFETY: lp is the &mut Vec passed below, alive for the whole EnumWindows call.
        let v = unsafe { &mut *(lp as *mut Vec<isize>) };
        if is_app_window(w) {
            v.push(w as isize);
        }
        1
    }
    let mut hs: Vec<isize> = vec![];
    // SAFETY: callback only touches the vector behind lp.
    unsafe { EnumWindows(Some(cb), &mut hs as *mut _ as LPARAM) };
    hs.into_iter().filter_map(info).filter(|w| w.title != "Program Manager").collect()
}

pub fn foreground() -> Option<Win> {
    // SAFETY: plain query.
    let f = unsafe { GetForegroundWindow() };
    if f.is_null() { None } else { info(f as isize) }
}

/// Windows whose title contains `q`, or whose program is called `q` ("chrome", "code"). Best match first.
pub fn find(q: &str) -> Vec<Win> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let qs = q.replace(' ', "");
    let mut scored: Vec<(u8, Win)> = list()
        .into_iter()
        .filter_map(|w| {
            let t = w.title.to_lowercase();
            let s = if w.exe_stem() == qs || w.exe_stem() == q {
                3
            } else if t == q {
                3
            } else if t.contains(&q) {
                2
            } else if w.exe_stem().contains(&qs) {
                1
            } else {
                0
            };
            (s > 0).then_some((s, w))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().map(|(_, w)| w).collect()
}

/// Brings a window to the front and checks that Windows really put it there.
pub fn focus(hwnd: isize) -> Result<Win, String> {
    crate::control::check_stop()?;
    let w = h(hwnd);
    for attempt in 0..4 {
        // SAFETY: Win32 calls on a window handle; AttachThreadInput is undone in the same block.
        unsafe {
            if IsWindow(w) == 0 {
                return Err("that window has closed".into());
            }
            if IsIconic(w) != 0 {
                ShowWindow(w, SW_RESTORE);
            } else {
                ShowWindow(w, SW_SHOW);
            }
            crate::input::nudge_foreground_rights();
            let fg = GetForegroundWindow();
            let fg_thread = if fg.is_null() { 0 } else { GetWindowThreadProcessId(fg, std::ptr::null_mut()) };
            let me = GetCurrentThreadId();
            let attached = attempt > 0 && fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, 1) != 0;
            SetForegroundWindow(w);
            BringWindowToTop(w);
            if attached {
                AttachThreadInput(me, fg_thread, 0);
            }
        }
        std::thread::sleep(Duration::from_millis(80 + attempt * 60));
        if let Some(f) = foreground()
            && (f.hwnd == hwnd || f.pid == info(hwnd).map(|i| i.pid).unwrap_or(0))
        {
            return info(hwnd).ok_or_else(|| "that window has closed".into());
        }
    }
    let name = info(hwnd).map(|i| i.title).unwrap_or_default();
    Err(format!("Windows would not bring \"{name}\" to the front (another app may be holding focus)"))
}

fn post(hwnd: isize, cmd: i32) -> Result<(), String> {
    crate::control::check_stop()?;
    // SAFETY: ShowWindow on a handle; stale handles fail harmlessly.
    unsafe {
        if IsWindow(h(hwnd)) == 0 {
            return Err("that window has closed".into());
        }
        ShowWindow(h(hwnd), cmd);
    }
    Ok(())
}

pub fn minimize(hwnd: isize) -> Result<(), String> {
    post(hwnd, SW_MINIMIZE)?;
    std::thread::sleep(Duration::from_millis(150));
    if info(hwnd).map(|i| i.minimized).unwrap_or(false) { Ok(()) } else { Err("the window did not minimise".into()) }
}

pub fn maximize(hwnd: isize) -> Result<(), String> {
    post(hwnd, SW_MAXIMIZE)?;
    std::thread::sleep(Duration::from_millis(150));
    let _ = focus(hwnd);
    if info(hwnd).map(|i| i.maximized).unwrap_or(false) { Ok(()) } else { Err("the window did not maximise".into()) }
}

/// Moves a window onto the monitor `r` ([left, top, right, bottom]) and maximises it there.
pub fn move_to(hwnd: isize, r: [i32; 4]) {
    let h = hwnd as HWND;
    // SAFETY: plain window calls on a window handle; a stale handle just fails.
    unsafe {
        ShowWindow(h, SW_RESTORE);
        SetWindowPos(h, std::ptr::null_mut(), r[0] + 40, r[1] + 40, (r[2] - r[0]) * 3 / 4, (r[3] - r[1]) * 3 / 4, SWP_NOZORDER | SWP_NOACTIVATE);
        ShowWindow(h, SW_MAXIMIZE);
    }
    std::thread::sleep(Duration::from_millis(120));
}

pub fn restore(hwnd: isize) -> Result<(), String> {
    post(hwnd, SW_RESTORE)?;
    focus(hwnd).map(|_| ())
}

/// Politely asks a window to close (like clicking X), then waits up to `wait_ms` to see it go.
/// Ok(true) = closed; Ok(false) = still open (often a "save changes?" dialog is showing).
pub fn close(hwnd: isize, wait_ms: u64) -> Result<bool, String> {
    crate::control::check_stop()?;
    // SAFETY: posts WM_CLOSE; the app decides what to do.
    unsafe {
        if IsWindow(h(hwnd)) == 0 {
            return Ok(true);
        }
        PostMessageW(h(hwnd), WM_CLOSE, 0, 0);
    }
    let t = Instant::now();
    while t.elapsed().as_millis() < wait_ms as u128 {
        std::thread::sleep(Duration::from_millis(100));
        // SAFETY: plain queries.
        if unsafe { IsWindow(h(hwnd)) == 0 || IsWindowVisible(h(hwnd)) == 0 } {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Waits for an app window matching `pred` that was not in `before`. Returns the newest such window.
pub fn wait_new(before: &[isize], timeout_ms: u64, pred: impl Fn(&Win) -> bool) -> Option<Win> {
    let t = Instant::now();
    while t.elapsed().as_millis() < timeout_ms as u128 {
        if let Some(w) = list().into_iter().find(|w| !before.contains(&w.hwnd) && pred(w)) {
            return Some(w);
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    None
}

/// Waits for any app window matching `pred` (new or old).
pub fn wait_any(timeout_ms: u64, pred: impl Fn(&Win) -> bool) -> Option<Win> {
    let t = Instant::now();
    loop {
        if let Some(w) = list().into_iter().find(|w| pred(w)) {
            return Some(w);
        }
        if t.elapsed().as_millis() >= timeout_ms as u128 {
            return None;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}
