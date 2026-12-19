//! Mouse and keyboard through SendInput (ported from laptop-control's screen.rs, read only).
//! Every call checks Kairo's stop flag first, and runs are rate-limited so a runaway model cannot spam input.

use std::time::Duration;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SetCursorPos, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};

#[derive(Debug, PartialEq)]
pub struct Combo {
    pub mods: Vec<u16>,
    pub key: u16,
    pub extended: bool,
}

/// "ctrl+shift+t", "enter", "f5", "win+d", "alt+left", "playpause" ...
pub fn parse_combo(text: &str) -> Result<Combo, String> {
    let lower = text.trim().to_lowercase().replace(' ', "");
    if lower.is_empty() {
        return Err("empty key".into());
    }
    let parts: Vec<&str> = lower.split('+').collect();
    let (last, mods_in) = parts.split_last().ok_or("empty key")?;
    let mut mods: Vec<u16> = vec![];
    for m in mods_in {
        let vk = match *m {
            "ctrl" | "control" => VK_CONTROL,
            "shift" => VK_SHIFT,
            "alt" => VK_MENU,
            "win" | "windows" | "meta" | "super" => VK_LWIN,
            other => return Err(format!("unknown modifier '{other}' (use ctrl, shift, alt, win)")),
        };
        if !mods.contains(&vk) {
            mods.push(vk);
        }
    }
    let (key, extended): (u16, bool) = match *last {
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_lowercase() => (k.as_bytes()[0].to_ascii_uppercase() as u16, false),
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => (k.as_bytes()[0] as u16, false),
        "enter" | "return" => (VK_RETURN, false),
        "tab" => (VK_TAB, false),
        "esc" | "escape" => (VK_ESCAPE, false),
        "space" | "spacebar" => (VK_SPACE, false),
        "backspace" => (VK_BACK, false),
        "delete" | "del" => (VK_DELETE, true),
        "insert" => (VK_INSERT, true),
        "home" => (VK_HOME, true),
        "end" => (VK_END, true),
        "pageup" | "pgup" => (VK_PRIOR, true),
        "pagedown" | "pgdn" => (VK_NEXT, true),
        "up" => (VK_UP, true),
        "down" => (VK_DOWN, true),
        "left" => (VK_LEFT, true),
        "right" => (VK_RIGHT, true),
        "printscreen" | "prtsc" => (VK_SNAPSHOT, true),
        "volumeup" => (VK_VOLUME_UP, true),
        "volumedown" => (VK_VOLUME_DOWN, true),
        "mute" | "volumemute" => (VK_VOLUME_MUTE, true),
        "playpause" | "mediaplaypause" => (VK_MEDIA_PLAY_PAUSE, true),
        "nexttrack" | "next" => (VK_MEDIA_NEXT_TRACK, true),
        "prevtrack" | "previous" => (VK_MEDIA_PREV_TRACK, true),
        "stop" | "mediastop" => (VK_MEDIA_STOP, true),
        "," | "comma" => (VK_OEM_COMMA, false),
        "." | "period" => (VK_OEM_PERIOD, false),
        "-" | "minus" => (VK_OEM_MINUS, false),
        "=" | "plus" => (VK_OEM_PLUS, false),
        k if k.starts_with('f') && k[1..].parse::<u16>().map(|n| (1..=24).contains(&n)).unwrap_or(false) => {
            (VK_F1 + k[1..].parse::<u16>().unwrap() - 1, false)
        }
        other => return Err(format!("unknown key '{other}'")),
    };
    Ok(Combo { mods, key, extended })
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    crate::control::check_stop()?;
    // SAFETY: inputs is a valid slice of INPUT structs for the length given.
    let n = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    if n as usize == inputs.len() {
        Ok(())
    } else {
        Err("Windows refused the input (an administrator window may be in front, or the screen is locked)".into())
    }
}

fn mouse(flags: u32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data as _, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn key(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

/// The whole desktop (all monitors) in real pixels: (left, top, width, height).
pub fn desktop() -> (i32, i32, i32, i32) {
    // SAFETY: plain metric queries.
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    // SAFETY: p is a valid out pointer.
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub fn move_to(x: i32, y: i32) -> Result<(), String> {
    crate::control::check_stop()?;
    let (l, t, w, h) = desktop();
    if x < l || y < t || x >= l + w || y >= t + h {
        return Err(format!("{x},{y} is outside the screen ({l},{t} to {},{})", l + w - 1, t + h - 1));
    }
    // SAFETY: sets the cursor position in physical screen pixels (the process is per-monitor DPI aware).
    if unsafe { SetCursorPos(x, y) } == 0 { Err("Windows refused to move the mouse".into()) } else { Ok(()) }
}

pub fn click(x: i32, y: i32, button: &str, double: bool) -> Result<(), String> {
    move_to(x, y)?;
    std::thread::sleep(Duration::from_millis(30));
    let (d, u) = match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };
    send(&[mouse(d, 0), mouse(u, 0)])?;
    if double {
        std::thread::sleep(Duration::from_millis(60));
        send(&[mouse(d, 0), mouse(u, 0)])?;
    }
    Ok(())
}

/// Positive = up / away from you, in wheel notches.
pub fn scroll(notches: i32, horizontal: bool) -> Result<(), String> {
    let n = notches.clamp(-30, 30);
    send(&[mouse(if horizontal { MOUSEEVENTF_HWHEEL } else { MOUSEEVENTF_WHEEL }, n * 120)])
}

pub fn drag(from: (i32, i32), to: (i32, i32)) -> Result<(), String> {
    move_to(from.0, from.1)?;
    send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0)])?;
    for i in 1..=12 {
        let x = from.0 + (to.0 - from.0) * i / 12;
        let y = from.1 + (to.1 - from.1) * i / 12;
        std::thread::sleep(Duration::from_millis(15));
        let _ = move_to(x, y);
    }
    send(&[mouse(MOUSEEVENTF_LEFTUP, 0)])
}

/// Press a combination such as "ctrl+a", "enter", "win+d", "volumeup".
pub fn press(keys: &str) -> Result<(), String> {
    let c = parse_combo(keys)?;
    let ext = if c.extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
    let mut v: Vec<INPUT> = c.mods.iter().map(|m| key(*m, 0, 0)).collect();
    v.push(key(c.key, 0, ext));
    v.push(key(c.key, 0, ext | KEYEVENTF_KEYUP));
    v.extend(c.mods.iter().rev().map(|m| key(*m, 0, KEYEVENTF_KEYUP)));
    send(&v)
}

/// Types text as Unicode key events (any language), in small batches so the stop word can cut in.
pub fn type_text(text: &str) -> Result<(), String> {
    if text.chars().count() > 5000 {
        return Err("text too long to type (max 5000 characters); paste it instead".into());
    }
    let mut v = vec![];
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\n' => {
                v.push(key(VK_RETURN, 0, 0));
                v.push(key(VK_RETURN, 0, KEYEVENTF_KEYUP));
            }
            '\t' => {
                v.push(key(VK_TAB, 0, 0));
                v.push(key(VK_TAB, 0, KEYEVENTF_KEYUP));
            }
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b).iter() {
                    v.push(key(0, *u, KEYEVENTF_UNICODE));
                    v.push(key(0, *u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
                }
            }
        }
    }
    for chunk in v.chunks(80) {
        send(chunk)?;
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

/// A harmless injected key (F24) so this process counts as having "the last input", which Windows requires before
/// it lets a background process bring a window to the front. Unlike the classic Alt tap it never opens a menu bar.
pub(crate) fn nudge_foreground_rights() {
    let v = [key(VK_F24, 0, 0), key(VK_F24, 0, KEYEVENTF_KEYUP)];
    // SAFETY: valid input slice.
    unsafe { SendInput(2, v.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combos() {
        let c = parse_combo("Ctrl+Shift+T").unwrap();
        assert_eq!(c.mods, vec![VK_CONTROL, VK_SHIFT]);
        assert_eq!(c.key, b'T' as u16);
        assert_eq!(parse_combo("f5").unwrap().key, VK_F5);
        assert!(parse_combo("volumeup").unwrap().extended);
        assert!(parse_combo("hyper+x").is_err());
    }
}
