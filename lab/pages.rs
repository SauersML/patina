// SECS seconds of every song (or ONLY=a,b), hashed; RAW=dir also keeps the samples; LANES=n splits the cards, ENGINE=n renders one song on n threads.
use std::sync::{atomic::{AtomicUsize, Ordering::SeqCst}, Mutex};
#[test]
fn pages() {
    let env = |k: &str| std::env::var(k).ok();
    let secs: usize = env("SECS").and_then(|v| v.parse().ok()).unwrap_or(25);
    let lanes: usize = env("LANES").and_then(|v| v.parse().ok()).unwrap_or(1);
    let threads: usize = env("THREADS").and_then(|v| v.parse().ok()).unwrap_or(4);
    let engine: usize = env("ENGINE").and_then(|v| v.parse().ok()).unwrap_or(1);
    let only = env("ONLY");
    let _ = engine;
    let mut names: Vec<String> = std::fs::read_dir("songs").unwrap().filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".song"))
        .filter(|n| only.as_ref().map_or(true, |o| o.split(',').any(|x| n == &format!("{x}.song")))).collect();
    names.sort();
    let (next, out) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| for _ in 0..threads {
        s.spawn(|| loop {
            let Some(name) = names.get(next.fetch_add(1, SeqCst)) else { break };
            let line = match patina::song::load_song(&format!("songs/{name}")) {
                Err(e) => format!("{name} ERR {}", e.lines().next().unwrap_or("")),
                Ok(song) => {
                    let (mut h, mut bad, mut peak, mut raw) = (0xcbf29ce484222325u64, 0, 0f32, Vec::new());
                    for (l, r) in patina::song::render_offline_threads(&song, 48000.0, None, engine).with_card_lanes(lanes).take(secs * 48000) {
                        for x in [l, r] {
                            for b in x.to_le_bytes() { h = (h ^ b as u64).wrapping_mul(0x100000001b3); }
                            bad += !x.is_finite() as usize;
                            peak = peak.max(x.abs());
                            raw.extend(x.to_le_bytes());
                        }
                    }
                    if let Some(d) = env("RAW") { std::fs::write(format!("{d}/{name}.f32"), &raw).unwrap(); }
                    format!("{name} {h:016x} peak {peak:.3} bad {bad}")
                }
            };
            out.lock().unwrap().push(line);
        });
    });
    let mut v = out.into_inner().unwrap(); v.sort();
    std::fs::write(env("OUT").unwrap() + ".side", patina::SIDE).unwrap();
    std::fs::write(env("OUT").unwrap(), v.join("\n") + "\n").unwrap();
}
