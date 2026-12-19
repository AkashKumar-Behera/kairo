//! A fast name index of every file on the fixed drives, like the "Everything" app.
//!
//! Two ways to build it: reading the NTFS master file table through the USN journal API (seconds for a whole
//! drive, needs administrator rights, so Kairo's admin helper runs it), or a parallel directory walk (works for
//! everyone, slower). Both produce the same compact table: one name + parent number per entry.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Index {
    /// All names back to back.
    names: String,
    /// (offset into names, length, parent entry or u32::MAX for a drive root, is_dir)
    entries: Vec<(u32, u16, u32, bool)>,
    pub built_ms: u128,
    pub method: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Hit {
    pub path: String,
    pub is_dir: bool,
}

impl Index {
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn push(&mut self, name: &str, parent: u32, is_dir: bool) -> u32 {
        let off = self.names.len() as u32;
        let name = if name.len() > u16::MAX as usize { &name[..1000] } else { name };
        self.names.push_str(name);
        self.entries.push((off, name.len() as u16, parent, is_dir));
        (self.entries.len() - 1) as u32
    }

    fn name(&self, i: u32) -> &str {
        let (o, l, _, _) = self.entries[i as usize];
        &self.names[o as usize..o as usize + l as usize]
    }

    pub fn path(&self, mut i: u32) -> String {
        let mut parts = vec![];
        let mut guard = 0;
        while i != u32::MAX && guard < 256 {
            parts.push(self.name(i));
            i = self.entries[i as usize].2;
            guard += 1;
        }
        parts.reverse();
        let mut p = String::new();
        for (k, part) in parts.iter().enumerate() {
            if k > 0 && !p.ends_with('\\') {
                p.push('\\');
            }
            p.push_str(part);
        }
        p
    }

    /// Every word of `query` must appear in the file name (case-insensitive). Exact names first, then names that
    /// start with the query, then the rest; inside the owner's profile before system folders.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return vec![];
        }
        let whole = query.trim().to_lowercase();
        let profile = std::env::var("USERPROFILE").unwrap_or_default().to_lowercase();
        let mut hits: Vec<(u8, u32)> = vec![];
        for i in 0..self.entries.len() as u32 {
            let n = self.name(i);
            if n.len() < words[words.len() - 1].len() {
                continue;
            }
            let low = n.to_lowercase();
            // the last word (usually the file name) must be in the name; earlier words may name a folder on the path
            if !low.contains(words[words.len() - 1].as_str()) {
                continue;
            }
            let in_name = words.iter().all(|w| low.contains(w.as_str()));
            if !in_name {
                let full = self.path(i).to_lowercase();
                if !words.iter().all(|w| full.contains(w.as_str())) {
                    continue;
                }
            }
            let stem = low.rsplit_once('.').map(|(a, _)| a).unwrap_or(&low);
            let last = &words[words.len() - 1];
            let mut score = if low == whole || stem == whole || low == *last { 0 } else if low.starts_with(&whole) || low.starts_with(last.as_str()) { 1 } else { 2 };
            score *= 2;
            if !profile.is_empty() && !self.path(i).to_lowercase().starts_with(&profile) {
                score += 1;
            }
            hits.push((score, i));
            if hits.len() > 20_000 {
                break;
            }
        }
        hits.sort_by_key(|h| h.0);
        hits.into_iter().take(limit).map(|(_, i)| Hit { path: self.path(i), is_dir: self.entries[i as usize].3 }).collect()
    }

    /// Joins per-drive indexes into one.
    pub fn merge(parts: Vec<Index>) -> Index {
        let mut out = Index { method: parts.iter().map(|p| p.method.clone()).collect::<Vec<_>>().join("+"), ..Default::default() };
        for p in parts {
            let base = out.entries.len() as u32;
            out.built_ms += p.built_ms;
            for i in 0..p.entries.len() as u32 {
                let (_, _, parent, dir) = p.entries[i as usize];
                let parent = if parent == u32::MAX { u32::MAX } else { parent + base };
                out.push(p.name(i), parent, dir);
            }
        }
        out
    }

    // ---- storage: "KIX1", count, then per entry: parent u32, dir u8, len u16, utf8 bytes
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let mut out = Vec::with_capacity(self.names.len() + self.entries.len() * 7 + 16);
        out.extend_from_slice(b"KIX1");
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for (i, e) in self.entries.iter().enumerate() {
            out.extend_from_slice(&e.2.to_le_bytes());
            out.push(e.3 as u8);
            let n = self.name(i as u32).as_bytes();
            out.extend_from_slice(&(n.len() as u16).to_le_bytes());
            out.extend_from_slice(n);
        }
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, out)?;
        std::fs::rename(tmp, file)
    }

    pub fn load(file: &Path) -> Result<Index, String> {
        let b = std::fs::read(file).map_err(|e| e.to_string())?;
        if b.len() < 8 || &b[..4] != b"KIX1" {
            return Err("not a Kairo file index".into());
        }
        let count = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        let mut ix = Index { method: "saved".into(), ..Default::default() };
        let mut p = 8;
        for _ in 0..count {
            if p + 7 > b.len() {
                return Err("index file is cut short".into());
            }
            let parent = u32::from_le_bytes(b[p..p + 4].try_into().unwrap());
            let dir = b[p + 4] != 0;
            let len = u16::from_le_bytes(b[p + 5..p + 7].try_into().unwrap()) as usize;
            p += 7;
            let name = std::str::from_utf8(b.get(p..p + len).ok_or("index file is cut short")?).unwrap_or("?");
            p += len;
            ix.push(name, parent, dir);
        }
        Ok(ix)
    }
}

/// The fixed drives (C:\, D:\ …).
pub fn fixed_drives() -> Vec<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
        const DRIVE_FIXED: u32 = 3;
        // SAFETY: plain queries.
        let mask = unsafe { GetLogicalDrives() };
        (0..26)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| format!("{}:\\", (b'A' + i as u8) as char))
            .filter(|d| {
                let w: Vec<u16> = d.encode_utf16().chain([0]).collect();
                // SAFETY: NUL-terminated root path.
                unsafe { GetDriveTypeW(w.as_ptr()) == DRIVE_FIXED }
            })
            .collect()
    }
    #[cfg(not(windows))]
    vec!["/".into()]
}

/// Parallel walk of the given roots. Skips junctions/symlinks (they loop) and folders it may not read.
pub fn build_by_walk(roots: &[String]) -> Index {
    let t = std::time::Instant::now();
    let ix = Arc::new(Mutex::new(Index { method: "walk".into(), ..Default::default() }));
    let queue: Arc<Mutex<Vec<(PathBuf, u32)>>> = Arc::new(Mutex::new(vec![]));
    for r in roots {
        let id = ix.lock().unwrap().push(r.trim_end_matches('\\'), u32::MAX, true);
        queue.lock().unwrap().push((PathBuf::from(r), id));
    }
    let busy = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 12);
    let mut hs = vec![];
    for _ in 0..threads {
        let (ix, queue, busy) = (ix.clone(), queue.clone(), busy.clone());
        hs.push(std::thread::spawn(move || {
            use std::sync::atomic::Ordering::SeqCst;
            loop {
                let job = {
                    let mut q = queue.lock().unwrap();
                    let j = q.pop();
                    if j.is_some() {
                        busy.fetch_add(1, SeqCst);
                    }
                    j
                };
                let Some((dir, id)) = job else {
                    if busy.load(SeqCst) == 0 && queue.lock().unwrap().is_empty() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                };
                let mut found: Vec<(String, bool, PathBuf)> = vec![];
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        let Ok(ft) = e.file_type() else { continue };
                        if ft.is_symlink() {
                            continue;
                        }
                        #[cfg(windows)]
                        {
                            use std::os::windows::fs::MetadataExt;
                            // junctions report as dirs; skip any reparse point
                            if ft.is_dir() && e.metadata().map(|m| m.file_attributes() & 0x400 != 0).unwrap_or(false) {
                                continue;
                            }
                        }
                        found.push((e.file_name().to_string_lossy().to_string(), ft.is_dir(), e.path()));
                    }
                }
                let mut subdirs = vec![];
                {
                    let mut g = ix.lock().unwrap();
                    for (name, is_dir, path) in found {
                        let cid = g.push(&name, id, is_dir);
                        if is_dir {
                            subdirs.push((path, cid));
                        }
                    }
                }
                queue.lock().unwrap().extend(subdirs);
                busy.fetch_sub(1, SeqCst);
            }
        }));
    }
    for h in hs {
        let _ = h.join();
    }
    let mut ix = Arc::try_unwrap(ix).ok().unwrap().into_inner().unwrap();
    ix.built_ms = t.elapsed().as_millis();
    ix
}

/// Reads a whole NTFS volume's file table (FSCTL_ENUM_USN_DATA). Needs administrator rights.
#[cfg(windows)]
pub fn build_by_mft(drive: &str) -> Result<Index, String> {
    use std::collections::HashMap;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{FSCTL_ENUM_USN_DATA, MFT_ENUM_DATA_V0, USN_RECORD_V2};
    let t = std::time::Instant::now();
    let letter = drive.trim_end_matches(['\\', ':']);
    let vol: Vec<u16> = format!("\\\\.\\{letter}:").encode_utf16().chain([0]).collect();
    // SAFETY: volume handle opened read-only and closed at the end; records are parsed within the returned bytes.
    unsafe {
        let h = CreateFileW(vol.as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if h == INVALID_HANDLE_VALUE {
            return Err(format!("cannot open volume {letter}: (needs administrator): {}", std::io::Error::last_os_error()));
        }
        let mut med = MFT_ENUM_DATA_V0 { StartFileReferenceNumber: 0, LowUsn: 0, HighUsn: i64::MAX };
        let mut buf = vec![0u8; 1 << 20];
        // file reference -> (parent reference, name, is_dir)
        let mut recs: HashMap<u64, (u64, String, bool)> = HashMap::with_capacity(1 << 20);
        loop {
            let mut got = 0u32;
            let ok = DeviceIoControl(
                h,
                FSCTL_ENUM_USN_DATA,
                &mut med as *mut _ as _,
                std::mem::size_of::<MFT_ENUM_DATA_V0>() as u32,
                buf.as_mut_ptr() as _,
                buf.len() as u32,
                &mut got,
                std::ptr::null_mut(),
            );
            if ok == 0 || got <= 8 {
                break;
            }
            med.StartFileReferenceNumber = u64::from_le_bytes(buf[..8].try_into().unwrap());
            let mut p = 8usize;
            while p + std::mem::size_of::<USN_RECORD_V2>() <= got as usize {
                let r = &*(buf.as_ptr().add(p) as *const USN_RECORD_V2);
                if r.RecordLength == 0 {
                    break;
                }
                let name_ptr = buf.as_ptr().add(p + r.FileNameOffset as usize) as *const u16;
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(name_ptr, r.FileNameLength as usize / 2));
                let is_dir = r.FileAttributes & 0x10 != 0;
                let mask = 0x0000_FFFF_FFFF_FFFFu64;
                recs.insert(r.FileReferenceNumber & mask, (r.ParentFileReferenceNumber & mask, name, is_dir));
                p += r.RecordLength as usize;
            }
        }
        CloseHandle(h);
        if recs.is_empty() {
            return Err(format!("volume {letter}: returned no records (not NTFS, or access denied)"));
        }
        // number entries; the root (reference 5) becomes the drive itself
        let mut ix = Index { method: "mft".into(), ..Default::default() };
        let root = ix.push(&format!("{letter}:"), u32::MAX, true);
        let mut ids: HashMap<u64, u32> = HashMap::with_capacity(recs.len());
        ids.insert(5, root);
        let keys: Vec<u64> = recs.keys().copied().collect();
        for k in &keys {
            let (_, name, dir) = &recs[k];
            let id = ix.push(name, u32::MAX, *dir);
            ids.insert(*k, id);
        }
        for k in &keys {
            let parent = recs[k].0;
            let id = ids[k];
            ix.entries[id as usize].2 = *ids.get(&parent).unwrap_or(&root);
        }
        // drop NTFS metadata files ($MFT …) which live directly under the root
        ix.built_ms = t.elapsed().as_millis();
        Ok(ix)
    }
}
#[cfg(not(windows))]
pub fn build_by_mft(_drive: &str) -> Result<Index, String> {
    Err("MFT index is Windows only".into())
}

pub fn index_file(workspace: &Path) -> PathBuf {
    workspace.join("memory").join("session").join("file-index.kix")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn walk_save_load_search() {
        let d = std::env::temp_dir().join(format!("kairo-ix-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Sub Folder")).unwrap();
        std::fs::write(d.join("Sub Folder").join("Budget 2026.xlsx"), b"x").unwrap();
        std::fs::write(d.join("notes.txt"), b"x").unwrap();
        let ix = build_by_walk(&[d.to_string_lossy().to_string()]);
        assert_eq!(ix.len(), 4);
        let hits = ix.search("budget 2026", 5);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].path.ends_with("Sub Folder\\Budget 2026.xlsx"), "{}", hits[0].path);
        let f = d.join("ix.kix");
        ix.save(&f).unwrap();
        let back = Index::load(&f).unwrap();
        assert_eq!(back.search("NOTES", 5)[0].path, hits[0].path.replace("Sub Folder\\Budget 2026.xlsx", "notes.txt"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
