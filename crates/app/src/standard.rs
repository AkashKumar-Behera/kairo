//! Standard mode: the real interactive Antigravity CLI in a hidden terminal (ConPTY). agy does the listening and
//! speaking itself (live voice); Kairo presses its keys, mirrors the conversation into the chat, turns its screens
//! into UI, and makes sure the hidden terminal never stays stuck on a panel.
//!
//! Screens this code matches were read from the real CLI (Phase 3 probes):
//!   startup          "? for shortcuts" ... footer "auto · Gemini Helium · low"
//!   trust prompt     "Do you trust the contents of this project?"  (first option = Yes)
//!   live voice       "● Live 00:04 · listening · f6 mute · esc hang up"  /  "· muted · f6 unmute ·"
//!   call ended       "🎤 Stopped voice chat"
//!   dictation        "○ Recording 01:10  enter or f5 to insert · esc to discard"
//!   panels           footer "... esc Close" (/usage "Models & Quota", /context "Context Usage", ...)

use crate::session::{Emit, UiEvent};
use kairo_agyterm::{SlashCommand, Term, keys};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const COLS: u16 = 110;
pub const ROWS: u16 = 34;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Voice {
    pub live: bool,
    pub muted: bool,
}

/// Reads the live-voice state from the screen. None = no call status row on screen.
pub fn voice_state(screen: &str) -> Option<Voice> {
    for line in screen.lines().rev() {
        let l = line.trim();
        // newest first: a "Stopped voice chat" below an old Live row means the call is over (owner said bye, Esc,
        // or agy hung up itself)
        if l.contains("Stopped voice chat") || l.contains("Voice chat stopped") || l.contains("Call ended") {
            return Some(Voice { live: false, muted: false });
        }
        if l.contains("● Live") || (l.contains("Live ") && l.contains("hang up")) {
            return Some(Voice { live: true, muted: l.contains("· muted") || l.contains("f6 unmute") });
        }
    }
    None
}

pub fn is_dictating(screen: &str) -> bool {
    screen.contains("○ Recording") && screen.contains("to discard")
}

pub fn trust_prompt(screen: &str) -> bool {
    screen.contains("Do you trust the contents")
}

/// agy's first-run screens (colour scheme, Terms of Service). Kairo never answers them for the owner.
pub fn first_run(screen: &str) -> bool {
    screen.contains("Choose your color scheme") || screen.contains("Terms of Service & Data Use")
}

/// A panel that needs Esc to leave (its footer ends in "esc Close").
pub fn panel_open(screen: &str) -> bool {
    screen.lines().rev().filter(|l| !l.trim().is_empty()).take(6).any(|l| l.contains("esc Close") || l.contains("Esc to close") || l.contains("esc close"))
}

/// The panel's own text: from its "└ Title" line down to (not including) the footer.
pub fn panel_text(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    let start = lines.iter().rposition(|l| l.trim_start().starts_with('└')).unwrap_or(0);
    lines[start..].iter().filter(|l| !(l.contains("esc Close") || l.contains("pgup/pgdown"))).map(|l| l.trim_end()).collect::<Vec<_>>().join("\n").trim().to_string()
}

struct Inner {
    voice: Voice,
    last_screen: String,
    slash: Vec<SlashCommand>,
    /// mirror: file -> lines already sent
    mirrored: std::collections::HashMap<PathBuf, usize>,
    /// (who, text) already put in the chat, newest last: stops the screen and voice mirrors repeating each other
    recent: std::collections::VecDeque<(String, String)>,
    /// screen at the previous tick, to mirror only once a reply has stopped changing
    settled: String,
}

pub struct Standard {
    term: Arc<Term>,
    inner: Arc<Mutex<Inner>>,
    stop: Arc<AtomicBool>,
    /// Serialises scripted key sequences (slash commands, panels) so they never interleave.
    keys: Arc<Mutex<()>>,
    home: PathBuf,
    workspace: PathBuf,
    emit: Emit,
}

impl Standard {
    pub fn start(cfg: &kairo_brain::BrainConfig, workspace: &Path, emit: Emit) -> Result<Standard, String> {
        let home = cfg.home.clone().ok_or("Standard mode needs Kairo's agy profile")?;
        let env = kairo_brain::agy_env(cfg, workspace);
        let term = Term::spawn(&cfg.cli, &cfg.interactive_args(), workspace, &env, COLS, ROWS, |_| {})?;
        let s = Standard {
            term: Arc::new(term),
            inner: Arc::new(Mutex::new(Inner { voice: Voice::default(), last_screen: String::new(), slash: vec![], mirrored: Default::default(), recent: Default::default(), settled: String::new() })),
            stop: Arc::new(AtomicBool::new(false)),
            keys: Arc::new(Mutex::new(())),
            home,
            workspace: workspace.to_path_buf(),
            emit,
        };
        s.mark_existing_transcripts();
        s.watch();
        Ok(s)
    }

    fn agy_dir(&self) -> PathBuf {
        self.home.join(".gemini").join("antigravity-cli")
    }

    /// Everything already on disk from earlier sessions is not mirrored again.
    fn mark_existing_transcripts(&self) {
        let mut g = self.inner.lock().unwrap();
        for f in transcript_files(&self.agy_dir()) {
            let n = count_lines(&f);
            g.mirrored.insert(f, n);
        }
    }

    /// Watches the screen 4× a second: answers the trust prompt, syncs the mic state, discards accidental
    /// dictation, publishes the screen for the terminal panel, and mirrors the conversation.
    fn watch(&self) {
        let (term, inner, stop, emit, keys_lock) = (self.term.clone(), self.inner.clone(), self.stop.clone(), self.emit.clone(), self.keys.clone());
        let dir = self.agy_dir();
        std::thread::spawn(move || {
            let mut tick = 0u64;
            let mut told_first_run = false;
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(250));
                tick += 1;
                if !term.is_running() {
                    emit(UiEvent::Log { level: "warn", text: "The Antigravity CLI terminal ended.".into() });
                    emit(UiEvent::Mic { live: false, muted: false });
                    break;
                }
                let screen = term.screen_text();
                if trust_prompt(&screen) {
                    let _ = term.send(keys::ENTER);
                    emit(UiEvent::Log { level: "info", text: "Accepted agy's trust prompt for the Kairo folder.".into() });
                    std::thread::sleep(Duration::from_millis(600));
                    continue;
                }
                if first_run(&screen) {
                    // only the owner may pick these (one of them is a Terms / data-sharing choice)
                    if !told_first_run {
                        told_first_run = true;
                        emit(UiEvent::Notice {
                            text: "Antigravity CLI needs its one-time setup.".into(),
                            detail: "Click Show terminal and finish agy's setup screens (colour scheme, Terms) yourself; Kairo does not answer them for you.".into(),
                        });
                    }
                    let mut g = inner.lock().unwrap();
                    if screen != g.last_screen {
                        g.last_screen = screen.clone();
                        emit(UiEvent::Terminal { text: screen });
                    }
                    continue;
                }
                if is_dictating(&screen) {
                    // F6 sometimes lands in dictation instead of a live call; dictation never sends anything, so drop it
                    let _ = term.send(keys::ESC);
                    emit(UiEvent::Log { level: "warn", text: "agy started dictation instead of a live call; discarded it.".into() });
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                }
                let v = voice_state(&screen).unwrap_or_default();
                let mut g = inner.lock().unwrap();
                if v != g.voice {
                    g.voice = v.clone();
                    emit(UiEvent::Mic { live: v.live, muted: v.muted });
                }
                if screen != g.last_screen {
                    g.last_screen = screen.clone();
                    emit(UiEvent::Terminal { text: screen });
                }
                drop(g);
                // a panel left open by the owner's own key presses (not by a scripted command) is closed after ~3 s
                if tick % 12 == 0 && panel_open(&term.screen_text()) && let Ok(_k) = keys_lock.try_lock() {
                    std::thread::sleep(Duration::from_millis(3000));
                    if panel_open(&term.screen_text()) {
                        let _ = term.send(keys::ESC);
                    }
                }
                if tick % 3 == 0 {
                    mirror(&dir, &inner, &emit);
                    mirror_screen(&term.screen_text(), &inner, &emit);
                }
            }
        });
    }

    pub fn voice(&self) -> Voice {
        self.inner.lock().unwrap().voice.clone()
    }

    /// Mic button: starts the live call, or mutes/unmutes it (agy's F6 does both).
    /// agy has drawn its normal input prompt (not a setup screen, trust prompt or panel).
    pub fn at_prompt(&self) -> bool {
        let screen = self.term.screen_text();
        screen.contains("for shortcuts") && !first_run(&screen) && !trust_prompt(&screen) && !panel_open(&screen)
    }

    /// Mic button. Not in a call: start the live call the way the owner does by hand (`/voice duplex on`, the chosen
    /// speaker, then `/voice`), so it never needs typing. In a call: F6 mutes / unmutes.
    pub fn mic_with(&self, speaker: Option<&str>, duplex: bool) -> Result<(), String> {
        let _k = self.keys.lock().unwrap();
        if self.voice().live {
            return self.term.send(keys::F6);
        }
        let mut cmds: Vec<String> = vec![format!("/voice duplex {}", if duplex { "on" } else { "off" })];
        if let Some(s) = speaker.filter(|s| !s.is_empty()) {
            cmds.push(format!("/voice speaker {s}"));
        }
        for c in cmds {
            self.term.send(keys::CLEAR_LINE)?;
            self.term.type_line(&c)?;
            std::thread::sleep(std::time::Duration::from_millis(350));
            // a settings command may answer with a short panel: close it
            if panel_open(&self.term.screen_text()) {
                self.term.send(keys::ESC)?;
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        }
        self.term.send(keys::CLEAR_LINE)?;
        self.term.type_line("/voice")?;
        // agy 1.5 used F6 to start the call; if `/voice` did not start it within ~2 s, try that too
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if voice_state(&self.term.screen_text()).is_some_and(|v| v.live) {
                return Ok(());
            }
        }
        self.term.send(keys::F6)
    }

    /// Red square: hangs up. agy 1.6 hangs up with Esc on an empty prompt; older versions used F7.
    pub fn end_call(&self) -> Result<(), String> {
        let _k = self.keys.lock().unwrap();
        self.term.send(keys::CLEAR_LINE)?;
        self.term.send(keys::ESC)?;
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            if !voice_state(&self.term.screen_text()).is_some_and(|v| v.live) {
                return Ok(());
            }
        }
        self.term.send(keys::F7)
    }

    /// Stop word: cancel whatever agy is doing (Esc interrupts a running turn).
    pub fn interrupt(&self) {
        let _ = self.term.send(keys::ESC);
    }

    /// A typed message, sent exactly as if typed into the terminal.
    pub fn type_message(&self, text: &str) -> Result<(), String> {
        let _k = self.keys.lock().unwrap();
        self.term.send(keys::CLEAR_LINE)?;
        self.term.type_line(text)
    }

    /// Raw keys from the terminal panel.
    pub fn send_keys(&self, s: &str) -> Result<(), String> {
        self.term.send(s)
    }

    /// The CLI's slash commands, read once from its own menu and cached in memory/session.
    pub fn slash_commands(&self) -> Vec<SlashCommand> {
        if let Some(c) = Some(self.inner.lock().unwrap().slash.clone()).filter(|c| !c.is_empty()) {
            return c;
        }
        let cache = self.workspace.join("memory").join("session").join("slash-commands.json");
        let cached: Vec<SlashCommand> = std::fs::read_to_string(&cache).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let list = if cached.len() > 5 {
            cached
        } else {
            let _k = self.keys.lock().unwrap();
            let l = self.term.read_slash_commands();
            if l.len() > 5 {
                let _ = std::fs::write(&cache, serde_json::to_string_pretty(&l).unwrap_or_default());
            }
            l
        };
        self.inner.lock().unwrap().slash = list.clone();
        list
    }

    /// Runs a slash command as if typed. If it opens a panel, reads the panel, sends Esc, and returns its text.
    pub fn run_slash(&self, cmd: &str) -> Result<Option<String>, String> {
        let cmd = cmd.trim();
        if !cmd.starts_with('/') {
            return Err("slash commands start with /".into());
        }
        let _k = self.keys.lock().unwrap();
        self.term.send(keys::CLEAR_LINE)?;
        self.term.type_line(cmd)?;
        // panels draw within ~1-2 s; long-running commands simply leave no panel
        let mut text = None;
        for _ in 0..12 {
            self.term.wait_quiet(250, 1000);
            let screen = self.term.screen_text();
            if panel_open(&screen) {
                text = Some(panel_text(&screen));
                let _ = self.term.send(keys::ESC);
                self.term.wait_quiet(150, 1000);
                if panel_open(&self.term.screen_text()) {
                    let _ = self.term.send(keys::ESC);
                }
                break;
            }
        }
        Ok(text)
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if self.voice().live {
            let _ = self.term.send(keys::F7);
            std::thread::sleep(Duration::from_millis(300));
        }
        self.term.kill();
    }
}

impl Drop for Standard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.term.kill();
    }
}

pub fn usage_json(env: &[(String, String)], cwd: &Path) -> Result<Value, String> {
    let mut c = std::process::Command::new("agy");
    c.args(["usage", "--json"]).current_dir(cwd);
    for (k, v) in env {
        c.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let o = c.output().map_err(|e| format!("agy usage: {e}"))?;
    let out = String::from_utf8_lossy(&o.stdout);
    serde_json::from_str(out.trim()).map_err(|_| format!("agy usage gave no JSON: {}", out.chars().take(300).collect::<String>()))
}

/// Simplifies `agy usage --json` into bars: [{group, name, window, used_percent, resets}]
pub fn usage_bars(v: &Value) -> Vec<Value> {
    let mut out = vec![];
    for g in v["command"]["data"]["groups"].as_array().into_iter().flatten() {
        for b in g["buckets"].as_array().into_iter().flatten() {
            let rem = b["remaining_fraction"].as_f64();
            out.push(serde_json::json!({
                "group": g["name"],
                "name": b["name"],
                "description": b["description"],
                "window": b["window"],
                "used_percent": rem.map(|r| ((1.0 - r) * 100.0).round()),
                // what the Antigravity app shows: "22% left"
                "left_percent": rem.map(|r| (r * 100.0).round()),
                "resets": b["reset_time"],
            }));
        }
    }
    out
}

fn transcript_files(dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(dir.join("brain")) {
        for e in rd.flatten() {
            let f = e.path().join(".system_generated").join("logs").join("transcript.jsonl");
            if f.is_file() {
                v.push(f);
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(dir.join("voice_chats")) {
        for e in rd.flatten() {
            if e.path().extension().is_some_and(|x| x == "json") {
                v.push(e.path());
            }
        }
    }
    v
}

fn count_lines(f: &Path) -> usize {
    if f.extension().is_some_and(|x| x == "json") {
        return voice_lines(f).len();
    }
    std::fs::read_to_string(f).map(|s| s.lines().count()).unwrap_or(0)
}

/// Voice chat file: {"chats":[{"lines":[{role,text,time}]}]} -> (role, text)
fn voice_lines(f: &Path) -> Vec<(String, String)> {
    let v: Value = std::fs::read_to_string(f).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let mut out = vec![];
    for c in v["chats"].as_array().into_iter().flatten() {
        for l in c["lines"].as_array().into_iter().flatten() {
            out.push((l["role"].as_str().unwrap_or("").to_string(), l["text"].as_str().unwrap_or("").to_string()));
        }
    }
    out
}

/// "user", "USER", "user_transcript", "human": the owner's own words.
fn is_owner_role(r: &str) -> bool {
    let r = r.to_lowercase();
    r.contains("user") || r.contains("human") || r == "owner"
}

/// One transcript line -> (who, text) for the chat, or None.
pub fn transcript_entry(line: &str) -> Option<(&'static str, String)> {
    let v: Value = serde_json::from_str(line).ok()?;
    let text = v["content"].as_str().unwrap_or("").trim();
    match v["type"].as_str()? {
        "USER_INPUT" if !text.is_empty() => {
            // agy wraps the owner's words in <USER_REQUEST> and adds hidden blocks (<ADDITIONAL_METADATA>, settings notes)
            let t = match (text.find("<USER_REQUEST>"), text.find("</USER_REQUEST>")) {
                (Some(a), Some(b)) if b > a => &text[a + "<USER_REQUEST>".len()..b],
                _ => text.split("\n<").next().unwrap_or(text).split("<ADDITIONAL_METADATA>").next().unwrap_or(text),
            };
            Some(("owner", t.trim().to_string())).filter(|(_, t)| !t.is_empty())
        }
        "PLANNER_RESPONSE" if !text.is_empty() => Some(("helium", text.to_string())),
        _ => None,
    }
}

fn mirror(dir: &Path, inner: &Arc<Mutex<Inner>>, emit: &Emit) {
    for f in transcript_files(dir) {
        let seen = inner.lock().unwrap().mirrored.get(&f).copied().unwrap_or(0);
        let entries: Vec<(String, String)> = if f.extension().is_some_and(|x| x == "json") {
            voice_lines(&f).into_iter().map(|(r, t)| (if is_owner_role(&r) { "owner".into() } else { "helium".into() }, t)).collect()
        } else {
            std::fs::read_to_string(&f).unwrap_or_default().lines().map(|l| transcript_entry(l).map(|(w, t)| (w.to_string(), t)).unwrap_or_default()).collect()
        };
        if entries.len() <= seen {
            continue;
        }
        for (who, text) in &entries[seen..] {
            let Some(text) = clean_mirror(text) else { continue };
            if remember(inner, who, &text) {
                emit(UiEvent::Mirror { who: who.clone(), text, voice: f.extension().is_some_and(|x| x == "json") });
            }
        }
        inner.lock().unwrap().mirrored.insert(f, entries.len());
    }
}

/// Text for the chat: hidden blocks (`<voice_instructions>…</voice_instructions>`, `<talker_agent_context>`, metadata)
/// and terminal noise (token counts, tool and spinner lines, a lone ">") removed. None when nothing real is left.
pub fn clean_mirror(text: &str) -> Option<String> {
    let mut t = text.to_string();
    // <tag …>…</tag> blocks, then any stray tags
    loop {
        let Some(a) = t.find('<') else { break };
        let Some(close) = t[a..].find('>').map(|i| a + i) else { break };
        let tag = t[a + 1..close].trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_string();
        let is_tag = !tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && tag.chars().any(|c| c == '_' || c.is_ascii_uppercase() || c.is_ascii_lowercase());
        if !is_tag {
            // a real "<" in the text: keep it and look further on
            let rest = t[close..].to_string();
            let head = t[..close].replace('<', "\u{2039}");
            t = head + &rest;
            continue;
        }
        let end_tag = format!("</{tag}>");
        match t[close..].find(&end_tag) {
            Some(e) if !t[a + 1..].starts_with('/') => t.replace_range(a..close + e + end_tag.len(), ""),
            _ => t.replace_range(a..=close, ""),
        }
    }
    let t = t.replace('\u{2039}', "<");
    let noise = |l: &str| {
        let x = l.trim();
        x.is_empty()
            || x == ">"
            || x.chars().all(|c| !c.is_alphanumeric())
            || x.contains(" tokens") && x.chars().filter(|c| c.is_ascii_digit()).count() > 0 && x.len() < 60
            || ["●", "⏺", "✓", "✗", "└", "├", "│", "⎿", "⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"].iter().any(|p| x.starts_with(p)) && x.len() < 120 && (x.contains('(') || x.contains("Ran ") || x.contains("Called ") || x.contains("tool"))
            || x.starts_with("Thinking") && x.len() < 40
            || x.starts_with("esc ") || x.contains("for shortcuts")
    };
    let lines: Vec<&str> = t.lines().filter(|l| !noise(l)).collect();
    let out = lines.join("\n").trim().trim_start_matches("● ").trim().to_string();
    (!out.is_empty()).then_some(out)
}

/// Records (who, text) as mirrored; false when it was already in the chat recently (same words, any spacing,
/// case or punctuation: the voice file and the screen show the same turn slightly differently).
fn remember(inner: &Arc<Mutex<Inner>>, who: &str, text: &str) -> bool {
    let norm: String = text.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
    let key = (who.to_string(), norm.split_whitespace().collect::<Vec<_>>().join(" "));
    let mut g = inner.lock().unwrap();
    if g.recent.contains(&key) {
        return false;
    }
    g.recent.push_back(key);
    if g.recent.len() > 60 {
        g.recent.pop_front();
    }
    true
}

/// The finished turns visible on agy's screen: (owner's line, agy's reply). agy 1.6 keeps its conversation in
/// binary databases, so the screen is the reliable source for typed turns: the owner's line starts with "> " at
/// column 0, a blank line follows, then the reply, up to the next "> " line or the input box.
pub fn screen_turns(screen: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = screen.lines().collect();
    let seps: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.contains("────")).map(|(i, _)| i).collect();
    if seps.len() < 2 {
        return vec![];
    }
    // everything above the input box (its top border is the second-to-last separator)
    let area = &lines[..seps[seps.len() - 2]];
    let mut turns: Vec<(String, String)> = vec![];
    let mut cur: Option<(Vec<String>, Vec<String>, bool)> = None; // (owner lines, reply lines, in reply)
    let flush = |cur: &mut Option<(Vec<String>, Vec<String>, bool)>, turns: &mut Vec<(String, String)>| {
        if let Some((u, r, _)) = cur.take() {
            let (u, r) = (u.join(" ").trim().to_string(), r.join("\n").trim().to_string());
            if !u.is_empty() && !u.starts_with('/') && !r.is_empty() {
                turns.push((u, r));
            }
        }
    };
    for l in area {
        if l.contains("────") {
            continue;
        }
        if let Some(t) = l.strip_prefix("> ") {
            flush(&mut cur, &mut turns);
            cur = Some((vec![t.trim().to_string()], vec![], false));
        } else if let Some((u, r, in_reply)) = cur.as_mut() {
            if l.trim().is_empty() {
                if !*in_reply {
                    *in_reply = true;
                } else if !r.is_empty() {
                    r.push(String::new());
                }
            } else if *in_reply {
                r.push(l.trim().to_string());
            } else {
                u.push(l.trim().to_string());
            }
        }
    }
    flush(&mut cur, &mut turns);
    turns
}

/// Mirrors typed turns from the screen once agy is back at its prompt and the screen has stopped changing.
fn mirror_screen(screen: &str, inner: &Arc<Mutex<Inner>>, emit: &Emit) {
    {
        let mut g = inner.lock().unwrap();
        let stable = g.settled == screen;
        g.settled = screen.to_string();
        if !stable || !screen.contains("for shortcuts") || panel_open(screen) {
            return;
        }
    }
    for (owner, reply) in screen_turns(screen) {
        if let Some(owner) = clean_mirror(&owner)
            && remember(inner, "owner", &owner)
        {
            emit(UiEvent::Mirror { who: "owner".into(), text: owner, voice: false });
        }
        if let Some(reply) = clean_mirror(&reply)
            && remember(inner, "helium", &reply)
        {
            emit(UiEvent::Mirror { who: "helium".into(), text: reply, voice: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_text_is_cleaned() {
        assert_eq!(clean_mirror("<voice_instructions>speak softly</voice_instructions>Hello there").as_deref(), Some("Hello there"));
        assert_eq!(clean_mirror("<talker_agent_context>\nctx\n</talker_agent_context>\nKya haal hai?").as_deref(), Some("Kya haal hai?"));
        assert_eq!(clean_mirror(">"), None);
        assert_eq!(clean_mirror("  ↑ 1.2k tokens  "), None);
        assert_eq!(clean_mirror("● Called kairo-laptop.volume (level 40)\nVolume is 40 now."), Some("Volume is 40 now.".into()));
        assert_eq!(clean_mirror("Is 3 < 5? Yes."), Some("Is 3 < 5? Yes.".into()));
        assert!(is_owner_role("USER") && is_owner_role("user_transcript") && !is_owner_role("model"));
    }

    #[test]
    fn strips_agy_metadata_from_owner_lines() {
        let line = serde_json::json!({"type":"USER_INPUT","content":"what is 2 plus 2?\n\n<ADDITIONAL_METADATA>\nThe current local time is: x\n</ADDITIONAL_METADATA>\n<USER_SETTINGS_CHANGE>y</USER_SETTINGS_CHANGE>"}).to_string();
        assert_eq!(transcript_entry(&line), Some(("owner", "what is 2 plus 2?".to_string())));
        let line = serde_json::json!({"type":"USER_INPUT","content":"<USER_REQUEST>\nopen chrome\n</USER_REQUEST>\n<ADDITIONAL_METADATA>t</ADDITIONAL_METADATA>"}).to_string();
        assert_eq!(transcript_entry(&line), Some(("owner", "open chrome".to_string())));
    }

    #[test]
    fn reads_turns_from_the_screen() {
        let screen = "      ▄▀▀▄        Antigravity CLI 1.6.1\n───────────\n> what is 2 plus 2? one word\n\n  Four.\n\n───────────\n>\n───────────\n? for shortcuts";
        assert_eq!(screen_turns(screen), vec![("what is 2 plus 2? one word".to_string(), "Four.".to_string())]);
        // still thinking: no reply yet, nothing to mirror
        assert!(screen_turns("───\n> hello\n\n───\n>\n───").is_empty());
        // slash commands are not conversation
        assert!(screen_turns("───\n> //usage\n\n  not a command\n───\n>\n───").is_empty());
        // a short panel leaves blank rows below its footer
        assert!(panel_open("└ Context Usage\n  ↑/↓ Scroll · esc Close\n   auto\n\n\n\n\n\n\n\n"));
    }

    #[test]
    fn reads_real_status_rows() {
        let live = "foo\n ● Live 00:01 · listening · f6 mute · esc hang up\n";
        assert_eq!(voice_state(live), Some(Voice { live: true, muted: false }));
        let muted = " ● Live 00:04 · muted · f6 unmute · esc hang up";
        assert_eq!(voice_state(muted), Some(Voice { live: true, muted: true }));
        let ended = " ● Live 06:12 · listening · f6 mute · esc hang up\n> /voice\n  L 🎤 Stopped voice chat · 06:13\n>\n";
        assert_eq!(voice_state(ended), Some(Voice { live: false, muted: false }));
        let again = "  L 🎤 Stopped voice chat · 06:13\n ● Live 00:02 · listening · f6 mute · esc hang up\n";
        assert_eq!(voice_state(again).map(|v| v.live), Some(true));
        assert_eq!(voice_state("? for shortcuts\nauto · Gemini Helium · low"), None);
        assert!(is_dictating(" ○ Recording 01:10  enter or f5 to insert · esc to discard"));
        assert!(trust_prompt("Do you trust the contents of this project?\n> Yes"));
        assert!(first_run("Welcome to Antigravity CLI!\nChoose your color scheme:"));
        assert!(!first_run("> Auto mode: edits & safe commands auto-approved"));
    }

    #[test]
    fn panels_are_detected_and_read() {
        let s = "> /usage\n└ Models & Quota\n  Gemini Pro  ████░░ 40%\n\n↑/↓ Scroll · pgup/pgdown Page · ctrl+end Bottom · ctrl+home Top · esc Close";
        assert!(panel_open(s));
        let t = panel_text(s);
        assert!(t.starts_with("└ Models & Quota"));
        assert!(t.contains("40%"));
        assert!(!t.contains("esc Close"));
        assert!(!panel_open("? for shortcuts"));
    }

    #[test]
    fn transcript_lines_map_to_chat() {
        let u = r#"{"type":"USER_INPUT","content":"<USER_REQUEST>\nopen chrome\n</USER_REQUEST>"}"#;
        assert_eq!(transcript_entry(u), Some(("owner", "open chrome".into())));
        let h = r#"{"type":"PLANNER_RESPONSE","content":"Opened Chrome."}"#;
        assert_eq!(transcript_entry(h), Some(("helium", "Opened Chrome.".into())));
        assert_eq!(transcript_entry(r#"{"type":"GENERIC","content":"x"}"#), None);
    }

    #[test]
    fn usage_json_to_bars() {
        let v: Value = serde_json::from_str(r#"{"command":{"data":{"groups":[{"name":"Gemini","buckets":[{"name":"Daily","window":"1d","remaining_fraction":0.75,"reset_time":"2026-12-21T00:00:00Z"}]}]}}}"#).unwrap();
        let b = usage_bars(&v);
        assert_eq!(b[0]["used_percent"], 25.0);
        assert_eq!(b[0]["left_percent"], 75.0);
        assert_eq!(b[0]["group"], "Gemini");
    }
}
