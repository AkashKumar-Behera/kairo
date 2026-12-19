// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;

/// What the UI shows before anything is running. Phase 1 has no live session yet: everything is "off".
#[derive(Debug, Serialize)]
struct Status {
    version: &'static str,
    session: &'static str,
    mode: kairo_voice::Mode,
    brain_model: String,
    vision_model: String,
}

fn status() -> Status {
    Status {
        version: env!("CARGO_PKG_VERSION"),
        session: "off",
        mode: kairo_voice::Mode::default(),
        brain_model: kairo_brain::BrainConfig::default().model,
        vision_model: kairo_vision::VisionConfig::default().model,
    }
}

#[tauri::command]
fn kairo_status() -> Status {
    status()
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![kairo_status])
        .run(tauri::generate_context!())
        .expect("Kairo could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_with_everything_off() {
        let s = status();
        assert_eq!(s.session, "off");
        assert_eq!(s.mode, kairo_voice::Mode::Standard);
        assert_eq!(s.brain_model, "gemini-helium-low");
    }
}
