//! The hub: Kairo's side of the control pipe. Every tool process (the MCP server inside agy) and Kairo's own local
//! router come here to ask the owner, to report what they did (undo log, learning diary), and for the jobs only the
//! app can do (numbered elements, coding tasks, admin work, undo, screen state).

use crate::diary::Call;
use crate::session::{Emit, UiEvent};
use crate::settings::Settings;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const ASK_TIMEOUT: Duration = Duration::from_secs(120);

struct Ask {
    id: u64,
    reply: Sender<bool>,
}

#[derive(Default)]
struct Turn {
    phrase: String,
    calls: Vec<Call>,
    failed: bool,
}

struct Inner {
    settings: Settings,
    asks: Vec<Ask>,
    next_ask: u64,
    /// (what was done, how to undo it), newest last
    undo: Vec<(String, Value)>,
    turn: Option<Turn>,
    /// recent window changes: (seconds since start, "title — program")
    screen: VecDeque<(f64, String)>,
}

pub struct Hub {
    inner: Mutex<Inner>,
    emit: Emit,
    settings_path: PathBuf,
    started: Instant,
    /// Shows/hides the numbered-elements overlay (set by main once the windows exist).
    pub overlay: OnceLock<Box<dyn Fn(bool) + Send + Sync>>,
}

pub fn is_kairo(exe: &str) -> bool {
    exe.to_lowercase().ends_with("\\kairo.exe")
}

/// True when `path` is inside `folder` (or is it), compared case-insensitively on whole path parts.
pub fn inside(path: &Path, folder: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (p, f) = (norm(path), norm(folder));
    !f.is_empty() && (p == f || p.starts_with(&format!("{f}\\")))
}

impl Hub {
    pub fn new(settings: Settings, settings_path: PathBuf, emit: Emit) -> Arc<Hub> {
        Arc::new(Hub {
            inner: Mutex::new(Inner { settings, asks: vec![], next_ask: 1, undo: vec![], turn: None, screen: VecDeque::new() }),
            emit,
            settings_path,
            started: Instant::now(),
            overlay: OnceLock::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    pub fn set_settings(&self, s: Settings) {
        self.lock().settings = s;
    }

    fn save_settings(&self) {
        let s = self.settings();
        if let Err(e) = s.save(&self.settings_path) {
            (self.emit)(UiEvent::Log { level: "error", text: format!("Settings: {e}") });
        }
        (self.emit)(UiEvent::Settings { settings: s });
    }

    // ------------------------------------------------------------------ asking the owner

    /// Shows the question (Yes/No buttons; the owner may also say yes/no) and waits for the answer.
    pub fn ask_owner(&self, kind: &str, say: &str) -> bool {
        let (tx, rx) = channel();
        let id = {
            let mut g = self.lock();
            let id = g.next_ask;
            g.next_ask += 1;
            g.asks.push(Ask { id, reply: tx });
            id
        };
        (self.emit)(UiEvent::Ask { id, kind: kind.to_string(), say: say.to_string() });
        let yes = rx.recv_timeout(ASK_TIMEOUT).unwrap_or(false);
        self.lock().asks.retain(|a| a.id != id);
        (self.emit)(UiEvent::AskDone { id, yes });
        yes
    }

    /// The newest open question, if any.
    pub fn pending_ask(&self) -> Option<u64> {
        self.lock().asks.last().map(|a| a.id)
    }

    /// Answer a question (from a button, or from the owner's voice).
    pub fn answer(&self, id: u64, yes: bool) -> bool {
        let g = self.lock();
        match g.asks.iter().find(|a| a.id == id) {
            Some(a) => a.reply.send(yes).is_ok(),
            None => false,
        }
    }

    /// Stop word: every open question is answered no.
    pub fn cancel_asks(&self) {
        for a in self.lock().asks.drain(..) {
            let _ = a.reply.send(false);
        }
    }

    /// The safety policy for one request from a tool. Returns (yes, reason).
    fn decide(&self, kind: &str, say: &str, details: &Value) -> (bool, String) {
        let s = self.settings();
        match kind {
            "delete" => {
                if !s.allow_delete {
                    return (false, "Deleting is switched off in Kairo's Settings. Tell the owner they can turn it on there.".into());
                }
                let permanent = details["permanent"].as_bool().unwrap_or(false);
                let paths: Vec<PathBuf> = details["paths"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(PathBuf::from)).collect()).unwrap_or_default();
                let allowed = !paths.is_empty() && paths.iter().all(|p| s.delete_allow.iter().any(|f| inside(p, f)));
                if allowed && !permanent {
                    return (true, String::new());
                }
                if self.ask_owner(kind, say) {
                    // the confirmed folder goes on the delete allow list (next time: no question inside it)
                    if let Some(folder) = details["folder"].as_str().filter(|f| !f.is_empty()) {
                        let f = PathBuf::from(folder);
                        let mut g = self.lock();
                        if !g.settings.delete_allow.iter().any(|x| inside(&f, x)) {
                            g.settings.delete_allow.push(f);
                            drop(g);
                            self.save_settings();
                        }
                    }
                    (true, String::new())
                } else {
                    (false, "The owner said no.".into())
                }
            }
            _ => {
                if self.ask_owner(kind, say) {
                    (true, String::new())
                } else {
                    (false, "The owner said no.".into())
                }
            }
        }
    }

    // ------------------------------------------------------------------ actions done

    pub fn begin_turn(&self, phrase: &str) {
        self.lock().turn = Some(Turn { phrase: phrase.to_string(), ..Default::default() });
    }

    /// Ends the brain turn: (phrase, successful calls, anything failed).
    pub fn end_turn(&self) -> Option<(String, Vec<Call>, bool)> {
        self.lock().turn.take().map(|t| (t.phrase, t.calls, t.failed))
    }

    fn did(&self, tool: &str, args: &Value, ok: bool, text: &str, undo: Option<&Value>, via_pipe: bool) {
        let mut g = self.lock();
        if let Some(t) = g.turn.as_mut() {
            if ok {
                t.calls.push(Call { tool: tool.to_string(), args: args.clone() });
            } else {
                t.failed = true;
            }
        }
        if ok && let Some(u) = undo.filter(|u| !u.is_null()) {
            g.undo.push((text.to_string(), u.clone()));
            let n = g.undo.len();
            if n > 50 {
                g.undo.drain(..n - 50);
            }
        }
        drop(g);
        // in-process calls (local router, diary) show their own result line; this is for the brain's MCP calls
        if via_pipe {
            (self.emit)(UiEvent::Action { utt: 0, text: if ok { text.to_string() } else { format!("{tool} failed: {text}") }, ms: 0, instant: false });
        }
    }

    pub fn undo_last(&self) -> Result<String, String> {
        let last = self.lock().undo.pop();
        let Some((what, u)) = last else { return Err("There is nothing to undo.".into()) };
        match kairo_mcp_laptop::undo::apply(&u) {
            Ok(t) => Ok(format!("Undid: {what} ({t})")),
            Err(e) => Err(format!("Could not undo \"{what}\": {e}")),
        }
    }

    // ------------------------------------------------------------------ screen

    pub fn window_changed(&self, title: &str, exe: &str) {
        let line = format!("\"{title}\" — {}", Path::new(exe).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        let t = self.started.elapsed().as_secs_f64();
        let mut g = self.lock();
        if g.screen.back().is_some_and(|(_, l)| *l == line) {
            return;
        }
        g.screen.push_back((t, line));
        if g.screen.len() > 40 {
            g.screen.pop_front();
        }
    }

    #[cfg(not(windows))]
    pub fn screen_state(&self) -> String {
        "Reading the screen works on Windows only for now.".into()
    }

    #[cfg(not(windows))]
    pub fn elements(&self, _find: &str, _page: usize) -> Result<String, String> {
        Err("Numbering the screen works on Windows only for now.".into())
    }

    #[cfg(windows)]
    pub fn screen_state(&self) -> String {
        let ws = kairo_mcp_laptop::win::list();
        let mine: Vec<_> = ws.iter().filter(|w| !is_kairo(&w.exe)).collect();
        let now = self.started.elapsed().as_secs_f64();
        let g = self.lock();
        let recent: Vec<String> = g.screen.iter().rev().take(8).map(|(t, l)| format!("{:.0} s ago: {l}", now - t)).collect();
        format!(
            "Front window: {}\nOther open windows: {}\nRecent window changes (newest first):\n{}",
            mine.first().map(|w| format!("\"{}\" ({}){}", w.title, w.exe_stem(), if w.minimized { " minimised" } else { "" })).unwrap_or("none".into()),
            mine.iter().skip(1).take(15).map(|w| format!("\"{}\"", w.title)).collect::<Vec<_>>().join(", "),
            if recent.is_empty() { "none".into() } else { recent.join("\n") }
        )
    }

    /// Numbers the owner's front window (never Kairo's own) and shows the numbers on screen.
    #[cfg(windows)]
    pub fn elements(&self, find: &str, page: usize) -> Result<String, String> {
        let front = kairo_mcp_laptop::win::list().into_iter().find(|w| !is_kairo(&w.exe) && !w.minimized).ok_or("no window to number")?;
        let e = kairo_mcp_laptop::uia::scan(Some(front.hwnd))?;
        let (shown, note) = kairo_mcp_laptop::uia::select(&e, find, page.max(1));
        // the on-screen numbers show what the answer lists, not hundreds at once
        (self.emit)(UiEvent::Numbers {
            window: e.window.clone(),
            items: shown.iter().map(|i| json!({ "n": i.n, "kind": i.kind, "name": i.name, "rect": i.rect })).collect(),
        });
        if let Some(f) = self.overlay.get() {
            f(true);
        }
        Ok(kairo_mcp_laptop::uia::describe_some(&e, &shown, &note))
    }

    // ------------------------------------------------------------------ jobs only the app does

    fn code_task(self: &Arc<Self>, args: &Value) -> Result<String, String> {
        let s = self.settings();
        let tool = args["tool"].as_str().filter(|t| !t.is_empty()).unwrap_or(&s.coding_tool).to_string();
        let prompt = args["prompt"].as_str().unwrap_or("");
        let folder = args["folder"].as_str().unwrap_or("");
        let t = crate::tasks::start(&s.workspace, folder, prompt, &tool)?;
        let name = if tool == "antigravity" || tool == "agy" { "Antigravity CLI" } else { "Claude Code" };
        let emit = self.emit.clone();
        let short: String = prompt.chars().take(60).collect();
        crate::tasks::watch(t, move |ok, last| {
            let text = if ok { format!("Coding task finished ({name}): {short}") } else { format!("Coding task ended with a problem ({name}): {short}") };
            emit(UiEvent::Notice { text: text.clone(), detail: last });
        });
        Ok(format!("Started {name} in a new terminal in {folder}. Kairo will tell the owner when it finishes."))
    }

    fn admin_task(&self, args: &Value) -> Result<String, String> {
        let action = args["action"].as_str().unwrap_or("");
        let id = args["id"].as_str().unwrap_or("");
        if !["install", "uninstall", "upgrade"].contains(&action) {
            return Err(format!("unknown admin action \"{action}\" (install, uninstall or upgrade)"));
        }
        let allowed = self.settings().admin_allow.iter().any(|a| a == id);
        if !allowed {
            let say = format!("{} the winget package \"{id}\" with administrator rights?", capitalize(action));
            if !self.ask_owner("install", &say) {
                return Err("The owner said no.".into());
            }
        }
        let v = admin_request(&json!({ "op": "winget", "action": action, "id": id }))?;
        let text = v["text"].as_str().unwrap_or("").to_string();
        if v["ok"].as_bool() == Some(true) { Ok(format!("winget {action} {id}: {text}")) } else { Err(format!("winget {action} {id} failed: {text}")) }
    }

    /// One request from the control pipe (or from the in-process handler).
    pub fn handle(self: &Arc<Self>, v: Value) -> Value {
        match v["type"].as_str().unwrap_or("") {
            "ask" => {
                let (yes, reason) = self.decide(v["kind"].as_str().unwrap_or(""), v["say"].as_str().unwrap_or(""), &v["details"]);
                json!({ "answer": if yes { "yes" } else { "no" }, "reason": reason })
            }
            "did" => {
                self.did(v["tool"].as_str().unwrap_or(""), &v["args"], v["ok"].as_bool().unwrap_or(false), v["text"].as_str().unwrap_or(""), v.get("undo"), v["via"] == "pipe");
                json!({ "ok": true })
            }
            "query" => match v["what"].as_str().unwrap_or("") {
                "delete_allowed" => json!({ "value": self.settings().allow_delete }),
                _ => json!({ "value": null }),
            },
            "call" => {
                let args = &v["args"];
                let r = match v["op"].as_str().unwrap_or("") {
                    "screen_state" => Ok(self.screen_state()),
                    "elements" => self.elements(args["find"].as_str().unwrap_or(""), args["page"].as_u64().unwrap_or(1) as usize),
                    #[cfg(windows)]
                    "press" => kairo_mcp_laptop::uia::press(args["n"].as_u64().unwrap_or(0) as usize),
                    #[cfg(windows)]
                    "type_into" => kairo_mcp_laptop::uia::type_into(
                        args["n"].as_u64().unwrap_or(0) as usize,
                        args["text"].as_str().unwrap_or(""),
                        args["submit"].as_bool().unwrap_or(false),
                    ),
                    #[cfg(not(windows))]
                    "press" | "type_into" => Err("Pressing screen elements works on Windows only for now.".to_string()),
                    "code_task" => self.code_task(args),
                    "admin_task" => self.admin_task(args),
                    "undo_last" => self.undo_last(),
                    other => Err(format!("Kairo does not know \"{other}\"")),
                };
                match r {
                    Ok(t) => json!({ "result": t }),
                    Err(e) => json!({ "error": e }),
                }
            }
            other => json!({ "error": format!("unknown request type \"{other}\"") }),
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Talks to the admin helper (kairo-admin), if it is installed and running.
pub fn admin_request(v: &Value) -> Result<Value, String> {
    use std::io::{BufRead, BufReader, Write};
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\kairo-admin")
        .map_err(|_| "The admin helper is not installed or not running. The owner can install it from Kairo's Settings (one Windows prompt).".to_string())?;
    f.write_all(format!("{v}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(f).read_line(&mut line).map_err(|e| e.to_string())?;
    serde_json::from_str(line.trim()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hub(s: Settings) -> Arc<Hub> {
        Hub::new(s, std::env::temp_dir().join(format!("kairo-hub-test-{}.json", std::process::id())), Arc::new(|_| {}))
    }

    #[test]
    fn inside_checks_whole_path_parts() {
        assert!(inside(Path::new(r"C:\Users\a\Temp\x.txt"), Path::new(r"C:\Users\a\Temp")));
        assert!(inside(Path::new(r"c:/users/a/temp/sub/y"), Path::new(r"C:\Users\a\Temp\")));
        assert!(!inside(Path::new(r"C:\Users\a\Temporary\x"), Path::new(r"C:\Users\a\Temp")));
        assert!(!inside(Path::new(r"C:\x"), Path::new("")));
    }

    #[test]
    fn delete_switched_off_is_refused_without_asking() {
        let h = hub(Settings::default());
        let (yes, why) = h.decide("delete", "Delete?", &json!({ "paths": [r"C:\Users\a\Temp\x"], "folder": r"C:\Users\a\Temp" }));
        assert!(!yes);
        assert!(why.contains("switched off"));
    }

    #[test]
    fn allow_listed_folder_deletes_to_recycle_bin_without_asking_but_permanent_still_asks() {
        let s = Settings { allow_delete: true, delete_allow: vec![PathBuf::from(r"C:\Users\a\Temp")], ..Settings::default() };
        let h = hub(s);
        let (yes, _) = h.decide("delete", "Delete?", &json!({ "paths": [r"C:\Users\a\Temp\x"], "folder": r"C:\Users\a\Temp" }));
        assert!(yes);
        // permanent: asks; answer "no" from another thread
        let h2 = h.clone();
        let t = std::thread::spawn(move || h2.decide("delete", "Delete permanently?", &json!({ "paths": [r"C:\Users\a\Temp\x"], "permanent": true })));
        for _ in 0..100 {
            if let Some(id) = h.pending_ask() {
                h.answer(id, false);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!t.join().unwrap().0);
    }

    #[test]
    fn confirmed_delete_adds_the_folder_to_the_allow_list() {
        let h = hub(Settings { allow_delete: true, ..Settings::default() });
        let h2 = h.clone();
        let t = std::thread::spawn(move || h2.decide("delete", "Delete 3 files in D:\\Junk?", &json!({ "paths": [r"D:\Junk\a"], "folder": r"D:\Junk" })));
        for _ in 0..100 {
            if let Some(id) = h.pending_ask() {
                assert!(h.answer(id, true));
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(t.join().unwrap().0);
        assert_eq!(h.settings().delete_allow, vec![PathBuf::from(r"D:\Junk")]);
        let _ = std::fs::remove_file(&h.settings_path);
    }

    #[test]
    fn undo_log_and_turn_recording() {
        let h = hub(Settings::default());
        h.begin_turn("volume 40");
        h.did("volume", &json!({ "level": 40 }), true, "Volume 40%.", Some(&json!({ "kind": "nothing_known" })), false);
        let (phrase, calls, failed) = h.end_turn().unwrap();
        assert_eq!((phrase.as_str(), calls.len(), failed), ("volume 40", 1, false));
        assert!(h.undo_last().is_err(), "unknown undo kinds fail politely");
        assert!(h.undo_last().unwrap_err().contains("nothing to undo"));
    }
}
