//! Kairo voice: local speech-to-text.
//!
//! Phase 2 fills this in: the microphone and the Whisper model are opened when a session starts and closed when it
//! ends, so nothing listens while Kairo is off. In Fast mode partial transcripts stream to the brain while the user is
//! still talking; in Standard mode only the finished sentence is sent.

use serde::{Deserialize, Serialize};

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

/// Settings for the local Whisper model. The model file lives under `models/` (git-ignored).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SttConfig {
    /// File name inside `models/`, e.g. a ggml whisper.cpp model.
    pub model_file: String,
    /// Spoken language hint ("auto" lets Whisper detect it).
    pub language: String,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self { model_file: "ggml-base.en-q5_1.bin".into(), language: "en".into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_is_standard_by_default_and_serialises_lowercase() {
        assert_eq!(Mode::default(), Mode::Standard);
        assert_eq!(serde_json::to_string(&Mode::Fast).unwrap(), "\"fast\"");
    }
}
