//! The local router: common commands in English and Hinglish, understood without any model, so they work in well
//! under a second and offline. Anything it does not fully understand goes to the diary and then the brain.

use crate::diary::Call;
use serde_json::json;

#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Tool calls to run in order.
    Calls(Vec<Call>),
    /// Show the numbers on the front window's controls.
    ShowNumbers,
    Undo,
    /// "error" / "galat": the last action did not work.
    Error,
    Stop,
}

fn c(tool: &str, args: serde_json::Value) -> Call {
    Call { tool: tool.into(), args }
}

fn has(ws: &[&str], any: &[&str]) -> bool {
    ws.iter().any(|w| any.contains(w))
}

fn num(ws: &[&str]) -> Option<i64> {
    ws.iter().find_map(|w| w.trim_end_matches('%').parse::<i64>().ok())
}

const YES: &[&str] = &["yes", "yeah", "yep", "haan", "han", "ha", "haa", "ji haan", "go ahead", "of course", "kar do", "karo", "theek hai", "thik hai", "sure", "do it", "confirm", "ok", "okay"];
const NO: &[&str] = &["no", "nope", "nahi", "nahin", "mat karo", "cancel", "mat", "don't", "dont", "rehne do", "ruko"];

/// Lower-case words only, nothing dropped (filler removal would turn "kairo stop" into "stop").
fn plain(text: &str) -> String {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Exact yes/no answers (only consulted while Kairo is waiting for one).
pub fn yes_no(text: &str) -> Option<bool> {
    let t = plain(text);
    if t.is_empty() || t.split(' ').count() > 4 {
        return None;
    }
    if NO.iter().any(|n| t == *n || t.starts_with(&format!("{n} "))) {
        return Some(false);
    }
    if YES.iter().any(|y| t == *y || t.starts_with(&format!("{y} ")) || t.ends_with(&format!(" {y}"))) {
        return Some(true);
    }
    None
}

/// The stop word anywhere in the sentence, as whole words ("kairo stop", "ruko ruko").
pub fn is_stop(text: &str, stop_words: &[String]) -> bool {
    let t = format!(" {} ", plain(text));
    stop_words.iter().map(|w| plain(w)).any(|w| !w.is_empty() && t.contains(&format!(" {w} ")))
}

/// One command (no "and"). None if not understood.
fn one(t: &str) -> Option<Intent> {
    let ws: Vec<&str> = t.split(' ').filter(|w| !w.is_empty()).collect();
    if ws.is_empty() {
        return None;
    }
    let first = ws[0];
    let last = *ws.last().unwrap();

    // ---- error / undo / numbers
    if ws.len() <= 4 && has(&ws, &["error", "galat", "wrong"]) || t == "nahi hua" || t == "kaam nahi kiya" || t == "kaam nahi hua" {
        return Some(Intent::Error);
    }
    if t == "undo" || t.starts_with("wapas karo") || t.starts_with("wapas kar do") || t == "undo that" || t == "undo last" || t == "pehle jaisa karo" {
        return Some(Intent::Undo);
    }
    if (has(&ws, &["numbers", "number", "numbering"]) && has(&ws, &["show", "dikhao", "dikha"])) || t == "numbers" {
        return Some(Intent::ShowNumbers);
    }

    // ---- press N
    if let Some(n) = num(&ws)
        && ws.len() <= 4
        && (has(&ws, &["press", "click", "dabao", "daba", "select", "tap"]) || (ws.len() <= 2 && has(&ws, &["number"])))
    {
        return Some(Intent::Calls(vec![c("element_press", json!({ "n": n }))]));
    }

    // ---- volume
    // device commands are short; a long sentence that merely mentions "volume" goes to the brain
    if ws.len() > 6 {
        return None;
    }
    let vol = has(&ws, &["volume", "awaaz", "awaz", "aawaz", "sound"]);
    if vol || has(&ws, &["mute", "unmute"]) {
        if has(&ws, &["unmute"]) || (vol && has(&ws, &["chalu", "on"]) && num(&ws).is_none()) {
            return Some(Intent::Calls(vec![c("volume", json!({ "mute": false }))]));
        }
        if has(&ws, &["mute"]) || (vol && has(&ws, &["band", "bandh", "off"])) {
            return Some(Intent::Calls(vec![c("volume", json!({ "mute": true }))]));
        }
        if vol {
            if let Some(n) = num(&ws) {
                return Some(Intent::Calls(vec![c("volume", json!({ "level": n.clamp(0, 100) }))]));
            }
            if has(&ws, &["full", "max", "maximum", "poora", "pura"]) {
                return Some(Intent::Calls(vec![c("volume", json!({ "level": 100 }))]));
            }
            if has(&ws, &["up", "badhao", "badha", "increase", "zyada", "jyada", "tez", "louder", "upar", "high"]) {
                return Some(Intent::Calls(vec![c("volume_step", json!({ "delta": 10 }))]));
            }
            if has(&ws, &["down", "kam", "decrease", "dheere", "dheema", "lower", "low", "neeche"]) {
                return Some(Intent::Calls(vec![c("volume_step", json!({ "delta": -10 }))]));
            }
        }
    }

    // ---- brightness
    if has(&ws, &["brightness", "roshni", "screen light"]) {
        if let Some(n) = num(&ws) {
            return Some(Intent::Calls(vec![c("brightness", json!({ "level": n.clamp(0, 100) }))]));
        }
        if has(&ws, &["up", "badhao", "badha", "increase", "zyada", "jyada", "high"]) {
            return Some(Intent::Calls(vec![c("brightness_step", json!({ "delta": 15 }))]));
        }
        if has(&ws, &["down", "kam", "decrease", "low", "dim"]) {
            return Some(Intent::Calls(vec![c("brightness_step", json!({ "delta": -15 }))]));
        }
    }

    // ---- wifi / bluetooth
    let radio = if has(&ws, &["wifi", "wi-fi", "wi"]) { Some("wifi") } else if has(&ws, &["bluetooth"]) { Some("bluetooth") } else { None };
    if let Some(r) = radio {
        if has(&ws, &["off", "band", "bandh", "disable", "close"]) {
            return Some(Intent::Calls(vec![c("radio", json!({ "radio": r, "on": false }))]));
        }
        if has(&ws, &["on", "chalu", "start", "enable", "kholo"]) {
            return Some(Intent::Calls(vec![c("radio", json!({ "radio": r, "on": true }))]));
        }
    }

    // ---- media
    let media = |k: &str| Some(Intent::Calls(vec![c("key_press", json!({ "keys": k }))]));
    match t {
        "pause" | "play" | "resume" | "play pause" | "gaana roko" | "gana roko" | "song roko" | "chalao gaana" | "pause karo" | "play karo" => return media("playpause"),
        "next" | "next song" | "agla gaana" | "agla gana" | "next track" | "skip" | "agla" => return media("nexttrack"),
        "previous" | "previous song" | "pichla gaana" | "pichla gana" | "previous track" | "pichla" => return media("prevtrack"),
        _ => {}
    }

    // ---- battery / health
    if has(&ws, &["battery", "charge", "charging", "ram", "memory"]) && ws.len() <= 5 {
        return Some(Intent::Calls(vec![c("laptop_health", json!({}))]));
    }

    // ---- scrolling
    if has(&ws, &["scroll"]) {
        let up = has(&ws, &["up", "upar", "oopar"]);
        return Some(Intent::Calls(vec![c("mouse_scroll", json!({ "notches": if up { 5 } else { -5 } }))]));
    }

    // ---- windows: minimise / maximise / close / switch
    let this = |rest: &[&str]| -> String {
        let r: Vec<&str> = rest.iter().copied().filter(|w| !["this", "is", "isko", "yeh", "ye", "window", "the", "current", "ko", "app"].contains(w)).collect();
        r.join(" ")
    };
    let verbs_tail = |w: &str| ["karo", "kar", "do", "dena", "kardo"].contains(&w);
    let strip_tail = |ws: &[&str]| -> Vec<String> {
        let mut v: Vec<&str> = ws.to_vec();
        while v.last().is_some_and(|w| verbs_tail(w)) {
            v.pop();
        }
        v.into_iter().map(str::to_string).collect()
    };
    let core = strip_tail(&ws);
    let core: Vec<&str> = core.iter().map(String::as_str).collect();
    if let Some(&verb) = core.last()
        && let Some(tool) = match verb {
            "minimize" | "minimise" | "chhota" => Some("window_minimize"),
            "maximize" | "maximise" | "bada" => Some("window_maximize"),
            "band" | "bandh" | "close" => Some("app_close"),
            _ => None,
        }
        && core.len() >= 1
    {
        let target = this(&core[..core.len() - 1]);
        return Some(Intent::Calls(vec![window_call(tool, &target)]));
    }
    if let Some(tool) = match first {
        "minimize" | "minimise" => Some("window_minimize"),
        "maximize" | "maximise" => Some("window_maximize"),
        "close" | "quit" | "exit" => Some("app_close"),
        _ => None,
    } {
        let target = this(&ws[1..]);
        return Some(Intent::Calls(vec![window_call(tool, &target)]));
    }
    if first == "switch" && ws.get(1) == Some(&"to") {
        let target = ws[2..].join(" ");
        if !target.is_empty() {
            return Some(Intent::Calls(vec![c("window_focus", json!({ "query": target }))]));
        }
    }
    if ws.len() >= 3 && (t.ends_with(" pe jao") || t.ends_with(" par jao") || t.ends_with(" pe chalo")) {
        let target = ws[..ws.len() - 2].join(" ");
        return Some(Intent::Calls(vec![c("window_focus", json!({ "query": target }))]));
    }

    // ---- open (whole sentence is just "open X" / "X kholo")
    // Whisper writes "kholo" as "kolo" / "kholo" / "khol do"; all mean open
    let open_verbs = ["open", "launch", "start", "kholo", "khol", "kolo", "kol", "kholiye", "kholna", "chalao", "chala", "chalu"];
    if open_verbs.contains(&first) && ws.len() >= 2 {
        let target = ws[1..].join(" ");
        return Some(Intent::Calls(vec![c("app_open", json!({ "name": target }))]));
    }
    let core_open = strip_tail(&ws);
    if core_open.len() >= 2 && open_verbs.contains(&core_open.last().unwrap().as_str()) {
        let target = core_open[..core_open.len() - 1].join(" ");
        return Some(Intent::Calls(vec![c("app_open", json!({ "name": target }))]));
    }
    let _ = last;
    None
}

fn window_call(tool: &str, target: &str) -> Call {
    if tool == "app_close" {
        if target.is_empty() {
            return c("window_close", json!({ "query": "" }));
        }
        return c("app_close", json!({ "name": target }));
    }
    c(tool, json!({ "query": target }))
}

/// Understands the whole sentence or nothing. "and" / "aur" / "phir" / "then" join several commands.
pub fn route(text: &str, stop_words: &[String]) -> Option<Intent> {
    if is_stop(text, stop_words) {
        return Some(Intent::Stop);
    }
    let t = crate::diary::normalize(text);
    if t.is_empty() {
        return None;
    }
    let parts: Vec<String> = t
        .replace(" and then ", " and ")
        .replace(" uske baad ", " and ")
        .split(" and ")
        .flat_map(|p| p.split(" aur ").map(str::to_string).collect::<Vec<_>>())
        .flat_map(|p| p.split(" phir ").map(str::to_string).collect::<Vec<_>>())
        // Whisper writes Hinglish "aur" (and) as "or"
        .flat_map(|p| p.split(" or ").map(str::to_string).collect::<Vec<_>>())
        .flat_map(|p| p.split(" then ").map(str::to_string).collect::<Vec<_>>())
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() == 1 {
        return one(&parts[0]);
    }
    let mut calls = vec![];
    for p in &parts {
        match one(p)? {
            Intent::Calls(c) => calls.extend(c),
            _ => return None,
        }
    }
    Some(Intent::Calls(calls))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calls(t: &str) -> Vec<(String, serde_json::Value)> {
        match route(t, &[]) {
            Some(Intent::Calls(v)) => v.into_iter().map(|c| (c.tool, c.args)).collect(),
            other => panic!("{t}: {other:?}"),
        }
    }

    #[test]
    fn hinglish_and_english_commands() {
        assert_eq!(calls("Chrome kholo"), vec![("app_open".into(), json!({ "name": "chrome" }))]);
        assert_eq!(calls("open notepad please"), vec![("app_open".into(), json!({ "name": "notepad" }))]);
        assert_eq!(calls("volume 40"), vec![("volume".into(), json!({ "level": 40 }))]);
        assert_eq!(calls("awaaz kam karo"), vec![("volume_step".into(), json!({ "delta": -10 }))]);
        assert_eq!(calls("volume thoda badhao"), vec![("volume_step".into(), json!({ "delta": 10 }))]);
        assert_eq!(calls("mute"), vec![("volume".into(), json!({ "mute": true }))]);
        assert_eq!(calls("wifi band karo"), vec![("radio".into(), json!({ "radio": "wifi", "on": false }))]);
        assert_eq!(calls("bluetooth on"), vec![("radio".into(), json!({ "radio": "bluetooth", "on": true }))]);
        assert_eq!(calls("press 5"), vec![("element_press".into(), json!({ "n": 5 }))]);
        assert_eq!(calls("5 dabao"), vec![("element_press".into(), json!({ "n": 5 }))]);
        assert_eq!(calls("chrome band karo"), vec![("app_close".into(), json!({ "name": "chrome" }))]);
        assert_eq!(calls("isko band karo"), vec![("window_close".into(), json!({ "query": "" }))]);
        assert_eq!(calls("minimize this"), vec![("window_minimize".into(), json!({ "query": "" }))]);
        assert_eq!(calls("next song"), vec![("key_press".into(), json!({ "keys": "nexttrack" }))]);
        assert_eq!(calls("brightness 70"), vec![("brightness".into(), json!({ "level": 70 }))]);
        assert_eq!(calls("open spotify and volume 30").len(), 2);
        assert_eq!(calls("Chrome kholo, aur volume thoda kam karo").len(), 2);
        // exactly what Whisper wrote for that clip
        let heard = calls("Chrome kolo, or volume thode kam karo.");
        assert_eq!(heard[0], ("app_open".into(), json!({ "name": "chrome" })));
        assert_eq!(heard[1], ("volume_step".into(), json!({ "delta": -10 })));
        assert_eq!(calls("Chrome-kolo."), vec![("app_open".into(), json!({ "name": "chrome" }))]);
    }

    #[test]
    fn special_intents_and_unknowns() {
        assert_eq!(route("wapas karo", &[]), Some(Intent::Undo));
        assert_eq!(route("error", &[]), Some(Intent::Error));
        assert_eq!(route("galat hai", &[]), Some(Intent::Error));
        assert_eq!(route("numbers dikhao", &[]), Some(Intent::ShowNumbers));
        assert_eq!(route("Kairo stop!", &["kairo stop".into()]), Some(Intent::Stop));
        assert_ne!(route("stop the music", &["kairo stop".into()]), Some(Intent::Stop));
        assert_eq!(route("ruko ruko", &["ruko ruko".into()]), Some(Intent::Stop));
        assert_eq!(route("what is the capital of France", &[]), None);
        assert_eq!(route("open chrome and search for cats", &[]), None, "half-understood goes to the brain");
        assert_eq!(yes_no("haan kar do"), Some(true));
        assert_eq!(yes_no("Go ahead."), Some(true));
        assert_eq!(yes_no("nahi"), Some(false));
        assert_eq!(yes_no("open chrome"), None);
    }
}
