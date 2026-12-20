//! Words local Whisper often mishears, fixed before anything acts on the sentence ("Cairo stop" must still stop).
//! Built-in list plus the owner's `memory/corrections.md` (`- heard -> meant`, one per line).

/// Always replaced (whole words, any case).
const ALWAYS: &[(&str, &str)] = &[
    ("cairo", "Kairo"),
    ("kyro", "Kairo"),
    ("kayro", "Kairo"),
    ("kaayro", "Kairo"),
    ("kairos", "Kairo"),
    ("khairo", "Kairo"),
    ("chiro", "Kairo"),
    ("kiro", "Kairo"),
    ("kaido", "Kairo"),
    ("crome", "Chrome"),
    ("krome", "Chrome"),
    ("kolo", "kholo"),
    ("colo", "kholo"),
    ("kholdo", "khol do"),
    ("you tube", "YouTube"),
    ("insta gram", "Instagram"),
    ("whats app", "WhatsApp"),
];

/// Replaced only in a short request about Kairo itself ("show users" → "show usage"), never inside dictation.
const USAGE: &[&str] = &["uses", "users", "usages", "uses's", "youses", "yusage"];
const USAGE_CONTEXT: &[&str] = &["show", "dikhao", "dikha", "check", "kitna", "kitni", "batao", "limit", "my", "mera", "meri", "slash", "kairo", "kya", "hai", "left", "remaining"];

fn word_eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Replaces whole-word (or whole-phrase) matches of `from`, keeping the punctuation around them.
fn replace_words(text: &str, from: &str, to: &str) -> String {
    let fw: Vec<&str> = from.split(' ').collect();
    let toks: Vec<&str> = text.split(' ').collect();
    let bare = |t: &str| t.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_string();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if i + fw.len() <= toks.len() && fw.iter().enumerate().all(|(k, f)| word_eq(&bare(toks[i + k]), f)) {
            let first = toks[i];
            let last = toks[i + fw.len() - 1];
            let lead: String = first.chars().take_while(|c| !c.is_alphanumeric()).collect();
            let tail: String = last.chars().rev().take_while(|c| !c.is_alphanumeric()).collect::<Vec<_>>().into_iter().rev().collect();
            out.push(format!("{lead}{to}{tail}"));
            i += fw.len();
        } else {
            out.push(toks[i].to_string());
            i += 1;
        }
    }
    out.join(" ")
}

/// `- heard -> meant` lines.
pub fn parse(md: &str) -> Vec<(String, String)> {
    md.lines()
        .filter_map(|l| {
            let l = l.trim().trim_start_matches(['-', '*']).trim();
            let (a, b) = l.split_once("->")?;
            let (a, b) = (a.trim().to_lowercase(), b.trim().to_string());
            (!a.is_empty() && !b.is_empty() && !a.starts_with("<!--")).then_some((a, b))
        })
        .collect()
}

/// Fixes the heard text. `owner` = the owner's own corrections (they win and run first).
pub fn fix(text: &str, owner: &[(String, String)]) -> String {
    let mut t = text.to_string();
    for (a, b) in owner {
        t = replace_words(&t, a, b);
    }
    for (a, b) in ALWAYS {
        t = replace_words(&t, a, b);
    }
    let low: Vec<String> = t.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).map(str::to_string).collect();
    let dictation = low.first().is_some_and(|w| ["type", "likho", "write"].contains(&w.as_str()));
    if !dictation && low.len() <= 6 && (low.len() <= 2 || low.iter().any(|w| USAGE_CONTEXT.contains(&w.as_str()))) {
        for u in USAGE {
            t = replace_words(&t, u, "usage");
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixes_names_and_usage_but_not_dictation() {
        assert_eq!(fix("Cairo stop!", &[]), "Kairo stop!");
        assert_eq!(fix("hey kyro, crome kolo", &[]), "hey Kairo, Chrome kholo");
        assert_eq!(fix("show my users", &[]), "show my usage");
        assert_eq!(fix("Uses dikhao.", &[]), "usage dikhao.");
        assert_eq!(fix("type the users list is ready", &[]), "type the users list is ready");
        assert_eq!(fix("how many users visited the website last month", &[]), "how many users visited the website last month");
        let mine = parse("<!-- heard -> meant -->\n- akaash -> Akash\n");
        assert_eq!(fix("open akaash folder", &mine), "open Akash folder");
    }
}
