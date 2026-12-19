//! Print the slash commands the real agy lists. cargo run -p kairo-agyterm --example agy_commands -- <cwd>
fn main() {
    let cwd = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or(".".into()));
    let t = kairo_agyterm::Term::spawn("agy", &[], &cwd, &[], 120, 40, |_| {}).unwrap();
    t.wait_for("for shortcuts", 60000);
    let t0 = std::time::Instant::now();
    let list = t.read_slash_commands();
    eprintln!("{} commands in {:.1}s", list.len(), t0.elapsed().as_secs_f32());
    for c in &list {
        println!("{:<22} {}", c.name, c.description);
    }
    println!("--- prompt after: {:?}", t.rows().iter().find(|r| r.starts_with('>')));
}
