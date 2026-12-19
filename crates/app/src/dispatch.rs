//! Splits one spoken request into parts that can run at the same time on different agents (one per signed-in
//! account). Only "and" / "aur" separate independent parts; "then" / "phir" / "uske baad" keep an order, so those
//! stay together on one agent. Parts that act on the screen in front ("type", "click", "isme") also stay together:
//! there is only one mouse, keyboard and focus.

/// Words that tie a part to the screen or to the part before it.
const SCREEN: &[&str] = &[
    "type", "likho", "click", "press", "dabao", "scroll", "select", "isme", "usme", "wahan", "yahan", "isko", "usko", "it", "there",
    "this", "that", "phir", "then", "baad", "uske", "same",
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The parts of `text`, in order. One part = nothing to split.
pub fn split(text: &str) -> Vec<String> {
    let t = format!(" {} ", text.trim().trim_end_matches(['.', '!', '?']));
    let mut parts: Vec<String> = vec![t];
    for sep in [" and also ", " and ", " aur ", " also ", ", "] {
        parts = parts.into_iter().flat_map(|p| p.split(sep).map(str::to_string).collect::<Vec<_>>()).collect();
    }
    let parts: Vec<String> = parts.into_iter().map(|p| p.trim().to_string()).filter(|p| words(p).len() >= 2).collect();
    if parts.len() < 2 {
        return vec![text.trim().to_string()];
    }
    // a part that depends on the screen or the previous part joins the previous one
    let mut out: Vec<String> = vec![];
    for p in parts {
        let w = words(&p);
        if !out.is_empty() && w.iter().any(|x| SCREEN.contains(&x.as_str())) {
            let last = out.last_mut().unwrap();
            last.push_str(" and ");
            last.push_str(&p);
        } else {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_only_independent_parts() {
        assert_eq!(split("find my resume pdf and tell me tomorrow's weather"), vec!["find my resume pdf", "tell me tomorrow's weather"]);
        assert_eq!(split("open chrome then search for cats").len(), 1);
        assert_eq!(split("open notepad and type hello"), vec!["open notepad and type hello"]);
        assert_eq!(split("what is rust"), vec!["what is rust"]);
        assert_eq!(split("summarise my downloads folder aur cricket score batao aur ek joke sunao").len(), 3);
    }
}
