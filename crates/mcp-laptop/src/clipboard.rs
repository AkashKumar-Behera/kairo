//! The clipboard, read through the Win32 API in the owner's session (PowerShell's Get-Clipboard fails inside agy's
//! sandbox with "Access is denied").

#[cfg(windows)]
pub fn read() -> Result<String, String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::DragQueryFileW;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    const MAX_CHARS: usize = 100_000;

    // another app may hold the clipboard for a moment: try for ~1 s
    let mut opened = false;
    for _ in 0..20 {
        // SAFETY: plain Win32 call; a null owner window is allowed.
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if !opened {
        return Err("the clipboard is busy (another app has it open); try again".into());
    }
    // SAFETY: the clipboard is open on this thread until CloseClipboard below; handles are only read while locked.
    let out = unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 {
            let h = GetClipboardData(CF_UNICODETEXT);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                Err("the clipboard text could not be read".to_string())
            } else {
                let cap = GlobalSize(h) / 2;
                let mut len = 0;
                while len < cap && *p.add(len) != 0 {
                    len += 1;
                }
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
                GlobalUnlock(h);
                Ok(text)
            }
        } else if IsClipboardFormatAvailable(CF_HDROP) != 0 {
            // copied files: list their paths
            let h = GetClipboardData(CF_HDROP);
            let n = DragQueryFileW(h, u32::MAX, std::ptr::null_mut(), 0);
            let mut paths = vec![];
            for i in 0..n.min(200) {
                let mut buf = [0u16; 1024];
                let l = DragQueryFileW(h, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
                paths.push(String::from_utf16_lossy(&buf[..l]));
            }
            Ok(format!("[copied files]\n{}", paths.join("\n")))
        } else {
            Err("the clipboard holds no text (it may be an image or empty)".into())
        }
    };
    // SAFETY: matches the successful OpenClipboard above.
    unsafe { CloseClipboard() };
    out.map(|t| {
        if t.chars().count() > MAX_CHARS {
            format!("{}\n[…cut at {MAX_CHARS} characters]", t.chars().take(MAX_CHARS).collect::<String>())
        } else {
            t
        }
    })
}

#[cfg(not(windows))]
pub fn read() -> Result<String, String> {
    Err("the clipboard is only read on Windows".into())
}
