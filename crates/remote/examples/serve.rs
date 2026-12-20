//! Test server: `cargo run -p kairo-remote --example serve` and open the printed link. Typed messages come back as
//! Kairo replies, so the page can be checked without the app.
use std::sync::{Arc, OnceLock};

static R: OnceLock<kairo_remote::Remote> = OnceLock::new();

fn main() {
    let token = std::env::var("KAIRO_REMOTE_TOKEN").unwrap_or_else(|_| kairo_remote::new_token());
    let r = kairo_remote::Remote::start(kairo_remote::Config {
        port: kairo_remote::DEFAULT_PORT,
        token,
        on_text: Arc::new(|text: String| {
            if let Some(r) = R.get() {
                r.send(&serde_json::json!({ "type": "transcript", "utt": 1, "text": text, "stable": "", "is_final": true }));
                r.send(&serde_json::json!({ "type": "reply", "text": format!("(test) heard: {text}"), "ok": true, "seconds": 0.1 }));
            }
        }),
    })
    .expect("start");
    for l in &r.links {
        println!("{l}");
    }
    let _ = R.set(r);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        eprintln!("viewers: {}", R.get().map(|r| r.viewers()).unwrap_or(0));
    }
}
