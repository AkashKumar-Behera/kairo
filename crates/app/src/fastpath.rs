//! Fast mode's instant path: "open Chrome …" / "YouTube kholo" runs straight away from the stable partial transcript,
//! with no model call. Only opening an app or a site qualifies: both are safe to repeat and easy to undo.

use kairo_mcp_laptop::apps::{self, App, AppIndex, Resolve, words};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    App(App),
    Site { name: String, url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instant {
    pub target: Target,
    /// Words the owner said after the app/site name (e.g. "and search for cats"). Empty: nothing left for the brain.
    pub rest: Vec<String>,
}

impl Instant {
    pub fn key(&self) -> String {
        match &self.target {
            Target::App(a) => format!("app:{}", a.id),
            Target::Site { url, .. } => format!("site:{url}"),
        }
    }
    pub fn label(&self) -> String {
        match &self.target {
            Target::App(a) => format!("Opened {}", a.name),
            Target::Site { name, .. } => format!("Opened {name}"),
        }
    }
    /// Opens it and checks the window really is in front; returns what is now true.
    pub fn run(&self) -> Result<String, String> {
        match &self.target {
            Target::App(a) => apps::open_app(a),
            Target::Site { url, .. } => apps::open_url(url),
        }
    }
}

const FILLER: &[&str] = &["hey", "hi", "ok", "okay", "kairo", "please", "can", "could", "would", "you", "just", "now", "jaldi", "zara"];
const VERBS: &[&[&str]] =
    &[&["open"], &["launch"], &["start"], &["go", "to"], &["goto"], &["switch", "to"], &["bring", "up"], &["show", "me"]];
const HINDI_VERBS: &[&[&str]] =
    &[&["kholo"], &["kolo"], &["khol", "do"], &["kholdo"], &["khol"], &["chalao"], &["open", "karo"], &["open", "kar", "do"], &["start", "karo"]];
const TAIL_FILLER: &[&str] = &["please", "now", "for", "me", "jaldi", "na", "yaar"];

/// Looks for an instant action in `text`. `finished` is true for the final transcript (nothing more is coming).
pub fn detect(text: &str, idx: &AppIndex, finished: bool) -> Option<Instant> {
    let mut w = words(text);
    while w.first().is_some_and(|x| FILLER.contains(&x.as_str())) {
        w.remove(0);
    }
    // English order: <verb> <name> [rest]
    if let Some(v) = VERBS.iter().find(|v| w.len() > v.len() && w.starts_with(&to_vec(v))) {
        let after = &w[v.len()..];
        let after = if after.first().is_some_and(|x| x == "the") { &after[1..] } else { after };
        for k in (1..=after.len().min(5)).rev() {
            let name = after[..k].join(" ");
            let more = after.len() > k;
            match idx.resolve(&name) {
                Resolve::App { app, longer_exists } => {
                    return (finished || more || !longer_exists).then(|| Instant { target: Target::App(app), rest: rest(&after[k..]) });
                }
                Resolve::Site { name, url } => {
                    return Some(Instant { target: Target::Site { name, url }, rest: rest(&after[k..]) });
                }
                _ => {}
            }
        }
        return None;
    }
    // Hindi order: <name> <verb>   ("chrome kholo", "youtube open karo")
    for v in HINDI_VERBS {
        let Some(pos) = find_seq(&w, v) else { continue };
        let before = &w[..pos];
        for k in (1..=before.len().min(5)).rev() {
            let name = before[before.len() - k..].join(" ");
            match idx.resolve(&name) {
                Resolve::App { app, .. } => return Some(Instant { target: Target::App(app), rest: rest(&w[pos + v.len()..]) }),
                Resolve::Site { name, url } => {
                    return Some(Instant { target: Target::Site { name, url }, rest: rest(&w[pos + v.len()..]) });
                }
                _ => {}
            }
        }
    }
    None
}

fn to_vec(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn find_seq(w: &[String], v: &[&str]) -> Option<usize> {
    (0..w.len().saturating_sub(v.len() - 1)).find(|&i| w[i..i + v.len()].iter().zip(v.iter()).all(|(a, b)| a == b))
}

fn rest(w: &[String]) -> Vec<String> {
    let mut r: Vec<String> = w.to_vec();
    while r.last().is_some_and(|x| TAIL_FILLER.contains(&x.as_str())) {
        r.pop();
    }
    if r.iter().all(|x| TAIL_FILLER.contains(&x.as_str())) { Vec::new() } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idx() -> AppIndex {
        let a = |n: &str| App { name: n.into(), id: format!("id.{n}"), exe: String::new(), lnk: String::new() };
        AppIndex::new(vec![a("Google Chrome"), a("Chrome Remote Desktop"), a("Notepad"), a("Spotify"), a("WhatsApp")])
    }

    fn name(i: &Option<Instant>) -> Option<String> {
        i.as_ref().map(|i| i.label())
    }

    #[test]
    fn opens_on_partial_once_the_name_is_certain() {
        let i = idx();
        // "chrome" could still become "Chrome Remote Desktop": wait for the next word…
        assert_eq!(detect("Open Chrome", &i, false), None);
        // …which settles it
        let hit = detect("Open Chrome and", &i, false);
        assert_eq!(name(&hit), Some("Opened Google Chrome".into()));
        assert_eq!(hit.unwrap().rest, vec!["and".to_string()]);
        // at the end of the sentence it is certain too
        assert_eq!(name(&detect("open chrome", &i, true)), Some("Opened Google Chrome".into()));
        // a name nothing else starts with fires at once
        assert_eq!(name(&detect("hey kairo open notepad", &i, false)), Some("Opened Notepad".into()));
    }

    #[test]
    fn sites_and_hindi_order() {
        let i = idx();
        let yt = detect("go to YouTube please", &i, false).unwrap();
        assert_eq!(yt.key(), "site:https://www.youtube.com");
        assert!(yt.rest.is_empty());
        assert_eq!(name(&detect("Spotify kholo", &i, false)), Some("Opened Spotify".into()));
        assert_eq!(name(&detect("whatsapp open karo", &i, false)), Some("Opened WhatsApp".into()));
    }

    #[test]
    fn leaves_everything_else_to_the_brain() {
        let i = idx();
        assert_eq!(detect("close chrome", &i, true), None);
        assert_eq!(detect("open the report I wrote yesterday", &i, true), None);
        assert_eq!(detect("what time is it", &i, true), None);
        let rest = detect("open chrome and search for cats", &i, true).unwrap().rest;
        assert_eq!(rest.join(" "), "and search for cats");
    }
}
