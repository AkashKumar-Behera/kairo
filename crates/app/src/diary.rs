//! The learning diary (SQLite, `memory/diary.sqlite`): phrase -> the exact tool calls that worked for it.
//! A phrase is saved only after Kairo verified the result and the owner did not say "error"; next time the calls
//! run directly, without the brain (offline too). "error" marks the entry wrong and the brain's fix replaces it.

use rusqlite::{params, Connection};
use serde_json::Value;
use std::path::Path;
use std::sync::Mutex;

pub struct Diary {
    db: Mutex<Connection>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub tool: String,
    pub args: Value,
}

/// Words that never change what a command means.
const FILLER: &[&str] = &["please", "pls", "kairo", "zara", "jara", "plz", "na", "yaar", "bhai", "ji", "hey", "ok", "okay"];

/// Lower case, punctuation and filler words dropped, spaces collapsed: "Kairo, open Chrome please!" -> "open chrome".
pub fn normalize(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '%'))
        .filter(|w| !w.is_empty() && !FILLER.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Diary {
    pub fn open(file: &Path) -> Result<Diary, String> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let db = Connection::open(file).map_err(|e| format!("diary: {e}"))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS entries (
                id INTEGER PRIMARY KEY,
                phrase TEXT NOT NULL,
                calls TEXT NOT NULL,
                created INTEGER NOT NULL,
                uses INTEGER NOT NULL DEFAULT 0,
                wrong INTEGER NOT NULL DEFAULT 0,
                note TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS entries_phrase ON entries(phrase);",
        )
        .map_err(|e| format!("diary: {e}"))?;
        Ok(Diary { db: Mutex::new(db) })
    }

    fn now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }

    /// The newest entry for this phrase that is not marked wrong.
    pub fn lookup(&self, phrase: &str) -> Option<(i64, Vec<Call>)> {
        let p = normalize(phrase);
        if p.is_empty() {
            return None;
        }
        let db = self.db.lock().unwrap();
        let (id, calls): (i64, String) = db
            .query_row("SELECT id, calls FROM entries WHERE phrase = ?1 AND wrong = 0 ORDER BY id DESC LIMIT 1", params![p], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()?;
        let v: Vec<Value> = serde_json::from_str(&calls).ok()?;
        let calls = v.into_iter().map(|c| Call { tool: c["tool"].as_str().unwrap_or("").into(), args: c["args"].clone() }).collect();
        Some((id, calls))
    }

    pub fn used(&self, id: i64) {
        let _ = self.db.lock().unwrap().execute("UPDATE entries SET uses = uses + 1 WHERE id = ?1", params![id]);
    }

    /// Saves phrase -> calls; older entries for the same phrase are marked replaced.
    pub fn save(&self, phrase: &str, calls: &[Call]) -> Result<(), String> {
        let p = normalize(phrase);
        if p.is_empty() || calls.is_empty() {
            return Ok(());
        }
        let json = serde_json::to_string(&calls.iter().map(|c| serde_json::json!({ "tool": c.tool, "args": c.args })).collect::<Vec<_>>()).unwrap();
        let db = self.db.lock().unwrap();
        db.execute("UPDATE entries SET wrong = 1, note = 'replaced' WHERE phrase = ?1 AND wrong = 0", params![p]).map_err(|e| e.to_string())?;
        db.execute("INSERT INTO entries (phrase, calls, created) VALUES (?1, ?2, ?3)", params![p, json, Self::now()]).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The owner said "error": the current entry for this phrase is wrong.
    pub fn mark_wrong(&self, phrase: &str, note: &str) -> usize {
        let p = normalize(phrase);
        self.db.lock().unwrap().execute("UPDATE entries SET wrong = 1, note = ?2 WHERE phrase = ?1 AND wrong = 0", params![p, note]).unwrap_or(0)
    }

    pub fn count(&self) -> i64 {
        self.db.lock().unwrap().query_row("SELECT COUNT(*) FROM entries WHERE wrong = 0", [], |r| r.get(0)).unwrap_or(0)
    }
}

/// Tools whose calls may be replayed from the diary: they mean the same thing every time (no screen positions or
/// numbered elements), change nothing that cannot be undone, and never ask the owner.
pub fn replayable(tool: &str) -> bool {
    matches!(
        tool,
        "app_open" | "app_close" | "site_open" | "window_focus" | "window_minimize" | "window_maximize" | "window_restore"
            | "window_close" | "volume" | "volume_step" | "brightness" | "brightness_step" | "radio" | "key_press" | "file_open"
            | "element_pick" | "app_close_all"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn save_lookup_replace_wrong() {
        let f = std::env::temp_dir().join(format!("kairo-diary-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let d = Diary::open(&f).unwrap();
        assert!(d.lookup("open spotify").is_none());
        d.save("Kairo, open Spotify please!", &[Call { tool: "app_open".into(), args: json!({ "name": "spotify" }) }]).unwrap();
        let (id, calls) = d.lookup("open spotify").unwrap();
        assert_eq!(calls[0].tool, "app_open");
        d.used(id);
        d.save("open spotify", &[Call { tool: "app_open".into(), args: json!({ "name": "Spotify Premium" }) }]).unwrap();
        assert_eq!(d.lookup("OPEN SPOTIFY").unwrap().1[0].args["name"], "Spotify Premium");
        assert_eq!(d.mark_wrong("open spotify", "owner said error"), 1);
        assert!(d.lookup("open spotify").is_none());
        drop(d);
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn normalizing() {
        assert_eq!(normalize("Kairo, Chrome kholo please!"), "chrome kholo");
        assert_eq!(normalize("volume 40%"), "volume 40%");
        assert!(!replayable("file_delete"));
        assert!(replayable("app_open"));
    }
}
