//! The session: starts voice, the brain (Fast mode) or the hidden agy terminal (Standard mode) together, routes
//! speech, and stops all of it together. While the session is off, nothing runs: no microphone, no model, no agy.
//!
//! Every spoken sentence goes, in order, to:
//!   1. the stop word (stops everything at once),
//!   2. an open Yes/No question,
//!   3. the local router (common English/Hinglish commands, no model, works offline),
//!   4. the learning diary (phrases that worked before, replayed without the brain),
//!   5. the brain (Fast mode), whose verified actions are written to the diary.
//! In Standard mode agy listens and speaks itself, so Kairo's own speech recognition only handles 1 and 2.

use crate::diary::{Call, Diary, replayable};
use crate::fastpath;
use crate::hub::Hub;
use crate::pipe::StopSwitch;
use crate::fixes;
use crate::router::{self, Intent};
use crate::settings::Settings;
use crate::standard::{self, Standard};
use kairo_brain::{Brain, BrainConfig, BrainEvent};
use kairo_mcp_laptop::apps::AppIndex;
use kairo_voice::{Mode, ModeCell, VoiceEngine, VoiceEvent};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiEvent {
    Session { state: &'static str, detail: String },
    Status { phase: &'static str, text: String },
    Level { value: f32 },
    Transcript { utt: u64, text: String, stable: String, is_final: bool },
    Action { utt: u64, text: String, ms: u64, instant: bool },
    ReplyDelta { delta: String },
    Reply { text: String, ok: bool, seconds: f64 },
    Log { level: &'static str, text: String },
    /// A question for the owner (Yes/No buttons; voice yes/no also answers it).
    Ask { id: u64, kind: String, say: String },
    AskDone { id: u64, yes: bool },
    Settings { settings: Settings },
    /// Numbered elements of the front window (for the overlay and the chat).
    Numbers { window: String, items: Vec<Value> },
    /// Something finished in the background (coding task, index build).
    Notice { text: String, detail: String },
    /// Microphone state for the mic button (Standard: agy's live call; Fast: Kairo's own mic).
    Mic { live: bool, muted: bool },
    /// The hidden terminal's screen (Standard mode).
    Terminal { text: String },
    /// A line of agy's conversation mirrored into the chat (Standard mode).
    Mirror { who: String, text: String, voice: bool },
    Usage { bars: Vec<Value>, raw: Value },
    Panel { cmd: String, text: String },
    /// One start-up step for the loading screen: id = account | agent | apps | mic; state = run | ok | fail.
    Step { id: &'static str, label: String, state: &'static str, detail: String },
}

pub type Emit = Arc<dyn Fn(UiEvent) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Off,
    Starting,
    On,
    Stopping,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Off => "off",
            State::Starting => "starting",
            State::On => "on",
            State::Stopping => "stopping",
        }
    }
}

/// A brain turn's verified actions, saved to the diary once the owner's next sentence is not "error".
struct PendingLearn {
    phrase: String,
    calls: Vec<Call>,
    at: Instant,
}

/// An extra agent on another signed-in account (Fast mode, parallel work).
struct Worker {
    account: String,
    label: String,
    brain: Brain,
    ready: bool,
    busy: bool,
}

struct Inner {
    state: State,
    workers: Vec<Worker>,
    /// Bumped on every start/stop, so callbacks from an older session are ignored.
    generation: u64,
    /// The backend chosen when this session started.
    standard_mode: bool,
    voice: Option<VoiceEngine>,
    brain: Option<Brain>,
    standard: Option<Arc<Standard>>,
    priming: bool,
    index: Option<Arc<AppIndex>>,
    done: HashMap<u64, Vec<(String, String)>>,
    sent_partial: HashSet<u64>,
    /// When each queued brain turn was sent (agy answers in order), to measure our own reply time.
    turns: VecDeque<Instant>,
    /// The current brain turn used a tool outside kairo-laptop (browser etc.): its actions are not replayable.
    foreign_tool: bool,
    learn: Option<PendingLearn>,
    /// The owner's last command, for "error".
    last_phrase: String,
    typed: u64,
    muted: bool,
    stopping_word: bool,
    last_status: (&'static str, String),
    /// Messages typed before the agent was ready: sent as soon as it is (typing starts the session by itself).
    pending: Vec<String>,
    /// "Live voice" pressed with the session off: start agy's live call once the CLI is ready.
    live_after_start: bool,
}

#[derive(Clone)]
pub struct Session {
    inner: Arc<Mutex<Inner>>,
    emit: Emit,
    mode: ModeCell,
    pub hub: Arc<Hub>,
    stop: Arc<StopSwitch>,
    diary: Option<Arc<Diary>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub session: &'static str,
    pub phase: &'static str,
    pub text: String,
    pub standard: bool,
    pub diary_entries: i64,
}

const PRIMING: &str = "Kairo session started. You are Kairo's brain: follow AGENTS.md in this folder. Every next message \
is one spoken command from the owner, turned into text by speech recognition (small mis-hearings happen; Hinglish is \
written in Roman letters). Act with the kairo-laptop tools first; playwright only if its tools are listed for you. Never use \
run_command or Start-Process to open apps, sites or files. You are Kairo; answer in one short line in the reply \
language from memory/profile.md (default Hinglish in Roman letters). Reply now with exactly: ready";

pub fn agy_home(workspace: &Path) -> PathBuf {
    workspace.join("memory").join("session").join("agy-home")
}

/// The agy setup Kairo uses: the chosen account's profile folder (only Kairo's MCP servers), Helium at low effort,
/// and the control pipe + stop event for the MCP server.
pub fn brain_config(workspace: &Path, account: &str) -> BrainConfig {
    let mut env = vec![
        ("KAIRO_CONTROL".into(), crate::pipe::pipe_name()),
        ("KAIRO_STOP_EVENT".into(), crate::pipe::stop_event_name()),
    ];
    env.extend(crate::accounts::env(account));
    BrainConfig { home: Some(crate::accounts::home(workspace, account)), env, ..BrainConfig::default() }
}

/// The account to use: the chosen one if it is still connected, otherwise main.
pub fn active_account(s: &Settings) -> String {
    if s.account != crate::accounts::MAIN && s.accounts.iter().any(|a| a.id == s.account) { s.account.clone() } else { crate::accounts::MAIN.into() }
}

impl Session {
    pub fn new(hub: Arc<Hub>, emit: Emit, stop: Arc<StopSwitch>) -> Self {
        let settings = hub.settings();
        let mode = ModeCell::new(settings.mode);
        let diary = match Diary::open(&settings.workspace.join("memory").join("diary.sqlite")) {
            Ok(d) => Some(Arc::new(d)),
            Err(e) => {
                emit(UiEvent::Log { level: "error", text: e });
                None
            }
        };
        let inner = Inner {
            state: State::Off,
            generation: 0,
            standard_mode: false,
            voice: None,
            brain: None,
            workers: Vec::new(),
            standard: None,
            priming: false,
            index: None,
            done: HashMap::new(),
            sent_partial: HashSet::new(),
            turns: VecDeque::new(),
            foreign_tool: false,
            learn: None,
            last_phrase: String::new(),
            typed: 1_000_000,
            muted: false,
            stopping_word: false,
            last_status: ("idle", "Session off · nothing is listening or running".into()),
            pending: Vec::new(),
            live_after_start: false,
        };
        Self { inner: Arc::new(Mutex::new(inner)), emit, mode, hub, stop, diary }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn snapshot(&self) -> Snapshot {
        let g = self.lock();
        Snapshot {
            session: g.state.name(),
            phase: g.last_status.0,
            text: g.last_status.1.clone(),
            standard: g.standard_mode,
            diary_entries: self.diary.as_ref().map(|d| d.count()).unwrap_or(0),
        }
    }

    pub fn settings(&self) -> Settings {
        self.hub.settings()
    }

    fn stop_words(&self) -> Vec<String> {
        self.hub.settings().stop_words
    }

    /// New settings. A change of mode, speech or mic restarts a running session.
    pub fn set_settings(&self, s: Settings) {
        let old = self.hub.settings();
        self.mode.set(s.mode);
        self.hub.set_settings(s.clone());
        if old.reply_language != s.reply_language {
            s.write_language();
        }
        // a new voice takes effect at the next live start (agy saves it in its own settings)
        if old.voice_speaker != s.voice_speaker
            && !s.voice_speaker.is_empty()
            && let Some(st) = self.standard()
            && !st.voice().live
        {
            let sp = s.voice_speaker.clone();
            std::thread::spawn(move || {
                let _ = st.type_message(&format!("/voice speaker {sp}"));
            });
        }
        let running = matches!(self.lock().state, State::On | State::Starting);
        if running && (old.mode != s.mode || old.speech != s.speech || old.mic != s.mic) {
            let me = self.clone();
            std::thread::spawn(move || {
                me.stop();
                me.start();
            });
        }
    }

    fn status(&self, g: &mut Inner, phase: &'static str, text: impl Into<String>) {
        let text = text.into();
        g.last_status = (phase, text.clone());
        (self.emit)(UiEvent::Status { phase, text });
    }

    fn log(&self, level: &'static str, text: impl Into<String>) {
        (self.emit)(UiEvent::Log { level, text: text.into() });
    }

    pub fn toggle(&self) {
        let state = self.lock().state;
        match state {
            State::Off => self.start(),
            State::On | State::Starting => self.stop(),
            State::Stopping => {}
        }
    }

    pub fn start(&self) {
        let (generation, settings) = {
            let mut g = self.lock();
            if g.state != State::Off {
                return;
            }
            g.state = State::Starting;
            g.generation += 1;
            g.priming = true;
            g.done.clear();
            g.sent_partial.clear();
            g.turns.clear();
            g.muted = false;
            g.standard_mode = self.hub.settings().mode == Mode::Standard;
            self.status(&mut g, "starting", "Starting session…");
            (g.generation, self.hub.settings())
        };
        (self.emit)(UiEvent::Session { state: "starting", detail: String::new() });
        let me = self.clone();
        std::thread::spawn(move || me.bring_up(generation, settings));
    }

    fn current(&self, generation: u64) -> Option<MutexGuard<'_, Inner>> {
        let g = self.lock();
        (g.generation == generation && matches!(g.state, State::Starting | State::On)).then_some(g)
    }

    fn bring_up(&self, generation: u64, settings: Settings) {
        let ws = settings.workspace.clone();
        let account = active_account(&settings);
        let cfg = brain_config(&ws, &account);
        if let Err(e) = kairo_brain::prepare_profile(&crate::accounts::home(&ws, &account), &ws) {
            self.log("error", e);
        }
        crate::write_mcp_config(&ws, &settings);
        settings.write_language();
        let label = crate::accounts::list(&settings.accounts).into_iter().find(|a| a.id == account).map(|a| a.label).unwrap_or(account.clone());
        (self.emit)(UiEvent::Step { id: "account", label: format!("Checking {label}"), state: "run", detail: String::new() });
        // a signed-out account would leave agy on its sign-in screen: say so plainly instead of hanging
        match crate::accounts::signed_in(&ws, &account) {
            Ok(true) => (self.emit)(UiEvent::Step { id: "account", label: format!("{label} signed in"), state: "ok", detail: String::new() }),
            Ok(false) => {
                (self.emit)(UiEvent::Step { id: "account", label: format!("{label} is not signed in"), state: "fail", detail: "Open Accounts and press Sign in. Local commands still work.".into() });
                (self.emit)(UiEvent::Notice {
                    text: format!("{label} is not signed in to Antigravity."),
                    detail: "Open Accounts and press Sign in (your browser opens; Kairo never sees the password). Local commands still work.".into(),
                });
            }
            Err(e) => (self.emit)(UiEvent::Step { id: "account", label: format!("Could not check {label}"), state: "fail", detail: e }),
        }
        (self.emit)(UiEvent::Step { id: "agent", label: if self.lock().standard_mode { "Starting the Antigravity CLI".into() } else { "Starting the brain".into() }, state: "run", detail: String::new() });
        let standard_mode = self.lock().standard_mode;

        // 1. Fast: the warm agy process (cold start ~15 s happens now). Standard: the interactive CLI in a hidden terminal.
        if standard_mode {
            match Standard::start(&cfg, &ws, self.emit.clone()) {
                Ok(s) => {
                    let s = Arc::new(s);
                    match self.current(generation) {
                        Some(mut g) => {
                            g.standard = Some(s.clone());
                            g.priming = false;
                        }
                        None => s.stop(),
                    }
                    // mic on by default: start the live call once agy has drawn its prompt
                    let me = self.clone();
                    std::thread::spawn(move || {
                        // wait for agy's real prompt (up to 30 s): F6 on a setup screen would do the wrong thing
                        for _ in 0..60 {
                            if s.at_prompt() || me.current(generation).is_none() {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(500));
                        }
                        std::thread::sleep(Duration::from_millis(500));
                        if s.at_prompt() {
                            (me.emit)(UiEvent::Step { id: "agent", label: "Antigravity CLI ready".into(), state: "ok", detail: String::new() });
                        } else if me.current(generation).is_some() {
                            (me.emit)(UiEvent::Step { id: "agent", label: "Antigravity CLI did not reach its prompt".into(), state: "fail", detail: "Open Show terminal to see what it is waiting for.".into() });
                        }
                        // the session only connects to the CLI; typed messages waiting for it go now, and the live
                        // call starts only if "Live voice" was what started the session
                        let (pending, live) = match me.current(generation) {
                            Some(mut g) => (std::mem::take(&mut g.pending), std::mem::take(&mut g.live_after_start)),
                            None => (Vec::new(), false),
                        };
                        if s.at_prompt() {
                            for t in pending {
                                if let Err(e) = s.type_message(&t) {
                                    me.log("error", format!("Could not send \"{t}\": {e}"));
                                }
                                std::thread::sleep(Duration::from_millis(300));
                            }
                            if live && std::env::var_os("KAIRO_NO_LIVE").is_none() {
                                let st = me.hub.settings();
                                if let Err(e) = s.mic_with(Some(&st.voice_speaker)) {
                                    me.log("error", format!("Live call: {e}"));
                                }
                            }
                        }
                    });
                }
                Err(e) => {
                    (self.emit)(UiEvent::Step { id: "agent", label: "Antigravity CLI did not start".into(), state: "fail", detail: e.clone() });
                    self.log("error", format!("Antigravity CLI terminal: {e}"))
                }
            }
        } else {
            let me = self.clone();
            match Brain::start(&cfg, &ws, move |e| me.on_brain(generation, e)) {
                Ok(brain) => {
                    if let Err(e) = brain.send(PRIMING) {
                        self.log("error", e);
                    }
                    match self.current(generation) {
                        Some(mut g) => {
                            g.brain = Some(brain);
                            g.turns.push_back(Instant::now());
                        }
                        None => brain.stop(),
                    }
                    if settings.parallel_agents {
                        self.start_workers(generation, &settings, &account);
                    }
                }
                Err(e) => {
                    (self.emit)(UiEvent::Step { id: "agent", label: "The brain did not start".into(), state: "fail", detail: e.clone() });
                    self.log("error", format!("Brain: {e} (local commands and the diary still work)"))
                }
            }
        }

        (self.emit)(UiEvent::Step { id: "apps", label: "Reading installed apps".into(), state: "run", detail: String::new() });
        // 2. App index: the cached list at once, then a fresh one in the background (also handed to the in-process tools).
        if let Some(idx) = kairo_mcp_laptop::load_index_cached(&ws) {
            kairo_mcp_laptop::set_index(idx.clone());
            (self.emit)(UiEvent::Step { id: "apps", label: format!("{} apps known", idx.apps.len()), state: "ok", detail: String::new() });
            if let Some(mut g) = self.current(generation) {
                g.index = Some(Arc::new(idx));
            }
        }
        let me = self.clone();
        let ws2 = ws.clone();
        std::thread::spawn(move || match kairo_mcp_laptop::load_index(&ws2) {
            Ok(idx) => {
                kairo_mcp_laptop::save_index_cache(&ws2, &idx);
                kairo_mcp_laptop::set_index(idx.clone());
                let n = idx.apps.len();
                (me.emit)(UiEvent::Step { id: "apps", label: format!("{n} apps known"), state: "ok", detail: String::new() });
                if let Some(mut g) = me.current(generation) {
                    g.index = Some(Arc::new(idx));
                    drop(g);
                    me.log("info", format!("App index ready: {n} apps"));
                }
            }
            Err(e) => {
                (me.emit)(UiEvent::Step { id: "apps", label: "Could not read installed apps".into(), state: "fail", detail: e.clone() });
                me.log("error", format!("App index: {e}"))
            }
        });

        (self.emit)(UiEvent::Step { id: "mic", label: "Loading speech and the microphone".into(), state: "run", detail: String::new() });
        // 3. Voice: load Whisper and open the microphone.
        let me = self.clone();
        let mic = (!settings.mic.is_empty()).then(|| settings.mic.clone());
        let voice = VoiceEngine::start(settings.models_dir(), settings.stt(), mic, self.mode.clone(), move |e| me.on_voice(generation, e));
        let mut g = self.lock();
        if g.generation != generation || g.state != State::Starting {
            drop(g);
            if let Ok(v) = voice {
                v.stop();
            }
            return;
        }
        match voice {
            Ok(v) => {
                g.voice = Some(v);
                (self.emit)(UiEvent::Step { id: "mic", label: "Microphone ready".into(), state: "ok", detail: String::new() });
            }
            Err(e) => {
                (self.emit)(UiEvent::Step { id: "mic", label: "Microphone unavailable".into(), state: "fail", detail: format!("{e}. You can still type commands.") });
                self.status(&mut g, "error", format!("Voice unavailable: {e}. You can still type commands."))
            }
        }
        g.state = State::On;
        let standard = g.standard_mode;
        drop(g);
        (self.emit)(UiEvent::Session { state: "on", detail: String::new() });
        if !standard {
            (self.emit)(UiEvent::Mic { live: true, muted: false });
        }
    }

    pub fn stop(&self) {
        let workers: Vec<Worker>;
        let (voice, brain, standard, learn) = {
            let mut g = self.lock();
            if matches!(g.state, State::Off | State::Stopping) {
                return;
            }
            g.state = State::Stopping;
            g.generation += 1;
            g.index = None;
            self.status(&mut g, "stopping", "Stopping…");
            // taken out here, stopped below without the lock: a stopping agent's last event needs the lock
            workers = std::mem::take(&mut g.workers);
            (g.voice.take(), g.brain.take(), g.standard.take(), g.learn.take())
        };
        for w in workers {
            w.brain.stop();
        }
        self.commit_learn(learn);
        self.hub.cancel_asks();
        (self.emit)(UiEvent::Session { state: "stopping", detail: String::new() });
        // Outside the lock: these wait for threads whose callbacks take the lock.
        if let Some(v) = voice {
            v.stop();
        }
        if let Some(b) = brain {
            b.stop();
        }
        if let Some(s) = standard {
            s.stop();
        }
        let mut g = self.lock();
        g.state = State::Off;
        g.turns.clear();
        self.status(&mut g, "idle", "Session off · nothing is listening or running");
        drop(g);
        (self.emit)(UiEvent::Mic { live: false, muted: false });
        (self.emit)(UiEvent::Session { state: "off", detail: String::new() });
    }

    // ------------------------------------------------------------------ buttons

    /// Mic button: off → start the session; Standard → start the live call or mute/unmute it (F6);
    /// Fast → mute/unmute Kairo's own listening.
    /// "Live voice": session off → start it, then agy's live call (Standard) / the microphone (Fast).
    /// Standard with a session: start or hang up the live call. Fast with a session: end the session.
    pub fn live_button(&self) {
        let (state, standard) = {
            let g = self.lock();
            (g.state, g.standard.clone())
        };
        match state {
            State::Off => {
                self.lock().live_after_start = true;
                self.start();
            }
            State::Starting => self.lock().live_after_start = true,
            State::Stopping => {}
            State::On => match standard {
                Some(s) => {
                    let st = self.hub.settings();
                    let me = self.clone();
                    std::thread::spawn(move || {
                        let r = if s.voice().live { s.end_call() } else { s.mic_with(Some(&st.voice_speaker)) };
                        if let Err(e) = r {
                            me.log("error", format!("Live call: {e}"));
                        }
                    });
                }
                None => self.stop(),
            },
        }
    }

    /// Stop button while a reply is coming: interrupts agy's turn (Esc) or, in Fast mode, stops its actions.
    pub fn interrupt_reply(&self) {
        let standard = self.lock().standard.clone();
        match standard {
            // Esc would hang up a live call: only interrupt typed turns
            Some(s) if !s.voice().live => s.interrupt(),
            Some(_) => {}
            None => self.emergency_stop(),
        }
        (self.emit)(UiEvent::Reply { text: String::new(), ok: true, seconds: 0.0 });
    }

    pub fn mic_button(&self) {
        let (state, standard) = {
            let g = self.lock();
            (g.state, g.standard.clone())
        };
        match state {
            State::Off => self.start(),
            State::Starting | State::Stopping => {}
            State::On => match standard {
                Some(s) => {
                    let st = self.hub.settings();
                    // agy waits for its keys: off the caller's thread
                    let me = self.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = s.mic_with(Some(&st.voice_speaker)) {
                            me.log("error", e);
                        }
                    });
                }
                None => {
                    let mut g = self.lock();
                    g.muted = !g.muted;
                    let muted = g.muted;
                    self.status(&mut g, "listening", if muted { "Muted · only the stop word is heard" } else { "Listening" });
                    drop(g);
                    (self.emit)(UiEvent::Mic { live: true, muted });
                }
            },
        }
    }

    /// Red square: Standard with a live call → end the call (F7); otherwise end the session.
    pub fn end_button(&self) {
        let standard = self.lock().standard.clone();
        match standard {
            Some(s) if s.voice().live => {
                std::thread::spawn(move || {
                    let _ = s.end_call();
                });
            }
            _ => self.stop(),
        }
    }

    pub fn standard(&self) -> Option<Arc<Standard>> {
        self.lock().standard.clone()
    }

    pub fn usage(&self) -> Result<(), String> {
        let settings = self.settings();
        let ws = settings.workspace.clone();
        let env = kairo_brain::agy_env(&brain_config(&ws, &active_account(&settings)), &ws);
        let raw = standard::usage_json(&env, &ws)?;
        (self.emit)(UiEvent::Usage { bars: standard::usage_bars(&raw), raw });
        Ok(())
    }

    /// Stop word: everything stops at once. Tools refuse to act until the brain's queued turns are over.
    pub fn emergency_stop(&self) {
        self.stop.set();
        self.hub.cancel_asks();
        let mut g = self.lock();
        g.stopping_word = true;
        g.learn = None;
        if let Some(s) = &g.standard {
            s.interrupt();
        }
        self.status(&mut g, "listening", "Stopped everything");
        drop(g);
        self.log("warn", "Stop word heard: all actions stopped.");
        let me = self.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(250));
                let busy = !me.lock().turns.is_empty();
                if t.elapsed() > Duration::from_millis(1500) && (!busy || t.elapsed() > Duration::from_secs(30)) {
                    break;
                }
            }
            me.stop.clear();
            me.lock().stopping_word = false;
        });
    }

    // ------------------------------------------------------------------ voice

    fn on_voice(&self, generation: u64, e: VoiceEvent) {
        if let VoiceEvent::Level(v) = e {
            (self.emit)(UiEvent::Level { value: v });
            return;
        }
        // fix words Whisper often mishears ("Cairo stop" → "Kairo stop") before anything acts on them
        let e = match e {
            VoiceEvent::Partial { utt, text, stable, since_start } => {
                let fx = self.corrections();
                VoiceEvent::Partial { utt, text: fixes::fix(&text, &fx), stable: fixes::fix(&stable, &fx), since_start }
            }
            VoiceEvent::Final { utt, text, since_start } => VoiceEvent::Final { utt, text: fixes::fix(&text, &self.corrections()), since_start },
            other => other,
        };
        let Some(mut g) = self.current(generation) else { return };
        let standard = g.standard_mode;
        match e {
            VoiceEvent::Ready => {
                let text = if standard {
                    "Listening for the stop word · agy handles the conversation"
                } else if g.priming {
                    "Listening · brain warming up"
                } else {
                    "Listening"
                };
                self.status(&mut g, "listening", text);
            }
            VoiceEvent::SpeechStart { utt } => {
                if !standard && !g.muted {
                    self.status(&mut g, "hearing", "Hearing you…");
                    (self.emit)(UiEvent::Transcript { utt, text: String::new(), stable: String::new(), is_final: false });
                }
            }
            VoiceEvent::Partial { utt, text, stable, since_start } => {
                // the stop word acts on partial text: no waiting for the sentence to end
                if !g.stopping_word && router::is_stop(&text, &self.stop_words()) {
                    drop(g);
                    self.emergency_stop();
                    return;
                }
                if standard || g.muted {
                    return;
                }
                (self.emit)(UiEvent::Transcript { utt, text, stable: stable.clone(), is_final: false });
                if self.mode.get() == Mode::Fast {
                    self.try_instant(&mut g, utt, &stable, false, since_start);
                    let handled = g.done.get(&utt).is_some_and(|d| !d.is_empty());
                    if self.hub.settings().partials_to_brain && !handled && stable.split_whitespace().count() >= 3 && g.sent_partial.insert(utt) {
                        let msg = format!(
                            "[voice utt={utt} mode=fast PARTIAL: the owner is still speaking. Act now only if the request is already clear and safe to repeat (open or focus an app or site); otherwise wait for the final message.]\n{stable}"
                        );
                        self.to_brain(&mut g, &msg, None);
                    }
                }
            }
            VoiceEvent::Final { utt, text, since_start } => {
                if standard {
                    // only the stop word and Yes/No answers; agy hears and handles everything else itself
                    drop(g);
                    self.stop_or_answer(&text);
                    return;
                }
                if g.muted && !router::is_stop(&text, &self.stop_words()) {
                    return;
                }
                (self.emit)(UiEvent::Transcript { utt, text: text.clone(), stable: text.clone(), is_final: true });
                drop(g);
                self.handle_final(utt, &text, since_start);
            }
            VoiceEvent::Error(e) => self.log("error", format!("Speech: {e}")),
            VoiceEvent::Level(_) => {}
        }
    }

    /// The owner's own corrections (`memory/corrections.md`), re-read when the file changes.
    fn corrections(&self) -> Vec<(String, String)> {
        static CACHE: std::sync::Mutex<Option<(std::time::SystemTime, Vec<(String, String)>)>> = std::sync::Mutex::new(None);
        let f = self.hub.settings().workspace.join("memory").join("corrections.md");
        let Ok(m) = std::fs::metadata(&f).and_then(|m| m.modified()) else { return vec![] };
        let mut c = CACHE.lock().unwrap();
        if let Some((t, v)) = c.as_ref()
            && *t == m
        {
            return v.clone();
        }
        let v = fixes::parse(&std::fs::read_to_string(&f).unwrap_or_default());
        *c = Some((m, v.clone()));
        v
    }

    /// Stop word or an answer to an open question. Returns true if `text` was one of them.
    fn stop_or_answer(&self, text: &str) -> bool {
        if router::is_stop(text, &self.stop_words()) {
            if !self.lock().stopping_word {
                self.emergency_stop();
            }
            return true;
        }
        if let Some(id) = self.hub.pending_ask()
            && let Some(yes) = router::yes_no(text)
        {
            self.hub.answer(id, yes);
            return true;
        }
        false
    }

    /// A typed command, handled like a spoken final sentence (Standard: typed into the hidden terminal).
    pub fn send_text(&self, text: &str) -> Result<(), String> {
        let mut g = self.lock();
        if !matches!(g.state, State::On | State::Starting) {
            drop(g);
            // offline basics work without a session too: local router and diary only; anything else starts a
            // session and goes to the agent as soon as it is ready
            if self.offline(text).is_ok() {
                return Ok(());
            }
            self.queue(text);
            self.start();
            return Ok(());
        }
        let agent_ready = if g.standard_mode { g.standard.is_some() && g.state == State::On } else { !g.priming && g.brain.is_some() };
        if g.state == State::Starting || !agent_ready {
            drop(g);
            self.queue(text);
            return Ok(());
        }
        if let Some(s) = g.standard.clone() {
            drop(g);
            if self.stop_or_answer(text) {
                return Ok(());
            }
            return if text.starts_with('/') { self.slash(text) } else { s.type_message(text) };
        }
        if text.trim_start().starts_with('/') {
            drop(g);
            if text.trim() == "/usage" {
                return self.usage();
            }
            return Err("Slash commands are Antigravity CLI commands: switch to Standard mode to use them (/usage works in both).".into());
        }
        g.typed += 1;
        let utt = g.typed;
        drop(g);
        (self.emit)(UiEvent::Transcript { utt, text: text.into(), stable: text.into(), is_final: true });
        self.handle_final(utt, text, Duration::ZERO);
        Ok(())
    }

    /// Keeps a typed message until the agent is ready, and shows it in the chat now.
    fn queue(&self, text: &str) {
        let mut g = self.lock();
        g.typed += 1;
        let utt = g.typed;
        g.pending.push(text.to_string());
        drop(g);
        (self.emit)(UiEvent::Transcript { utt, text: text.into(), stable: text.into(), is_final: true });
    }

    /// Without a session: the local router and the diary only (no microphone, no brain).
    fn offline(&self, text: &str) -> Result<(), String> {
        match router::route(text, &self.stop_words()) {
            Some(Intent::Calls(c)) => {
                self.run_calls(0, c, "local");
                return Ok(());
            }
            Some(Intent::Usage) => {
                let me = self.clone();
                std::thread::spawn(move || {
                    if let Err(e) = me.usage() {
                        (me.emit)(UiEvent::Action { utt: 0, text: format!("Usage: {e}"), ms: 0, instant: true });
                    }
                });
                return Ok(());
            }
            Some(Intent::Undo) => {
                let t = self.hub.undo_last().unwrap_or_else(|e| e);
                (self.emit)(UiEvent::Action { utt: 0, text: t, ms: 0, instant: true });
                return Ok(());
            }
            _ => {}
        }
        if let Some(d) = &self.diary
            && let Some((id, calls)) = d.lookup(text)
        {
            d.used(id);
            self.run_calls(0, calls, "diary");
            return Ok(());
        }
        Err("Start a session first (this command needs the brain).".into())
    }

    /// Runs a slash command in the hidden terminal; a panel's text is read, closed with Esc, and shown.
    pub fn slash(&self, cmd: &str) -> Result<(), String> {
        let s = self.standard().ok_or("Slash commands need Standard mode with a running session")?;
        let cmd = cmd.trim().to_string();
        let emit = self.emit.clone();
        let me = self.clone();
        std::thread::spawn(move || {
            if cmd == "/usage" {
                // the CLI has JSON for this one: bars from JSON, the panel text as well
                if let Err(e) = me.usage() {
                    emit(UiEvent::Log { level: "warn", text: e });
                }
            }
            match s.run_slash(&cmd) {
                Ok(Some(text)) => emit(UiEvent::Panel { cmd, text }),
                Ok(None) => {}
                Err(e) => emit(UiEvent::Log { level: "error", text: e }),
            }
        });
        Ok(())
    }

    fn handle_final(&self, utt: u64, text: &str, since_start: Duration) {
        if self.stop_or_answer(text) {
            return;
        }
        let intent = router::route(text, &self.stop_words());
        // the previous brain turn is confirmed by any next sentence except "error" or "undo"
        if !matches!(intent, Some(Intent::Error | Intent::Undo)) {
            let learn = self.lock().learn.take();
            self.commit_learn(learn);
        }
        match intent {
            Some(Intent::Error) => return self.error_flow(utt),
            Some(Intent::Undo) => {
                self.lock().learn = None;
                let (hub, emit) = (self.hub.clone(), self.emit.clone());
                std::thread::spawn(move || {
                    let text = hub.undo_last().unwrap_or_else(|e| e);
                    emit(UiEvent::Action { utt, text, ms: 0, instant: true });
                });
                return;
            }
            Some(Intent::Usage) => {
                let me = self.clone();
                std::thread::spawn(move || {
                    if let Err(e) = me.usage() {
                        (me.emit)(UiEvent::Action { utt, text: format!("Usage: {e}"), ms: 0, instant: true });
                    }
                });
                return;
            }
            Some(Intent::ShowNumbers) => {
                let (hub, emit) = (self.hub.clone(), self.emit.clone());
                std::thread::spawn(move || {
                    let text = match hub.elements("", 1) {
                        Ok(t) => t.lines().next().unwrap_or("").to_string(),
                        Err(e) => e,
                    };
                    emit(UiEvent::Action { utt, text, ms: 0, instant: true });
                });
                return;
            }
            Some(Intent::Calls(mut c)) => {
                let mut g = self.lock();
                g.last_phrase = text.to_string();
                // the instant path may already have opened the app/site of this sentence while it was spoken
                if g.done.get(&utt).is_some_and(|d| !d.is_empty()) {
                    // (a search address is new work, keep it)
                    c.retain(|x| match x.tool.as_str() {
                        "app_open" => false,
                        "site_open" => x.args["target"].as_str().is_some_and(|t| t.contains('?')),
                        _ => true,
                    });
                }
                drop(g);
                self.run_calls(utt, c, "local");
                return;
            }
            Some(Intent::Stop) | None => {}
        }
        if let Some(d) = &self.diary
            && let Some((id, calls)) = d.lookup(text)
            && calls.iter().all(|c| replayable(&c.tool))
        {
            d.used(id);
            self.lock().last_phrase = text.to_string();
            self.run_calls(utt, calls, "diary");
            return;
        }

        let mut g = self.lock();
        g.last_phrase = text.to_string();
        let fast = self.mode.get() == Mode::Fast;
        if fast && self.try_instant(&mut g, utt, text, true, since_start).is_some_and(|rest| rest.is_empty()) {
            self.status(&mut g, "listening", "Listening");
            return;
        }
        let done: Vec<String> = g.done.get(&utt).map(|d| d.iter().map(|(_, l)| l.clone()).collect()).unwrap_or_default();
        // independent parts ("X aur Y"): local ones run now, the rest go to free parallel agents; the main agent keeps
        // whatever is left
        let mut text = text.to_string();
        let parts = crate::dispatch::split(&text);
        if parts.len() > 1 && done.is_empty() {
            let mut keep: Vec<String> = vec![];
            for p in parts {
                if let Some(Intent::Calls(c)) = router::route(&p, &self.stop_words()) {
                    self.run_calls(utt, c, "local");
                } else if keep.is_empty() || !self.to_worker(&mut g, utt, &p) {
                    keep.push(p);
                }
            }
            if keep.is_empty() {
                self.status(&mut g, "listening", "Listening");
                return;
            }
            text = keep.join(" and ");
        }
        let text = text.as_str();
        let mut msg = format!("[voice utt={utt} mode=fast final]\n{text}");
        if !done.is_empty() {
            msg.push_str(&format!("\n[Kairo already did this instantly; do not repeat it: {}]", done.join("; ")));
        }
        let learn_as = done.is_empty().then(|| text.to_string());
        self.to_brain(&mut g, &msg, learn_as);
    }

    /// "error": the last action did not work. The diary entry is marked wrong, and the brain gets the request again
    /// with a look at the screen; its fix replaces the entry.
    fn error_flow(&self, utt: u64) {
        let mut g = self.lock();
        g.learn = None;
        let prev = g.last_phrase.clone();
        if prev.is_empty() {
            self.status(&mut g, "listening", "Nothing to fix yet");
            return;
        }
        if let Some(d) = &self.diary {
            d.mark_wrong(&prev, "owner said error");
        }
        let msg = format!(
            "[voice utt={utt} mode=fast final]\nerror\n[The owner says the last action did not work. Their request was: \"{prev}\". \
             Read screen_state (and screen_elements if needed), find what went wrong, and do it correctly.]"
        );
        self.to_brain(&mut g, &msg, Some(prev));
    }

    fn commit_learn(&self, learn: Option<PendingLearn>) {
        if let (Some(l), Some(d)) = (learn, &self.diary)
            && l.at.elapsed() < Duration::from_secs(600)
        {
            match d.save(&l.phrase, &l.calls) {
                Ok(()) => self.log("info", format!("Learned \"{}\" → {}", l.phrase, l.calls.iter().map(|c| c.tool.as_str()).collect::<Vec<_>>().join(", "))),
                Err(e) => self.log("error", format!("Diary: {e}")),
            }
        }
    }

    /// Runs tool calls in-process, one after another, each verified by the tool itself.
    fn run_calls(&self, utt: u64, calls: Vec<Call>, source: &'static str) {
        let emit = self.emit.clone();
        let t0 = Instant::now();
        std::thread::spawn(move || {
            for c in calls {
                let o = kairo_mcp_laptop::run_tool(&c.tool, &c.args);
                let ms = t0.elapsed().as_millis() as u64;
                let text = if o.error { format!("{} ({source}): {}", c.tool, o.text) } else { format!("{} · {source}", o.text) };
                emit(UiEvent::Action { utt, text, ms, instant: true });
                if o.error {
                    break;
                }
            }
        });
    }

    /// Runs an instant action if `text` has one not yet done for `utt`. Returns the words left for the brain.
    fn try_instant(&self, g: &mut Inner, utt: u64, text: &str, finished: bool, since_start: Duration) -> Option<Vec<String>> {
        let idx = g.index.clone()?;
        let hit = fastpath::detect(text, &idx, finished)?;
        let key = hit.key();
        let rest = hit.rest.clone();
        let done = g.done.entry(utt).or_default();
        if done.iter().any(|(k, _)| *k == key) {
            return Some(rest);
        }
        done.push((key, hit.label()));
        let (emit, label) = (self.emit.clone(), hit.label());
        let ms = since_start.as_millis() as u64;
        self.status(g, "acting", format!("{label} · instant"));
        // opening and verifying the window takes ~0.5-2 s: off the session lock
        std::thread::spawn(move || match hit.run() {
            Ok(t) => emit(UiEvent::Action { utt, text: t, ms, instant: true }),
            Err(e) => emit(UiEvent::Action { utt, text: format!("{label} failed: {e}"), ms, instant: true }),
        });
        Some(rest)
    }

    fn to_brain(&self, g: &mut Inner, msg: &str, learn_as: Option<String>) {
        match &g.brain {
            Some(b) => match b.send(msg) {
                Ok(()) => {
                    // the diary learns only from a turn that runs alone (actions of queued turns would mix)
                    match learn_as {
                        Some(p) if g.turns.is_empty() => self.hub.begin_turn(&p),
                        _ => {
                            self.hub.end_turn();
                        }
                    }
                    g.foreign_tool = false;
                    g.turns.push_back(Instant::now());
                    self.status(g, "thinking", "Thinking…");
                }
                Err(e) => self.status(g, "error", e),
            },
            None => self.status(g, "error", "The brain is not running; only local commands and learned phrases work now."),
        }
    }

    // ------------------------------------------------------------------ parallel agents

    /// One warm agent per other signed-in account, started in the background (cold start ~15 s each).
    fn start_workers(&self, generation: u64, settings: &Settings, main: &str) {
        let ws = settings.workspace.clone();
        let others: Vec<crate::accounts::Account> = crate::accounts::list(&settings.accounts).into_iter().filter(|a| a.id != main).collect();
        for a in others {
            let me = self.clone();
            let ws = ws.clone();
            std::thread::spawn(move || {
                if !matches!(crate::accounts::signed_in(&ws, &a.id), Ok(true)) {
                    return;
                }
                let cfg = brain_config(&ws, &a.id);
                if let Err(e) = kairo_brain::prepare_profile(&crate::accounts::home(&ws, &a.id), &ws) {
                    me.log("warn", format!("{}: {e}", a.label));
                }
                let me2 = me.clone();
                let id = a.id.clone();
                match Brain::start(&cfg, &ws, move |e| me2.on_worker(generation, &id, e)) {
                    Ok(b) => {
                        let _ = b.send(PRIMING);
                        match me.current(generation) {
                            Some(mut g) => g.workers.push(Worker { account: a.id.clone(), label: a.label.clone(), brain: b, ready: false, busy: true }),
                            None => b.stop(),
                        }
                    }
                    Err(e) => me.log("warn", format!("Parallel agent {}: {e}", a.label)),
                }
            });
        }
    }

    fn on_worker(&self, generation: u64, account: &str, e: BrainEvent) {
        let Some(mut g) = self.current(generation) else { return };
        let Some(i) = g.workers.iter().position(|w| w.account == account) else { return };
        match e {
            BrainEvent::TurnDone { ok, response, seconds } => {
                let label = g.workers[i].label.clone();
                if !g.workers[i].ready {
                    g.workers[i].ready = ok;
                    g.workers[i].busy = false;
                    drop(g);
                    self.log("info", format!("Parallel agent ready: {label} ({seconds:.1} s)"));
                    return;
                }
                g.workers[i].busy = false;
                drop(g);
                (self.emit)(UiEvent::Notice { text: format!("{label}: {}", response.trim()), detail: if ok { String::new() } else { "did not finish".into() } });
            }
            BrainEvent::Exited => {
                let w = g.workers.remove(i);
                drop(g);
                self.log("warn", format!("Parallel agent {} stopped", w.label));
            }
            _ => {}
        }
    }

    /// Gives `part` to an idle parallel agent. False when none is free (the main agent takes it).
    fn to_worker(&self, g: &mut Inner, utt: u64, part: &str) -> bool {
        let Some(w) = g.workers.iter_mut().find(|w| w.ready && !w.busy) else { return false };
        let msg = format!("[voice utt={utt} mode=fast final · parallel part, other parts run on other agents]\n{part}");
        if w.brain.send(&msg).is_ok() {
            w.busy = true;
            let label = w.label.clone();
            (self.emit)(UiEvent::Action { utt, text: format!("{label} is doing: {part}"), ms: 0, instant: false });
            return true;
        }
        false
    }

    // ------------------------------------------------------------------ brain

    fn on_brain(&self, generation: u64, e: BrainEvent) {
        let Some(mut g) = self.current(generation) else { return };
        let priming = g.priming;
        match e {
            BrainEvent::Ready { model } => self.log("info", format!("Brain process up ({model})")),
            BrainEvent::Thinking if !priming => self.status(&mut g, "thinking", "Thinking…"),
            BrainEvent::Text { delta } if !priming => (self.emit)(UiEvent::ReplyDelta { delta }),
            BrainEvent::Tool { name, done, output } if !priming => {
                let ours = name.starts_with("kairo-laptop");
                // agy reading its own files (AGENTS.md, memory) does not change the laptop; anything else that acts
                // (browser, shell, file edits, other servers) makes the turn's actions not replayable
                if !ours && acts(&name) {
                    g.foreign_tool = true;
                }
                if !done {
                    self.status(&mut g, "acting", format!("Using {name}"));
                } else if !ours {
                    // kairo-laptop actions reach the chat (verified) through the hub; show the others here
                    let out = output.unwrap_or_default();
                    (self.emit)(UiEvent::Action { utt: 0, text: format!("{name}: {out}"), ms: 0, instant: false });
                }
            }
            BrainEvent::TurnDone { ok, response, seconds: agy_seconds } => {
                // Our own clock: from sending the sentence to the answer, including any wait behind earlier turns.
                let seconds = g.turns.pop_front().map(|t| t.elapsed().as_secs_f64()).unwrap_or(agy_seconds);
                if priming {
                    g.priming = false;
                    (self.emit)(UiEvent::Step { id: "agent", label: format!("Brain ready ({seconds:.1} s)"), state: if ok { "ok" } else { "fail" }, detail: if ok { String::new() } else { response.chars().take(200).collect() } });
                    self.status(&mut g, "listening", format!("Ready · brain warm in {seconds:.1} s"));
                    let pending = std::mem::take(&mut g.pending);
                    if !pending.is_empty() {
                        let me = self.clone();
                        std::thread::spawn(move || {
                            for t in pending {
                                // already shown in the chat when it was queued
                                let utt = {
                                    let mut g = me.lock();
                                    g.typed += 1;
                                    g.typed
                                };
                                me.handle_final(utt, &t, Duration::ZERO);
                            }
                        });
                    }
                } else {
                    if let Some((phrase, calls, failed)) = self.hub.end_turn()
                        && ok
                        && !failed
                        && !g.foreign_tool
                        && !phrase.is_empty()
                        && !calls.is_empty()
                        && calls.iter().all(|c| replayable(&c.tool))
                    {
                        g.learn = Some(PendingLearn { phrase, calls, at: Instant::now() });
                    }
                    (self.emit)(UiEvent::Reply { text: response, ok, seconds });
                    self.status(&mut g, "listening", "Listening");
                }
            }
            BrainEvent::Warning { message } => self.log("warn", message),
            BrainEvent::Exited => {
                g.brain = None;
                self.status(&mut g, "error", "The brain process stopped. Stop and start the session to restart it.");
            }
            _ => {}
        }
    }
}

/// True for an agy tool that changes something (browser, shell, file edits, other MCP servers).
fn acts(tool: &str) -> bool {
    const READS: &[&str] = &["read_file", "view_file", "list_dir", "list_directory", "grep_search", "find_by_name", "search_files", "codebase_search", "read_resource"];
    !READS.iter().any(|r| tool == *r || tool.ends_with(&format!(" · {r}")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reading_files_does_not_block_learning() {
        assert!(!super::acts("read_file"));
        assert!(super::acts("run_command"));
        assert!(super::acts("playwright · browser_navigate"));
    }
}
