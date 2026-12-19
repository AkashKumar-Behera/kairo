//! Kairo brain: one long-lived Antigravity CLI (`agy`) process per session.
//!
//! When a session starts, Kairo spawns `agy` in print mode with stream-json in and out, inside the Kairo folder (so
//! it reads AGENTS.md, skills/ and `.agents/mcp_config.json`), and sends a short priming turn. The process stays warm
//! for the whole session, so each spoken command is one NDJSON line on stdin instead of a ~10 s cold start.
//!
//! Wire format (found by probing agy):
//!   in : {"event":"user","message":{"role":"user","content":"..."}}
//!   out: {"event":"init",...} · {"event":"step_update","step_update":{step_type,state,text_delta,tool_name,tool_info}}
//!        · {"event":"result","result":{status,response,duration_seconds}}

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrainConfig {
    /// The CLI to run.
    pub cli: String,
    /// Model id as `agy models` lists it.
    pub model: String,
    /// Reasoning effort (`agy --effort`).
    pub effort: String,
    /// Kairo's own agy profile folder (used as USERPROFILE/HOME). agy then loads only this folder's MCP servers,
    /// not the owner's ~35 global ones, and stays signed in. None = the owner's normal profile.
    pub home: Option<std::path::PathBuf>,
    /// Extra environment for agy and the MCP servers it starts (control pipe, stop event, …).
    pub env: Vec<(String, String)>,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self { cli: "agy".into(), model: "gemini-helium-low".into(), effort: "low".into(), home: None, env: vec![] }
    }
}

/// Settings for Kairo's own agy profile: the local MCPs may run without permission prompts (a prompt would block
/// the hidden terminal), and the Kairo folder is trusted.
pub fn profile_settings(workspace: &Path) -> Value {
    json!({
        "permissions": { "allow": ["mcp(kairo-laptop/*)", "mcp(playwright/*)"] },
        "trustedWorkspaces": [workspace.to_string_lossy()],
        "showTips": false,
        "showFeedbackSurvey": false,
        "verbosity": "low"
    })
}

/// Creates (or refreshes) Kairo's agy profile folder and returns it.
pub fn prepare_profile(home: &Path, workspace: &Path) -> Result<std::path::PathBuf, String> {
    let dir = home.join(".gemini").join("antigravity-cli");
    std::fs::create_dir_all(&dir).map_err(|e| format!("agy profile: {e}"))?;
    let file = dir.join("settings.json");
    let mut cur: Value = std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(json!({}));
    let want = profile_settings(workspace);
    for (k, v) in want.as_object().unwrap() {
        cur[k] = v.clone();
    }
    std::fs::write(&file, serde_json::to_string_pretty(&cur).unwrap()).map_err(|e| format!("agy profile: {e}"))?;
    // A fresh profile makes interactive agy stop at its first-run screens (colour scheme, Terms), so the hidden
    // terminal never reaches its prompt. Copy the owner's own finished first-run state from their real profile:
    // Kairo never accepts anything itself, it only reuses what the owner already chose.
    if let Ok(real) = std::env::var("USERPROFILE") {
        copy_onboarding(&Path::new(&real).join(".gemini").join("antigravity-cli").join("cache"), &dir.join("cache"));
    }
    Ok(home.to_path_buf())
}

/// Copies `onboarding.json` and `nux_state.json` from `from` to `to`, only when `from` says onboarding is complete.
pub fn copy_onboarding(from: &Path, to: &Path) -> bool {
    let done = std::fs::read_to_string(from.join("onboarding.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .is_some_and(|v| v["onboardingComplete"] == json!(true));
    if !done || from == to {
        return false;
    }
    let _ = std::fs::create_dir_all(to);
    for f in ["onboarding.json", "nux_state.json"] {
        if let Ok(b) = std::fs::read(from.join(f)) {
            let _ = std::fs::write(to.join(f), b);
        }
    }
    true
}

/// Environment for an agy process using `cfg` (profile folder + Kairo's variables).
pub fn agy_env(cfg: &BrainConfig, cwd: &Path) -> Vec<(String, String)> {
    let mut env = vec![("KAIRO_HOME".to_string(), cwd.to_string_lossy().to_string())];
    if let Some(h) = &cfg.home {
        let h = h.to_string_lossy().to_string();
        // the MCP servers agy starts put these back, so what they open sees the owner's real profile
        env.push(("KAIRO_REAL_USERPROFILE".into(), std::env::var("USERPROFILE").unwrap_or_default()));
        env.push(("KAIRO_REAL_HOME".into(), std::env::var("HOME").unwrap_or_default()));
        env.push(("USERPROFILE".into(), h.clone()));
        env.push(("HOME".into(), h));
    }
    env.extend(cfg.env.iter().cloned());
    env
}

impl BrainConfig {
    /// Arguments for the pre-warmed process: one turn per NDJSON line on stdin, events back as NDJSON on stdout.
    /// `--print=` (empty prompt) must come last: a bare `--print` would swallow the next flag as its prompt.
    pub fn warm_args(&self) -> Vec<String> {
        [
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--model",
            &self.model,
            "--effort",
            &self.effort,
        ]
        .iter()
        .map(|s| s.to_string())
        .chain(self.home.is_some().then(|| "--no-server".to_string()))
        .chain(std::iter::once("--print=".to_string()))
        .collect()
    }

    /// Arguments for the interactive CLI (the hidden terminal in Standard mode).
    pub fn interactive_args(&self) -> Vec<String> {
        let mut a: Vec<String> = ["--model", &self.model, "--effort", &self.effort].iter().map(|s| s.to_string()).collect();
        if self.home.is_some() {
            a.push("--no-server".into());
        }
        a
    }
}

/// One user turn as agy's stream-json input expects it.
pub fn user_line(text: &str) -> String {
    json!({ "event": "user", "message": { "role": "user", "content": text } }).to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrainEvent {
    /// The process is up and has its tools.
    Ready { model: String },
    /// The model is thinking / writing.
    Thinking,
    /// Streaming answer text.
    Text { delta: String },
    /// A tool started (`done: false`) or finished (`done: true`).
    Tool { name: String, done: bool, output: Option<String> },
    /// A turn finished.
    TurnDone { ok: bool, response: String, seconds: f64 },
    /// stderr line or protocol problem.
    Warning { message: String },
    /// The process ended.
    Exited,
}

/// Human name of a tool call: MCP calls show as `server · tool`.
fn tool_name(su: &Value) -> String {
    let info = &su["tool_info"];
    let p = &info["parameters"];
    if let (Some(s), Some(t)) = (p["ServerName"].as_str(), p["ToolName"].as_str()) {
        return format!("{s} · {t}");
    }
    su["tool_name"].as_str().or(info["name"].as_str()).unwrap_or("tool").to_string()
}

/// Maps one stdout line to events. Unknown lines map to nothing.
pub fn parse_line(line: &str) -> Vec<BrainEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { return vec![] };
    match v["event"].as_str() {
        Some("init") => vec![BrainEvent::Ready { model: v["init"]["model"].as_str().unwrap_or("").to_string() }],
        Some("step_update") => {
            let su = &v["step_update"];
            let done = su["state"].as_str() == Some("DONE");
            match su["step_type"].as_str() {
                Some("agent_response") => match su["text_delta"].as_str() {
                    Some(d) if !d.is_empty() => vec![BrainEvent::Text { delta: d.to_string() }],
                    _ if !done => vec![BrainEvent::Thinking],
                    _ => vec![],
                },
                Some("tool") => vec![BrainEvent::Tool {
                    name: tool_name(su),
                    done,
                    output: su["tool_info"]["output"].as_str().map(|s| s.chars().take(500).collect()),
                }],
                Some("user_input") if done => vec![BrainEvent::Thinking],
                _ => vec![],
            }
        }
        Some("result") => {
            let r = &v["result"];
            vec![BrainEvent::TurnDone {
                ok: r["status"].as_str() == Some("SUCCESS"),
                response: r["response"].as_str().unwrap_or("").trim().to_string(),
                seconds: r["duration_seconds"].as_f64().unwrap_or(0.0),
            }]
        }
        _ => vec![],
    }
}

pub struct Brain {
    child: Child,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    readers: Vec<JoinHandle<()>>,
}

impl Brain {
    /// Spawns the warm process in `cwd` and returns at once; `Ready` arrives when agy has started.
    pub fn start(cfg: &BrainConfig, cwd: &Path, on_event: impl Fn(BrainEvent) + Send + Sync + 'static) -> Result<Self, String> {
        let mut cmd = Command::new(&cfg.cli);
        cmd.args(cfg.warm_args()).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (k, v) in agy_env(cfg, cwd) {
            cmd.env(k, v);
        }
        hide(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| format!("could not start {}: {e}", cfg.cli))?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let stdin = Arc::new(Mutex::new(child.stdin.take()));
        let on_event = Arc::new(on_event);
        let ev = on_event.clone();
        let out = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                for e in parse_line(&line) {
                    ev(e);
                }
            }
            ev(BrainEvent::Exited);
        });
        let ev = on_event.clone();
        let err = std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    ev(BrainEvent::Warning { message: line });
                }
            }
        });
        Ok(Self { child, stdin, readers: vec![out, err] })
    }

    /// Queues one user turn. agy runs turns in order.
    pub fn send(&self, text: &str) -> Result<(), String> {
        let mut g = self.stdin.lock().map_err(|_| "brain stdin poisoned")?;
        let w = g.as_mut().ok_or("the brain has stopped")?;
        writeln!(w, "{}", user_line(text)).and_then(|_| w.flush()).map_err(|e| format!("brain: {e}"))
    }

    /// Ends the process and everything it started (its MCP servers too).
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Ok(mut g) = self.stdin.lock() {
            g.take(); // closing stdin lets agy exit on its own
        }
        kill_tree(&mut self.child);
        for t in self.readers.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Brain {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &child.id().to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
        hide(&mut c);
        let _ = c.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn hide(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd;
}

#[cfg(test)]
mod onboarding_tests {
    use super::*;

    #[test]
    fn copies_only_finished_onboarding() {
        let base = std::env::temp_dir().join(format!("kairo-onb-{}", std::process::id()));
        let (from, to) = (base.join("from"), base.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("onboarding.json"), r#"{"onboardingComplete":false}"#).unwrap();
        assert!(!copy_onboarding(&from, &to));
        std::fs::write(from.join("onboarding.json"), r#"{"onboardingComplete":true}"#).unwrap();
        std::fs::write(from.join("nux_state.json"), r#"{"dismissed":[1]}"#).unwrap();
        assert!(copy_onboarding(&from, &to));
        assert!(std::fs::read_to_string(to.join("nux_state.json")).unwrap().contains("dismissed"));
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_args_use_stream_json_and_helium_low() {
        let a = BrainConfig::default().warm_args();
        assert!(a.windows(2).any(|w| w == ["--input-format", "stream-json"]));
        assert!(a.windows(2).any(|w| w == ["--output-format", "stream-json"]));
        assert!(a.windows(2).any(|w| w == ["--model", "gemini-helium-low"]));
        assert!(a.windows(2).any(|w| w == ["--effort", "low"]));
        assert_eq!(a.last().unwrap(), "--print=");
        let own = BrainConfig { home: Some("C:/k/home".into()), ..BrainConfig::default() };
        assert!(own.warm_args().contains(&"--no-server".to_string()));
        assert_eq!(own.warm_args().last().unwrap(), "--print=");
        let env = agy_env(&own, Path::new("C:/k"));
        assert!(env.iter().any(|(k, v)| k == "USERPROFILE" && v == "C:/k/home"));
    }

    #[test]
    fn profile_allows_only_local_mcps() {
        let s = profile_settings(Path::new("C:/Development/kairo"));
        assert_eq!(s["permissions"]["allow"], json!(["mcp(kairo-laptop/*)", "mcp(playwright/*)"]));
    }

    #[test]
    fn user_line_shape() {
        let v: Value = serde_json::from_str(&user_line("open \"chrome\"")).unwrap();
        assert_eq!(v["event"], "user");
        assert_eq!(v["message"]["content"], "open \"chrome\"");
    }

    #[test]
    fn parses_real_agy_lines() {
        let init = r#"{"event":"init","conversation_id":"c","init":{"model":"gemini-helium-low","tools":[]}}"#;
        assert_eq!(parse_line(init), vec![BrainEvent::Ready { model: "gemini-helium-low".into() }]);
        let text = r#"{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"agent_response","text_delta":"pong"}}"#;
        assert_eq!(parse_line(text), vec![BrainEvent::Text { delta: "pong".into() }]);
        let tool = r#"{"event":"step_update","step_update":{"state":"DONE","step_type":"tool","tool_name":"call_mcp_tool","tool_info":{"name":"call_mcp_tool","parameters":{"Arguments":{},"ServerName":"kairo-laptop","ToolName":"laptop_health"},"output":"ok"}}}"#;
        assert_eq!(
            parse_line(tool),
            vec![BrainEvent::Tool { name: "kairo-laptop · laptop_health".into(), done: true, output: Some("ok".into()) }]
        );
        let res = r#"{"event":"result","result":{"status":"SUCCESS","response":"pong\n","duration_seconds":2.5}}"#;
        assert_eq!(parse_line(res), vec![BrainEvent::TurnDone { ok: true, response: "pong".into(), seconds: 2.5 }]);
        assert!(parse_line("not json").is_empty());
    }
}
