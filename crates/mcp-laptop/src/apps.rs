//! Installed apps and well-known sites, matched by spoken name, opened without a model call, and checked.
//!
//! The index is built from the Start-menu shortcuts (each resolved to the exact .exe it starts), the registry's
//! App Paths, and Windows' own Start list (`Get-StartApps`, for Store and web apps). Opening goes through the
//! breakaway launcher (see `launch.rs`), then Kairo waits for the window and brings it to the front.

use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    pub name: String,
    /// Start-menu id (`Get-StartApps` AppID) or "" if the app only came from a shortcut / App Paths.
    pub id: String,
    /// Exact program file, "" when unknown (Store apps, advertised shortcuts).
    #[serde(default)]
    pub exe: String,
    /// The Start-menu shortcut, launched as-is so its arguments (e.g. a browser profile) are kept.
    #[serde(default)]
    pub lnk: String,
}

/// A spoken name resolved against the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolve {
    /// One clear winner. `longer_exists` is true when another app's name starts with the same words
    /// ("chrome" vs "Chrome Remote Desktop"), so a caller acting on half a sentence should wait for one more word.
    App { app: App, longer_exists: bool },
    Site { name: String, url: String },
    Ambiguous(Vec<String>),
    None,
}

/// Lower-case words, punctuation dropped.
pub fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Sites that open in the default browser by name, with the short and Hinglish names people say. The owner's own
/// list (`memory/sites.md`) is added on top and wins.
pub const BUILTIN_SITES: &[(&str, &str)] = &[
    ("youtube", "https://www.youtube.com"),
    ("you tube", "https://www.youtube.com"),
    ("yt", "https://www.youtube.com"),
    ("utube", "https://www.youtube.com"),
    ("youtube music", "https://music.youtube.com"),
    ("yt music", "https://music.youtube.com"),
    ("gmail", "https://mail.google.com"),
    ("mail", "https://mail.google.com"),
    ("g mail", "https://mail.google.com"),
    ("email", "https://mail.google.com"),
    ("google", "https://www.google.com"),
    ("google drive", "https://drive.google.com"),
    ("drive", "https://drive.google.com"),
    ("google docs", "https://docs.google.com"),
    ("docs", "https://docs.google.com"),
    ("google sheets", "https://sheets.google.com"),
    ("sheets", "https://sheets.google.com"),
    ("google slides", "https://slides.google.com"),
    ("slides", "https://slides.google.com"),
    ("google forms", "https://forms.google.com"),
    ("google calendar", "https://calendar.google.com"),
    ("calendar", "https://calendar.google.com"),
    ("google meet", "https://meet.google.com"),
    ("meet", "https://meet.google.com"),
    ("google photos", "https://photos.google.com"),
    ("google keep", "https://keep.google.com"),
    ("keep", "https://keep.google.com"),
    ("google translate", "https://translate.google.com"),
    ("translate", "https://translate.google.com"),
    ("google news", "https://news.google.com"),
    ("news", "https://news.google.com"),
    ("google classroom", "https://classroom.google.com"),
    ("classroom", "https://classroom.google.com"),
    ("colab", "https://colab.research.google.com"),
    ("google maps", "https://maps.google.com"),
    ("maps", "https://maps.google.com"),
    ("map", "https://maps.google.com"),
    ("gemini", "https://gemini.google.com"),
    ("ai studio", "https://aistudio.google.com"),
    ("chatgpt", "https://chatgpt.com"),
    ("chat gpt", "https://chatgpt.com"),
    ("claude", "https://claude.ai"),
    ("perplexity", "https://www.perplexity.ai"),
    ("deepseek", "https://chat.deepseek.com"),
    ("copilot", "https://copilot.microsoft.com"),
    ("grok", "https://grok.com"),
    ("github", "https://github.com"),
    ("git hub", "https://github.com"),
    ("gitlab", "https://gitlab.com"),
    ("stack overflow", "https://stackoverflow.com"),
    ("stackoverflow", "https://stackoverflow.com"),
    ("leetcode", "https://leetcode.com"),
    ("leet code", "https://leetcode.com"),
    ("geeksforgeeks", "https://www.geeksforgeeks.org"),
    ("gfg", "https://www.geeksforgeeks.org"),
    ("w3schools", "https://www.w3schools.com"),
    ("mdn", "https://developer.mozilla.org"),
    ("npm", "https://www.npmjs.com"),
    ("crates", "https://crates.io"),
    ("vercel", "https://vercel.com"),
    ("netlify", "https://app.netlify.com"),
    ("cloudflare", "https://dash.cloudflare.com"),
    ("hostinger", "https://hpanel.hostinger.com"),
    ("hugging face", "https://huggingface.co"),
    ("huggingface", "https://huggingface.co"),
    ("kaggle", "https://www.kaggle.com"),
    ("codeforces", "https://codeforces.com"),
    ("hackerrank", "https://www.hackerrank.com"),
    ("instagram", "https://www.instagram.com"),
    ("insta", "https://www.instagram.com"),
    ("facebook", "https://www.facebook.com"),
    ("fb", "https://www.facebook.com"),
    ("linkedin", "https://www.linkedin.com"),
    ("linked in", "https://www.linkedin.com"),
    ("twitter", "https://x.com"),
    ("x", "https://x.com"),
    ("threads", "https://www.threads.net"),
    ("snapchat", "https://web.snapchat.com"),
    ("pinterest", "https://www.pinterest.com"),
    ("reddit", "https://www.reddit.com"),
    ("quora", "https://www.quora.com"),
    ("medium", "https://medium.com"),
    ("discord", "https://discord.com/app"),
    ("telegram web", "https://web.telegram.org"),
    ("whatsapp web", "https://web.whatsapp.com"),
    ("outlook", "https://outlook.live.com"),
    ("netflix", "https://www.netflix.com"),
    ("prime video", "https://www.primevideo.com"),
    ("amazon prime", "https://www.primevideo.com"),
    ("hotstar", "https://www.hotstar.com"),
    ("jio hotstar", "https://www.hotstar.com"),
    ("jiohotstar", "https://www.hotstar.com"),
    ("jio cinema", "https://www.hotstar.com"),
    ("sony liv", "https://www.sonyliv.com"),
    ("zee5", "https://www.zee5.com"),
    ("twitch", "https://www.twitch.tv"),
    ("spotify web", "https://open.spotify.com"),
    ("jiosaavn", "https://www.jiosaavn.com"),
    ("gaana", "https://gaana.com"),
    ("wynk", "https://wynk.in"),
    ("amazon", "https://www.amazon.in"),
    ("flipkart", "https://www.flipkart.com"),
    ("myntra", "https://www.myntra.com"),
    ("meesho", "https://www.meesho.com"),
    ("ajio", "https://www.ajio.com"),
    ("nykaa", "https://www.nykaa.com"),
    ("zomato", "https://www.zomato.com"),
    ("swiggy", "https://www.swiggy.com"),
    ("blinkit", "https://blinkit.com"),
    ("zepto", "https://www.zeptonow.com"),
    ("bigbasket", "https://www.bigbasket.com"),
    ("irctc", "https://www.irctc.co.in"),
    ("makemytrip", "https://www.makemytrip.com"),
    ("uber", "https://m.uber.com"),
    ("ola", "https://www.olacabs.com"),
    ("cricbuzz", "https://www.cricbuzz.com"),
    ("cricinfo", "https://www.espncricinfo.com"),
    ("wikipedia", "https://www.wikipedia.org"),
    ("wiki", "https://www.wikipedia.org"),
    ("udemy", "https://www.udemy.com"),
    ("coursera", "https://www.coursera.org"),
    ("khan academy", "https://www.khanacademy.org"),
    ("nptel", "https://nptel.ac.in"),
    ("notion", "https://www.notion.so"),
    ("figma", "https://www.figma.com"),
    ("canva", "https://www.canva.com"),
    ("trello", "https://trello.com"),
    ("speedtest", "https://www.speedtest.net"),
    ("speed test", "https://www.speedtest.net"),
    ("fast", "https://fast.com"),
];

/// Spoken names for installed apps (spoken -> words of the app's real name). Used only when that app is installed;
/// the owner's `memory/apps.md` wins.
pub const BUILTIN_ALIASES: &[(&str, &str)] = &[
    ("vs code", "Visual Studio Code"),
    ("vscode", "Visual Studio Code"),
    ("code", "Visual Studio Code"),
    ("file explorer", "File Explorer"),
    ("explorer", "File Explorer"),
    ("files", "File Explorer"),
    ("my computer", "File Explorer"),
    ("this pc", "File Explorer"),
    ("file manager", "File Explorer"),
    ("cmd", "Command Prompt"),
    ("command prompt", "Command Prompt"),
    ("terminal", "Terminal"),
    ("powershell", "Windows PowerShell"),
    ("task manager", "Task Manager"),
    ("control panel", "Control Panel"),
    ("settings", "Settings"),
    ("setting", "Settings"),
    ("calculator", "Calculator"),
    ("calc", "Calculator"),
    ("camera", "Camera"),
    ("photos", "Photos"),
    ("gallery", "Photos"),
    ("clock", "Clock"),
    ("alarm", "Clock"),
    ("paint", "Paint"),
    ("snipping tool", "Snipping Tool"),
    ("screenshot tool", "Snipping Tool"),
    ("word", "Word"),
    ("excel", "Excel"),
    ("powerpoint", "PowerPoint"),
    ("ppt", "PowerPoint"),
    ("edge", "Microsoft Edge"),
    ("browser", "Google Chrome"),
    ("chrome", "Google Chrome"),
    ("crome", "Google Chrome"),
    ("krome", "Google Chrome"),
    ("brave", "Brave"),
    ("store", "Microsoft Store"),
    ("play store", "Microsoft Store"),
    ("whatsapp", "WhatsApp"),
    ("whats app", "WhatsApp"),
    ("telegram", "Telegram"),
    ("spotify", "Spotify"),
    ("music", "Spotify"),
    ("gaane", "Spotify"),
    ("antigravity", "Antigravity"),
    ("anti gravity", "Antigravity"),
    ("claude app", "Claude"),
    ("notepad", "Notepad"),
    ("note pad", "Notepad"),
    ("obs", "OBS Studio"),
    ("steam", "Steam"),
    ("vlc", "VLC media player"),
];

#[derive(Debug, Clone, Default)]
pub struct AppIndex {
    pub apps: Vec<App>,
    /// spoken alias -> app name (from `memory/apps.md`)
    pub aliases: Vec<(String, String)>,
    /// spoken name -> URL (built-ins plus `memory/sites.md`)
    pub sites: Vec<(String, String)>,
}

impl AppIndex {
    pub fn new(apps: Vec<App>) -> Self {
        let sites = BUILTIN_SITES.iter().map(|(n, u)| (n.to_string(), u.to_string())).collect();
        Self { apps, aliases: Vec::new(), sites }
    }

    /// Reads the installed apps from Windows: shortcuts + App Paths + Start list. Takes a second or two; call it
    /// off the UI thread and keep the cached copy for the next session.
    pub fn load_installed() -> Result<Self, String> {
        let mut apps = scan_shortcuts();
        if let Ok(start) = start_apps() {
            for s in start {
                match apps.iter_mut().find(|a| a.name.eq_ignore_ascii_case(&s.name)) {
                    Some(a) => a.id = s.id,
                    None => apps.push(s),
                }
            }
        }
        for (stem, exe) in app_paths() {
            if !apps.iter().any(|a| a.exe.eq_ignore_ascii_case(&exe)) {
                apps.push(App { name: stem, id: String::new(), exe, lnk: String::new() });
            }
        }
        if apps.is_empty() {
            return Err("found no installed apps".into());
        }
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        apps.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
        Ok(Self::new(apps))
    }

    /// Adds `- spoken -> target` lines from the memory files. Unknown lines are ignored.
    pub fn add_memory(&mut self, apps_md: &str, sites_md: &str) {
        self.aliases.extend(arrow_lines(apps_md));
        for (name, url) in arrow_lines(sites_md) {
            self.sites.retain(|(n, _)| *n != name);
            self.sites.push((name, url));
        }
    }

    /// Resolves a spoken name. Owner aliases first, then installed apps, then sites.
    pub fn resolve(&self, spoken: &str) -> Resolve {
        let sw = words(spoken);
        if sw.is_empty() {
            return Resolve::None;
        }
        let joined = sw.join(" ");
        if let Some((_, target)) = self.aliases.iter().find(|(a, _)| words(a).join(" ") == joined) {
            if target.starts_with("http://") || target.starts_with("https://") {
                return Resolve::Site { name: joined, url: target.clone() };
            }
            if let Resolve::App { app, .. } = self.resolve_app(&words(target)) {
                return Resolve::App { app, longer_exists: false };
            }
        }
        match self.resolve_app(&sw) {
            Resolve::None => {}
            other => return other,
        }
        // built-in spoken names ("vs code", "files", "crome"), only for apps that are installed
        if let Some((_, target)) = BUILTIN_ALIASES.iter().find(|(a, _)| words(a).join(" ") == joined)
            && let Resolve::App { app, .. } = self.resolve_app(&words(target))
        {
            return Resolve::App { app, longer_exists: false };
        }
        if let Some((n, u)) = self.sites.iter().find(|(n, _)| words(n).join(" ") == joined) {
            return Resolve::Site { name: n.clone(), url: u.clone() };
        }
        Resolve::None
    }

    fn resolve_app(&self, sw: &[String]) -> Resolve {
        // 3 = whole name, 2 = the last words of the name ("chrome" for "Google Chrome"), 1 = the first words.
        let mut best: Vec<(&App, u8)> = Vec::new();
        for app in &self.apps {
            let aw = words(&app.name);
            let score = if aw == sw {
                3
            } else if aw.len() > sw.len() && aw.ends_with(sw) {
                2
            } else if aw.len() > sw.len() && aw.starts_with(sw) {
                1
            } else {
                0
            };
            if score > 0 {
                best.push((app, score));
            }
        }
        let Some(top) = best.iter().map(|(_, s)| *s).max() else { return Resolve::None };
        let mut winners: Vec<&App> = best.iter().filter(|(_, s)| *s == top).map(|(a, _)| *a).collect();
        winners.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
        match winners.as_slice() {
            [one] => Resolve::App { app: (*one).clone(), longer_exists: has_longer(&self.apps, sw, one) },
            many => Resolve::Ambiguous(many.iter().map(|a| a.name.clone()).collect()),
        }
    }
}

/// Another app whose name extends the matched app's own name.
fn has_longer(apps: &[App], sw: &[String], chosen: &App) -> bool {
    let cw = words(&chosen.name);
    apps.iter().any(|a| {
        let aw = words(&a.name);
        aw.len() > sw.len() && aw.starts_with(sw) && aw != cw
    })
}

fn arrow_lines(md: &str) -> Vec<(String, String)> {
    md.lines()
        .filter_map(|l| {
            let l = l.trim().trim_start_matches(['-', '*']).trim();
            let (a, b) = l.split_once("->")?;
            let (a, b) = (a.trim(), b.trim());
            (!a.is_empty() && !b.is_empty()).then(|| (words(a).join(" "), b.to_string()))
        })
        .collect()
}

fn parse_start_apps(json: &str) -> Result<Vec<App>, String> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(rename = "Name")]
        name: Option<String>,
        #[serde(rename = "AppID")]
        id: Option<String>,
    }
    let v: serde_json::Value = serde_json::from_str(json.trim()).map_err(|e| format!("bad app list: {e}"))?;
    let list = if v.is_array() { v } else { serde_json::Value::Array(vec![v]) };
    let raws: Vec<Raw> = serde_json::from_value(list).map_err(|e| format!("bad app list: {e}"))?;
    Ok(raws
        .into_iter()
        .filter_map(|r| Some(App { name: r.name?.trim().to_string(), id: r.id?.trim().to_string(), exe: String::new(), lnk: String::new() }))
        .filter(|a| !a.name.is_empty() && !a.id.is_empty())
        .collect())
}

fn start_apps() -> Result<Vec<App>, String> {
    let out = hidden(Command::new("powershell.exe").args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | Select-Object Name,AppID | ConvertTo-Json -Compress",
    ]))
    .output()
    .map_err(|e| format!("could not list apps: {e}"))?;
    if !out.status.success() {
        return Err(format!("listing apps failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    parse_start_apps(&String::from_utf8_lossy(&out.stdout))
}

const SKIP_WORDS: &[&str] = &["uninstall", "readme", "read me", "release notes", "documentation", "help", "website", "license", "manual"];

/// Every Start-menu shortcut (all users + this user), resolved to the program it starts.
#[cfg(windows)]
fn scan_shortcuts() -> Vec<App> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};
    let mut roots = vec![];
    if let Some(p) = std::env::var_os("ProgramData") {
        roots.push(std::path::PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(p) = std::env::var_os("APPDATA") {
        roots.push(std::path::PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    let mut files = vec![];
    while let Some(d) = roots.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                roots.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                files.push(p);
            }
        }
    }
    let mut out = vec![];
    // SAFETY: COM objects are created, used and dropped on this thread; buffers outlive the calls.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return out };
        let Ok(pf) = link.cast::<IPersistFile>() else { return out };
        for f in files {
            let name = f.file_stem().map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default();
            let low = name.to_lowercase();
            if name.is_empty() || SKIP_WORDS.iter().any(|w| low.contains(w)) {
                continue;
            }
            let wide: Vec<u16> = f.to_string_lossy().encode_utf16().chain([0]).collect();
            let mut exe = String::new();
            if pf.Load(PCWSTR(wide.as_ptr()), STGM_READ).is_ok() {
                let mut buf = [0u16; 1024];
                if link.GetPath(&mut buf, std::ptr::null_mut(), 0).is_ok() {
                    let n = buf.iter().position(|c| *c == 0).unwrap_or(0);
                    exe = String::from_utf16_lossy(&buf[..n]);
                }
            }
            let lower = exe.to_lowercase();
            // shortcuts to documents or web pages are not apps
            if !exe.is_empty() && !lower.ends_with(".exe") {
                continue;
            }
            out.push(App { name, id: String::new(), exe, lnk: f.to_string_lossy().to_string() });
        }
    }
    out
}
#[cfg(not(windows))]
fn scan_shortcuts() -> Vec<App> {
    vec![]
}

/// Registry App Paths ("chrome.exe" -> its full path), for programs that have no Start-menu entry.
#[cfg(windows)]
fn app_paths() -> Vec<(String, String)> {
    use windows_sys::Win32::System::Registry::*;
    let mut out = vec![];
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let sub: Vec<u16> = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths".encode_utf16().chain([0]).collect();
        let mut key = std::ptr::null_mut();
        // SAFETY: registry reads with sized buffers; every opened key is closed.
        unsafe {
            if RegOpenKeyExW(root, sub.as_ptr(), 0, KEY_READ, &mut key) != 0 {
                continue;
            }
            let mut i = 0;
            loop {
                let mut name = [0u16; 260];
                let mut n = name.len() as u32;
                if RegEnumKeyExW(key, i, name.as_mut_ptr(), &mut n, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) != 0 {
                    break;
                }
                i += 1;
                let sub_name = String::from_utf16_lossy(&name[..n as usize]);
                let mut val = [0u16; 1024];
                let mut bytes = (val.len() * 2) as u32;
                let subw: Vec<u16> = sub_name.encode_utf16().chain([0]).collect();
                if RegGetValueW(key, subw.as_ptr(), std::ptr::null(), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, std::ptr::null_mut(), val.as_mut_ptr() as _, &mut bytes) == 0 {
                    let len = val.iter().position(|c| *c == 0).unwrap_or(0);
                    let path = String::from_utf16_lossy(&val[..len]).trim_matches('"').to_string();
                    let stem = sub_name.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
                    if path.to_lowercase().ends_with(".exe") && std::path::Path::new(&path).is_file() {
                        out.push((stem, path));
                    }
                }
            }
            RegCloseKey(key);
        }
    }
    out
}
#[cfg(not(windows))]
fn app_paths() -> Vec<(String, String)> {
    vec![]
}

fn stem(path: &str) -> String {
    std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

#[cfg(windows)]
/// Does this window belong to `app`? Exact program file when known, else the app's name in the title / program.
pub fn window_is(app: &App, w: &crate::win::Win) -> bool {
    if !app.exe.is_empty() && !w.exe.is_empty() {
        return w.exe.eq_ignore_ascii_case(&app.exe) || (stem(&app.exe) == w.exe_stem() && stem(&app.exe) != "update");
    }
    let name = app.name.to_lowercase();
    let main = words(&name).into_iter().filter(|x| x.len() > 2 && x != "microsoft" && x != "google").last().unwrap_or(name.clone());
    w.title.to_lowercase().contains(&main) || w.exe_stem().contains(&main)
}

#[cfg(windows)]
/// Opens an app, or brings it to the front if it is already open; then checks its window really is in front.
/// The Ok text is what Kairo tells the owner; it is only returned once the window was seen in front.
pub fn open_app(app: &App) -> Result<String, String> {
    if let Some(w) = crate::win::list().into_iter().find(|w| window_is(app, w)) {
        crate::win::focus(w.hwnd)?;
        crate::show::place(w.hwnd);
        return Ok(format!("{} was already open; it is now in front.", app.name));
    }
    let before: Vec<isize> = crate::win::list().iter().map(|w| w.hwnd).collect();
    let how = if !app.lnk.is_empty() && std::path::Path::new(&app.lnk).is_file() {
        crate::launch::How::Shell(app.lnk.clone())
    } else if !app.exe.is_empty() {
        crate::launch::How::Shell(app.exe.clone())
    } else if !app.id.is_empty() {
        crate::launch::How::AppsFolder(app.id.clone())
    } else {
        return Err(format!("don't know how to start {}", app.name));
    };
    let pid = crate::launch::start(&how)?;
    let w = crate::win::wait_new(&before, 15000, |w| Some(w.pid) == pid || window_is(app, w))
        .ok_or_else(|| format!("Started {} but no window appeared within 15 s.", app.name))?;
    // give the window a moment to finish showing, then make sure it is in front
    std::thread::sleep(std::time::Duration::from_millis(150));
    crate::win::focus(w.hwnd)?;
    crate::show::place(w.hwnd);
    Ok(format!("Opened {}; its window is in front.", app.name))
}

#[cfg(windows)]
/// Opens a web address in the default browser, then brings that browser window to the front.
pub fn open_url(url: &str) -> Result<String, String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(format!("not a web address: {url}"));
    }
    let browser = crate::launch::default_browser_exe().unwrap_or_default();
    let host = url.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("").trim_start_matches("www.").to_string();
    let site = host.split('.').next().unwrap_or("").to_lowercase();
    let is_browser = |w: &crate::win::Win| !browser.is_empty() && w.exe.eq_ignore_ascii_case(&browser);
    crate::launch::start(&crate::launch::How::Shell(url.to_string()))?;
    // the page title usually carries the site name ("YouTube"); fall back to any window of the browser
    let w = crate::win::wait_any(8000, |w| is_browser(w) && !site.is_empty() && w.title.to_lowercase().contains(&site))
        .or_else(|| crate::win::list().into_iter().find(|w| is_browser(w)));
    match w {
        Some(w) => {
            crate::win::focus(w.hwnd)?;
            crate::show::place(w.hwnd);
            let seen = w.title.to_lowercase().contains(&site);
            Ok(if seen {
                format!("Opened {host}; the browser is in front.")
            } else {
                format!("Asked the browser to open {host}; the browser is in front but the page title does not show it yet.")
            })
        }
        None => Err(format!("Asked Windows to open {url}, but no browser window appeared within 8 s.")),
    }
}

#[cfg(not(windows))]
pub fn open_app(app: &App) -> Result<String, String> {
    Err(format!("Opening {} works on Windows only for now.", app.name))
}

#[cfg(not(windows))]
pub fn open_url(url: &str) -> Result<String, String> {
    Err(format!("Opening {url} works on Windows only for now."))
}

/// No console window flashes up for helper processes.
pub fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idx() -> AppIndex {
        let a = |n: &str| App { name: n.into(), id: format!("id.{n}"), exe: String::new(), lnk: String::new() };
        let mut i = AppIndex::new(vec![
            a("Google Chrome"),
            a("Chrome Remote Desktop"),
            a("Notepad"),
            a("Spotify"),
            a("Microsoft Edge"),
            a("Visual Studio Code"),
            a("Visual Studio Installer"),
        ]);
        i.add_memory("- music -> Spotify\n- code -> Visual Studio Code\n", "- yt -> https://www.youtube.com\n");
        i
    }

    #[test]
    fn suffix_beats_prefix_but_flags_longer_names() {
        match idx().resolve("Chrome") {
            Resolve::App { app, longer_exists } => {
                assert_eq!(app.name, "Google Chrome");
                assert!(longer_exists, "Chrome Remote Desktop starts with the same word");
            }
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn exact_name_and_alias() {
        assert!(matches!(idx().resolve("notepad"), Resolve::App { app, longer_exists: false } if app.name == "Notepad"));
        assert!(matches!(idx().resolve("music"), Resolve::App { app, .. } if app.name == "Spotify"));
        assert!(matches!(idx().resolve("code"), Resolve::App { app, .. } if app.name == "Visual Studio Code"));
        assert!(matches!(idx().resolve("edge"), Resolve::App { app, .. } if app.name == "Microsoft Edge"));
    }

    #[test]
    fn ambiguous_and_sites() {
        assert!(matches!(idx().resolve("visual studio"), Resolve::Ambiguous(v) if v.len() == 2));
        assert!(matches!(idx().resolve("YouTube"), Resolve::Site { url, .. } if url == "https://www.youtube.com"));
        assert!(matches!(idx().resolve("yt"), Resolve::Site { .. }));
        assert_eq!(idx().resolve("banana"), Resolve::None);
    }

    #[test]
    fn parses_start_apps_json_single_and_list() {
        let one = parse_start_apps(r#"{"Name":"Notepad","AppID":"Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"}"#).unwrap();
        assert_eq!(one.len(), 1);
        let many = parse_start_apps(r#"[{"Name":"A","AppID":"a"},{"Name":null,"AppID":"b"}]"#).unwrap();
        assert_eq!(many.len(), 1);
    }

    #[test]
    fn open_url_rejects_non_web() {
        assert!(open_url("file:///C:/Windows").is_err());
    }

    #[test]
    fn window_matching_by_exe_and_name() {
        let w = |title: &str, exe: &str| crate::win::Win {
            hwnd: 1,
            title: title.into(),
            pid: 1,
            exe: exe.into(),
            class: String::new(),
            minimized: false,
            maximized: false,
            rect: [0; 4],
        };
        let chrome = App { name: "Google Chrome".into(), id: String::new(), exe: r"C:\P\Google\Chrome\Application\chrome.exe".into(), lnk: String::new() };
        assert!(window_is(&chrome, &w("New Tab - Google Chrome", r"C:\P\Google\Chrome\Application\chrome.exe")));
        assert!(!window_is(&chrome, &w("Google Chrome help - Edge", r"C:\P\msedge.exe")));
        let store = App { name: "Calculator".into(), id: "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(), exe: String::new(), lnk: String::new() };
        assert!(window_is(&store, &w("Calculator", r"C:\Windows\System32\ApplicationFrameHost.exe")));
    }
}
