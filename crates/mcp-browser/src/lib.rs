//! Kairo browser control.
//!
//! Phase 3 fills this in. The main path is the Playwright MCP server in extension mode: it attaches to the Chrome or
//! Brave the user already has open (logged-in tabs) through the "Playwright MCP Bridge" extension. If the extension is
//! not connected, Kairo falls back to a Chromium started with a remote-debugging port. Page content is read as
//! structured text ("cards"), never by moving the mouse.

use serde::{Deserialize, Serialize};

/// Pinned so a surprise upstream release cannot change behaviour under us. Bump on purpose.
pub const PLAYWRIGHT_MCP_PACKAGE: &str = "@playwright/mcp@0.0.88";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Backend {
    /// Attach to the user's open browser through the Playwright MCP Bridge extension.
    Extension,
    /// Connect to a browser started with `--remote-debugging-port`.
    Cdp { port: u16 },
}

impl Default for Backend {
    fn default() -> Self {
        Backend::Extension
    }
}

impl Backend {
    /// `npx` arguments that start the Playwright MCP server for this backend.
    pub fn npx_args(&self) -> Vec<String> {
        let mut a = vec!["-y".to_string(), PLAYWRIGHT_MCP_PACKAGE.to_string()];
        match self {
            Backend::Extension => a.push("--extension".into()),
            Backend::Cdp { port } => a.push(format!("--cdp-endpoint=http://127.0.0.1:{port}")),
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_mode_is_default() {
        assert_eq!(Backend::default().npx_args().last().unwrap(), "--extension");
    }

    #[test]
    fn cdp_fallback_points_at_localhost_only() {
        let a = Backend::Cdp { port: 9222 }.npx_args();
        assert_eq!(a.last().unwrap(), "--cdp-endpoint=http://127.0.0.1:9222");
    }
}
