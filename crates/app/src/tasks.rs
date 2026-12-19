//! Coding tasks. Kairo does not write code: it opens a visible terminal in the project folder, runs the owner's
//! coding CLI (Claude Code or Antigravity) with the owner's own words, and reports when it finishes.

use std::path::{Path, PathBuf};

pub struct Started {
    pub dir: PathBuf,
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Writes the task's files and opens its terminal (outside Kairo's job, so closing Kairo leaves it running).
pub fn start(workspace: &Path, folder: &str, prompt: &str, tool: &str) -> Result<Started, String> {
    let folder = Path::new(folder.trim().trim_matches('"'));
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let f = folder.to_string_lossy().to_lowercase();
    if f.contains(r"\development\laptop-control") {
        return Err("the old laptop-control project is off limits".into());
    }
    if prompt.trim().is_empty() {
        return Err("no request given".into());
    }
    let id = format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis());
    let dir = workspace.join("memory").join("session").join("tasks").join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let prompt_file = dir.join("prompt.txt");
    std::fs::write(&prompt_file, prompt).map_err(|e| e.to_string())?;
    let (out, done) = (dir.join("output.txt"), dir.join("done.txt"));
    // The prompt travels as a file (never through a command line), so no quoting can break or inject anything.
    let run = match tool {
        "antigravity" | "agy" => "$p = Get-Content -Raw -LiteralPath $prompt; agy --mode accept-edits -p $p".to_string(),
        _ => "Get-Content -Raw -LiteralPath $prompt | claude -p --permission-mode acceptEdits".to_string(),
    };
    let name = if tool == "antigravity" || tool == "agy" { "Antigravity CLI" } else { "Claude Code" };
    let ps = format!(
        "$prompt = {pf}\r\n$host.UI.RawUI.WindowTitle = 'Kairo task: {name}'\r\nSet-Location -LiteralPath {folder}\r\nWrite-Host \"[Kairo] {name} in $(Get-Location)\" -ForegroundColor DarkYellow\r\nWrite-Host (Get-Content -Raw -LiteralPath $prompt) -ForegroundColor Gray\r\nWrite-Host ''\r\n{run} 2>&1 | Tee-Object -FilePath {out}\r\n$code = $LASTEXITCODE\r\nSet-Content -LiteralPath {done} -Value $code\r\nWrite-Host \"`n[Kairo] Finished (exit $code). You can close this window.\" -ForegroundColor DarkYellow\r\n",
        pf = ps_quote(&prompt_file.to_string_lossy()),
        folder = ps_quote(&folder.to_string_lossy()),
        out = ps_quote(&out.to_string_lossy()),
        done = ps_quote(&done.to_string_lossy()),
    );
    std::fs::write(dir.join("run.ps1"), ps).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("run.cmd"), "@powershell -NoExit -NoProfile -ExecutionPolicy Bypass -File \"%~dp0run.ps1\"\r\n").map_err(|e| e.to_string())?;
    kairo_mcp_laptop::launch::start(&kairo_mcp_laptop::launch::How::Shell(dir.join("run.cmd").to_string_lossy().to_string()))?;
    Ok(Started { dir })
}

/// Waits (on its own thread) for the task to finish, then calls `done(ok, last_lines)`. Gives up after 3 hours.
pub fn watch(t: Started, done: impl FnOnce(bool, String) + Send + 'static) {
    std::thread::spawn(move || {
        let f = t.dir.join("done.txt");
        for _ in 0..(3 * 3600 / 2) {
            std::thread::sleep(std::time::Duration::from_secs(2));
            if let Ok(code) = std::fs::read_to_string(&f) {
                let out = std::fs::read_to_string(t.dir.join("output.txt")).unwrap_or_default();
                let tail: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
                let last = tail[tail.len().saturating_sub(4)..].join("\n");
                done(code.trim().trim_start_matches('\u{feff}') == "0", last);
                return;
            }
        }
        done(false, "no result after 3 hours".into());
    });
}
