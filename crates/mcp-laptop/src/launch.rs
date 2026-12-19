//! Starting things in the owner's own desktop session so they look and behave as if the owner opened them.
//!
//! Kairo, agy and this MCP server live in a Windows job object that kills them all when Kairo quits. Anything we
//! open for the owner must NOT be in that job (or it would close with Kairo), so every launch goes through a tiny
//! helper process started with CREATE_BREAKAWAY_FROM_JOB, which then calls the shell exactly like Explorer does.

use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum How {
    /// An .exe, a .lnk shortcut, a document or a URL: whatever the shell would open on a double-click.
    Shell(String),
    /// A Start-menu id (Store app "Pkg!App", or a desktop app id) opened through shell:AppsFolder.
    AppsFolder(String),
}

pub const FLAG: &str = "--kairo-launch";

fn launcher_exe() -> Result<std::path::PathBuf, String> {
    if let Some(p) = std::env::var_os("KAIRO_LAUNCHER") {
        return Ok(p.into());
    }
    std::env::current_exe().map_err(|e| e.to_string())
}

/// Starts `how` outside Kairo's job. Returns the new process id when Windows reports one.
pub fn start(how: &How) -> Result<Option<u32>, String> {
    crate::control::check_stop()?;
    let (kind, target) = match how {
        How::Shell(t) => ("shell", t.as_str()),
        How::AppsFolder(t) => ("apps", t.as_str()),
    };
    let exe = launcher_exe()?;
    let mut cmd = Command::new(&exe);
    cmd.args([FLAG, kind, target]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    let child = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB);
        match cmd.spawn() {
            Ok(c) => c,
            // the job does not allow breakaway (e.g. run under another tool's job): start normally
            Err(_) => {
                cmd.creation_flags(CREATE_NO_WINDOW);
                cmd.spawn().map_err(|e| format!("could not start the launcher: {e}"))?
            }
        }
    };
    #[cfg(not(windows))]
    let child = cmd.spawn().map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Windows could not open {target}: {}", err.trim()));
    }
    Ok(stdout.trim().parse::<u32>().ok().filter(|p| *p != 0))
}

/// The launcher side: `<exe> --kairo-launch shell|apps <target>`. Prints the process id (0 if unknown).
pub fn child_main(args: &[String]) -> i32 {
    let (Some(kind), Some(target)) = (args.first(), args.get(1)) else {
        eprintln!("usage: {FLAG} shell|apps <target>");
        return 2;
    };
    let r = match kind.as_str() {
        "shell" => shell_open(target),
        "apps" if target.contains('!') => activate_store_app(target).or_else(|_| shell_open(&format!("shell:AppsFolder\\{target}"))),
        "apps" => shell_open(&format!("shell:AppsFolder\\{target}")),
        _ => Err(format!("unknown launch kind {kind}")),
    };
    match r {
        Ok(pid) => {
            println!("{pid}");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(windows)]
fn shell_open(target: &str) -> Result<u32, String> {
    use windows_sys::Win32::System::Threading::GetProcessId;
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file: Vec<u16> = target.encode_utf16().chain([0]).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain([0]).collect();
    // SAFETY: the struct is zeroed, sized, and its string pointers outlive the call.
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC;
        sei.lpVerb = verb.as_ptr();
        sei.lpFile = file.as_ptr();
        sei.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut sei) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let pid = if sei.hProcess.is_null() { 0 } else { GetProcessId(sei.hProcess) };
        if !sei.hProcess.is_null() {
            windows_sys::Win32::Foundation::CloseHandle(sei.hProcess);
        }
        Ok(pid)
    }
}

#[cfg(windows)]
fn activate_store_app(aumid: &str) -> Result<u32, String> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, AO_NONE};
    use windows::core::HSTRING;
    // SAFETY: COM calls with owned arguments.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let m: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER).map_err(|e| e.message())?;
        m.ActivateApplication(&HSTRING::from(aumid), &HSTRING::new(), AO_NONE).map_err(|e| e.message())
    }
}

#[cfg(not(windows))]
fn shell_open(_t: &str) -> Result<u32, String> {
    Err("not supported on this OS yet".into())
}
#[cfg(not(windows))]
fn activate_store_app(_t: &str) -> Result<u32, String> {
    Err("not supported on this OS yet".into())
}

/// The program that opens https links (the default browser), e.g. C:\...\chrome.exe.
#[cfg(windows)]
pub fn default_browser_exe() -> Option<String> {
    use windows_sys::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE};
    let proto: Vec<u16> = "https".encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    // SAFETY: buffer and length match; the protocol string is NUL-terminated.
    let hr = unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL as _, ASSOCSTR_EXECUTABLE, proto.as_ptr(), std::ptr::null(), buf.as_mut_ptr(), &mut n) };
    (hr == 0).then(|| String::from_utf16_lossy(&buf[..n.saturating_sub(1) as usize]))
}
#[cfg(not(windows))]
pub fn default_browser_exe() -> Option<String> {
    None
}
