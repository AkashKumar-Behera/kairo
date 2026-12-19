//! A real terminal (ConPTY on Windows) for an interactive CLI, plus a screen model (vt100) so Kairo can read what
//! the CLI shows and type into it exactly like a person at a keyboard.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

pub mod keys {
    pub const ENTER: &str = "\r";
    pub const ESC: &str = "\x1b";
    pub const F6: &str = "\x1b[17~";
    pub const F7: &str = "\x1b[18~";
    pub const CTRL_C: &str = "\x03";
    pub const UP: &str = "\x1b[A";
    pub const DOWN: &str = "\x1b[B";
    pub const TAB: &str = "\t";
    pub const BACKSPACE: &str = "\x7f";
    /// Clears the whole prompt line (Backspace does not reliably).
    pub const CLEAR_LINE: &str = "\x15";
}

pub struct Term {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    screen: Arc<Mutex<vt100::Parser>>,
    /// Bumped on every chunk of output, so callers can wait for the screen to settle.
    pub seq: Arc<std::sync::atomic::AtomicU64>,
    pub pid: Option<u32>,
}

impl Term {
    /// Start `program args` in `cwd` inside a new pseudo console of `cols` x `rows`. `on_output` sees every raw
    /// chunk (for logs); the parsed screen is always available through [`Term::screen_text`].
    pub fn spawn(
        program: &str,
        args: &[String],
        cwd: &Path,
        env: &[(String, String)],
        cols: u16,
        rows: u16,
        on_output: impl Fn(&[u8]) + Send + 'static,
    ) -> Result<Term, String> {
        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| format!("could not open a terminal: {e}"))?;
        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        cmd.cwd(cwd);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let child = pair.slave.spawn_command(cmd).map_err(|e| format!("could not start {program}: {e}"))?;
        drop(pair.slave);
        let pid = child.process_id();
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(pair.master.take_writer().map_err(|e| e.to_string())?));
        let screen = Arc::new(Mutex::new(vt100::Parser::new(rows, cols, 2000)));
        let seq = Arc::new(std::sync::atomic::AtomicU64::new(0));
        {
            let screen = screen.clone();
            let seq = seq.clone();
            let answer = writer.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let reply = {
                                let mut p = screen.lock().unwrap();
                                p.process(&buf[..n]);
                                replies(&buf[..n], p.screen().cursor_position())
                            };
                            if !reply.is_empty() {
                                let mut w = answer.lock().unwrap();
                                let _ = w.write_all(reply.as_bytes()).and_then(|_| w.flush());
                            }
                            seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            on_output(&buf[..n]);
                        }
                    }
                }
            });
        }
        Ok(Term { master: Mutex::new(pair.master), writer, child: Mutex::new(child), screen, seq, pid })
    }

    /// Send keys or text exactly as typed.
    pub fn send(&self, s: &str) -> Result<(), String> {
        let mut w = self.writer.lock().unwrap();
        w.write_all(s.as_bytes()).and_then(|_| w.flush()).map_err(|e| format!("terminal write failed: {e}"))
    }

    /// Type a line of text then Enter, with a short pause so the TUI sees the text before the Enter.
    pub fn type_line(&self, s: &str) -> Result<(), String> {
        self.send(s)?;
        std::thread::sleep(std::time::Duration::from_millis(120));
        self.send(keys::ENTER)
    }

    /// The visible screen as plain text, one line per row, trailing spaces trimmed.
    pub fn screen_text(&self) -> String {
        let p = self.screen.lock().unwrap();
        p.screen().contents()
    }

    /// Visible rows (trimmed), for line-based parsing.
    pub fn rows(&self) -> Vec<String> {
        let p = self.screen.lock().unwrap();
        let s = p.screen();
        let (_, cols) = s.size();
        s.rows(0, cols).map(|r| r.trim_end().to_string()).collect()
    }

    pub fn alternate_screen(&self) -> bool {
        self.screen.lock().unwrap().screen().alternate_screen()
    }

    /// Wait until no new output arrived for `quiet_ms`, or `max_ms` passed. Returns true if it settled.
    pub fn wait_quiet(&self, quiet_ms: u64, max_ms: u64) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let start = std::time::Instant::now();
        let mut last = self.seq.load(SeqCst);
        let mut since = std::time::Instant::now();
        while start.elapsed().as_millis() < max_ms as u128 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let now = self.seq.load(SeqCst);
            if now != last {
                last = now;
                since = std::time::Instant::now();
            } else if since.elapsed().as_millis() >= quiet_ms as u128 {
                return true;
            }
        }
        false
    }

    /// Wait until the screen contains `needle` (case-insensitive) or `max_ms` passes.
    pub fn wait_for(&self, needle: &str, max_ms: u64) -> bool {
        let n = needle.to_lowercase();
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < max_ms as u128 {
            if self.screen_text().to_lowercase().contains(&n) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
        false
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.master.lock().unwrap().resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        self.screen.lock().unwrap().screen_mut().set_size(rows, cols);
    }

    pub fn is_running(&self) -> bool {
        matches!(self.child.lock().unwrap().try_wait(), Ok(None))
    }

    pub fn kill(&self) {
        let _ = self.child.lock().unwrap().kill();
    }
}

/// Answers the questions a program asks its terminal (a real terminal would answer them; without an answer
/// ConPTY and many TUIs wait forever): cursor position, device attributes, colours.
fn replies(chunk: &[u8], cursor: (u16, u16)) -> String {
    let s = String::from_utf8_lossy(chunk);
    let mut out = String::new();
    if s.contains("\x1b[6n") {
        out.push_str(&format!("\x1b[{};{}R", cursor.0 + 1, cursor.1 + 1));
    }
    if s.contains("\x1b[c") || s.contains("\x1b[0c") {
        out.push_str("\x1b[?62;22c");
    }
    if s.contains("\x1b[>c") || s.contains("\x1b[>0c") {
        out.push_str("\x1b[>0;10;1c");
    }
    if s.contains("\x1b]10;?") {
        out.push_str("\x1b]10;rgb:e6e6/e1e1/d8d8\x1b\\");
    }
    if s.contains("\x1b]11;?") {
        out.push_str("\x1b]11;rgb:1a1a/1919/1717\x1b\\");
    }
    if false && s.contains("\x1b[?u") {
        out.push_str("\x1b[?0u");
    }
    out
}

impl Drop for Term {
    fn drop(&mut self) {
        self.kill();
    }
}

/// One slash command as the CLI lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
}

/// Parse slash-menu rows such as `> /btw                Ask a side question …` or `  /clear (new)   Clear …`.
pub fn parse_menu_rows(rows: &[String]) -> Vec<SlashCommand> {
    let mut out = vec![];
    for r in rows {
        let t = r.trim_start_matches(['>', ' ']);
        if !t.starts_with('/') {
            continue;
        }
        // the name ends at the first run of 2+ spaces
        let Some(gap) = t.find("  ") else { continue };
        let name = t[..gap].trim().to_string();
        let description = t[gap..].trim().to_string();
        if name.len() > 1 && !description.is_empty() && !name.contains(' ') || name.ends_with(')') {
            out.push(SlashCommand { name, description });
        }
    }
    out
}

impl Term {
    /// Read the CLI's own slash-command list: open the menu with "/", walk it with Down until nothing new
    /// appears, then close it with Esc. Needs an idle, empty prompt.
    pub fn read_slash_commands(&self) -> Vec<SlashCommand> {
        let mut seen: Vec<SlashCommand> = vec![];
        if self.send("/").is_err() {
            return seen;
        }
        self.wait_quiet(250, 2500);
        let mut stale = 0;
        for _ in 0..120 {
            let before = seen.len();
            for c in parse_menu_rows(&self.rows()) {
                if !seen.iter().any(|s| s.name == c.name) {
                    seen.push(c);
                }
            }
            stale = if seen.len() == before { stale + 1 } else { 0 };
            if stale >= 6 {
                break;
            }
            let _ = self.send(keys::DOWN);
            self.wait_quiet(60, 600);
        }
        let _ = self.send(keys::ESC);
        self.wait_quiet(150, 1500);
        // a leftover "/" in the prompt would turn the next message into a command
        let _ = self.send(keys::CLEAR_LINE);
        self.wait_quiet(100, 800);
        seen
    }
}
