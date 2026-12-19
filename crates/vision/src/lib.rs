//! Kairo vision: a small local vision model, used only when UI Automation cannot say what is on screen.
//!
//! Phase 4 fills this in. Rules that this crate must keep:
//! * The model is loaded (Ollama `keep_alive`) when a session starts and unloaded (`keep_alive: 0`) when it ends.
//! * Screenshots never touch the disk: capture -> describe -> keep the text -> drop the pixels.
//! * At most `max_images` images in RAM and the last `max_texts` descriptions, both rotating.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisionConfig {
    /// Ollama's local API. Never a remote host.
    pub endpoint: String,
    /// Ollama model tag.
    pub model: String,
    pub max_images: usize,
    pub max_texts: usize,
}

impl Default for VisionConfig {
    fn default() -> Self {
        Self { endpoint: "http://127.0.0.1:11434".into(), model: "qwen3-vl:4b".into(), max_images: 3, max_texts: 10 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_local_and_bounded() {
        let c = VisionConfig::default();
        assert!(c.endpoint.starts_with("http://127.0.0.1:"));
        assert!(c.max_images <= 3);
        assert_eq!(c.max_texts, 10);
    }
}
