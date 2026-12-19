//! kairo-admin: does a FIXED set of administrator jobs for Kairo, without UAC popups.
//!
//! Installed once (one UAC prompt the owner approves) as a scheduled task "Kairo Admin Helper" that starts at
//! logon with highest privileges. It listens on `\\.\pipe\kairo-admin`, which only the owner's account may open,
//! and serves only clients whose program file is Kairo's own (kairo.exe / kairo-mcp-laptop.exe in the Kairo
//! build folder given at install). Jobs: winget install/uninstall/upgrade by exact package id, run an installer
//! whose digital signature is valid, and build the fast file index from the NTFS file table. Nothing else: there
//! is no "run this command" job. Kairo decides when to ask the owner; this helper only does the job.
//!
//!   kairo-admin --install --client-dir <dir>   (run elevated: creates + starts the task)
//!   kairo-admin --uninstall                    (run elevated)
//!   kairo-admin --serve --client-dir <dir>     (what the task runs)
//!   kairo-admin --status                       (is the helper answering?)

use serde_json::{Value, json};
use std::process::Command;

const TASK: &str = "Kairo Admin Helper";
pub const PIPE: &str = r"\\.\pipe\kairo-admin";

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("--install") => install(&arg(&args, "--client-dir").unwrap_or_default()),
        Some("--uninstall") => uninstall(),
        Some("--serve") => serve(&arg(&args, "--client-dir").unwrap_or_default()),
        Some("--status") => match request(&json!({ "op": "ping" })) {
            Ok(v) => {
                println!("{v}");
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        _ => {
            eprintln!("usage: kairo-admin --install --client-dir <dir> | --uninstall | --serve --client-dir <dir> | --status");
            2
        }
    };
    std::process::exit(code);
}

fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000)
}

fn install(client_dir: &str) -> i32 {
    let exe = std::env::current_exe().unwrap();
    if client_dir.is_empty() || !std::path::Path::new(client_dir).is_dir() {
        eprintln!("--client-dir must be Kairo's build folder");
        return 2;
    }
    let tr = format!("\"{}\" --serve --client-dir \"{}\"", exe.display(), client_dir.trim_end_matches('\\'));
    let st = hidden(Command::new("schtasks").args(["/Create", "/TN", TASK, "/TR", &tr, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F", "/IT"])).status();
    if !st.map(|s| s.success()).unwrap_or(false) {
        eprintln!("could not create the scheduled task (run this elevated)");
        return 1;
    }
    let _ = hidden(Command::new("schtasks").args(["/Run", "/TN", TASK])).status();
    println!("installed and started");
    0
}

fn uninstall() -> i32 {
    let _ = hidden(Command::new("schtasks").args(["/End", "/TN", TASK])).status();
    let ok = hidden(Command::new("schtasks").args(["/Delete", "/TN", TASK, "/F"])).status().map(|s| s.success()).unwrap_or(false);
    println!("{}", if ok { "removed" } else { "was not installed" });
    0
}

/// Client side (used by --status and by Kairo through the same code): one JSON line each way.
pub fn request(v: &Value) -> Result<Value, String> {
    use std::io::{BufRead, BufReader, Write};
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(PIPE).map_err(|_| "the admin helper is not running".to_string())?;
    f.write_all(format!("{v}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(f).read_line(&mut line).map_err(|e| e.to_string())?;
    serde_json::from_str(line.trim()).map_err(|e| e.to_string())
}

/// Exact winget id: letters, digits, dots, dashes, underscores, plus. Never a free-text name.
fn valid_winget_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 120 && id.contains('.') && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
}

fn run_job(req: &Value, client_dir: &str) -> Value {
    match req["op"].as_str().unwrap_or("") {
        "ping" => json!({ "ok": true, "text": "admin helper running", "elevated": true }),
        "winget" => {
            let action = req["action"].as_str().unwrap_or("");
            let id = req["id"].as_str().unwrap_or("");
            if !["install", "uninstall", "upgrade"].contains(&action) {
                return json!({ "ok": false, "text": format!("unknown winget action {action}") });
            }
            if !valid_winget_id(id) {
                return json!({ "ok": false, "text": format!("\"{id}\" is not an exact winget package id") });
            }
            let mut c = Command::new("winget");
            c.args([action, "--id", id, "--exact", "--silent", "--disable-interactivity"]);
            if action != "uninstall" {
                c.args(["--accept-package-agreements", "--accept-source-agreements"]);
            }
            match hidden(&mut c).output() {
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stdout);
                    let last: Vec<&str> = text.lines().map(str::trim).filter(|l| l.len() > 3 && !l.chars().all(|c| "-\\|/ █▒".contains(c))).collect();
                    json!({ "ok": o.status.success(), "text": last[last.len().saturating_sub(3)..].join(" · ") })
                }
                Err(e) => json!({ "ok": false, "text": format!("winget: {e}") }),
            }
        }
        "installer" => {
            let path = req["path"].as_str().unwrap_or("");
            let p = std::path::Path::new(path);
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !p.is_file() || !["exe", "msi"].contains(&ext.as_str()) {
                return json!({ "ok": false, "text": "not an .exe or .msi file" });
            }
            let sig = signature(path);
            let Some(signer) = sig else {
                return json!({ "ok": false, "text": "the installer has no valid digital signature; refusing" });
            };
            let args: Vec<String> = req["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let st = if ext == "msi" {
                hidden(Command::new("msiexec").args(["/i", path, "/qn", "/norestart"])).status()
            } else {
                hidden(Command::new(path).args(&args)).status()
            };
            json!({ "ok": st.as_ref().map(|s| s.success()).unwrap_or(false), "text": format!("ran installer signed by {signer}: {:?}", st.map(|s| s.code())) })
        }
        "index_files" => {
            // only into Kairo's own folder: <client-dir>\..\..\memory\session\file-index.kix
            let ws = std::path::Path::new(client_dir).ancestors().find(|d| d.join("AGENTS.md").is_file()).map(|d| d.to_path_buf());
            let Some(ws) = ws else { return json!({ "ok": false, "text": "cannot find the Kairo folder" }) };
            let out = kairo_mcp_laptop::fileindex::index_file(&ws);
            let mut total = kairo_mcp_laptop::fileindex::Index::default();
            let _ = &mut total;
            let drives = kairo_mcp_laptop::fileindex::fixed_drives();
            let t = std::time::Instant::now();
            let mut parts = vec![];
            for d in &drives {
                match kairo_mcp_laptop::fileindex::build_by_mft(d) {
                    Ok(ix) => parts.push(ix),
                    Err(_) => parts.push(kairo_mcp_laptop::fileindex::build_by_walk(std::slice::from_ref(d))),
                }
            }
            let merged = kairo_mcp_laptop::fileindex::Index::merge(parts);
            match merged.save(&out) {
                Ok(()) => json!({ "ok": true, "text": format!("indexed {} entries in {} s", merged.len(), t.elapsed().as_secs()) }),
                Err(e) => json!({ "ok": false, "text": e.to_string() }),
            }
        }
        other => json!({ "ok": false, "text": format!("the admin helper does not do \"{other}\"") }),
    }
}

/// Signer name if Windows says the file's Authenticode signature is valid.
fn signature(path: &str) -> Option<String> {
    let script = format!(
        "$s = Get-AuthenticodeSignature -LiteralPath '{}'; if ($s.Status -eq 'Valid') {{ $s.SignerCertificate.GetNameInfo('SimpleName', $false) }}",
        path.replace('\'', "''")
    );
    let o = hidden(Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script])).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(windows)]
fn serve(client_dir: &str) -> i32 {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::Storage::FileSystem::{FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::*;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    if client_dir.is_empty() {
        eprintln!("--client-dir needed");
        return 2;
    }
    // Only SYSTEM, Administrators and the owner's own account may open the pipe.
    // SAFETY: token query into a sized buffer; strings freed with LocalFree; descriptor kept for the process life.
    let sa = unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok);
        let mut buf = vec![0u8; 512];
        let mut n = 0u32;
        GetTokenInformation(tok, TokenUser, buf.as_mut_ptr() as _, buf.len() as u32, &mut n);
        CloseHandle(tok);
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut sid_str: *mut u16 = std::ptr::null_mut();
        ConvertSidToStringSidW(tu.User.Sid, &mut sid_str);
        let len = (0..).take_while(|&i| *sid_str.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(sid_str, len));
        LocalFree(sid_str as _);
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{sid})").encode_utf16().chain([0]).collect();
        let mut sd = std::ptr::null_mut();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut());
        SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 }
    };
    let name: Vec<u16> = PIPE.encode_utf16().chain([0]).collect();
    let allowed = client_dir.trim_end_matches('\\').to_lowercase();
    loop {
        // SAFETY: one pipe instance at a time; jobs are serialised (admin work should not run in parallel).
        unsafe {
            let h = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 * 1024,
                64 * 1024,
                0,
                &sa,
            );
            if h == INVALID_HANDLE_VALUE {
                std::thread::sleep(std::time::Duration::from_secs(2));
                continue;
            }
            if ConnectNamedPipe(h, std::ptr::null_mut()) == 0 && std::io::Error::last_os_error().raw_os_error() != Some(535) {
                CloseHandle(h);
                continue;
            }
            let mut pid = 0u32;
            GetNamedPipeClientProcessId(h, &mut pid);
            let client = kairo_mcp_laptop::win::exe_of_pid(pid).to_lowercase();
            let file = std::path::Path::new(&client).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            let trusted = client.starts_with(&format!("{allowed}\\")) && ["kairo.exe", "kairo-mcp-laptop.exe", "kairo-admin.exe"].contains(&file.as_str());
            let mut buf = vec![];
            let mut chunk = [0u8; 4096];
            loop {
                let mut n = 0u32;
                if ReadFile(h, chunk.as_mut_ptr(), chunk.len() as u32, &mut n, std::ptr::null_mut()) == 0 || n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n as usize]);
                if buf.contains(&b'\n') || buf.len() > 1 << 16 {
                    break;
                }
            }
            let reply = if !trusted {
                json!({ "ok": false, "text": format!("refused: {client} is not Kairo") })
            } else {
                match serde_json::from_slice::<Value>(&buf) {
                    Ok(req) => run_job(&req, client_dir),
                    Err(e) => json!({ "ok": false, "text": format!("bad request: {e}") }),
                }
            };
            let out = format!("{reply}\n");
            let mut w = 0u32;
            WriteFile(h, out.as_ptr(), out.len() as u32, &mut w, std::ptr::null_mut());
            FlushFileBuffers(h);
            DisconnectNamedPipe(h);
            CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
fn serve(_c: &str) -> i32 {
    2
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn winget_ids_are_exact_ids_only() {
        assert!(valid_winget_id("Google.Chrome"));
        assert!(valid_winget_id("Microsoft.VisualStudioCode"));
        assert!(!valid_winget_id("chrome"));
        assert!(!valid_winget_id("Google.Chrome & calc"));
        assert!(!valid_winget_id(""));
    }
    #[test]
    fn unknown_jobs_are_refused() {
        assert_eq!(run_job(&json!({ "op": "shell", "cmd": "whoami" }), "C:/x")["ok"], false);
        assert_eq!(run_job(&json!({ "op": "winget", "action": "install", "id": "chrome" }), "C:/x")["ok"], false);
    }
}
