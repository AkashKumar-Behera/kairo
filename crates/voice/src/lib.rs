//! Kairo voice: local speech-to-text.
//!
//! The microphone and the Whisper model are opened when a session starts and closed when it ends, so nothing
//! listens while Kairo is off. Partial transcripts are produced while the owner speaks (Fast mode sends them on; in
//! Standard mode they only feed the live transcript), and a final transcript after a short silence.

pub mod audio;
pub mod stabilize;
pub mod vad;
pub mod whisper;

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How speech reaches the brain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Wait for the full sentence, then act.
    #[default]
    Standard,
    /// Stream partial text while the user speaks; app and site names act at once.
    Fast,
}

impl Mode {
    /// Silence that ends an utterance.
    pub fn end_silence_ms(self) -> u32 {
        match self {
            Mode::Standard => 800,
            Mode::Fast => 450,
        }
    }

    /// How often a partial transcript is made while speaking.
    pub fn partial_every(self) -> Duration {
        match self {
            Mode::Standard => Duration::from_millis(700),
            Mode::Fast => Duration::from_millis(300),
        }
    }
}

/// The mode, shared so Settings can change it while a session runs.
#[derive(Debug, Clone, Default)]
pub struct ModeCell(Arc<AtomicU8>);

impl ModeCell {
    pub fn new(m: Mode) -> Self {
        let c = Self::default();
        c.set(m);
        c
    }
    pub fn get(&self) -> Mode {
        if self.0.load(Ordering::Relaxed) == 1 { Mode::Fast } else { Mode::Standard }
    }
    pub fn set(&self, m: Mode) {
        self.0.store(matches!(m, Mode::Fast) as u8, Ordering::Relaxed);
    }
}

/// Settings for the local Whisper model. Model files live under `models/` (git-ignored).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SttConfig {
    /// File name inside `models/`.
    pub model_file: String,
    /// Whisper's decoding language ("en" or "hi"). Never "auto": auto-detect turns short Hinglish commands into
    /// Telugu, Portuguese or Korean.
    pub language: String,
    /// Example sentences that steer spelling (e.g. Roman Hinglish). Empty = none.
    pub prompt: String,
    pub use_gpu: bool,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self { model_file: "ggml-base.en-q5_1.bin".into(), language: "en".into(), prompt: String::new(), use_gpu: true }
    }
}

#[derive(Debug, Clone)]
pub enum VoiceEvent {
    /// Model loaded and microphone open.
    Ready,
    /// Input level 0..1, about ten times a second.
    Level(f32),
    SpeechStart { utt: u64 },
    /// `text` is the newest guess; `stable` is the part that has stopped changing.
    Partial { utt: u64, text: String, stable: String, since_start: Duration },
    Final { utt: u64, text: String, since_start: Duration },
    Error(String),
}

pub struct VoiceEngine {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

const PRE_ROLL: usize = 16_000 * 3 / 10; // 300 ms kept from before speech starts
const MAX_UTTERANCE: usize = 16_000 * 20; // 20 s
const MIN_SPEECH: usize = 16_000 * 3 / 10; // shorter than 300 ms is a noise, not a word

impl VoiceEngine {
    /// Loads the model and opens the microphone (or `file:<wav>` source). Blocks until both are ready (~1–3 s).
    pub fn start(
        models_dir: PathBuf,
        stt: SttConfig,
        mic: Option<String>,
        mode: ModeCell,
        on_event: impl Fn(VoiceEvent) + Send + 'static,
    ) -> Result<Self, String> {
        let exe = whisper::find_server(&models_dir)
            .ok_or_else(|| format!("whisper-server not found under {}", models_dir.join("whisper").display()))?;
        let server = whisper::WhisperServer::start(&exe, &models_dir.join(&stt.model_file), &stt.language, &stt.prompt, stt.use_gpu)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Vec<f32>>();
        let capture = audio::start(mic, tx, stop.clone())?;
        let stop2 = stop.clone();
        let worker = std::thread::spawn(move || {
            on_event(VoiceEvent::Ready);
            run(server, rx, mode, stop2, &on_event);
        });
        Ok(Self { stop, threads: vec![capture, worker] })
    }

    /// Closes the microphone and unloads the model. Waits for both threads.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for VoiceEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run(
    server: whisper::WhisperServer,
    rx: mpsc::Receiver<Vec<f32>>,
    mode: ModeCell,
    stop: Arc<AtomicBool>,
    on_event: &dyn Fn(VoiceEvent),
) {
    let mut vad = vad::Vad::new(mode.get().end_silence_ms());
    let mut stab = stabilize::Stabilizer::default();
    let mut pending: Vec<f32> = Vec::new();
    let mut pre: VecDeque<f32> = VecDeque::with_capacity(PRE_ROLL + vad::FRAME);
    let mut utt_buf: Vec<f32> = Vec::new();
    let mut utt: u64 = 0;
    let mut started = Instant::now();
    let mut last_partial = Instant::now();
    let mut last_partial_len = 0usize;
    let mut level_acc = (0f32, 0usize);

    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(chunk) => pending.extend(chunk),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let m = mode.get();
        vad.set_end_silence_ms(m.end_silence_ms());
        let frames = pending.len() / vad::FRAME;
        for i in 0..frames {
            let frame = &pending[i * vad::FRAME..(i + 1) * vad::FRAME];
            level_acc.0 += frame.iter().map(|s| s * s).sum::<f32>();
            level_acc.1 += frame.len();
            if level_acc.1 >= 1600 {
                let rms = (level_acc.0 / level_acc.1 as f32).sqrt();
                on_event(VoiceEvent::Level((rms * 8.0).min(1.0)));
                level_acc = (0.0, 0);
            }
            let ev = vad.push(frame);
            if vad.speaking() || ev == Some(vad::VadEvent::End) {
                if ev == Some(vad::VadEvent::Start) {
                    utt += 1;
                    started = Instant::now();
                    last_partial = Instant::now();
                    last_partial_len = 0;
                    stab.reset();
                    utt_buf.clear();
                    utt_buf.extend(pre.iter());
                    on_event(VoiceEvent::SpeechStart { utt });
                }
                utt_buf.extend_from_slice(frame);
            } else {
                pre.extend(frame.iter());
                while pre.len() > PRE_ROLL {
                    pre.pop_front();
                }
            }
            let too_long = utt_buf.len() >= MAX_UTTERANCE;
            if ev == Some(vad::VadEvent::End) || (vad.speaking() && too_long) {
                if utt_buf.len() >= MIN_SPEECH + PRE_ROLL {
                    match server.transcribe(&utt_buf) {
                        Ok(text) if !text.is_empty() => {
                            on_event(VoiceEvent::Final { utt, text, since_start: started.elapsed() })
                        }
                        Ok(_) => {}
                        Err(e) => on_event(VoiceEvent::Error(e)),
                    }
                }
                utt_buf.clear();
                pre.clear();
                if too_long {
                    vad = vad::Vad::new(m.end_silence_ms());
                }
            }
        }
        pending.drain(..frames * vad::FRAME);

        // Partial transcript while still speaking.
        if vad.speaking()
            && utt_buf.len() >= PRE_ROLL + 16_000 / 2
            && last_partial.elapsed() >= m.partial_every()
            && utt_buf.len() > last_partial_len
        {
            last_partial = Instant::now();
            last_partial_len = utt_buf.len();
            match server.transcribe(&utt_buf) {
                Ok(text) if !text.is_empty() => {
                    stab.push(&text);
                    on_event(VoiceEvent::Partial { utt, text, stable: stab.stable_text(), since_start: started.elapsed() });
                }
                Ok(_) => {}
                Err(e) => on_event(VoiceEvent::Error(e)),
            }
        }
    }
    drop(server); // kills whisper-server and frees the GPU memory
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_is_standard_by_default_and_serialises_lowercase() {
        assert_eq!(Mode::default(), Mode::Standard);
        assert_eq!(serde_json::to_string(&Mode::Fast).unwrap(), "\"fast\"");
    }

    #[test]
    fn fast_mode_ends_sooner_and_updates_more_often() {
        assert!(Mode::Fast.end_silence_ms() < Mode::Standard.end_silence_ms());
        assert!(Mode::Fast.partial_every() < Mode::Standard.partial_every());
        let c = ModeCell::new(Mode::Fast);
        assert_eq!(c.get(), Mode::Fast);
        c.set(Mode::Standard);
        assert_eq!(c.get(), Mode::Standard);
    }
}
