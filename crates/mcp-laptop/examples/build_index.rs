//! cargo run -p kairo-mcp-laptop --example build_index --release -- [walk|mft] <out.kix>
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let how = a.first().map(String::as_str).unwrap_or("walk");
    let out = std::path::PathBuf::from(a.get(1).cloned().unwrap_or("file-index.kix".into()));
    let drives = kairo_mcp_laptop::fileindex::fixed_drives();
    let ix = if how == "mft" {
        match kairo_mcp_laptop::fileindex::build_by_mft(&drives[0]) {
            Ok(i) => i,
            Err(e) => {
                eprintln!("mft: {e}");
                std::process::exit(1)
            }
        }
    } else {
        kairo_mcp_laptop::fileindex::build_by_walk(&drives)
    };
    ix.save(&out).unwrap();
    println!("{} entries on {:?} by {} in {} ms -> {}", ix.len(), drives, ix.method, ix.built_ms, out.display());
    let t = std::time::Instant::now();
    let hits = ix.search("agents.md", 5);
    println!("search 'agents.md': {} hits in {} ms; first {:?}", hits.len(), t.elapsed().as_millis(), hits.first().map(|h| &h.path));
}
