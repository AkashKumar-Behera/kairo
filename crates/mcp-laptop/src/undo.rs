//! Reversing recent actions ("wapas karo"). Each tool reports an `undo` value; Kairo keeps the last ones and calls
//! [`apply`] on the newest when the owner asks.

use serde_json::Value;

/// A short description of what undoing would do, for the owner.
pub fn describe(u: &Value) -> String {
    match u["kind"].as_str().unwrap_or("") {
        "volume" => format!("set the volume back to {}", u["level"]),
        "brightness" => format!("set the brightness back to {}", u["level"]),
        "radio" => format!("turn {} {}", u["radio"].as_str().unwrap_or("the radio"), if u["on"].as_bool().unwrap_or(false) { "on" } else { "off" }),
        "close_app" => format!("close {}", u["name"].as_str().unwrap_or("the app")),
        "restore_window" => "restore the window".into(),
        "minimize_window" => "minimise the window again".into(),
        "move_back" => format!("move {} back", u["from"].as_str().unwrap_or("it")),
        "restore_recycled" => "restore the deleted items from the Recycle Bin".into(),
        "remove_created" => format!("remove {}", u["path"].as_str().unwrap_or("the new file")),
        "mute" => if u["muted"].as_bool().unwrap_or(false) { "mute again".into() } else { "unmute".into() },
        k => format!("undo {k}"),
    }
}

#[cfg(not(windows))]
pub fn apply(u: &Value) -> Result<String, String> {
    Err(format!("Undo works on Windows only for now ({}).", describe(u)))
}

#[cfg(windows)]
pub fn apply(u: &Value) -> Result<String, String> {
    match u["kind"].as_str().unwrap_or("") {
        "volume" => crate::system::set_volume(u["level"].as_u64().unwrap_or(50) as u32).map(|v| format!("Volume is back to {}.", v.level)),
        "mute" => crate::system::set_mute(u["muted"].as_bool().unwrap_or(false)).map(|v| format!("Sound is {}.", if v.muted { "muted" } else { "on" })),
        "brightness" => crate::system::set_brightness(u["level"].as_u64().unwrap_or(50) as u32).map(|b| format!("Brightness is back to {b}.")),
        "radio" => {
            let r = u["radio"].as_str().unwrap_or("");
            crate::system::set_radio(r, u["on"].as_bool().unwrap_or(false)).map(|on| format!("{r} is {}.", if on { "on" } else { "off" }))
        }
        "close_app" => {
            let name = u["name"].as_str().unwrap_or("");
            let ws = crate::win::find(name);
            let w = ws.first().ok_or_else(|| format!("{name} is not open any more"))?;
            match crate::win::close(w.hwnd, 3000)? {
                true => Ok(format!("Closed {name}.")),
                false => Err(format!("{name} did not close (it may be asking to save)")),
            }
        }
        "restore_window" => crate::win::restore(u["hwnd"].as_i64().unwrap_or(0) as isize).map(|_| "Restored the window.".into()),
        "minimize_window" => crate::win::minimize(u["hwnd"].as_i64().unwrap_or(0) as isize).map(|_| "Minimised the window again.".into()),
        "move_back" => crate::files::move_path(u["from"].as_str().unwrap_or(""), u["to"].as_str().unwrap_or("")).map(|r| r.0),
        "restore_recycled" => {
            let paths: Vec<String> = serde_json::from_value(u["paths"].clone()).unwrap_or_default();
            crate::files::restore_recycled(&paths)
        }
        "remove_created" => crate::files::delete(&[u["path"].as_str().unwrap_or("").to_string()], false).map(|r| r.0),
        k => Err(format!("cannot undo {k}")),
    }
}
