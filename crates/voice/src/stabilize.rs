//! Turns a stream of changing partial transcripts into a prefix that no longer changes ("local agreement"):
//! the words two hypotheses in a row agree on are stable. The stable part only grows within one utterance.

use std::fmt::Write;

#[derive(Debug, Default, Clone)]
pub struct Stabilizer {
    last: Vec<String>,
    stable: Vec<String>,
}

fn norm(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

impl Stabilizer {
    pub fn reset(&mut self) {
        self.last.clear();
        self.stable.clear();
    }

    /// Feed the newest partial; returns the stable text when it grew.
    pub fn push(&mut self, partial: &str) -> Option<String> {
        let words: Vec<String> = partial.split_whitespace().map(str::to_string).collect();
        let agree = self.last.iter().zip(&words).take_while(|(a, b)| norm(a) == norm(b)).count();
        self.last = words;
        if agree > self.stable.len() {
            self.stable = self.last[..agree].to_vec();
            return Some(self.stable_text());
        }
        None
    }

    pub fn stable_text(&self) -> String {
        let mut s = String::new();
        for (i, w) in self.stable.iter().enumerate() {
            if i > 0 {
                s.push(' ');
            }
            let _ = write!(s, "{w}");
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_only_on_agreement() {
        let mut s = Stabilizer::default();
        assert_eq!(s.push("open"), None);
        assert_eq!(s.push("open chrome"), Some("open".into()));
        assert_eq!(s.push("Open Chrome and"), Some("Open Chrome".into()));
        // a revision of the tail does not shrink what is already stable
        assert_eq!(s.push("open chrome then"), None);
        assert_eq!(s.stable_text(), "Open Chrome");
        s.reset();
        assert_eq!(s.stable_text(), "");
    }
}
