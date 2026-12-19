//! Runs the voice engine on a 16 kHz WAV (or the microphone) and prints every event with its timing.
//!   cargo run -p kairo-voice --example voice_probe -- <models dir> <file:path.wav | mic> [fast|standard] [model file] [seconds]
use kairo_voice::{Mode, ModeCell, SttConfig, VoiceEngine, VoiceEvent};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let models = a.first().cloned().unwrap_or_else(|| "models".into());
    let src = a.get(1).cloned().unwrap_or_else(|| "mic".into());
    let mode = if a.get(2).map(String::as_str) == Some("standard") { Mode::Standard } else { Mode::Fast };
    let mut stt = SttConfig::default();
    if let Some(m) = a.get(3) {
        stt.model_file = m.clone();
        if !m.contains(".en") {
            stt.language = "auto".into();
        }
    }
    let secs: u64 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(6);
    let t0 = Instant::now();
    let engine = VoiceEngine::start(models.into(), stt, (src != "mic").then_some(src), ModeCell::new(mode), move |e| match e {
        VoiceEvent::Level(_) => {}
        VoiceEvent::Partial { text, stable, since_start, .. } => {
            println!("{:>6} ms  partial  +{:>4} ms  {text:?}  stable={stable:?}", t0.elapsed().as_millis(), since_start.as_millis())
        }
        VoiceEvent::Final { text, since_start, .. } => {
            println!("{:>6} ms  FINAL    +{:>4} ms  {text:?}", t0.elapsed().as_millis(), since_start.as_millis())
        }
        other => println!("{:>6} ms  {other:?}", t0.elapsed().as_millis()),
    })
    .expect("voice engine");
    println!("{:>6} ms  started ({mode:?})", t0.elapsed().as_millis());
    std::thread::sleep(Duration::from_secs(secs));
    engine.stop();
    println!("{:>6} ms  stopped", t0.elapsed().as_millis());
}
