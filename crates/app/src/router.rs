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
    /// "usage" / "usage dikhao" / "limit kitna bacha hai": the account's limits as bars.
    Usage,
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
    if t == "usage" || t == "/usage" || (ws.len() <= 5 && has(&ws, &["usage", "limit", "limits", "quota"]) && has(&ws, &["show", "dikhao", "dikha", "check", "kitna", "kitni", "batao", "bacha", "bachi", "left", "remaining", "mera", "meri", "my"])) {
        return Some(Intent::Usage);
    }
    if (has(&ws, &["numbers", "number", "numbering"]) && has(&ws, &["show", "dikhao", "dikha"])) || t == "numbers" {
        return Some(Intent::ShowNumbers);
    }

    // ---- close everything
    if matches!(t, "close all apps" | "close all" | "close everything" | "sab band karo" | "sab apps band karo" | "saare apps band karo" | "sare apps band karo" | "sab kuch band karo" | "all apps band karo" | "close all windows") {
        return Some(Intent::Calls(vec![c("app_close_all", json!({}))]));
    }
    // ---- keys said on their own
    match t {
        "enter" | "press enter" | "enter dabao" | "enter karo" | "enter press karo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "enter" }))])),
        "back" | "go back" | "peeche jao" | "wapas jao" | "back jao" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "alt+left" }))])),
        "new tab" | "naya tab" | "new tab kholo" | "naya tab kholo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "ctrl+t" }))])),
        "close tab" | "tab band karo" | "ye tab band karo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "ctrl+w" }))])),
        "refresh" | "reload" | "refresh karo" | "reload karo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "f5" }))])),
        "copy" | "copy karo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "ctrl+c" }))])),
        "paste" | "paste karo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "ctrl+v" }))])),
        "select all" | "sab select karo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "ctrl+a" }))])),
        "save" | "save karo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "ctrl+s" }))])),
        "full screen" | "fullscreen" | "full screen karo" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "f11" }))])),
        "desktop" | "show desktop" | "desktop dikhao" | "sab minimize karo" | "minimize all" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "win+d" }))])),
        "screenshot" | "screenshot lo" | "take screenshot" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "win+shift+s" }))])),
        "lock" | "lock karo" | "laptop lock karo" | "lock screen" => return Some(Intent::Calls(vec![c("key_press", json!({ "keys": "win+l" }))])),
        _ => {}
    }
    if let Some(i) = search(t) {
        return Some(i);
    }
    if let Some(i) = ordinal(&ws) {
        return Some(i);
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

/// "type hello world" / "likho kal milte hain" / "hello world type karo": the owner's own words, typed as said
/// (case and punctuation kept). Never used for passwords: the owner types those.
fn typing(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches(['.', '!']);
    let low = t.to_lowercase();
    for p in ["type ", "likho ", "likh do ", "write ", "type karo "] {
        if low.starts_with(p) && t.len() > p.len() {
            return Some(t[p.len()..].trim().to_string());
        }
    }
    for p in [" type karo", " type kar do", " likho", " likh do"] {
        if low.ends_with(p) && t.len() > p.len() {
            return Some(t[..t.len() - p.len()].trim().to_string());
        }
    }
    None
}

/// Search URL for a site name, `{}` = the query.
fn search_url(site: &str) -> Option<&'static str> {
    Some(match site {
        "youtube" | "you tube" | "yt" => "https://www.youtube.com/results?search_query={}",
        "google" | "" => "https://www.google.com/search?q={}",
        "amazon" => "https://www.amazon.in/s?k={}",
        "flipkart" => "https://www.flipkart.com/search?q={}",
        "wikipedia" | "wiki" => "https://en.wikipedia.org/w/index.php?search={}",
        "github" => "https://github.com/search?q={}",
        "maps" | "google maps" | "map" => "https://www.google.com/maps/search/{}",
        "spotify" => "https://open.spotify.com/search/{}",
        "reddit" => "https://www.reddit.com/search/?q={}",
        "myntra" => "https://www.myntra.com/{}",
        "stackoverflow" | "stack overflow" => "https://stackoverflow.com/search?q={}",
        "images" | "image" | "photos" => "https://www.google.com/search?tbm=isch&q={}",
        "news" => "https://news.google.com/search?q={}",
        _ => return None,
    })
}

fn encode(q: &str) -> String {
    q.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// "youtube pe lofi search karo", "search lofi on youtube", "google karo weather delhi", "amazon par headphones dhundo".
fn search(t: &str) -> Option<Intent> {
    let ws: Vec<&str> = t.split(' ').collect();
    let verbs = ["search", "dhundo", "dhoondo", "khojo", "sarch"];
    let mut v: Vec<&str> = ws.clone();
    while v.last().is_some_and(|w| ["karo", "kar", "do", "kardo", "please"].contains(w)) {
        v.pop();
    }
    let (site, query): (String, String) = if v.first().is_some_and(|w| verbs.contains(w)) {
        // search [for] X [on|in|pe Y]
        let mut rest = &v[1..];
        if rest.first() == Some(&"for") {
            rest = &rest[1..];
        }
        match rest.iter().rposition(|w| ["on", "in", "pe", "par", "per"].contains(w)) {
            Some(i) if i + 1 < rest.len() && search_url(&rest[i + 1..].join(" ")).is_some() => (rest[i + 1..].join(" "), rest[..i].join(" ")),
            _ => (String::new(), rest.join(" ")),
        }
    } else if v.last().is_some_and(|w| verbs.contains(w)) {
        // [Y pe] X search (karo)
        let body = &v[..v.len() - 1];
        match body.iter().position(|w| ["pe", "par", "per", "mein", "me"].contains(w)) {
            Some(i) if i > 0 && search_url(&body[..i].join(" ")).is_some() => (body[..i].join(" "), body[i + 1..].join(" ")),
            _ => (String::new(), body.join(" ")),
        }
    } else if v.len() >= 2 && ["google", "youtube"].contains(&v[0]) && !["kholo", "open", "kolo", "khol"].iter().any(|o| v.contains(o)) {
        // "google weather delhi" / "youtube lofi songs"
        (v[0].to_string(), v[1..].join(" ").trim_start_matches("karo ").to_string())
    } else {
        return None;
    };
    let query = query.trim().to_string();
    if query.is_empty() {
        return None;
    }
    let url = search_url(&site)?.replace("{}", &encode(&query));
    Some(Intent::Calls(vec![c("site_open", json!({ "target": url }))]))
}

/// "pehla video chalao", "click the second link", "teesra result kholo", "play first video".
fn ordinal(ws: &[&str]) -> Option<Intent> {
    const ORD: &[(&[&str], i64)] = &[
        (&["first", "pehla", "pehli", "pahla", "pahli", "1st"], 1),
        (&["second", "doosra", "dusra", "doosri", "dusri", "2nd"], 2),
        (&["third", "teesra", "tisra", "teesri", "tisri", "3rd"], 3),
        (&["fourth", "chautha", "chauthi", "4th"], 4),
        (&["fifth", "paanchva", "panchva", "panchvi", "5th"], 5),
        (&["last", "aakhri", "akhri"], -1),
    ];
    let nth = ORD.iter().find(|(w, _)| has(ws, w)).map(|(_, n)| *n)?;
    let what = if has(ws, &["video", "videos", "vdo"]) {
        "video"
    } else if has(ws, &["link", "result", "results", "song", "gaana", "post", "article"]) {
        "link"
    } else if has(ws, &["button"]) {
        "button"
    } else if has(ws, &["tab"]) {
        "tab"
    } else {
        return None;
    };
    if ws.len() > 6 || nth < 1 {
        return None;
    }
    Some(Intent::Calls(vec![c("element_pick", json!({ "what": what, "nth": nth }))]))
}

/// Understands the whole sentence or nothing. "and" / "aur" / "phir" / "then" join several commands.
pub fn route(text: &str, stop_words: &[String]) -> Option<Intent> {
    if is_stop(text, stop_words) {
        return Some(Intent::Stop);
    }
    if let Some(words) = typing(text) {
        return Some(Intent::Calls(vec![c("type_text", json!({ "text": words }))]));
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
    fn typing_search_and_ordinals() {
        assert_eq!(calls("type Hello World, kal milte hain"), vec![("type_text".into(), json!({ "text": "Hello World, kal milte hain" }))]);
        assert_eq!(calls("Kal milte hain type karo."), vec![("type_text".into(), json!({ "text": "Kal milte hain" }))]);
        assert_eq!(calls("youtube pe lofi songs search karo"), vec![("site_open".into(), json!({ "target": "https://www.youtube.com/results?search_query=lofi+songs" }))]);
        assert_eq!(calls("search rust tutorial on youtube"), vec![("site_open".into(), json!({ "target": "https://www.youtube.com/results?search_query=rust+tutorial" }))]);
        assert_eq!(calls("weather delhi search karo"), vec![("site_open".into(), json!({ "target": "https://www.google.com/search?q=weather+delhi" }))]);
        assert_eq!(calls("google weather in delhi"), vec![("site_open".into(), json!({ "target": "https://www.google.com/search?q=weather+in+delhi" }))]);
        assert_eq!(calls("amazon par headphones dhundo"), vec![("site_open".into(), json!({ "target": "https://www.amazon.in/s?k=headphones" }))]);
        assert_eq!(calls("pehla video chalao"), vec![("element_pick".into(), json!({ "what": "video", "nth": 1 }))]);
        assert_eq!(calls("click the second link"), vec![("element_pick".into(), json!({ "what": "link", "nth": 2 }))]);
        assert_eq!(calls("enter dabao"), vec![("key_press".into(), json!({ "keys": "enter" }))]);
        assert_eq!(calls("new tab"), vec![("key_press".into(), json!({ "keys": "ctrl+t" }))]);
        assert_eq!(calls("sab apps band karo"), vec![("app_close_all".into(), json!({}))]);
        assert!(route("google kholo", &[]).is_some_and(|i| matches!(i, Intent::Calls(ref v) if v[0].tool == "app_open")));
    }

    #[test]
    fn special_intents_and_unknowns() {
        assert_eq!(route("wapas karo", &[]), Some(Intent::Undo));
        assert_eq!(route("error", &[]), Some(Intent::Error));
        assert_eq!(route("galat hai", &[]), Some(Intent::Error));
        assert_eq!(route("numbers dikhao", &[]), Some(Intent::ShowNumbers));
        assert_eq!(route("usage dikhao", &[]), Some(Intent::Usage));
        assert_eq!(route("mera limit kitna bacha hai", &[]), Some(Intent::Usage));
        assert_eq!(route("Kairo stop!", &["kairo stop".into()]), Some(Intent::Stop));
        assert_ne!(route("stop the music", &["kairo stop".into()]), Some(Intent::Stop));
        assert_eq!(route("ruko ruko", &["ruko ruko".into()]), Some(Intent::Stop));
        assert_eq!(route("what is the capital of France", &[]), None);
        // both halves are understood now: open Chrome, then a Google search, no brain
        assert_eq!(calls("open chrome and search for cats").len(), 2);
        assert_eq!(route("open chrome and tell me a joke about cats", &[]), None, "half-understood goes to the brain");
        assert_eq!(yes_no("haan kar do"), Some(true));
        assert_eq!(yes_no("Go ahead."), Some(true));
        assert_eq!(yes_no("nahi"), Some(false));
        assert_eq!(yes_no("open chrome"), None);
    }
}
