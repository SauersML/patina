

#[test]
fn the_typo_hunt() {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    let env = |k: &str, or: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (seconds, seed, big) = (env("HUNT_SECONDS", 5), env("HUNT_SEED", 1), env("HUNT_BIG", 0) == 1);
    let last = std::env::var("HUNT_LAST").unwrap_or_default();
    let mut songs = Vec::new();
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/songs")).unwrap() {
        let path = entry.unwrap().path();
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let start = std::time::Instant::now();
        if path.extension().is_some_and(|e| e == "song") && parse_song_gens(&text, None).is_ok() && start.elapsed().as_millis() < 60 {
            songs.push((path.file_stem().unwrap().to_string_lossy().to_string(), text));
        }
    }
    songs.sort();
    println!("HUNT {} songs, seed {seed}, big {big}", songs.len());
    let found: Arc<Mutex<BTreeMap<String, (u64, String)>>> = Default::default();
    let at: Arc<Mutex<String>> = Default::default();
    let hook = (found.clone(), at.clone());
    std::panic::set_hook(Box::new(move |info| {
        let what = info.payload();
        let what = what.downcast_ref::<String>().cloned().or(what.downcast_ref::<&str>().map(|s| s.to_string()));
        let place = format!("{} {}", info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default(), what.unwrap_or_default().chars().take(110).collect::<String>());
        let key: String = place.split(' ').next().unwrap().to_string();
        let mut found = hook.0.lock().unwrap();
        let slot = found.entry(key).or_insert_with(|| (0, format!("{place}\n{}", hook.1.lock().unwrap())));
        slot.0 += 1;
    }));
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut roll = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as usize % n.max(1)
    };
    let odd = ["0", "-1", "-0.5", "0.0001", "999", "1e3", "nan", "inf", "", "x", "é", ":", "@", "=", "..", "(", ")", "[", "]", "{", "}", "|", "~", ">", "<", "*", "x0", "x3", "-", "#", ",", "/", "%"];
    let huge = ["1e9", "99999999999", "1e300", "-1e9", "4294967296", "x100000", "0.0000000001"];
    let end = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    let (mut n, mut fine, mut slow) = (0u64, 0u64, (0u128, String::new()));
    while std::time::Instant::now() < end {
        let (name, text) = &songs[roll(songs.len())];
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let mut told = format!("    in {name}:");
        for _ in 0..1 + roll(2) {
            let l = roll(lines.len());
            if lines[l].trim().is_empty() || lines[l].starts_with('#') {
                continue;
            }
            let was = lines[l].clone();
            let chars: Vec<char> = was.chars().collect();
            let word = odd[roll(odd.len())];
            let word = if big && roll(2) == 0 { huge[roll(huge.len())] } else { word };
            let mut cuts: Vec<usize> = (0..chars.len()).filter(|&i| " :@=.()[]{},|".contains(chars[i])).collect();
            cuts.push(chars.len());
            let c = roll(cuts.len());
            let (a, b) = (if c == 0 { 0 } else { (cuts[c - 1] + 1).min(cuts[c]) }, cuts[c]);
            let s = |r: &[char]| r.iter().collect::<String>();
            lines[l] = match roll(8) {
                0 => { let i = roll(chars.len()); format!("{}{}", s(&chars[..i]), s(&chars[i + 1..])) }
                1 => { let i = roll(chars.len()); format!("{}{word}{}", s(&chars[..i]), s(&chars[i..])) }
                2 => format!("{}{}", s(&chars[..a]), s(&chars[b..])),
                3 | 4 => format!("{}{word}{}", s(&chars[..a]), s(&chars[b..])),
                5 => s(&chars[..roll(chars.len())]),
                6 => { let i = roll(chars.len()); s(&chars[i..]) }
                _ => String::new(),
            };
            told += &format!("\n      line {}: {}\n        now: {}", l + 1, was.chars().take(150).collect::<String>(), lines[l].chars().take(150).collect::<String>());
        }
        let text = lines.join("\n");
        if !last.is_empty() {
            std::fs::write(&last, &told).unwrap();
        }
        *at.lock().unwrap() = told.clone();
        let start = std::time::Instant::now();
        if let Ok(Ok(_)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parse_song_gens(&text, None))) {
            fine += 1;
        }
        let took = start.elapsed().as_millis();
        if took > slow.0 {
            slow = (took, told);
        }
        n += 1;
    }
    let _ = std::panic::take_hook();
    println!("HUNT {n} garbled songs, {fine} still read; the slowest took {} ms\n{}", slow.0, slow.1);
    for (count, first) in found.lock().unwrap().values() {
        println!("HUNT PANIC {count} times: {first}");
    }
}

