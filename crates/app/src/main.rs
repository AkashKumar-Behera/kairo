// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod dispatch;
mod fixes;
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
    let old = v.clone();
    let args = if s.browser == "cdp" {
        json!(["-y", "@playwright/mcp@0.0.88", "--cdp-endpoint", "http://127.0.0.1:9222"])
    } else {
        json!(["-y", "@playwright/mcp@0.0.88", "--extension"])
    };
    // extension mode without the extension: every Playwright call fails after a long wait, so the brain does not
    // get Playwright at all until the "Playwright MCP Bridge" extension is installed
    let usable = s.browser == "cdp" || playwright_extension().is_some();
    if usable {
        v["mcpServers"]["playwright"] = json!({ "command": "npx.cmd", "args": args });
    } else if let Some(m) = v["mcpServers"].as_object_mut() {
        m.remove("playwright");
    }
    if v != old {
        let _ = std::fs::write(&f, serde_json::to_string_pretty(&v).unwrap() + "\n");
    }
}

/// The browser profile folder that has the "Playwright MCP Bridge" extension (Chrome or Brave), if any.
pub fn playwright_extension() -> Option<std::path::PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let local = Path::new(&local);
    for base in [local.join("Google").join("Chrome").join("User Data"), local.join("BraveSoftware").join("Brave-Browser").join("User Data")] {
        let Ok(profiles) = std::fs::read_dir(&base) else { continue };
        for p in profiles.flatten() {
            let Ok(exts) = std::fs::read_dir(p.path().join("Extensions")) else { continue };
            for e in exts.flatten() {
                // the store id of "Playwright MCP Bridge" (now listed as "Playwright Extension")
                if e.file_name() == "mmlmfjhmonkocbjadbfplnigmagldckm" {
                    return Some(p.path());
                }
                let Ok(vers) = std::fs::read_dir(e.path()) else { continue };
                for ver in vers.flatten() {
                    let m = std::fs::read_to_string(ver.path().join("manifest.json")).unwrap_or_default();
                    if m.contains("\"Playwright MCP Bridge\"") || m.contains("\"Playwright Extension\"") {
                        return Some(p.path());
                    }
                }
            }
        }
    }
    None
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
fn save_settings(st: State<AppState>, mut settings: Settings) -> Result<(), String> {
    // the page never holds the token: keep the stored one
    if settings.remote_token.is_empty() {
        settings.remote_token = st.session.settings().remote_token;
    }
    if settings.remote && settings.remote_token.is_empty() {
        settings.remote_token = kairo_remote::new_token();
    }
    settings.save(&st.settings_path)?;
    apply_remote(&st.session, &settings);
    apply_display(&settings);
    GLOW_ON.store(settings.work_glow, std::sync::atomic::Ordering::Relaxed);
    st.session.set_settings(settings);
    Ok(())
}

// ---- Kairo Remote (Phase 3.75) -------------------------------------------------------------------------------

static REMOTE: std::sync::Mutex<Option<kairo_remote::Remote>> = std::sync::Mutex::new(None);

/// Starts or stops the remote server to match Settings.
fn apply_remote(session: &Session, s: &Settings) {
    let mut r = REMOTE.lock().unwrap();
    if !s.remote {
        if let Some(old) = r.take() {
            old.stop();
        }
        return;
    }
    if r.is_some() {
        return;
    }
    let sess = session.clone();
    let cfg = kairo_remote::Config {
        port: kairo_remote::DEFAULT_PORT,
        token: s.remote_token.clone(),
        on_text: Arc::new(move |text: String| {
            let _ = sess.send_text(&text);
        }),
    };
    match kairo_remote::Remote::start(cfg) {
        Ok(rem) => *r = Some(rem),
        Err(e) => eprintln!("[kairo] remote: {e}"),
    }
}

#[derive(Serialize)]
struct RemoteStatus {
    on: bool,
    links: Vec<String>,
    viewers: usize,
    tailscale: Vec<String>,
}

#[tauri::command]
fn remote_status() -> RemoteStatus {
    let r = REMOTE.lock().unwrap();
    RemoteStatus {
        on: r.is_some(),
        links: r.as_ref().map(|x| x.links.clone()).unwrap_or_default(),
        viewers: r.as_ref().map(|x| x.viewers()).unwrap_or(0),
        tailscale: kairo_remote::tailscale_addresses().iter().map(|a| a.to_string()).collect(),
    }
}

/// A new pairing token: old links stop working at once.
#[tauri::command]
fn remote_new_link(st: State<AppState>) -> Result<RemoteStatus, String> {
    let mut s = st.session.settings();
    s.remote_token = kairo_remote::new_token();
    s.save(&st.settings_path)?;
    st.session.set_settings(s.clone());
    if let Some(old) = REMOTE.lock().unwrap().take() {
        old.stop();
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    apply_remote(&st.session, &s);
    Ok(remote_status())
}

// ---- Accounts ------------------------------------------------------------------------------------------------

/// Every account with its sign-in state and usage. Runs agy once or twice per account, so off the UI thread.
#[tauri::command]
async fn accounts_list(st: State<'_, AppState>) -> Result<Vec<accounts::AccountStatus>, String> {
    let s = st.session.settings();
    let active = session::active_account(&s);
    tauri::async_runtime::spawn_blocking(move || {
        accounts::statuses(&s.workspace, &accounts::list(&s.accounts), &active)
    })
    .await
    .map_err(|e| e.to_string())
}

/// One account's usage bars (~8 s; the Accounts tab asks for each signed-in account after showing the list).
#[tauri::command]
async fn account_usage(st: State<'_, AppState>, id: String) -> Result<Vec<serde_json::Value>, String> {
    let s = st.session.settings();
    if id != accounts::MAIN && !s.accounts.iter().any(|a| a.id == id) {
        return Err("unknown account".into());
    }
    tauri::async_runtime::spawn_blocking(move || accounts::usage(&s.workspace, &id)).await.map_err(|e| e.to_string())?
}

fn store(st: &AppState, s: Settings) -> Result<Settings, String> {
    s.save(&st.settings_path)?;
    st.session.set_settings(s.clone());
    Ok(s)
}

/// Connect: makes the account's own folder, saves it, and opens the sign-in terminal.
#[tauri::command]
fn account_connect(st: State<AppState>, label: String) -> Result<Settings, String> {
    let mut s = st.session.settings();
    let id = accounts::next_id(&s.accounts);
    accounts::create(&s.workspace, &id)?;
    let label = if label.trim().is_empty() { format!("Account {}", &id[5..]) } else { label.trim().to_string() };
    s.accounts.push(accounts::Account { id: id.clone(), label });
    let s = store(&st, s)?;
    accounts::open_sign_in(&s.workspace, &id)?;
    Ok(s)
}

/// Opens the sign-in terminal again (signed out, or a different Google account wanted).
#[tauri::command]
fn account_sign_in(st: State<AppState>, id: String) -> Result<(), String> {
    let s = st.session.settings();
    if id != accounts::MAIN && !s.accounts.iter().any(|a| a.id == id) {
        return Err("unknown account".into());
    }
    if id != accounts::MAIN {
        accounts::create(&s.workspace, &id)?;
    }
    accounts::open_sign_in(&s.workspace, &id)
}

/// Makes Kairo use this account. A running session restarts on the next start.
#[tauri::command]
fn account_use(st: State<AppState>, id: String) -> Result<Settings, String> {
    let mut s = st.session.settings();
    if id != accounts::MAIN && !s.accounts.iter().any(|a| a.id == id) {
        return Err("unknown account".into());
    }
    s.account = id;
    store(&st, s)
}

#[tauri::command]
fn account_rename(st: State<AppState>, id: String, label: String) -> Result<Settings, String> {
    let mut s = st.session.settings();
    let a = s.accounts.iter_mut().find(|a| a.id == id).ok_or("unknown account")?;
    a.label = label.trim().to_string();
    store(&st, s)
}

/// Removes a connected account: signs it out and deletes its folder. The UI asks the owner first.
#[tauri::command]
fn account_remove(st: State<AppState>, id: String) -> Result<Settings, String> {
    let mut s = st.session.settings();
    accounts::remove(&s.workspace, &id)?;
    s.accounts.retain(|a| a.id != id);
    if s.account == id {
        s.account = accounts::MAIN.into();
    }
    store(&st, s)
}

#[tauri::command]
fn list_mics() -> Vec<String> {
    kairo_voice::audio::input_devices()
}

#[tauri::command]
fn session_toggle(st: State<AppState>) {
    let s = st.session.clone();
    std::thread::spawn(move || s.toggle());
}

#[tauri::command]
fn live_button(st: State<AppState>) {
    let s = st.session.clone();
    std::thread::spawn(move || s.live_button());
}

#[tauri::command]
fn interrupt_reply(st: State<AppState>) {
    let s = st.session.clone();
    std::thread::spawn(move || s.interrupt_reply());
}

#[tauri::command]
fn session_stop(st: State<AppState>) {
    // stopping waits for agy processes to exit (seconds): never on the window's thread
    let s = st.session.clone();
    std::thread::spawn(move || s.stop());
}

#[tauri::command]
fn mic_button(st: State<AppState>) {
    st.session.mic_button();
}

#[tauri::command]
fn end_button(st: State<AppState>) {
    let s = st.session.clone();
    std::thread::spawn(move || s.end_button());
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
    tauri::async_runtime::spawn_blocking(move || hub.elements("", 1)).await.map_err(|e| e.to_string())?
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
        .inner_size(BUBBLE_W, BUBBLE_H)
        .build()?;
    let _ = w.set_ignore_cursor_events(true);
    exclude_from_capture(&w);
    Ok(w)
}

const BUBBLE_W: f64 = 380.0;
const BUBBLE_H: f64 = 120.0;

static SESSION_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static BUBBLE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The bubble shows while a session runs and Kairo's own window is not in front (minimised, or another app on top),
/// so replies and progress stay visible over whatever the owner is doing.
fn update_bubble(app: &tauri::AppHandle) {
    let (Some(m), Some(b)) = (app.get_webview_window("main"), app.get_webview_window("bubble")) else { return };
    let behind = m.is_minimized().unwrap_or(false) || !m.is_focused().unwrap_or(true);
    let show = behind && SESSION_ON.load(std::sync::atomic::Ordering::Relaxed) && BUBBLE_ON.load(std::sync::atomic::Ordering::Relaxed);
    let _ = if show { b.show() } else { b.hide() };
    if show {
        let _ = b.set_ignore_cursor_events(true);
    }
}

fn place_bubble(app: &tauri::AppHandle) {
    let Some(b) = app.get_webview_window("bubble") else { return };
    if let Ok(Some(m)) = b.primary_monitor() {
        let s = m.scale_factor();
        let (mw, mh) = (m.size().width as f64, m.size().height as f64);
        let (w, h) = (BUBBLE_W * s, BUBBLE_H * s);
        let _ = b.set_position(tauri::PhysicalPosition::new(m.position().x as f64 + mw - w - 16.0 * s, m.position().y as f64 + mh - h - 64.0 * s));
    }
}

/// Work display: "second" and a second monitor present → Kairo opens things there.
fn apply_display(s: &Settings) {
    #[cfg(windows)]
    {
        let ms = kairo_mcp_laptop::show::monitors();
        let target = (s.work_display == "second").then(|| ms.get(1).copied()).flatten();
        kairo_mcp_laptop::show::set_work_monitor(target);
    }
}

/// The whole desktop (all monitors): position and size in physical pixels.
fn desktop(w: &tauri::WebviewWindow) -> Option<(i32, i32, u32, u32)> {
    let ms = w.available_monitors().unwrap_or_default();
    if ms.is_empty() {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for m in &ms {
        x0 = x0.min(m.position().x);
        y0 = y0.min(m.position().y);
        x1 = x1.max(m.position().x + m.size().width as i32);
        y1 = y1.max(m.position().y + m.size().height as i32);
    }
    Some((x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

static CURSOR_SEEN: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Show mode: Kairo's cursor glides to (x, y); returns once it has arrived. Hidden again after 2.5 s without moves.
fn show_cursor(app: &tauri::AppHandle, x: i32, y: i32) {
    let Some(c) = app.get_webview_window("cursor") else { return };
    let Some((x0, y0, w, h)) = desktop(&c) else { return };
    let first = CURSOR_SEEN.lock().unwrap().is_none();
    *CURSOR_SEEN.lock().unwrap() = Some(std::time::Instant::now());
    if first {
        let _ = c.set_position(tauri::PhysicalPosition::new(x0, y0));
        let _ = c.set_size(tauri::PhysicalSize::new(w, h));
        let _ = c.show();
        let _ = c.set_ignore_cursor_events(true);
        let app = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let mut seen = CURSOR_SEEN.lock().unwrap();
            if seen.is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(2500)) {
                *seen = None;
                if let Some(c) = app.get_webview_window("cursor") {
                    let _ = c.hide();
                }
                break;
            }
        });
    }
    let _ = app.emit_to("cursor", "cursor-move", json!({ "x": x - x0, "y": y - y0 }));
    std::thread::sleep(std::time::Duration::from_millis(if first { 700 } else { 520 }));
}

static GLOW_SEEN: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
static GLOW_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// "Kairo is at work" glow: a click-through, glowing frame around the monitor Kairo works on, like a browser agent's
/// border. Each call keeps it up; ~2.5 s after the last tool call it fades out.
fn glow_pulse(app: &tauri::AppHandle) {
    if !GLOW_ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(g) = app.get_webview_window("glow") else { return };
    let first = GLOW_SEEN.lock().unwrap().replace(std::time::Instant::now()).is_none();
    if !first {
        return;
    }
    let [l, t, r, b] = kairo_mcp_laptop::show::work_monitor()
        .or_else(|| kairo_mcp_laptop::show::monitors().first().copied())
        .unwrap_or([0, 0, 1920, 1080]);
    let _ = g.set_position(tauri::PhysicalPosition::new(l, t));
    let _ = g.set_size(tauri::PhysicalSize::new((r - l) as u32, (b - t) as u32));
    let _ = g.show();
    let _ = g.set_ignore_cursor_events(true);
    let _ = app.emit_to("glow", "glow", true);
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut seen = GLOW_SEEN.lock().unwrap();
        if seen.is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(2500)) {
            *seen = None;
            drop(seen);
            let _ = app.emit_to("glow", "glow", false);
            std::thread::sleep(std::time::Duration::from_millis(450)); // let the fade finish
            if GLOW_SEEN.lock().unwrap().is_none()
                && let Some(g) = app.get_webview_window("glow")
            {
                let _ = g.hide();
            }
            break;
        }
    });
}

/// True when the CLI's newest lines show a browser (Playwright) tool at work.
fn browser_tool_on_screen(screen: &str) -> bool {
    screen.lines().rev().filter(|l| !l.trim().is_empty()).take(8).any(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("playwright") || l.contains("browser_")
    })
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
                        // the voice shortcut acts like the "Live voice" button
                        let s = st.session.clone();
                        std::thread::spawn(move || s.live_button());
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
            let bubble_handle = app.handle().clone();
            let glow_handle = app.handle().clone();
            let emit: Emit = Arc::new(move |e: UiEvent| {
                match &e {
                    UiEvent::Action { .. } => glow_pulse(&glow_handle),
                    UiEvent::Status { phase, .. } if *phase == "acting" => glow_pulse(&glow_handle),
                    UiEvent::Terminal { text } if browser_tool_on_screen(text) => glow_pulse(&glow_handle),
                    _ => {}
                }
                if let UiEvent::Session { state, .. } = &e {
                    SESSION_ON.store(*state == "on" || *state == "starting", std::sync::atomic::Ordering::Relaxed);
                    update_bubble(&bubble_handle);
                }
                if trace && !matches!(e, UiEvent::Level { .. } | UiEvent::Terminal { .. }) {
                    eprintln!("[kairo] {}", serde_json::to_string(&e).unwrap_or_default());
                }
                if matches!(
                    e,
                    UiEvent::Transcript { is_final: true, .. }
                        | UiEvent::Reply { .. }
                        | UiEvent::Mirror { .. }
                        | UiEvent::Action { .. }
                        | UiEvent::Notice { .. }
                        | UiEvent::Session { .. }
                ) && let Some(r) = REMOTE.lock().unwrap().as_ref()
                {
                    r.send(&serde_json::to_value(&e).unwrap_or_default());
                }
                let _ = handle.emit("kairo", e);
            });

            // The hub answers the control pipe (MCP server inside agy) and, in-process, Kairo's own tool calls.
            let ws = settings.workspace.clone();
            let hub = Hub::new(settings, settings_path.clone(), emit.clone());
            let h = hub.clone();
            kairo_mcp_laptop::control::set_local_handler(move |v| h.handle(v));
            let h = hub.clone();
            let glow_pipe = app.handle().clone();
            pipe::serve(Arc::new(move |mut v| {
                // agy calling a kairo-laptop tool (Standard mode included); not for questions or settings reads
                if matches!(v["type"].as_str(), Some("did" | "call")) {
                    glow_pulse(&glow_pipe);
                }
                v["via"] = json!("pipe");
                h.handle(v)
            }));
            let stop = Arc::new(pipe::StopSwitch::new());

            make_glass(app, "bubble", "bubble")?;
            make_glass(app, "overlay", "overlay")?;
            make_glass(app, "cursor", "cursor")?;
            make_glass(app, "glow", "glow")?;
            GLOW_ON.store(hub.settings().work_glow, std::sync::atomic::Ordering::Relaxed);
            apply_display(&hub.settings());
            {
                let ah = app.handle().clone();
                let hub3 = hub.clone();
                kairo_mcp_laptop::show::set_point_hook(move |x, y| {
                    if hub3.settings().show_mode {
                        show_cursor(&ah, x, y);
                    }
                });
            }
            place_bubble(app.handle());
            let ah = app.handle().clone();
            let _ = hub.overlay.set(Box::new(move |on| show_overlay(&ah, on)));
            // the bubble shows while the main window is minimised (if switched on in Settings)
            if let Some(main) = app.get_webview_window("main") {
                let ah = app.handle().clone();
                let hub2 = hub.clone();
                BUBBLE_ON.store(hub2.settings().bubble, std::sync::atomic::Ordering::Relaxed);
                main.on_window_event(move |e| {
                    if matches!(e, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
                        BUBBLE_ON.store(hub2.settings().bubble, std::sync::atomic::Ordering::Relaxed);
                        update_bubble(&ah);
                    }
                });
            }
            watch_screen(app.handle().clone(), hub.clone(), ws.clone());
            refresh_file_index(ws, emit.clone());

            let session = Session::new(hub, emit, stop);
            apply_remote(&session, &session.settings());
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
            remote_status,
            remote_new_link,
            list_mics,
            session_toggle,
            session_stop,
            mic_button,
            live_button,
            interrupt_reply,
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
            install_admin_helper,
            accounts_list,
            account_usage,
            account_connect,
            account_sign_in,
            account_use,
            account_rename,
            account_remove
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
