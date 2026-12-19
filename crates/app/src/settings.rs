//! Settings, saved as JSON in the app's config folder (%APPDATA%\dev.kairo.desktop\settings.json).

use kairo_voice::Mode;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MODEL_ENGLISH: &str = "ggml-base.en-q5_1.bin";
pub const MODEL_MULTILINGUAL: &str = "ggml-small-q5_1.bin";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    /// Microphone name; empty = Windows default.
    pub mic: String,
    /// "english" (fast) or "multilingual" (Hindi + English).
    pub speech_model: String,
    /// "en", "hi" or "auto" (only used by the multilingual model).
    pub language: String,
    pub use_gpu: bool,
    /// Fast mode: also send one early partial to the brain while still speaking (off: only the final sentence).
    pub partials_to_brain: bool,
    /// The Kairo folder (AGENTS.md, skills, memory, models).
    pub workspace: PathBuf,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Standard,
            mic: String::new(),
            speech_model: "english".into(),
            language: "auto".into(),
            use_gpu: true,
            partials_to_brain: false,
            workspace: default_workspace(),
        }
    }
}

impl Settings {
    pub fn stt(&self) -> kairo_voice::SttConfig {
        let multilingual = self.speech_model == "multilingual";
        kairo_voice::SttConfig {
            model_file: if multilingual { MODEL_MULTILINGUAL } else { MODEL_ENGLISH }.into(),
            language: if multilingual { self.language.clone() } else { "en".into() },
            use_gpu: self.use_gpu,
        }
    }

    pub fn models_dir(&self) -> PathBuf {
        self.workspace.join("models")
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }
}

/// The folder holding AGENTS.md above this exe (dev builds), else C:\Development\kairo.
pub fn default_workspace() -> PathBuf {
    let found = kairo_mcp_laptop::workspace_dir();
    if found.join("AGENTS.md").is_file() { found } else { PathBuf::from(r"C:\Development\kairo") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_model_forces_english_and_old_files_still_load() {
        let s = Settings::default();
        assert_eq!(s.stt().model_file, MODEL_ENGLISH);
        assert_eq!(s.stt().language, "en");
        let m = Settings { speech_model: "multilingual".into(), language: "hi".into(), ..Settings::default() };
        assert_eq!(m.stt().model_file, MODEL_MULTILINGUAL);
        assert_eq!(m.stt().language, "hi");
        // missing fields fall back to defaults
        let partial: Settings = serde_json::from_str(r#"{"mode":"fast"}"#).unwrap();
        assert_eq!(partial.mode, Mode::Fast);
        assert!(partial.use_gpu);
    }
}
