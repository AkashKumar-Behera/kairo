//! The session: starts voice, brain and the app index together, routes speech to the instant path and the brain,
//! and stops all of it together. While the session is off, nothing runs: no microphone, no model, no agy process.

use crate::fastpath;
use crate::settings::Settings;
use kairo_brain::{Brain, BrainConfig, BrainEvent};
use kairo_mcp_laptop::apps::AppIndex;
use kairo_voice::{Mode, ModeCell, VoiceEngine, VoiceEvent};
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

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

struct Inner {
    state: State,
    /// Bumped on every start/stop, so callbacks from an older session are ignored.
    generation: u64,
    voice: Option<VoiceEngine>,
    brain: Option<Brain>,
    priming: bool,
    index: Option<Arc<AppIndex>>,
    /// utterance -> keys of instant actions already done for it
    done: HashMap<u64, Vec<(String, String)>>,
    sent_partial: HashSet<u64>,
    /// When each queued brain turn was sent (agy answers in order), to measure our own reply time.
    turns: VecDeque<std::time::Instant>,
    typed: u64,
    settings: Settings,
    last_status: (&'static str, String),
}

#[derive(Clone)]
pub struct Session {
    inner: Arc<Mutex<Inner>>,
    emit: Emit,
    mode: ModeCell,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub session: &'static str,
    pub phase: &'static str,
    pub text: String,
}

const PRIMING: &str = "Kairo session started. You are Kairo's brain: follow AGENTS.md in this folder. Every next message \
is one spoken command from the owner, turned into text by speech recognition (small mis-hearings happen). Use only the \
kairo-laptop and playwright MCP servers plus your built-in tools; never call any other MCP server. Answer in one short \
line. Reply now with exactly: ready";

impl Session {
    pub fn new(settings: Settings, emit: Emit) -> Self {
        let mode = ModeCell::new(settings.mode);
        let inner = Inner {
            state: State::Off,
            generation: 0,
            voice: None,
            brain: None,
            priming: false,
            index: None,
            done: HashMap::new(),
            sent_partial: HashSet::new(),
            turns: VecDeque::new(),
            typed: 1_000_000,
            settings,
            last_status: ("idle", "Session off · nothing is listening or running".into()),
        };
        Self { inner: Arc::new(Mutex::new(inner)), emit, mode }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn snapshot(&self) -> Snapshot {
        let g = self.lock();
        Snapshot { session: g.state.name(), phase: g.last_status.0, text: g.last_status.1.clone() }
    }

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// New settings. The mode applies at once; the rest at the next session start.
    pub fn set_settings(&self, s: Settings) {
        self.mode.set(s.mode);
        self.lock().settings = s;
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
            self.status(&mut g, "starting", "Starting session…");
            (g.generation, g.settings.clone())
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
        // 1. Brain: spawn the warm agy process and prime it (cold start ~10 s happens now, not on the first command).
        let me = self.clone();
        match Brain::start(&BrainConfig::default(), &settings.workspace, move |e| me.on_brain(generation, e)) {
            Ok(brain) => {
                if let Err(e) = brain.send(PRIMING) {
                    self.log("error", e);
                }
                match self.current(generation) {
                    Some(mut g) => {
                        g.brain = Some(brain);
                        g.turns.push_back(std::time::Instant::now());
                    }
                    None => brain.stop(),
                }
            }
            Err(e) => self.log("error", format!("Brain: {e}")),
        }

        // 2. App index for Fast mode's instant path: the cached list at once, then a fresh one in the background.
        if let Some(idx) = kairo_mcp_laptop::load_index_cached(&settings.workspace)
            && let Some(mut g) = self.current(generation) {
                g.index = Some(Arc::new(idx));
            }
        let me = self.clone();
        let ws = settings.workspace.clone();
        std::thread::spawn(move || match kairo_mcp_laptop::load_index(&ws) {
            Ok(idx) => {
                kairo_mcp_laptop::save_index_cache(&ws, &idx);
                let n = idx.apps.len();
                if let Some(mut g) = me.current(generation) {
                    g.index = Some(Arc::new(idx));
                    drop(g);
                    me.log("info", format!("App index ready: {n} apps"));
                }
            }
            Err(e) => me.log("error", format!("App index: {e}")),
        });

        // 3. Voice: load Whisper and open the microphone.
        let me = self.clone();
        let mic = (!settings.mic.is_empty()).then(|| settings.mic.clone());
        let voice = VoiceEngine::start(settings.models_dir(), settings.stt(), mic, self.mode.clone(), move |e| {
            me.on_voice(generation, e)
        });
        let mut g = self.lock();
        if g.generation != generation || g.state != State::Starting {
            drop(g);
            if let Ok(v) = voice {
                v.stop();
            }
            return;
        }
        match voice {
            Ok(v) => g.voice = Some(v),
            Err(e) => {
                self.status(&mut g, "error", format!("Voice unavailable: {e}. You can still type commands."));
            }
        }
        g.state = State::On;
        drop(g);
        (self.emit)(UiEvent::Session { state: "on", detail: String::new() });
    }

    pub fn stop(&self) {
        let (voice, brain) = {
            let mut g = self.lock();
            if matches!(g.state, State::Off | State::Stopping) {
                return;
            }
            g.state = State::Stopping;
            g.generation += 1;
            g.index = None;
            self.status(&mut g, "stopping", "Stopping…");
            (g.voice.take(), g.brain.take())
        };
        (self.emit)(UiEvent::Session { state: "stopping", detail: String::new() });
        // Outside the lock: these wait for threads whose callbacks take the lock.
        if let Some(v) = voice {
            v.stop();
        }
        if let Some(b) = brain {
            b.stop();
        }
        let mut g = self.lock();
        g.state = State::Off;
        self.status(&mut g, "idle", "Session off · nothing is listening or running");
        drop(g);
        (self.emit)(UiEvent::Session { state: "off", detail: String::new() });
    }

    // ------------------------------------------------------------------ voice

    fn on_voice(&self, generation: u64, e: VoiceEvent) {
        if let VoiceEvent::Level(v) = e {
            (self.emit)(UiEvent::Level { value: v });
            return;
        }
        let Some(mut g) = self.current(generation) else { return };
        match e {
            VoiceEvent::Ready => {
                let text = if g.priming { "Listening · brain warming up" } else { "Listening" };
                self.status(&mut g, "listening", text);
            }
            VoiceEvent::SpeechStart { utt } => {
                self.status(&mut g, "hearing", "Hearing you…");
                (self.emit)(UiEvent::Transcript { utt, text: String::new(), stable: String::new(), is_final: false });
            }
            VoiceEvent::Partial { utt, text, stable, since_start } => {
                (self.emit)(UiEvent::Transcript { utt, text, stable: stable.clone(), is_final: false });
                if self.mode.get() == Mode::Fast {
                    self.try_instant(&mut g, utt, &stable, false, since_start);
                    let handled = g.done.get(&utt).is_some_and(|d| !d.is_empty());
                    if g.settings.partials_to_brain && !handled && stable.split_whitespace().count() >= 3 && g.sent_partial.insert(utt) {
                        let msg = format!(
                            "[voice utt={utt} mode=fast PARTIAL: the owner is still speaking. Act now only if the request is already clear and safe to repeat (open or focus an app or site); otherwise wait for the final message.]\n{stable}"
                        );
                        self.to_brain(&mut g, &msg);
                    }
                }
            }
            VoiceEvent::Final { utt, text, since_start } => {
                (self.emit)(UiEvent::Transcript { utt, text: text.clone(), stable: text.clone(), is_final: true });
                self.handle_final(&mut g, utt, &text, since_start);
            }
            VoiceEvent::Error(e) => self.log("error", format!("Speech: {e}")),
            VoiceEvent::Level(_) => {}
        }
    }

    /// A typed command, handled like a spoken final sentence.
    pub fn send_text(&self, text: &str) -> Result<(), String> {
        let mut g = self.lock();
        if !matches!(g.state, State::On | State::Starting) {
            return Err("Start a session first.".into());
        }
        g.typed += 1;
        let utt = g.typed;
        (self.emit)(UiEvent::Transcript { utt, text: text.into(), stable: text.into(), is_final: true });
        self.handle_final(&mut g, utt, text, Duration::ZERO);
        Ok(())
    }

    fn handle_final(&self, g: &mut Inner, utt: u64, text: &str, since_start: Duration) {
        let fast = self.mode.get() == Mode::Fast;
        let mut rest_empty = false;
        if fast {
            rest_empty = self.try_instant(g, utt, text, true, since_start).is_some_and(|rest| rest.is_empty());
        }
        if rest_empty {
            self.status(g, "listening", "Listening");
            return;
        }
        let done: Vec<String> = g.done.get(&utt).map(|d| d.iter().map(|(_, l)| l.clone()).collect()).unwrap_or_default();
        let mode = if fast { "fast" } else { "standard" };
        let mut msg = format!("[voice utt={utt} mode={mode} final]\n{text}");
        if !done.is_empty() {
            msg.push_str(&format!("\n[Kairo already did this instantly; do not repeat it: {}]", done.join("; ")));
        }
        self.to_brain(g, &msg);
    }

    /// Runs an instant action if `text` has one not yet done for `utt`. Returns the words left for the brain.
    fn try_instant(&self, g: &mut Inner, utt: u64, text: &str, finished: bool, since_start: Duration) -> Option<Vec<String>> {
        let idx = g.index.clone()?;
        let hit = fastpath::detect(text, &idx, finished)?;
        let key = hit.key();
        let done = g.done.entry(utt).or_default();
        if done.iter().any(|(k, _)| *k == key) {
            return Some(hit.rest);
        }
        done.push((key, hit.label()));
        match hit.run() {
            Ok(()) => {
                let ms = since_start.as_millis() as u64;
                (self.emit)(UiEvent::Action { utt, text: hit.label(), ms, instant: true });
                self.status(g, "acting", format!("{} · instant", hit.label()));
            }
            Err(e) => self.log("error", e),
        }
        Some(hit.rest)
    }

    fn to_brain(&self, g: &mut Inner, msg: &str) {
        match &g.brain {
            Some(b) => match b.send(msg) {
                Ok(()) => {
                    g.turns.push_back(std::time::Instant::now());
                    self.status(g, "thinking", "Thinking…");
                }
                Err(e) => self.status(g, "error", e),
            },
            None => self.status(g, "error", "The brain is not running."),
        }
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
                if done {
                    let out = output.unwrap_or_default();
                    (self.emit)(UiEvent::Action { utt: 0, text: format!("{name}: {out}"), ms: 0, instant: false });
                } else {
                    self.status(&mut g, "acting", format!("Using {name}"));
                }
            }
            BrainEvent::TurnDone { ok, response, seconds: agy_seconds } => {
                // Our own clock: from sending the sentence to the answer, including any wait behind earlier turns.
                let seconds = g.turns.pop_front().map(|t| t.elapsed().as_secs_f64()).unwrap_or(agy_seconds);
                if priming {
                    g.priming = false;
                    self.status(&mut g, "listening", format!("Ready · brain warm in {seconds:.1} s"));
                } else {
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
