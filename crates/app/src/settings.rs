//! Settings, saved as JSON in the app's config folder (%APPDATA%\dev.kairo.desktop\settings.json).

use kairo_voice::Mode;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MODEL_ENGLISH: &str = "ggml-base.en-q5_1.bin";
pub const MODEL_MULTILINGUAL: &str = "ggml-small-q5_1.bin";
pub const HINGLISH_PROMPT: &str = "Chrome kholo. Volume kam karo. YouTube chalao. Notepad band karo. Haan, theek hai. Wapas karo.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    /// Microphone name; empty = Windows default.
    pub mic: String,
    /// How the owner speaks: "hinglish" (Hindi + English in Roman letters, default), "english" (fastest model) or
    /// "hindi". Never auto-detect: it turns short Hinglish commands into Telugu, Portuguese or Korean.
    pub speech: String,
    pub use_gpu: bool,
    /// Fast mode: also send one early partial to the brain while still speaking (off: only the final sentence).
    pub partials_to_brain: bool,
    /// The Kairo folder (AGENTS.md, skills, memory, models).
    pub workspace: PathBuf,
    /// Kairo may delete files at all (it still says what and asks). Off by default.
    pub allow_delete: bool,
    /// Folders where a delete was confirmed once: deletes inside them no longer ask.
    pub delete_allow: Vec<PathBuf>,
    /// Coding tasks run in this CLI: "claude" (Claude Code) or "antigravity".
    pub coding_tool: String,
    /// The small status bubble while Kairo is minimised.
    pub bubble: bool,
    /// Saying any of these stops everything at once.
    pub stop_words: Vec<String>,
    /// winget package ids the admin helper may install/upgrade without asking (exact ids only, never names).
    pub admin_allow: Vec<String>,
    /// How the brain reaches the owner's browser: "extension" (Playwright extension in the owner's open Chrome/Brave)
    /// or "cdp" (Chrome started with --remote-debugging-port=9222).
    pub browser: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Standard,
            mic: String::new(),
            speech: "hinglish".into(),
            use_gpu: true,
            partials_to_brain: false,
            workspace: default_workspace(),
            allow_delete: false,
            delete_allow: vec![],
            coding_tool: "claude".into(),
            bubble: true,
            stop_words: vec!["kairo stop".into(), "stop stop".into(), "ruko ruko".into(), "bas bas".into()],
            admin_allow: vec![],
            browser: "extension".into(),
        }
    }
}

impl Settings {
    pub fn stt(&self) -> kairo_voice::SttConfig {
        // Measured on a Hinglish clip: auto-detect gave "Chrom-Colo", Hindi gave broken Devanagari, English decoding
        // with this prompt gave "Chrome kholo, or volume thode kam karo."
        let (model, language, prompt) = match self.speech.as_str() {
            "english" => (MODEL_ENGLISH, "en", ""),
            "hindi" => (MODEL_MULTILINGUAL, "hi", HINGLISH_PROMPT),
            _ => (MODEL_MULTILINGUAL, "en", HINGLISH_PROMPT),
        };
        kairo_voice::SttConfig { model_file: model.into(), language: language.into(), prompt: prompt.into(), use_gpu: self.use_gpu }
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
    fn speech_settings_never_auto_detect_and_old_files_still_load() {
        let s = Settings::default();
        assert_eq!(s.stt().model_file, MODEL_MULTILINGUAL);
        assert_eq!(s.stt().language, "en");
        assert!(!s.stt().prompt.is_empty());
        let e = Settings { speech: "english".into(), ..Settings::default() };
        assert_eq!(e.stt().model_file, MODEL_ENGLISH);
        let h = Settings { speech: "hindi".into(), ..Settings::default() };
        assert_eq!(h.stt().language, "hi");
        for x in ["english", "hinglish", "hindi", "auto", ""] {
            assert_ne!(Settings { speech: x.into(), ..Settings::default() }.stt().language, "auto");
        }
        assert!(!s.allow_delete, "deleting is off until the owner turns it on");
        // missing fields fall back to defaults
        let partial: Settings = serde_json::from_str(r#"{"mode":"fast"}"#).unwrap();
        assert_eq!(partial.mode, Mode::Fast);
        assert!(partial.use_gpu);
    }
}
