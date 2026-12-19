//! Drive the real interactive agy and dump its screen after each step.
//! cargo run -p kairo-agyterm --example agy_probe -- <cwd> <step>...   step = "wait:ms" | "type:text" | "key:esc|f6|f7|enter|up|down|tab" | "dump" | "quiet:ms"
use kairo_agyterm::{keys, Term};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::path::PathBuf::from(&a[0]);
    let log = std::sync::Arc::new(std::sync::Mutex::new(std::fs::File::create(std::env::temp_dir().join("agy-probe.raw")).unwrap()));
    let l2 = log.clone();
    // AGY_EXTRA="--no-server" adds arguments (Kairo's Standard mode uses --no-server with its own profile)
    let mut args: Vec<String> = vec!["--model".into(), "gemini-helium-low".into(), "--effort".into(), "low".into()];
    args.extend(std::env::var("AGY_EXTRA").unwrap_or_default().split_whitespace().map(str::to_string));
    let t = Term::spawn(
        "agy",
        &args,
        &cwd,
        &[],
        std::env::var("COLS").ok().and_then(|v| v.parse().ok()).unwrap_or(120),
        std::env::var("ROWS").ok().and_then(|v| v.parse().ok()).unwrap_or(40),
        move |b| {
            use std::io::Write;
            let _ = l2.lock().unwrap().write_all(b);
        },
    )
    .unwrap();
    let t0 = std::time::Instant::now();
    for step in &a[1..] {
        let (k, v) = step.split_once(':').unwrap_or((step.as_str(), ""));
        match k {
            "wait" => std::thread::sleep(std::time::Duration::from_millis(v.parse().unwrap())),
            "quiet" => {
                t.wait_quiet(v.parse().unwrap(), 30000);
            }
            "until" => {
                let ok = t.wait_for(v, 60000);
                println!("[until {v:?}: {ok} at {:.1}s]", t0.elapsed().as_secs_f32());
            }
            "type" => t.send(v).unwrap(),
            "line" => t.type_line(v).unwrap(),
            "key" => t
                .send(match v {
                    "esc" => keys::ESC,
                    "f6" => keys::F6,
                    "f7" => keys::F7,
                    "enter" => keys::ENTER,
                    "up" => keys::UP,
                    "down" => keys::DOWN,
                    "tab" => keys::TAB,
                    "right" => "\x1b[C",
                    "left" => "\x1b[D",
                    "ctrlc" => keys::CTRL_C,
                    _ => panic!("key {v}"),
                })
                .unwrap(),
            "dump" => {
                println!("===== {:.1}s alt={} =====", t0.elapsed().as_secs_f32(), t.alternate_screen());
                for (i, r) in t.rows().iter().enumerate() {
                    if !r.is_empty() {
                        println!("{i:02}|{r}");
                    }
                }
            }
            _ => panic!("step {step}"),
        }
    }
    t.kill();
}
