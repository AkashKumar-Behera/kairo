//! Microphone capture to 16 kHz mono f32, on its own thread (cpal streams are not `Send`).
//! A `file:<path.wav>` source plays a 16 kHz WAV in real time instead, for tests without a microphone.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::Duration;

/// Names of the input devices, default first.
pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.name().ok());
    let mut names: Vec<String> = host.input_devices().map(|it| it.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    if let Some(d) = &default {
        names.retain(|n| n != d);
        names.insert(0, d.clone());
    }
    names
}

/// Linear resampler from the device rate to 16 kHz, keeping state across chunks.
pub struct Resampler {
    step: f64,
    t: f64,
    prev: f32,
}

impl Resampler {
    pub fn new(in_rate: u32) -> Self {
        Self { step: in_rate as f64 / 16_000.0, t: 0.0, prev: 0.0 }
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for &x in input {
            while self.t <= 1.0 {
                out.push(self.prev + (x - self.prev) * self.t as f32);
                self.t += self.step;
            }
            self.t -= 1.0;
            self.prev = x;
        }
    }
}

/// Starts capturing; chunks of 16 kHz mono samples go to `tx` until `stop` is set.
pub fn start(source: Option<String>, tx: Sender<Vec<f32>>, stop: Arc<AtomicBool>) -> Result<JoinHandle<()>, String> {
    if let Some(path) = source.as_deref().and_then(|s| s.strip_prefix("file:")) {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        let samples = crate::whisper::read_wav(&bytes)?;
        return Ok(std::thread::spawn(move || play_file(samples, tx, stop)));
    }
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let handle = std::thread::spawn(move || {
        let stream = match open_mic(source.as_deref(), tx) {
            Ok(s) => s,
            Err(e) => {
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
        let _ = ready_tx.send(Ok(()));
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(stream); // closes the microphone
    });
    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(())) => Ok(handle),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("the microphone did not open within 10 s".into()),
    }
}

fn play_file(samples: Vec<f32>, tx: Sender<Vec<f32>>, stop: Arc<AtomicBool>) {
    // 1 s of silence, the file, then silence until stopped, in 20 ms chunks at real-time pace.
    let silence = vec![0.0f32; 320];
    let chunks = std::iter::repeat_n(silence.clone(), 50).chain(samples.chunks(320).map(|c| c.to_vec()));
    for c in chunks.chain(std::iter::repeat(silence)) {
        if stop.load(Ordering::Relaxed) || tx.send(c).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn open_mic(name: Option<&str>, tx: Sender<Vec<f32>>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = match name.filter(|n| !n.is_empty()) {
        Some(n) => host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().map(|dn| dn == n).unwrap_or(false))
            .ok_or_else(|| format!("microphone \"{n}\" not found"))?,
        None => host.default_input_device().ok_or("no microphone found")?,
    };
    let cfg = device.default_input_config().map_err(|e| format!("microphone: {e}"))?;
    let channels = cfg.channels() as usize;
    let mut rs = Resampler::new(cfg.sample_rate().0);
    let fmt = cfg.sample_format();
    let config: cpal::StreamConfig = cfg.into();
    let err = |e| eprintln!("kairo-voice: microphone error: {e}");
    let mut emit = move |mono: Vec<f32>| {
        let mut out = Vec::with_capacity(mono.len() / 2 + 8);
        rs.push(&mono, &mut out);
        let _ = tx.send(out);
    };
    let mono = move |data: &[f32]| data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect::<Vec<f32>>();
    let stream = match fmt {
        cpal::SampleFormat::F32 => device.build_input_stream(&config, move |d: &[f32], _| emit(mono(d)), err, None),
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config,
            move |d: &[i16], _| emit(mono(&d.iter().map(|s| *s as f32 / 32768.0).collect::<Vec<_>>())),
            err,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_input_stream(
            &config,
            move |d: &[u16], _| emit(mono(&d.iter().map(|s| (*s as f32 - 32768.0) / 32768.0).collect::<Vec<_>>())),
            err,
            None,
        ),
        other => return Err(format!("unsupported microphone sample format {other:?}")),
    }
    .map_err(|e| format!("microphone: {e}"))?;
    stream.play().map_err(|e| format!("microphone: {e}"))?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::Resampler;

    #[test]
    fn resamples_48k_to_16k() {
        let mut r = Resampler::new(48_000);
        let mut out = vec![];
        r.push(&vec![0.1; 4800], &mut out);
        assert!((out.len() as i32 - 1600).abs() <= 1, "{}", out.len());
    }
}
