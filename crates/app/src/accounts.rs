//! Antigravity accounts. agy normally keeps its sign-in in ONE Windows Credential Manager entry
//! (`gemini:antigravity-unified`) shared by every profile folder of the Windows user; a profile only marks that it uses
//! it (`.gemini/antigravity-unified-session`). The last sign-in anywhere (Antigravity app, a terminal) replaces it, which
//! once signed Kairo out. With `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1` agy keeps the sign-in in a file inside the profile
//! folder instead (checked: a fresh folder with it says "Please sign in" while the owner's own sign-in stays untouched).
//! So every Kairo account, the main one included, is its own folder with its own file sign-in: "main" = Kairo's profile
//! (memory/session/agy-home), others = memory/accounts/<id>. Signing in or out elsewhere never touches them.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const MAIN: &str = "main";
const FILE_TOKENS: &str = "AGY_CLI_FORCE_FILE_TOKEN_STORAGE";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    /// "main" or "acct-N"
    pub id: String,
    /// The owner's name for it ("Account 2", an email, …)
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountStatus {
    pub id: String,
    pub label: String,
    pub active: bool,
    pub signed_in: bool,
    /// Usage bars (same shape as the Session usage panel); empty when not signed in.
    pub bars: Vec<Value>,
    pub error: Option<String>,
}

/// Profile folder of an account.
pub fn home(ws: &Path, id: &str) -> PathBuf {
    if id == MAIN { crate::session::agy_home(ws) } else { ws.join("memory").join("accounts").join(id) }
}

/// Extra environment for an account: every account keeps its sign-in in its own folder.
pub fn env(_id: &str) -> Vec<(String, String)> {
    vec![(FILE_TOKENS.into(), "1".into())]
}

/// The full environment for running agy as this account.
pub fn agy_env(ws: &Path, id: &str) -> Vec<(String, String)> {
    let cfg = kairo_brain::BrainConfig { home: Some(home(ws, id)), env: env(id), ..Default::default() };
    kairo_brain::agy_env(&cfg, ws)
}

/// The next free id ("acct-2", "acct-3", …; "main" is account 1).
pub fn next_id(existing: &[Account]) -> String {
    (2..).map(|n| format!("acct-{n}")).find(|id| !existing.iter().any(|a| &a.id == id)).unwrap()
}

/// Creates the account's folder with Kairo's agy settings and the owner's finished first-run state.
pub fn create(ws: &Path, id: &str) -> Result<PathBuf, String> {
    if id == MAIN || id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("bad account id {id:?}"));
    }
    let h = home(ws, id);
    std::fs::create_dir_all(&h).map_err(|e| format!("account folder: {e}"))?;
    kairo_brain::prepare_profile(&h, ws)?;
    Ok(h)
}

/// Opens a visible terminal that runs `agy login` for this account: the owner signs in in their browser. Kairo never
/// types or sees the password.
pub fn open_sign_in(ws: &Path, id: &str) -> Result<(), String> {
    let h = home(ws, id);
    if !h.is_dir() {
        return Err("account folder is missing".into());
    }
    let mut lines = vec!["@echo off".to_string(), "title Kairo - sign in to Antigravity".to_string()];
    for (k, v) in agy_env(ws, id) {
        lines.push(format!("set \"{k}={v}\""));
    }
    lines.push(format!("cd /d \"{}\"", ws.display()));
    lines.push("echo Sign in with the Google account you want for this Kairo account.".into());
    lines.push("echo.".into());
    lines.push("agy login".into());
    lines.push("echo.".into());
    lines.push("echo Done. You can close this window; Kairo checks the sign-in by itself.".into());
    lines.push("pause".into());
    let script = h.join("sign-in.cmd");
    std::fs::write(&script, lines.join("\r\n") + "\r\n").map_err(|e| format!("sign-in script: {e}"))?;
    kairo_mcp_laptop::launch::start(&kairo_mcp_laptop::launch::How::Shell(script.to_string_lossy().to_string())).map(|_| ())
}

fn agy(ws: &Path, id: &str, args: &[&str]) -> Result<std::process::Output, String> {
    let mut c = std::process::Command::new("agy");
    c.args(args).current_dir(ws);
    for (k, v) in agy_env(ws, id) {
        c.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.output().map_err(|e| format!("agy: {e}"))
}

/// `agy login --status` for this account (Ok(false) = not signed in).
pub fn signed_in(ws: &Path, id: &str) -> Result<bool, String> {
    agy(ws, id, &["login", "--status"]).map(|o| o.status.success())
}

/// Signed in or not (`agy login --status`, ~1 s). Usage is separate (`usage`, ~8 s: agy starts its server for it).
pub fn status(ws: &Path, a: &Account, active: &str) -> AccountStatus {
    let mut s = AccountStatus { id: a.id.clone(), label: a.label.clone(), active: a.id == active, signed_in: false, bars: vec![], error: None };
    if a.id != MAIN && !home(ws, &a.id).is_dir() {
        s.error = Some("folder missing: connect it again".into());
        return s;
    }
    match signed_in(ws, &a.id) {
        Ok(v) => s.signed_in = v,
        Err(e) => s.error = Some(e),
    }
    s
}

/// The account's usage bars (`agy usage --json`, slow: run it after the list is shown).
pub fn usage(ws: &Path, id: &str) -> Result<Vec<Value>, String> {
    crate::standard::usage_json(&agy_env(ws, id), ws).map(|raw| crate::standard::usage_bars(&raw))
}

/// All accounts at once (each check runs agy, ~1-3 s; in parallel the list takes as long as the slowest one).
pub fn statuses(ws: &Path, list: &[Account], active: &str) -> Vec<AccountStatus> {
    std::thread::scope(|sc| {
        let hs: Vec<_> = list.iter().map(|a| sc.spawn(move || status(ws, a, active))).collect();
        hs.into_iter().zip(list).map(|(h, a)| h.join().unwrap_or_else(|_| AccountStatus {
            id: a.id.clone(), label: a.label.clone(), active: a.id == active, signed_in: false, bars: vec![], error: Some("check failed".into()),
        })).collect()
    })
}

/// Removes a connected account: signs it out, then deletes its folder (only inside memory/accounts).
pub fn remove(ws: &Path, id: &str) -> Result<(), String> {
    if id == MAIN {
        return Err("the main account cannot be removed".into());
    }
    let h = home(ws, id);
    let root = ws.join("memory").join("accounts");
    if !h.starts_with(&root) || h == root {
        return Err("refusing to delete outside memory/accounts".into());
    }
    let _ = agy(ws, id, &["logout"]);
    if h.exists() {
        std::fs::remove_dir_all(&h).map_err(|e| format!("delete account folder: {e}"))?;
    }
    Ok(())
}

/// The account list as the owner sees it: main first, then the connected ones.
pub fn list(connected: &[Account]) -> Vec<Account> {
    let mut v = vec![Account { id: MAIN.into(), label: "Account 1 (main)".into() }];
    v.extend(connected.iter().filter(|a| a.id != MAIN).cloned());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_folders() {
        let ws = Path::new("C:/k");
        assert_eq!(next_id(&[]), "acct-2");
        assert_eq!(next_id(&[Account { id: "acct-2".into(), label: "x".into() }]), "acct-3");
        assert!(home(ws, "acct-2").ends_with("memory/accounts/acct-2"));
        assert_eq!(env(MAIN)[0].0, FILE_TOKENS);
        assert_eq!(env("acct-2")[0].0, FILE_TOKENS);
        assert!(create(ws, "../evil").is_err());
        assert!(remove(ws, MAIN).is_err());
        assert_eq!(list(&[Account { id: "acct-2".into(), label: "B".into() }]).len(), 2);
    }
}
