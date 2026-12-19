// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod diary;
mod fastpath;
mod hub;
mod job;
mod pipe;
mod router;
mod session;
mod settings;
mod standard;
mod tasks;

use hub::Hub;
use serde::Serialize;
use serde_json::{Value, json};
use session::{Emit, Session, Snapshot, UiEvent};
use settings::Settings;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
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
    admin_helper: bool,
}

/// Start/stop shortcuts, first free one wins (another app may already own one).
const SHORTCUTS: &[(&str, Modifiers, Code)] = &[
    ("Ctrl+Alt+Space", Modifiers::CONTROL.union(Modifiers::ALT), Code::Space),
    ("Ctrl+Alt+K", Modifiers::CONTROL.union(Modifiers::ALT), Code::KeyK),
    ("Ctrl+Shift+Space", Modifiers::CONTROL.union(Modifiers::SHIFT), Code::Space),
];

/// Writes the folder's MCP config for the chosen browser backend (only if it changed). Only local servers.
pub fn write_mcp_config(ws: &Path, s: &Settings) {
    let f = ws.join(".agents").join("mcp_config.json");
    let Ok(text) = std::fs::read_to_string(&f) else { return };
    let Ok(mut v) = serde_json::from_str::<Value>(&text) else { return };
    let args = if s.browser == "cdp" {
        json!(["-y", "@playwright/mcp@0.0.88", "--cdp-endpoint", "http://127.0.0.1:9222"])
    } else {
        json!(["-y", "@playwright/mcp@0.0.88", "--extension"])
    };
    if v["mcpServers"]["playwright"]["args"] != args {
        v["mcpServers"]["playwright"]["args"] = args;
        let _ = std::fs::write(&f, serde_json::to_string_pretty(&v).unwrap() + "\n");
    }
}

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
        admin_helper: hub::admin_request(&json!({ "op": "ping" })).is_ok(),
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
fn mic_button(st: State<AppState>) {
    st.session.mic_button();
}

#[tauri::command]
fn end_button(st: State<AppState>) {
    st.session.end_button();
}

#[tauri::command]
fn send_text(st: State<AppState>, text: String) -> Result<(), String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(());
    }
    st.session.send_text(t)
}

#[tauri::command]
fn answer_ask(st: State<AppState>, id: u64, yes: bool) -> bool {
    st.session.hub.answer(id, yes)
}

#[tauri::command]
async fn slash_list(st: State<'_, AppState>) -> Result<Vec<kairo_agyterm::SlashCommand>, String> {
    let s = st.session.standard().ok_or("Slash commands need Standard mode with a running session")?;
    tauri::async_runtime::spawn_blocking(move || s.slash_commands()).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn run_slash(st: State<AppState>, cmd: String) -> Result<(), String> {
    st.session.slash(&cmd)
}

#[tauri::command]
async fn usage_refresh(st: State<'_, AppState>) -> Result<(), String> {
    let s = st.session.clone();
    tauri::async_runtime::spawn_blocking(move || s.usage()).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn terminal_keys(st: State<AppState>, keys: String) -> Result<(), String> {
    st.session.standard().ok_or("no terminal running")?.send_keys(&keys)
}

#[tauri::command]
async fn show_numbers(st: State<'_, AppState>) -> Result<String, String> {
    let hub = st.session.hub.clone();
    tauri::async_runtime::spawn_blocking(move || hub.elements()).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn undo_last(st: State<'_, AppState>) -> Result<String, String> {
    let hub = st.session.hub.clone();
    tauri::async_runtime::spawn_blocking(move || hub.undo_last()).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn overlay_hide(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.hide();
    }
}

/// Installs the admin helper: one Windows (UAC) prompt that the owner answers.
#[tauri::command]
async fn install_admin_helper() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = std::env::current_exe().map_err(|e| e.to_string())?.parent().ok_or("no exe folder")?.to_path_buf();
        let exe = dir.join("kairo-admin.exe");
        if !exe.is_file() {
            return Err(format!("{} is missing (build it with cargo build -p kairo-admin)", exe.display()));
        }
        let q = |p: &Path| p.to_string_lossy().replace('\'', "''");
        let script = format!(
            "$p = Start-Process -FilePath '{}' -ArgumentList '--install','--client-dir','\"{}\"' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            q(&exe),
            q(&dir)
        );
        let mut c = std::process::Command::new("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let st = c.status().map_err(|e| e.to_string())?;
        std::thread::sleep(std::time::Duration::from_millis(800));
        match hub::admin_request(&json!({ "op": "ping" })) {
            Ok(_) => Ok("Admin helper installed and running.".into()),
            Err(_) if !st.success() => Err("Not installed (the Windows prompt was declined or failed).".into()),
            Err(e) => Err(e),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Makes a window invisible to screenshots and screen recording (so vision never sees Kairo's own overlays).
fn exclude_from_capture(w: &tauri::WebviewWindow) {
    #[cfg(windows)]
    if let Ok(h) = w.hwnd() {
        // SAFETY: valid top-level window handle owned by this process.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(h.0 as _, 0x11 /* WDA_EXCLUDEFROMCAPTURE */);
        }
    }
    let _ = w;
}

/// The small status bubble (shown while Kairo is minimised) and the numbered-elements overlay: transparent,
/// always on top, never focused, clicks pass through, excluded from screen capture.
fn make_glass(app: &tauri::App, label: &str, hash: &str) -> tauri::Result<tauri::WebviewWindow> {
    let w = WebviewWindowBuilder::new(app, label, WebviewUrl::App(format!("index.html#{hash}").into()))
        .title("")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .inner_size(280.0, 64.0)
        .build()?;
    let _ = w.set_ignore_cursor_events(true);
    exclude_from_capture(&w);
    Ok(w)
}

fn place_bubble(app: &tauri::AppHandle) {
    let Some(b) = app.get_webview_window("bubble") else { return };
    if let Ok(Some(m)) = b.primary_monitor() {
        let s = m.scale_factor();
        let (mw, mh) = (m.size().width as f64, m.size().height as f64);
        let (w, h) = (280.0 * s, 64.0 * s);
        let _ = b.set_position(tauri::PhysicalPosition::new(m.position().x as f64 + mw - w - 16.0 * s, m.position().y as f64 + mh - h - 64.0 * s));
    }
}

/// Covers the whole desktop (all monitors) for the numbers; tells the page where its origin is.
fn show_overlay(app: &tauri::AppHandle, on: bool) {
    let Some(o) = app.get_webview_window("overlay") else { return };
    if !on {
        let _ = o.hide();
        return;
    }
    let ms = o.available_monitors().unwrap_or_default();
    if ms.is_empty() {
        return;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for m in &ms {
        x0 = x0.min(m.position().x);
        y0 = y0.min(m.position().y);
        x1 = x1.max(m.position().x + m.size().width as i32);
        y1 = y1.max(m.position().y + m.size().height as i32);
    }
    let _ = o.set_position(tauri::PhysicalPosition::new(x0, y0));
    let _ = o.set_size(tauri::PhysicalSize::new((x1 - x0) as u32, (y1 - y0) as u32));
    let _ = o.show();
    let _ = o.set_ignore_cursor_events(true);
    let _ = app.emit_to("overlay", "overlay-origin", json!({ "x": x0, "y": y0 }));
}

/// Window changes → hub (screen state) + memory/screen-log.jsonl; any change hides the numbers.
fn watch_screen(app: tauri::AppHandle, hub: Arc<Hub>, ws: PathBuf) {
    #[cfg(windows)]
    {
        let (tx, rx) = std::sync::mpsc::channel::<kairo_mcp_laptop::win::Win>();
        kairo_mcp_laptop::watch::start(tx);
        std::thread::spawn(move || {
            use std::io::Write;
            let log = ws.join("memory").join("screen-log.jsonl");
            for w in rx {
                if hub::is_kairo(&w.exe) || w.title.is_empty() {
                    continue;
                }
                hub.window_changed(&w.title, &w.exe);
                show_overlay(&app, false);
                if std::fs::metadata(&log).map(|m| m.len() > 2 << 20).unwrap_or(false) {
                    let _ = std::fs::rename(&log, log.with_extension("old.jsonl"));
                }
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
                    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                    let _ = writeln!(f, "{}", json!({ "t": t, "title": w.title, "exe": w.exe_stem(), "minimized": w.minimized }));
                }
            }
        });
    }
}

/// Keeps the whole-drive file index fresh (rebuilt when older than a day): through the admin helper's NTFS file
/// table read when it is installed, else by walking the drives (minutes, in the background).
fn refresh_file_index(ws: PathBuf, emit: Emit) {
    std::thread::spawn(move || {
        let f = kairo_mcp_laptop::fileindex::index_file(&ws);
        let fresh = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 24 * 3600);
        if fresh {
            return;
        }
        let t = std::time::Instant::now();
        let text = match hub::admin_request(&json!({ "op": "index_files" })) {
            Ok(v) if v["ok"] == true => v["text"].as_str().unwrap_or("").to_string(),
            _ => {
                let drives = kairo_mcp_laptop::fileindex::fixed_drives();
                let ix = kairo_mcp_laptop::fileindex::build_by_walk(&drives);
                match ix.save(&f) {
                    Ok(()) => format!("{} files and folders", ix.len()),
                    Err(e) => format!("could not save: {e}"),
                }
            }
        };
        emit(UiEvent::Notice { text: format!("File index rebuilt in {} s", t.elapsed().as_secs()), detail: text });
    });
}

fn main() {
    // `kairo.exe --kairo-launch …` is the tiny breakaway launcher (see kairo_mcp_laptop::launch), not the app.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(kairo_mcp_laptop::launch::FLAG) {
        std::process::exit(kairo_mcp_laptop::launch::child_main(&args[1..]));
    }
    job::kill_children_on_exit();
    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    let ours = SHORTCUTS.iter().any(|(_, m, c)| Shortcut::new(Some(*m), *c) == *shortcut);
                    if event.state() == ShortcutState::Pressed
                        && ours
                        && let Some(st) = app.try_state::<AppState>()
                    {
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
                if trace && !matches!(e, UiEvent::Level { .. } | UiEvent::Terminal { .. }) {
                    eprintln!("[kairo] {}", serde_json::to_string(&e).unwrap_or_default());
                }
                let _ = handle.emit("kairo", e);
            });

            // The hub answers the control pipe (MCP server inside agy) and, in-process, Kairo's own tool calls.
            let ws = settings.workspace.clone();
            let hub = Hub::new(settings, settings_path.clone(), emit.clone());
            let h = hub.clone();
            kairo_mcp_laptop::control::set_local_handler(move |v| h.handle(v));
            let h = hub.clone();
            pipe::serve(Arc::new(move |mut v| {
                v["via"] = json!("pipe");
                h.handle(v)
            }));
            let stop = Arc::new(pipe::StopSwitch::new());

            make_glass(app, "bubble", "bubble")?;
            make_glass(app, "overlay", "overlay")?;
            place_bubble(app.handle());
            let ah = app.handle().clone();
            let _ = hub.overlay.set(Box::new(move |on| show_overlay(&ah, on)));
            // the bubble shows while the main window is minimised (if switched on in Settings)
            if let Some(main) = app.get_webview_window("main") {
                let ah = app.handle().clone();
                let hub2 = hub.clone();
                main.on_window_event(move |e| {
                    if matches!(e, WindowEvent::Resized(_) | WindowEvent::Focused(_))
                        && let (Some(m), Some(b)) = (ah.get_webview_window("main"), ah.get_webview_window("bubble"))
                    {
                        let show = m.is_minimized().unwrap_or(false) && hub2.settings().bubble;
                        let _ = if show { b.show() } else { b.hide() };
                        if show {
                            let _ = b.set_ignore_cursor_events(true);
                        }
                    }
                });
            }
            watch_screen(app.handle().clone(), hub.clone(), ws.clone());
            refresh_file_index(ws, emit.clone());

            let session = Session::new(hub, emit, stop);
            // KAIRO_AUTOSTART=1 starts a session as soon as the app opens.
            if std::env::var_os("KAIRO_AUTOSTART").is_some() {
                session.start();
            }
            // KAIRO_SCRIPT="12:volume 30;20:/usage" types commands at those seconds after launch (tests, no microphone).
            if let Ok(script) = std::env::var("KAIRO_SCRIPT") {
                let s = session.clone();
                std::thread::spawn(move || {
                    let t0 = std::time::Instant::now();
                    for step in script.split(';') {
                        let Some((at, text)) = step.split_once(':') else { continue };
                        let at = std::time::Duration::from_secs_f64(at.trim().parse().unwrap_or(0.0));
                        if let Some(wait) = at.checked_sub(t0.elapsed()) {
                            std::thread::sleep(wait);
                        }
                        eprintln!("[kairo] {}", json!({ "type": "script", "text": text }));
                        if text.trim() == "!slash_list" {
                            if let Some(st) = s.standard() {
                                let l = st.slash_commands();
                                eprintln!("[kairo] {}", json!({ "type": "script_slash", "count": l.len(), "first": l.iter().take(8).map(|c| c.name.clone()).collect::<Vec<_>>() }));
                            }
                        } else if let Err(e) = s.send_text(text.trim()) {
                            eprintln!("[kairo] {}", json!({ "type": "script_error", "error": e }));
                        }
                    }
                });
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
        .invoke_handler(tauri::generate_handler![
            kairo_status,
            save_settings,
            list_mics,
            session_toggle,
            session_stop,
            mic_button,
            end_button,
            send_text,
            answer_ask,
            slash_list,
            run_slash,
            usage_refresh,
            terminal_keys,
            show_numbers,
            undo_last,
            overlay_hide,
            install_admin_helper
        ])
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
