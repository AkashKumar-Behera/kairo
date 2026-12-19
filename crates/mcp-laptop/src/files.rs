//! Files. Reading, listing and searching are free anywhere. Every change (write, move, delete) asks the owner
//! through Kairo first, and Kairo applies the owner's rules (delete switch, delete allow list).

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const READ_LIMIT: u64 = 200 * 1024;

fn clean(p: &str) -> Result<PathBuf, String> {
    let p = p.trim().trim_matches('"');
    if p.is_empty() {
        return Err("no path given".into());
    }
    let expanded = if let Some(rest) = p.strip_prefix("~") {
        PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join(rest.trim_start_matches(['\\', '/']))
    } else {
        PathBuf::from(p)
    };
    if !expanded.is_absolute() {
        return Err(format!("use a full path (got {p})"));
    }
    Ok(expanded)
}

pub fn read(path: &str) -> Result<String, String> {
    let p = clean(path)?;
    let meta = std::fs::metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    if meta.is_dir() {
        return Err(format!("{} is a folder; use file_list", p.display()));
    }
    let mut bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let cut = bytes.len() as u64 > READ_LIMIT;
    bytes.truncate(READ_LIMIT as usize);
    if bytes.iter().take(4096).filter(|b| **b == 0).count() > 4 {
        return Err(format!("{} looks like a binary file ({} bytes); open it with its app instead", p.display(), meta.len()));
    }
    let mut s = String::from_utf8_lossy(&bytes).to_string();
    if cut {
        s.push_str(&format!("\n… [cut at 200 KB of {} KB]", meta.len() / 1024));
    }
    Ok(s)
}

pub fn list(path: &str) -> Result<String, String> {
    let p = clean(path)?;
    let mut rows = vec![];
    for e in std::fs::read_dir(&p).map_err(|e| format!("{}: {e}", p.display()))?.flatten() {
        let md = e.metadata().ok();
        let dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = md.as_ref().map(|m| m.len()).unwrap_or(0);
        rows.push((dir, e.file_name().to_string_lossy().to_string(), size));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let total = rows.len();
    let mut out: Vec<String> = rows
        .into_iter()
        .take(400)
        .map(|(d, n, s)| if d { format!("[dir]  {n}") } else { format!("{:>9}  {n}", human(s)) })
        .collect();
    if total > 400 {
        out.push(format!("… and {} more", total - 400));
    }
    Ok(format!("{} ({} items)\n{}", p.display(), total, out.join("\n")))
}

fn human(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} B"),
    }
}

/// Counts files and total size below a path (stops counting at 100 000 entries).
pub fn measure(p: &Path) -> (u64, u64) {
    if p.is_file() {
        return (1, std::fs::metadata(p).map(|m| m.len()).unwrap_or(0));
    }
    let (mut n, mut size) = (0u64, 0u64);
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            n += 1;
            if n > 100_000 {
                return (n, size);
            }
            match e.file_type() {
                Ok(t) if t.is_dir() && !t.is_symlink() => stack.push(e.path()),
                _ => size += e.metadata().map(|m| m.len()).unwrap_or(0),
            }
        }
    }
    (n, size)
}

/// Deletes paths after the owner said yes (Kairo enforces the switch and allow list). Recycle Bin unless
/// `permanent`. Returns what happened, verified by checking the paths are gone.
pub fn delete(paths: &[String], permanent: bool) -> Result<(String, Option<Value>), String> {
    crate::control::check_stop()?;
    let ps: Vec<PathBuf> = paths.iter().map(|p| clean(p)).collect::<Result<_, _>>()?;
    if ps.is_empty() {
        return Err("nothing to delete".into());
    }
    for p in &ps {
        if !p.exists() {
            return Err(format!("{} does not exist", p.display()));
        }
        let s = p.to_string_lossy().to_lowercase();
        if p.parent().is_none() || s.len() <= 3 || s.starts_with(r"c:\windows") || s == r"c:\users" || s.contains(r"\development\laptop-control") {
            return Err(format!("refusing to delete {} (a drive, a system folder, or a protected project)", p.display()));
        }
    }
    let (count, size) = ps.iter().map(|p| measure(p)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let folder = common_parent(&ps);
    let where_to = if permanent { "permanently (no Recycle Bin)" } else { "to the Recycle Bin" };
    let what = if ps.len() == 1 { format!("{}", ps[0].display()) } else { format!("{} items in {}", ps.len(), folder.display()) };
    let say = format!("Delete {what} ({count} files, {}) {where_to}?", human(size));
    let details = json!({ "paths": paths, "folder": folder, "count": count, "bytes": size, "permanent": permanent });
    if let crate::control::Answer::No(why) = crate::control::ask("delete", &say, details) {
        return Err(format!("not deleted: {why}"));
    }
    if permanent {
        for p in &ps {
            let r = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
            r.map_err(|e| format!("could not delete {}: {e}", p.display()))?;
        }
    } else {
        recycle(&ps)?;
    }
    let left: Vec<String> = ps.iter().filter(|p| p.exists()).map(|p| p.display().to_string()).collect();
    if !left.is_empty() {
        return Err(format!("some items are still there: {}", left.join(", ")));
    }
    let undo = (!permanent).then(|| json!({ "kind": "restore_recycled", "paths": paths }));
    Ok((format!("Deleted {what} {where_to}."), undo))
}

fn common_parent(ps: &[PathBuf]) -> PathBuf {
    let mut base = ps[0].parent().map(Path::to_path_buf).unwrap_or_default();
    for p in &ps[1..] {
        while !p.starts_with(&base) {
            match base.parent() {
                Some(b) => base = b.to_path_buf(),
                None => break,
            }
        }
    }
    base
}

#[cfg(windows)]
fn recycle(ps: &[PathBuf]) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    let mut from: Vec<u16> = vec![];
    for p in ps {
        from.extend(p.to_string_lossy().encode_utf16());
        from.push(0);
    }
    from.push(0);
    // SAFETY: double-NUL-terminated list; struct zeroed then filled.
    let r = unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
        SHFileOperationW(&mut op)
    };
    if r == 0 { Ok(()) } else { Err(format!("Windows could not move it to the Recycle Bin (code {r})")) }
}
#[cfg(not(windows))]
fn recycle(_ps: &[PathBuf]) -> Result<(), String> {
    Err("not supported".into())
}

/// Puts recycled items back where they were (undo of a Recycle Bin delete).
pub fn restore_recycled(paths: &[String]) -> Result<String, String> {
    let list = paths.iter().map(|p| format!("'{}'", p.replace('\'', "''"))).collect::<Vec<_>>().join(",");
    let script = format!(
        "$want=@({list}); $bin=(New-Object -ComObject Shell.Application).NameSpace(10); $n=0; foreach($i in @($bin.Items())){{ $orig=Join-Path $bin.GetDetailsOf($i,1) $i.Name; if($want -contains $orig){{ $i.InvokeVerb('undelete'); $n++ }} }}; $n"
    );
    let out = crate::apps::hidden(std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]))
        .output()
        .map_err(|e| e.to_string())?;
    let n = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let back = paths.iter().filter(|p| Path::new(p).exists()).count();
    if back == paths.len() { Ok(format!("Restored {back} item(s) from the Recycle Bin.")) } else { Err(format!("restored {back} of {} (bin matched {n})", paths.len())) }
}

/// Moves or renames, after asking. Never overwrites.
pub fn move_path(from: &str, to: &str) -> Result<(String, Option<Value>), String> {
    crate::control::check_stop()?;
    let (f, t) = (clean(from)?, clean(to)?);
    if !f.exists() {
        return Err(format!("{} does not exist", f.display()));
    }
    let t = if t.is_dir() { t.join(f.file_name().unwrap_or_default()) } else { t };
    if t.exists() {
        return Err(format!("{} already exists; not overwriting", t.display()));
    }
    let say = format!("Move {} to {}?", f.display(), t.display());
    if let crate::control::Answer::No(why) = crate::control::ask("move", &say, json!({ "from": f, "to": t })) {
        return Err(format!("not moved: {why}"));
    }
    std::fs::rename(&f, &t).map_err(|e| format!("could not move: {e}"))?;
    if !t.exists() {
        return Err("the move did not happen".into());
    }
    Ok((format!("Moved to {}.", t.display()), Some(json!({ "kind": "move_back", "from": t, "to": f }))))
}

/// Writes a text file after asking (says whether it creates or overwrites).
pub fn write(path: &str, text: &str) -> Result<(String, Option<Value>), String> {
    crate::control::check_stop()?;
    let p = clean(path)?;
    let exists = p.exists();
    let say = if exists { format!("Overwrite {} ({} characters)?", p.display(), text.chars().count()) } else { format!("Create {}?", p.display()) };
    if let crate::control::Answer::No(why) = crate::control::ask(if exists { "overwrite" } else { "write" }, &say, json!({ "path": p })) {
        return Err(format!("not written: {why}"));
    }
    let old = if exists { std::fs::read(&p).ok() } else { None };
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&p, text).map_err(|e| format!("could not write: {e}"))?;
    let undo = match old {
        Some(_) => None, // old content is not kept in the undo log (could be private); overwrite is not undoable
        None => Some(json!({ "kind": "remove_created", "path": p })),
    };
    Ok((format!("{} {}.", if exists { "Overwrote" } else { "Created" }, p.display()), undo))
}
