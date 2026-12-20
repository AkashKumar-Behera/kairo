//! Kairo Remote (Phase 3.75): a small web server on the laptop, reachable only over the owner's Tailscale network
//! (and from the laptop itself). A browser (Mac, iPad, another PC) gets one page with Kairo's chat and the laptop's
//! live screen. The screen goes over WebRTC as H.264; chat, taps and keys go over one WebSocket.
//!
//! Safety: the server listens only on Tailscale addresses (100.64.0.0/10) and 127.0.0.1, and every WebSocket must
//! first send the pairing token (kept in Kairo's settings, shown in Settings → Remote). Without it nothing is
//! answered. The page itself carries no secrets; the token travels in the link's `#` part, which browsers never
//! send to the server in the request line.

mod screen;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::{Html, IntoResponse};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::{broadcast, mpsc, oneshot};

pub const DEFAULT_PORT: u16 = 7790;
const PAGE: &str = include_str!("page.html");

/// What a remote viewer asked Kairo to do (the app decides how).
pub type OnText = Arc<dyn Fn(String) + Send + Sync>;

pub struct Config {
    pub port: u16,
    pub token: String,
    /// Typed messages from the remote page ("open chrome") go here, like the chat box in the app.
    pub on_text: OnText,
}

/// A running server. Dropping it (or [`Remote::stop`]) shuts it down.
pub struct Remote {
    events: broadcast::Sender<String>,
    shutdown: Option<oneshot::Sender<()>>,
    viewers: Arc<AtomicUsize>,
    /// Links that open the page (Tailscale first), token included.
    pub links: Vec<String>,
}

impl Remote {
    pub fn start(cfg: Config) -> Result<Remote, String> {
        if cfg.token.len() < 16 {
            return Err("the remote token is too short".into());
        }
        let mut ips: Vec<IpAddr> = tailscale_addresses().into_iter().map(IpAddr::V4).collect();
        ips.push(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let (events, _) = broadcast::channel::<String>(256);
        let viewers = Arc::new(AtomicUsize::new(0));
        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<Vec<IpAddr>, String>>();
        let shared = Arc::new(Shared { token: cfg.token.clone(), on_text: cfg.on_text, events: events.clone(), viewers: viewers.clone() });
        let port = cfg.port;
        std::thread::Builder::new()
            .name("kairo-remote".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                rt.block_on(async move {
                    let mut bound = Vec::new();
                    let mut tasks = Vec::new();
                    for ip in ips {
                        let listener = match tokio::net::TcpListener::bind(SocketAddr::new(ip, port)).await {
                            Ok(l) => l,
                            Err(_) => continue,
                        };
                        bound.push(ip);
                        let app = axum::Router::new()
                            .route("/", get(page))
                            .route("/ws", get(ws))
                            .with_state(Conn { shared: shared.clone(), local_ip: ip });
                        tasks.push(tokio::spawn(async move {
                            let _ = axum::serve(listener, app).await;
                        }));
                    }
                    if bound.is_empty() {
                        let _ = ready_tx.send(Err(format!("port {port} is busy")));
                        return;
                    }
                    let _ = ready_tx.send(Ok(bound));
                    let _ = stop_rx.await;
                    for t in tasks {
                        t.abort();
                    }
                });
            })
            .map_err(|e| e.to_string())?;
        let bound = ready_rx.recv_timeout(std::time::Duration::from_secs(5)).map_err(|_| "the remote server did not start".to_string())??;
        let links = bound.iter().map(|ip| format!("http://{ip}:{port}/#t={}", cfg.token)).collect();
        Ok(Remote { events, shutdown: Some(stop_tx), viewers, links })
    }

    /// Sends one of Kairo's UI events (as JSON) to every connected page.
    pub fn send(&self, event: &Value) {
        if self.viewers.load(Ordering::Relaxed) > 0 {
            let _ = self.events.send(json!({ "t": "event", "e": event }).to_string());
        }
    }

    pub fn viewers(&self) -> usize {
        self.viewers.load(Ordering::Relaxed)
    }

    pub fn stop(mut self) {
        if let Some(s) = self.shutdown.take() {
            let _ = s.send(());
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        if let Some(s) = self.shutdown.take() {
            let _ = s.send(());
        }
    }
}

/// A new random pairing token (32 hex characters).
pub fn new_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("random numbers");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// This laptop's Tailscale IPv4 addresses (100.64.0.0/10).
pub fn tailscale_addresses() -> Vec<Ipv4Addr> {
    let mut v: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(a) if is_tailscale(a) => Some(a),
            _ => None,
        })
        .collect();
    v.dedup();
    v
}

fn is_tailscale(a: Ipv4Addr) -> bool {
    let o = a.octets();
    o[0] == 100 && (64..128).contains(&o[1])
}

struct Shared {
    token: String,
    on_text: OnText,
    events: broadcast::Sender<String>,
    viewers: Arc<AtomicUsize>,
}

#[derive(Clone)]
struct Conn {
    shared: Arc<Shared>,
    local_ip: IpAddr,
}

async fn page() -> impl IntoResponse {
    ([("cache-control", "no-store"), ("x-frame-options", "DENY")], Html(PAGE))
}

async fn ws(State(c): State<Conn>, up: WebSocketUpgrade) -> impl IntoResponse {
    up.max_message_size(256 * 1024).on_upgrade(move |s| session(s, c))
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn session(socket: WebSocket, c: Conn) {
    let (mut tx, mut rx) = socket.split();
    // the first message must be the token, within 10 s
    let first = tokio::time::timeout(std::time::Duration::from_secs(10), rx.next()).await;
    let ok = matches!(&first, Ok(Some(Ok(Message::Text(t)))) if {
        let v: Value = serde_json::from_str(t).unwrap_or_default();
        v["t"] == "hello" && same(v["token"].as_str().unwrap_or(""), &c.shared.token)
    });
    if !ok {
        let _ = tx.send(Message::Text(json!({ "t": "denied" }).to_string().into())).await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        return;
    }
    c.shared.viewers.fetch_add(1, Ordering::Relaxed);
    let (out_tx, mut out_rx) = mpsc::channel::<String>(64);
    let _ = out_tx.send(json!({ "t": "ok", "screen": screen::available() }).to_string()).await;
    let mut events = c.shared.events.subscribe();
    let writer = tokio::spawn(async move {
        loop {
            let msg = tokio::select! {
                m = out_rx.recv() => match m { Some(m) => m, None => break },
                e = events.recv() => match e {
                    Ok(e) => e,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                },
            };
            if tx.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });
    let mut stream: Option<screen::Stream> = None;
    let mut display = screen::default_display();
    while let Some(Ok(m)) = rx.next().await {
        let Message::Text(t) = m else { continue };
        let v: Value = serde_json::from_str(&t).unwrap_or_default();
        match v["t"].as_str().unwrap_or("") {
            "send" => {
                let text = v["text"].as_str().unwrap_or("").trim().to_string();
                if !text.is_empty() {
                    let f = c.shared.on_text.clone();
                    std::thread::spawn(move || f(text));
                }
            }
            "offer" => {
                if let Some(old) = stream.take() {
                    old.stop().await;
                }
                let count = screen::displays().len().max(1);
                if let Some(n) = v["display"].as_u64() {
                    display = n as usize % count;
                }
                match screen::Stream::answer(v["sdp"].clone(), c.local_ip, display, out_tx.clone()).await {
                    Ok((s, answer)) => {
                        stream = Some(s);
                        let _ = out_tx.send(json!({ "t": "answer", "sdp": answer, "display": display, "displays": count }).to_string()).await;
                    }
                    Err(e) => {
                        let _ = out_tx.send(json!({ "t": "error", "text": format!("screen: {e}") }).to_string()).await;
                    }
                }
            }
            "click" | "scroll" | "key" | "type" | "move" | "drag" => {
                let v2 = v.clone();
                let r = tokio::task::spawn_blocking(move || screen::input(&v2)).await.unwrap_or_else(|e| Err(e.to_string()));
                if let Err(e) = r {
                    let _ = out_tx.send(json!({ "t": "error", "text": e }).to_string()).await;
                }
            }
            _ => {}
        }
    }
    if let Some(s) = stream.take() {
        s.stop().await;
    }
    writer.abort();
    c.shared.viewers.fetch_sub(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_hex() {
        let a = new_token();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, new_token());
    }

    #[test]
    fn only_tailscale_range_counts() {
        assert!(is_tailscale(Ipv4Addr::new(100, 108, 52, 29)));
        assert!(is_tailscale(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_tailscale(Ipv4Addr::new(192, 168, 1, 5)));
    }

    #[test]
    fn token_compare() {
        assert!(same("abcd", "abcd"));
        assert!(!same("abcd", "abce"));
        assert!(!same("abc", "abcd"));
    }
}
