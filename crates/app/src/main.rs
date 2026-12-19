// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fastpath;
mod job;
mod session;
mod settings;

use serde::Serialize;
use session::{Emit, Session, Snapshot, UiEvent};
use settings::Settings;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager, RunEvent, State};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

struct AppState {
    session: Session,
    settings_path: PathBuf,
    shortcut: String,
}

#[derive(Debug, Serialize)]
struct Status {
    version: &'static str,
    brain_model: String,
    shortcut: String,
    #[serde(flatten)]
    snapshot: Snapshot,
    settings: Settings,
    models_ok: bool,
}

/// Start/stop shortcuts, first free one wins (another app may already own one).
const SHORTCUTS: &[(&str, Modifiers, Code)] = &[
    ("Ctrl+Alt+Space", Modifiers::CONTROL.union(Modifiers::ALT), Code::Space),
    ("Ctrl+Alt+K", Modifiers::CONTROL.union(Modifiers::ALT), Code::KeyK),
    ("Ctrl+Shift+Space", Modifiers::CONTROL.union(Modifiers::SHIFT), Code::Space),
];

#[tauri::command]
fn kairo_status(st: State<AppState>) -> Status {
    let settings = st.session.settings();
    let models = settings.models_dir();
    Status {
        version: env!("CARGO_PKG_VERSION"),
        brain_model: kairo_brain::BrainConfig::default().model,
        shortcut: st.shortcut.clone(),
        snapshot: st.session.snapshot(),
        models_ok: kairo_voice::whisper::find_server(&models).is_some() && models.join(settings.stt().model_file).is_file(),
        settings,
    }
}

#[tauri::command]
fn save_settings(st: State<AppState>, settings: Settings) -> Result<(), String> {
    settings.save(&st.settings_path)?;
    st.session.set_settings(settings);
    Ok(())
}

#[tauri::command]
fn list_mics() -> Vec<String> {
    kairo_voice::audio::input_devices()
}

#[tauri::command]
fn session_toggle(st: State<AppState>) {
    st.session.toggle();
}

#[tauri::command]
fn session_stop(st: State<AppState>) {
    st.session.stop();
}

#[tauri::command]
fn send_text(st: State<AppState>, text: String) -> Result<(), String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(());
    }
    st.session.send_text(t)
}

fn main() {
    job::kill_children_on_exit();
    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    let ours = SHORTCUTS.iter().any(|(_, m, c)| Shortcut::new(Some(*m), *c) == *shortcut);
                    if event.state() == ShortcutState::Pressed && ours
                        && let Some(st) = app.try_state::<AppState>() {
                            st.session.toggle();
                        }
                })
                .build(),
        )
        .setup(move |app| {
            let settings_path = app.path().app_config_dir()?.join("settings.json");
            let mut settings = Settings::load(&settings_path);
            // Test overrides, never saved: KAIRO_MIC=file:<wav> plays a clip instead of the microphone; KAIRO_MODE=fast|standard.
            if let Ok(m) = std::env::var("KAIRO_MIC") {
                settings.mic = m;
            }
            match std::env::var("KAIRO_MODE").as_deref() {
                Ok("fast") => settings.mode = kairo_voice::Mode::Fast,
                Ok("standard") => settings.mode = kairo_voice::Mode::Standard,
                _ => {}
            }
            let handle = app.handle().clone();
            // KAIRO_TRACE=1 prints every UI event to stderr (used by the end-to-end test scripts).
            let trace = std::env::var_os("KAIRO_TRACE").is_some();
            let emit: Emit = Arc::new(move |e: UiEvent| {
                if trace && !matches!(e, UiEvent::Level { .. }) {
                    eprintln!("[kairo] {}", serde_json::to_string(&e).unwrap_or_default());
                }
                let _ = handle.emit("kairo", e);
            });
            let session = Session::new(settings, emit);
            // KAIRO_AUTOSTART=1 starts a session as soon as the app opens.
            if std::env::var_os("KAIRO_AUTOSTART").is_some() {
                session.start();
            }
            let mut shortcut = String::from("no shortcut (all taken)");
            for (label, m, c) in SHORTCUTS {
                match app.global_shortcut().register(Shortcut::new(Some(*m), *c)) {
                    Ok(()) => {
                        shortcut = label.to_string();
                        break;
                    }
                    Err(e) => eprintln!("{label} is taken: {e}"),
                }
            }
            app.manage(AppState { session, settings_path, shortcut });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![kairo_status, save_settings, list_mics, session_toggle, session_stop, send_text])
        .build(tauri::generate_context!())
        .expect("Kairo could not start");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Nothing may outlive the app: microphone, Whisper and agy all stop here.
            if let Some(st) = app.try_state::<AppState>() {
                st.session.stop();
            }
        }
    });
}
