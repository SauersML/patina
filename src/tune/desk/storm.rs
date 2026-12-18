// Lab only, never for main. An editor saves a song at a random moment of our own save, 4000 times. How many of its
// saves does nobody here ever see? And how long is the instant in which that can happen?

use super::{tests, write};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

const N: u64 = 4000;

type Way = fn(&Path, &str, &str) -> Result<bool, String>;
type Editor = fn(&Path, &str) -> std::io::Result<()>;

/// main before all this: `Desk::save` looks, then the new file is written, and then it takes the song's name.
fn today(path: &Path, was: &str, text: &str) -> Result<bool, String> {
    let all = || -> std::io::Result<bool> {
        if std::fs::read(path)? != was.as_bytes() {
            return Ok(false);
        }
        let new = path.with_file_name(".today.tmp");
        let mut f = std::fs::File::create(&new)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::set_permissions(&new, std::fs::metadata(path)?.permissions())?;
        std::fs::rename(&new, path)?;
        Ok(true)
    };
    all().map_err(|e| e.to_string())
}

/// As it is with this commit: changing places, or the lock on Windows.
fn now(path: &Path, was: &str, text: &str) -> Result<bool, String> {
    tests::can_swap(true);
    write(path, was, text)
}

/// The same where a disk can't change places.
#[cfg(not(windows))]
fn network(path: &Path, was: &str, text: &str) -> Result<bool, String> {
    tests::can_swap(false);
    write(path, was, text)
}

fn new_file(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("swp");
    std::fs::write(&new, text)?;
    std::fs::rename(new, path)
}

fn same_file(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}

/// The older call, which most editors on Windows use.
#[cfg(windows)]
fn new_file_the_old_way(path: &Path, text: &str) -> std::io::Result<()> {
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(file: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let name = |path: &Path| -> Vec<u16> { std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect() };
    let new = path.with_extension("swp");
    std::fs::write(&new, text)?;
    // SAFETY: both names end with a zero and live until the call is over.
    let done = unsafe { MoveFileExW(name(&new).as_ptr(), name(path).as_ptr(), 1) != 0 };
    if done { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

fn number(text: &str) -> Option<(u64, u64)> {
    let (i, k) = text.split_once(' ')?;
    Some((i.parse().ok()?, k.parse().ok()?))
}

fn one(dir: &Path, (way_is, way): (&str, Way), (editor_is, save): (&str, Editor)) {
    let path = dir.join("storm.song");
    std::fs::write(&path, "0 0").unwrap();
    let begin = Instant::now();
    for k in 0..100 {
        way(&path, &format!("0 {k}"), &format!("0 {}", k + 1)).unwrap();
    }
    let round = begin.elapsed() / 100;
    // (we wait a moment before our second look. The editor aims at what comes before that)
    let waits = way_is.starts_with("now") && !cfg!(windows);
    let naps = if waits { 50 } else { 0 };
    let begin = Instant::now();
    for _ in 0..naps {
        std::thread::sleep(super::AN_EDITOR);
    }
    let aim = round.saturating_sub(begin.elapsed() / 50).max(Duration::from_micros(20));
    let (seen, rounds, over) = (AtomicU64::new(0), AtomicU64::new(0), AtomicBool::new(false));
    let (mut faster, mut two, mut failed) = (0u64, 0u64, 0u64);
    let (mut unread, mut why) = (0u64, String::new());
    let (lost, refused) = std::thread::scope(|all| {
        let editor = all.spawn(|| {
            let (mut lost, mut refused) = (0u64, 0u64);
            for i in 1..=N {
                let (since, wait) = (Instant::now(), aim.mul_f64((i * 7919 % 1000) as f64 / 1000.0));
                while since.elapsed() < wait {
                    std::hint::spin_loop();
                }
                // (an editor that is turned away says so, and somebody saves again)
                while save(&path, &format!("{i} 0")).is_err() {
                    refused += 1;
                    std::thread::yield_now();
                }
                let from = rounds.load(SeqCst);
                while seen.load(SeqCst) < i && rounds.load(SeqCst) < from + 3 {
                    std::hint::spin_loop();
                }
                lost += (seen.load(SeqCst) < i) as u64;
            }
            over.store(true, SeqCst);
            (lost, refused)
        });
        while !over.load(SeqCst) {
            let was = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                (unread, why) = (unread + 1, format!("{e}"));
                String::new()
            });
            if let Some((i, k)) = number(&was) {
                seen.fetch_max(i, SeqCst);
                match way(&path, &was, &format!("{i} {}", k + 1)) {
                    Ok(true) => {}
                    Ok(false) => faster += 1,
                    Err(e) if e.contains("before") => {
                        two += 1;
                        let beside = std::fs::read_dir(dir).unwrap().flatten().map(|file| file.path());
                        for file in beside.filter(|file| file.to_string_lossy().contains(".before")) {
                            let since = Instant::now();
                            let mut there = None;
                            while there.is_none() && since.elapsed() < Duration::from_millis(100) {
                                there = number(&std::fs::read_to_string(&file).unwrap_or_default());
                            }
                            seen.fetch_max(there.map_or(0, |(i, _)| i), SeqCst);
                            let _ = std::fs::remove_file(file);
                        }
                    }
                    Err(e) => (failed, why) = (failed + 1, e),
                }
            }
            rounds.fetch_add(1, SeqCst);
        }
        editor.join().unwrap()
    });
    println!(
        "STORM {way_is} | {editor_is}: {lost} of {N} never seen (one save of ours takes {} us, aimed at the first {}; theirs faster {faster}, \
         two at once {two}, ours failed {failed}, theirs turned away {refused}, not to be read {unread}; {why})",
        round.as_micros(),
        aim.as_micros()
    );
}

fn times(what: &str, mut one: impl FnMut() -> Duration) {
    let mut all: Vec<Duration> = (0..1000).map(|_| one()).collect();
    all.sort();
    println!("INSTANT {what}: middle {} us, 95% {} us, worst {} us", all[500].as_micros(), all[950].as_micros(), all[999].as_micros());
}

#[test]
fn storm() {
    let dir = std::env::temp_dir().join(format!("patina-storm-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let [one_file, other] = ["one", "other"].map(|name| dir.join(name));
    [&one_file, &other].into_iter().for_each(|file| std::fs::write(file, "").unwrap());
    println!("SWAP in {}: {:?}", dir.display(), super::places::rename(&one_file, &other, super::places::SWAP));
    let ways: &[(&str, Way)] = &[
        ("today", today),
        ("now", now),
        #[cfg(not(windows))]
        ("now, on a disk that can't change places", network),
    ];
    let editors: &[(&str, Editor)] = &[
        ("a new file takes the name", new_file),
        ("writes in the song's file", same_file),
        #[cfg(windows)]
        ("a new file, the older call", new_file_the_old_way),
    ];
    for way in ways {
        for editor in editors {
            one(&dir, *way, *editor);
        }
    }
    let [path, new, old] = ["t.song", "t.new", "t.old"].map(|name| dir.join(name));
    std::fs::write(&path, "a song").unwrap();
    times("today, from the look to the end", || {
        let begin = Instant::now();
        today(&path, "a song", "a song").unwrap();
        begin.elapsed()
    });
    #[cfg(windows)]
    times("now, from the lock to the end", || {
        std::fs::write(&new, "a song").unwrap();
        let begin = Instant::now();
        let held = super::places::hold(&path).unwrap();
        std::fs::read(&path).unwrap();
        std::fs::rename(&new, &path).unwrap();
        let took = begin.elapsed();
        drop(held);
        took
    });
    #[cfg(not(windows))]
    times("a second name, from there to the end", || {
        std::fs::write(&new, "a song").unwrap();
        let begin = Instant::now();
        std::fs::hard_link(&path, &old).unwrap();
        std::fs::rename(&new, &path).unwrap();
        let took = begin.elapsed();
        std::fs::remove_file(&old).unwrap();
        took
    });
    let _ = &old;
    std::fs::remove_dir_all(&dir).unwrap();
}
