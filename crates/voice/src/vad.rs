//! Energy voice-activity detection with an adaptive noise floor. Works on 20 ms frames of 16 kHz mono audio.
//! Simple on purpose: Whisper decides *what* was said; this only decides *when* someone is talking.

pub const RATE: usize = 16_000;
pub const FRAME: usize = RATE / 50; // 20 ms

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadEvent {
    Start,
    End,
}

#[derive(Debug, Clone)]
pub struct Vad {
    floor: f32,
    speaking: bool,
    loud_run: u32,
    quiet_run: u32,
    /// frames of silence that end an utterance
    pub end_frames: u32,
}

impl Vad {
    pub fn new(end_silence_ms: u32) -> Self {
        Self { floor: 0.003, speaking: false, loud_run: 0, quiet_run: 0, end_frames: (end_silence_ms / 20).max(1) }
    }

    pub fn set_end_silence_ms(&mut self, ms: u32) {
        self.end_frames = (ms / 20).max(1);
    }

    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// Feed one 20 ms frame; returns Start/End when the state flips.
    pub fn push(&mut self, frame: &[f32]) -> Option<VadEvent> {
        let rms = (frame.iter().map(|s| s * s).sum::<f32>() / frame.len().max(1) as f32).sqrt();
        let threshold = (self.floor * 3.0).max(0.008);
        let loud = rms > threshold;
        if !self.speaking {
            // the floor follows the room only while nobody is talking
            self.floor = if rms < self.floor { self.floor * 0.9 + rms * 0.1 } else { self.floor * 0.995 + rms * 0.005 };
            self.floor = self.floor.clamp(0.0005, 0.05);
        }
        if loud {
            self.loud_run += 1;
            self.quiet_run = 0;
        } else {
            self.quiet_run += 1;
            self.loud_run = 0;
        }
        if !self.speaking && self.loud_run >= 3 {
            self.speaking = true;
            return Some(VadEvent::Start);
        }
        if self.speaking && self.quiet_run >= self.end_frames {
            self.speaking = false;
            return Some(VadEvent::End);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32) -> Vec<f32> {
        (0..FRAME).map(|i| amp * ((i as f32) * 0.3).sin()).collect()
    }

    #[test]
    fn detects_start_and_end() {
        let mut v = Vad::new(200);
        for _ in 0..50 {
            assert_eq!(v.push(&tone(0.001)), None);
        }
        let mut events = vec![];
        for _ in 0..20 {
            events.extend(v.push(&tone(0.2)));
        }
        for _ in 0..20 {
            events.extend(v.push(&tone(0.001)));
        }
        assert_eq!(events, vec![VadEvent::Start, VadEvent::End]);
    }

    #[test]
    fn a_single_click_is_not_speech() {
        let mut v = Vad::new(200);
        for _ in 0..30 {
            v.push(&tone(0.001));
        }
        assert_eq!(v.push(&tone(0.5)), None);
        assert_eq!(v.push(&tone(0.001)), None);
        assert!(!v.speaking());
    }
}
