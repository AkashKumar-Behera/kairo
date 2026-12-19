//! whisper.cpp's `whisper-server` as a child process on a loopback port. Loaded once per session (model stays on the
//! GPU while the session lives) and killed when the session ends.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct WhisperServer {
    child: Child,
    addr: SocketAddr,
    language: String,
    prompt: String,
}

/// Finds `whisper-server.exe` under `models/whisper` (the release zip nests it in `Release/`).
pub fn find_server(models: &Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "whisper-server.exe" } else { "whisper-server" };
    [models.join("whisper").join("Release").join(exe), models.join("whisper").join(exe)].into_iter().find(|p| p.is_file())
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

impl WhisperServer {
    pub fn start(exe: &Path, model: &Path, language: &str, prompt: &str, use_gpu: bool) -> Result<Self, String> {
        if !model.is_file() {
            return Err(format!("speech model not found: {}", model.display()));
        }
        let port = free_port().map_err(|e| format!("no free port: {e}"))?;
        let mut cmd = Command::new(exe);
        cmd.arg("-m").arg(model).args(["--host", "127.0.0.1", "--port", &port.to_string(), "-l", language, "-t", "4"]);
        if !use_gpu {
            cmd.arg("-ng");
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        hide(&mut cmd);
        let child = cmd.spawn().map_err(|e| format!("could not start whisper-server: {e}"))?;
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let mut server = Self { child, addr, language: language.to_string(), prompt: prompt.to_string() };
        // Wait until it accepts connections (model load takes ~0.5–2 s).
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Ok(Some(status)) = server.child.try_wait() {
                return Err(format!("whisper-server exited during start ({status})"));
            }
            if TcpStream::connect_timeout(&server.addr, Duration::from_millis(200)).is_ok() {
                break;
            }
            if Instant::now() > deadline {
                server.stop();
                return Err("whisper-server did not start within 30 s".into());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        Ok(server)
    }

    /// Transcribes 16 kHz mono samples. Returns trimmed text with Whisper's non-speech markers removed.
    pub fn transcribe(&self, samples: &[f32]) -> Result<String, String> {
        let wav = wav_bytes(samples);
        let boundary = "----kairo7f3a9c";
        let mut body = Vec::with_capacity(wav.len() + 512);
        let field = |b: &mut Vec<u8>, name: &str, value: &str| {
            let _ = write!(b, "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n");
        };
        field(&mut body, "response_format", "json");
        field(&mut body, "temperature", "0");
        field(&mut body, "language", &self.language);
        if !self.prompt.is_empty() {
            // a few example sentences steer spelling and script (Roman Hinglish instead of random languages)
            field(&mut body, "prompt", &self.prompt);
        }
        let _ = write!(
            body,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        );
        body.extend_from_slice(&wav);
        let _ = write!(body, "\r\n--{boundary}--\r\n");

        let mut s = TcpStream::connect_timeout(&self.addr, Duration::from_secs(2)).map_err(|e| format!("whisper: {e}"))?;
        s.set_read_timeout(Some(Duration::from_secs(20))).ok();
        let head = format!(
            "POST /inference HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).and_then(|_| s.write_all(&body)).map_err(|e| format!("whisper: {e}"))?;
        let mut resp = Vec::new();
        s.read_to_end(&mut resp).map_err(|e| format!("whisper: {e}"))?;
        let resp = String::from_utf8_lossy(&resp);
        let json = resp.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
        let v: serde_json::Value = serde_json::from_str(json.trim()).map_err(|_| format!("whisper: bad reply: {}", json.trim()))?;
        Ok(clean(v.get("text").and_then(|t| t.as_str()).unwrap_or("")))
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for WhisperServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Removes "[BLANK_AUDIO]", "(music)" and similar markers, and collapses spaces.
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    let (mut depth, mut star) = (0i32, false);
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            '*' => star = !star,
            _ if depth == 0 && !star => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 16-bit PCM WAV, 16 kHz mono.
pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&16_000u32.to_le_bytes());
    b.extend_from_slice(&32_000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    b
}

/// Reads a 16 kHz mono 16-bit PCM WAV (used by tests and the file-input test mode).
pub fn read_wav(bytes: &[u8]) -> Result<Vec<f32>, String> {
    let pos = bytes.windows(4).position(|w| w == b"data").ok_or("no data chunk")?;
    let data = bytes.get(pos + 8..).ok_or("short wav")?;
    Ok(data.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect())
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
mod tests {
    use super::*;

    #[test]
    fn cleans_markers() {
        assert_eq!(clean(" [BLANK_AUDIO]"), "");
        assert_eq!(clean(" Open Chrome (music) now. "), "Open Chrome now.");
        assert_eq!(clean("*laughs* hi"), "hi");
    }

    #[test]
    fn wav_round_trip() {
        let s = vec![0.0, 0.5, -0.5, 0.25];
        let back = read_wav(&wav_bytes(&s)).unwrap();
        assert_eq!(back.len(), 4);
        assert!((back[1] - 0.5).abs() < 0.001);
    }
}
