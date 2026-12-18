// What it costs to have something on the disk, and what a file's name goes through while a
// new text takes the old one's place. Standard library only: rustc -O measure.rs, then
// ./measure FOLDER.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

fn say(what: &str, mut all: Vec<Duration>) {
    all.sort();
    let ms = |part: f64| all[((all.len() - 1) as f64 * part) as usize].as_secs_f64() * 1e3;
    println!("{what}: middle {:.3} ms, 95 of 100 below {:.3}, longest {:.3} ({} times)", ms(0.5), ms(0.95), ms(1.0), all.len());
}

fn costs(dir: &Path) -> io::Result<()> {
    let line = format!("{}\n", "x".repeat(199));
    let mut journal = OpenOptions::new().create(true).append(true).open(dir.join("journal"))?;
    let (mut bare, mut flushed) = (Vec::new(), Vec::new());
    for n in 0..400 {
        let began = Instant::now();
        journal.write_all(line.as_bytes())?;
        if n % 2 == 0 {
            journal.sync_data()?;
            flushed.push(began.elapsed());
        } else {
            bare.push(began.elapsed());
        }
    }
    say("a line of 200 bytes, not flushed", bare);
    say("a line of 200 bytes, flushed", flushed);
    let (song, new, text) = (dir.join("a.song"), dir.join("a.tmp"), "x".repeat(20_000));
    fs::write(&song, &text)?;
    let (mut whole, mut gap, mut folder) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..200 {
        let began = Instant::now();
        let mut file = File::create(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_data()?;
        drop(file);
        whole.push(began.elapsed());
        let was = dir.join(format!("a.{n}.was"));
        let began = Instant::now();
        fs::rename(&song, &was)?;
        place(&new, &song)?;
        gap.push(began.elapsed());
        if cfg!(unix) {
            let began = Instant::now();
            File::open(dir)?.sync_all()?;
            folder.push(began.elapsed());
        }
        fs::remove_file(was)?;
    }
    say("a new text of 20 kB, flushed", whole);
    say("two steps, old one away and new one there", gap);
    if !folder.is_empty() {
        say("the folder flushed", folder);
    }
    Ok(())
}

/// Only where nothing is.
#[cfg(not(windows))]
fn place(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}

#[cfg(windows)]
use there::place;

#[cfg(windows)]
mod there {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, how: u32) -> i32;
        fn ReplaceFileW(old: *const u16, new: *const u16, was: *const u16, how: u32, a: *mut c_void, b: *mut c_void) -> i32;
        fn MoveFileTransactedW(from: *const u16, to: *const u16, call: *const c_void, data: *const c_void, how: u32, all: *mut c_void) -> i32;
        fn CloseHandle(it: *mut c_void) -> i32;
    }

    #[link(name = "ktmw32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn CreateTransaction(a: *mut c_void, id: *mut c_void, o: u32, l: u32, f: u32, most: u32, name: *const u16) -> *mut c_void;
        fn CommitTransaction(it: *mut c_void) -> i32;
    }

    fn name(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    fn ok(done: i32) -> io::Result<()> {
        if done == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    pub fn place(from: &Path, to: &Path) -> io::Result<()> {
        ok(unsafe { MoveFileExW(name(from).as_ptr(), name(to).as_ptr(), 0) })
    }

    pub fn replace(new: &Path, song: &Path, was: &Path) -> io::Result<()> {
        ok(unsafe { ReplaceFileW(name(song).as_ptr(), name(new).as_ptr(), name(was).as_ptr(), 0, null_mut(), null_mut()) })
    }

    pub fn both_at_once(new: &Path, song: &Path, was: &Path) -> io::Result<()> {
        unsafe {
            let all = CreateTransaction(null_mut(), null_mut(), 0, 0, 0, 0, null());
            if all as isize == -1 {
                return Err(io::Error::last_os_error());
            }
            let step = |a: &Path, b: &Path| ok(MoveFileTransactedW(name(a).as_ptr(), name(b).as_ptr(), null(), null(), 0, all));
            let done = step(song, was).and_then(|()| step(new, song)).and_then(|()| ok(CommitTransaction(all)));
            CloseHandle(all);
            done
        }
    }
}

fn two_steps(new: &Path, song: &Path, was: &Path) -> io::Result<()> {
    fs::rename(song, was)?;
    place(new, song).inspect_err(|_| drop(place(was, song)))
}

/// The name is never empty, but the second step replaces whatever is there by then.
fn second_name(new: &Path, song: &Path, was: &Path) -> io::Result<()> {
    fs::hard_link(song, was)?;
    fs::rename(new, song)
}

type Way = fn(&Path, &Path, &Path) -> io::Result<()>;

/// One writes again and again, and an editor saves in between, each time as soon as its last
/// save has been taken. How often is nothing there, and is every save found again?
fn race(dir: &Path, what: &str, way: Way) -> io::Result<()> {
    let dir = dir.join(what.replace(' ', "-"));
    fs::create_dir_all(&dir)?;
    let song = dir.join("a.song");
    fs::write(&song, "ours")?;
    let (over, looks, empty) = (AtomicBool::new(false), AtomicUsize::new(0), AtomicUsize::new(0));
    let (mut done, mut failed, mut why, mut took) = (0, 0, String::new(), Vec::new());
    let mut found: HashSet<String> = HashSet::new();
    let saved = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !over.load(SeqCst) {
                looks.fetch_add(1, SeqCst);
                if matches!(fs::symlink_metadata(&song), Err(e) if e.kind() == ErrorKind::NotFound) {
                    empty.fetch_add(1, SeqCst);
                }
            }
        });
        let editor = scope.spawn(|| {
            let (mut saved, mut n, new) = (Vec::new(), 0, dir.join("editor.new"));
            while !over.load(SeqCst) {
                // (an editor's save that is still there would only be replaced by its own next one)
                if fs::read_to_string(&song).is_ok_and(|text| text == "ours") {
                    n += 1;
                    let text = format!("save {n}");
                    if fs::write(&new, &text).is_ok() && fs::rename(&new, &song).is_ok() {
                        saved.push(text);
                    }
                }
            }
            saved
        });
        let since = Instant::now();
        for n in 0.. {
            if since.elapsed() > Duration::from_secs(5) {
                break;
            }
            let (new, was) = (dir.join("a.tmp"), dir.join(format!("a.{n}.was")));
            if fs::write(&new, "ours").is_err() {
                continue;
            }
            let began = Instant::now();
            match way(&new, &song, &was) {
                Ok(()) => (done, _) = (done + 1, took.push(began.elapsed())),
                Err(e) => (failed, why) = (failed + 1, e.to_string()),
            }
            if let Ok(text) = fs::read_to_string(&was) {
                found.insert(text);
                let _ = fs::remove_file(was);
            }
            if done == 0 && failed > 50 {
                break;
            }
        }
        over.store(true, SeqCst);
        editor.join().unwrap()
    });
    found.extend(fs::read_to_string(&song).ok());
    found.extend(fs::read_to_string(dir.join("a.tmp")).ok());
    let lost = saved.iter().filter(|text| !found.contains(*text)).count();
    println!(
        "{what}: {done} times, {failed} failed {why}; nothing there in {} of {} looks; {lost} of {} saves lost",
        empty.load(SeqCst),
        looks.load(SeqCst),
        saved.len()
    );
    if !took.is_empty() {
        say("   each", took);
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let dir = PathBuf::from(std::env::args().nth(1).expect("a folder"));
    fs::create_dir_all(&dir)?;
    println!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    costs(&dir)?;
    let mut ways: Vec<(&str, Way)> = vec![("two steps", two_steps), ("second name", second_name)];
    #[cfg(windows)]
    ways.extend([("ReplaceFile", there::replace as Way), ("one transaction", there::both_at_once as Way)]);
    for (what, way) in ways.drain(..) {
        if let Err(e) = race(&dir, what, way) {
            println!("{what}: {e}");
        }
    }
    Ok(())
}
