//! Kairo brain: one long-lived Antigravity CLI (`agy`) process per session.
//!
//! Phase 2 fills this in. When a session starts, Kairo spawns `agy` in print mode with stream-json in and out, inside
//! the Kairo folder (so it reads AGENTS.md, skills/ and `.agents/mcp_config.json`). The process stays warm for the
//! whole session, so each spoken command is one NDJSON line on stdin instead of a cold start.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrainConfig {
    /// The CLI to run.
    pub cli: String,
    /// Model id as `agy models` lists it.
    pub model: String,
    /// Reasoning effort (`agy --effort`).
    pub effort: String,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self { cli: "agy".into(), model: "gemini-helium-low".into(), effort: "low".into() }
    }
}

impl BrainConfig {
    /// Arguments for the pre-warmed process: one turn per NDJSON line on stdin, events back as NDJSON on stdout.
    pub fn warm_args(&self) -> Vec<String> {
        [
            "--print",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--model",
            &self.model,
            "--effort",
            &self.effort,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_args_use_stream_json_and_helium_low() {
        let a = BrainConfig::default().warm_args();
        assert!(a.windows(2).any(|w| w == ["--input-format", "stream-json"]));
        assert!(a.windows(2).any(|w| w == ["--output-format", "stream-json"]));
        assert!(a.windows(2).any(|w| w == ["--model", "gemini-helium-low"]));
        assert!(a.windows(2).any(|w| w == ["--effort", "low"]));
    }
}
