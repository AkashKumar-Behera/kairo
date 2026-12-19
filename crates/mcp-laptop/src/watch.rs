//! Screen state: a WinEvent hook that reports every change of the front window (and its title), so Kairo always
//! knows what "this window" means without a screenshot.

use std::sync::OnceLock;
use std::sync::mpsc::Sender;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, GetMessageW, TranslateMessage, EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, MSG,
    OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

static TX: OnceLock<Sender<crate::win::Win>> = OnceLock::new();

unsafe extern "system" fn on_event(_h: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, _child: i32, _thread: u32, _time: u32) {
    if id_object != OBJID_WINDOW || hwnd.is_null() {
        return;
    }
    // title changes only matter for the window in front
    // SAFETY: plain query.
    if event == EVENT_OBJECT_NAMECHANGE && unsafe { GetForegroundWindow() } != hwnd {
        return;
    }
    if let (Some(tx), Some(w)) = (TX.get(), crate::win::info(hwnd as isize))
        && !w.title.is_empty()
    {
        let _ = tx.send(w);
    }
}

/// Starts the hook on its own thread (it needs a message loop). Changes arrive on `tx`, not de-duplicated.
pub fn start(tx: Sender<crate::win::Win>) {
    if TX.set(tx).is_err() {
        return;
    }
    std::thread::spawn(|| {
        // SAFETY: hooks are installed and serviced on this thread's message loop for the life of the process.
        unsafe {
            for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE)] {
                SetWinEventHook(a, b, std::ptr::null_mut(), Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });
}
