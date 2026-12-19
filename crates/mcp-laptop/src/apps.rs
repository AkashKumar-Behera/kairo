//! Installed apps and well-known sites, matched by spoken name, and launched without a model call.
//!
//! The index comes from Windows' own Start menu list (`Get-StartApps`), which covers normal desktop apps, Store apps
//! and installed web apps alike, and launches all of them the same way: `explorer.exe shell:AppsFolder\<AppID>`.

use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    pub name: String,
    pub id: String,
}

/// A spoken name resolved against the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolve {
    /// One clear winner. `longer_exists` is true when another app's name starts with the same words
    /// ("chrome" vs "Chrome Remote Desktop"), so a caller acting on half a sentence should wait for one more word.
    App { app: App, longer_exists: bool },
    Site { name: String, url: String },
    Ambiguous(Vec<String>),
    None,
}

/// Lower-case words, punctuation dropped.
pub fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Sites that open in the default browser by name. The owner's own list (`memory/sites.md`) is added on top.
pub const BUILTIN_SITES: &[(&str, &str)] = &[
    ("youtube", "https://www.youtube.com"),
    ("gmail", "https://mail.google.com"),
    ("google", "https://www.google.com"),
    ("google drive", "https://drive.google.com"),
    ("google docs", "https://docs.google.com"),
    ("google calendar", "https://calendar.google.com"),
    ("github", "https://github.com"),
    ("chatgpt", "https://chatgpt.com"),
    ("claude", "https://claude.ai"),
    ("gemini", "https://gemini.google.com"),
    ("instagram", "https://www.instagram.com"),
    ("facebook", "https://www.facebook.com"),
    ("linkedin", "https://www.linkedin.com"),
    ("twitter", "https://x.com"),
    ("x", "https://x.com"),
    ("netflix", "https://www.netflix.com"),
    ("amazon", "https://www.amazon.in"),
    ("flipkart", "https://www.flipkart.com"),
    ("whatsapp web", "https://web.whatsapp.com"),
    ("wikipedia", "https://www.wikipedia.org"),
    ("reddit", "https://www.reddit.com"),
    ("notion", "https://www.notion.so"),
    ("figma", "https://www.figma.com"),
    ("canva", "https://www.canva.com"),
    ("spotify web", "https://open.spotify.com"),
    ("google maps", "https://maps.google.com"),
    ("maps", "https://maps.google.com"),
];

#[derive(Debug, Clone, Default)]
pub struct AppIndex {
    pub apps: Vec<App>,
    /// spoken alias -> app name (from `memory/apps.md`)
    pub aliases: Vec<(String, String)>,
    /// spoken name -> URL (built-ins plus `memory/sites.md`)
    pub sites: Vec<(String, String)>,
}

impl AppIndex {
    pub fn new(apps: Vec<App>) -> Self {
        let sites = BUILTIN_SITES.iter().map(|(n, u)| (n.to_string(), u.to_string())).collect();
        Self { apps, aliases: Vec::new(), sites }
    }

    /// Reads the installed apps from Windows. Takes about a second; call it once per session, off the UI thread.
    pub fn load_installed() -> Result<Self, String> {
        let out = hidden(Command::new("powershell.exe").args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | Select-Object Name,AppID | ConvertTo-Json -Compress",
        ]))
        .output()
        .map_err(|e| format!("could not list apps: {e}"))?;
        if !out.status.success() {
            return Err(format!("listing apps failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(Self::new(parse_start_apps(&String::from_utf8_lossy(&out.stdout))?))
    }

    /// Adds `- spoken -> target` lines from the memory files. Unknown lines are ignored.
    pub fn add_memory(&mut self, apps_md: &str, sites_md: &str) {
        self.aliases.extend(arrow_lines(apps_md));
        for (name, url) in arrow_lines(sites_md) {
            self.sites.retain(|(n, _)| *n != name);
            self.sites.push((name, url));
        }
    }

    /// Resolves a spoken name. Owner aliases first, then installed apps, then sites.
    pub fn resolve(&self, spoken: &str) -> Resolve {
        let sw = words(spoken);
        if sw.is_empty() {
            return Resolve::None;
        }
        let joined = sw.join(" ");
        if let Some((_, target)) = self.aliases.iter().find(|(a, _)| words(a).join(" ") == joined) {
            if target.starts_with("http://") || target.starts_with("https://") {
                return Resolve::Site { name: joined, url: target.clone() };
            }
            if let Resolve::App { app, .. } = self.resolve_app(&words(target)) {
                return Resolve::App { app, longer_exists: false };
            }
        }
        match self.resolve_app(&sw) {
            Resolve::None => {}
            other => return other,
        }
        if let Some((n, u)) = self.sites.iter().find(|(n, _)| words(n).join(" ") == joined) {
            return Resolve::Site { name: n.clone(), url: u.clone() };
        }
        Resolve::None
    }

    fn resolve_app(&self, sw: &[String]) -> Resolve {
        // 3 = whole name, 2 = the last words of the name ("chrome" for "Google Chrome"), 1 = the first words.
        let mut best: Vec<(&App, u8)> = Vec::new();
        for app in &self.apps {
            let aw = words(&app.name);
            let score = if aw == sw {
                3
            } else if aw.len() > sw.len() && aw.ends_with(sw) {
                2
            } else if aw.len() > sw.len() && aw.starts_with(sw) {
                1
            } else {
                0
            };
            if score > 0 {
                best.push((app, score));
            }
        }
        let Some(top) = best.iter().map(|(_, s)| *s).max() else { return Resolve::None };
        let mut winners: Vec<&App> = best.iter().filter(|(_, s)| *s == top).map(|(a, _)| *a).collect();
        winners.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
        match winners.as_slice() {
            [one] => Resolve::App { app: (*one).clone(), longer_exists: has_longer(&self.apps, sw, one) },
            many => Resolve::Ambiguous(many.iter().map(|a| a.name.clone()).collect()),
        }
    }
}

/// Another app whose name extends the matched app's own name.
fn has_longer(apps: &[App], sw: &[String], chosen: &App) -> bool {
    let cw = words(&chosen.name);
    apps.iter().any(|a| {
        let aw = words(&a.name);
        aw.len() > sw.len() && aw.starts_with(sw) && aw != cw
    })
}

fn arrow_lines(md: &str) -> Vec<(String, String)> {
    md.lines()
        .filter_map(|l| {
            let l = l.trim().trim_start_matches(['-', '*']).trim();
            let (a, b) = l.split_once("->")?;
            let (a, b) = (a.trim(), b.trim());
            (!a.is_empty() && !b.is_empty()).then(|| (words(a).join(" "), b.to_string()))
        })
        .collect()
}

fn parse_start_apps(json: &str) -> Result<Vec<App>, String> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(rename = "Name")]
        name: Option<String>,
        #[serde(rename = "AppID")]
        id: Option<String>,
    }
    let v: serde_json::Value = serde_json::from_str(json.trim()).map_err(|e| format!("bad app list: {e}"))?;
    let list = if v.is_array() { v } else { serde_json::Value::Array(vec![v]) };
    let raws: Vec<Raw> = serde_json::from_value(list).map_err(|e| format!("bad app list: {e}"))?;
    Ok(raws
        .into_iter()
        .filter_map(|r| Some(App { name: r.name?.trim().to_string(), id: r.id?.trim().to_string() }))
        .filter(|a| !a.name.is_empty() && !a.id.is_empty())
        .collect())
}

/// Starts an app from the index. Returns at once; the app opens in the background.
pub fn launch(app: &App) -> Result<(), String> {
    hidden(Command::new("explorer.exe").arg(format!("shell:AppsFolder\\{}", app.id)))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not open {}: {e}", app.name))
}

/// Opens a web address in the default browser. Only http(s) addresses are accepted.
pub fn open_url(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(format!("not a web address: {url}"));
    }
    hidden(Command::new("explorer.exe").arg(url)).spawn().map(|_| ()).map_err(|e| format!("could not open {url}: {e}"))
}

/// No console window flashes up for helper processes.
pub fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idx() -> AppIndex {
        let a = |n: &str| App { name: n.into(), id: format!("id.{n}") };
        let mut i = AppIndex::new(vec![
            a("Google Chrome"),
            a("Chrome Remote Desktop"),
            a("Notepad"),
            a("Spotify"),
            a("Microsoft Edge"),
            a("Visual Studio Code"),
            a("Visual Studio Installer"),
        ]);
        i.add_memory("- music -> Spotify\n- code -> Visual Studio Code\n", "- yt -> https://www.youtube.com\n");
        i
    }

    #[test]
    fn suffix_beats_prefix_but_flags_longer_names() {
        match idx().resolve("Chrome") {
            Resolve::App { app, longer_exists } => {
                assert_eq!(app.name, "Google Chrome");
                assert!(longer_exists, "Chrome Remote Desktop starts with the same word");
            }
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn exact_name_and_alias() {
        assert!(matches!(idx().resolve("notepad"), Resolve::App { app, longer_exists: false } if app.name == "Notepad"));
        assert!(matches!(idx().resolve("music"), Resolve::App { app, .. } if app.name == "Spotify"));
        assert!(matches!(idx().resolve("code"), Resolve::App { app, .. } if app.name == "Visual Studio Code"));
        assert!(matches!(idx().resolve("edge"), Resolve::App { app, .. } if app.name == "Microsoft Edge"));
    }

    #[test]
    fn ambiguous_and_sites() {
        assert!(matches!(idx().resolve("visual studio"), Resolve::Ambiguous(v) if v.len() == 2));
        assert!(matches!(idx().resolve("YouTube"), Resolve::Site { url, .. } if url == "https://www.youtube.com"));
        assert!(matches!(idx().resolve("yt"), Resolve::Site { .. }));
        assert_eq!(idx().resolve("banana"), Resolve::None);
    }

    #[test]
    fn parses_start_apps_json_single_and_list() {
        let one = parse_start_apps(r#"{"Name":"Notepad","AppID":"Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"}"#).unwrap();
        assert_eq!(one.len(), 1);
        let many = parse_start_apps(r#"[{"Name":"A","AppID":"a"},{"Name":null,"AppID":"b"}]"#).unwrap();
        assert_eq!(many.len(), 1);
    }

    #[test]
    fn open_url_rejects_non_web() {
        assert!(open_url("file:///C:/Windows").is_err());
    }
}
