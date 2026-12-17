// How long until a change is heard while the song plays, as the window has it:
// a thread that wants a block when a sound card would, `watch.rs` beside it, and
// hands that change notes, turn knobs or bring tracks.
//
//   cargo run --release --example heard -- [SONG] [--from S] [--for S]
//       [--every S] [--hands N] [--what notes|knobs|tracks] [--block FRAMES]
//       [--texts FOLDER]
//
// With a folder it plays the first .song in it, and each change is the next one.
// Without a song it plays eight bars of its own, round and round. A time runs
// from the call of `Line::say` to the sample that has the change in it, at the
// moment a sound card would play that sample: one block after it was asked for. A
// text that a later one has overtaken is heard with that one.

use patina::hand::{Edit, Hand};
use patina::song::{read_song, Player};
use patina::voice_manager::VoiceManager;
use patina::watch;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const RATE: f32 = 48000.0;
/// As in the app.
const VOICES: usize = 20;

const EIGHT_BARS: &str = "\
bpm 112
track keys patch=pulsechord gain=0.5 reverb_send=0.3
([A3 C4 E4]:3 R:1 [F3 A3 C4]:3 R:1 [G3 B3 D4]:3 R:1 [E3 G3 B3]:3 R:1 [A3 C4 E4]:3 R:1 [F3 A3 C4]:3 R:1 [D3 F3 A3]:3 R:1 [E3 G#3 B3]:3 R:1)x12
track bass patch=heartbass gain=0.8
(A1:1.5 A1:0.5 E2:1 A1:1 F1:1.5 F1:0.5 C2:1 F1:1 G1:1.5 G1:0.5 D2:1 G1:1 E1:1.5 E1:0.5 B1:1 E1:1)x24
track drums kit=909 gain=0.8
(BD:0.5 CH:0.5 SD:0.5 CH:0.5)x192
";

/// What the sound thread says: which change has come in, and when its first sample
/// is heard.
struct Heard {
    at: Instant,
    /// When the engine began with that block.
    made: Instant,
}

/// What a thread has had so far.
#[derive(Clone, Copy, Default)]
struct Spent {
    /// Pages of memory that the system had to hand out when they were first touched. (A Mac
    /// says it for the whole program only.)
    pages: i64,
    /// How often another thread was given its processor. (On a Mac: any thread's.)
    aside: i64,
    /// Seconds of a processor, and those of all other threads.
    cpu: f64,
    others: f64,
}

#[cfg(all(any(target_os = "linux", target_os = "macos"), target_pointer_width = "64"))]
fn spent() -> Spent {
    extern "C" {
        fn getrusage(who: i32, usage: *mut [i64; 34]) -> i32;
        fn clock_gettime(clock: i32, time: *mut [i64; 2]) -> i32;
    }
    // (whose usage; the clocks of this thread's processor time and of the program's)
    let (whose, its, all) = if cfg!(target_os = "linux") { (1, 3, 2) } else { (0, 16, 12) };
    let mut usage = [0; 34];
    let clock = |which: i32| {
        let mut time = [0; 2];
        // SAFETY: on 64-bit Linux and on a Mac this struct is two longs
        unsafe { clock_gettime(which, &mut time) };
        time[0] as f64 + 1e-9 * time[1] as f64
    };
    // SAFETY: there it is as long as 18 longs, or 34 with what some systems keep free
    unsafe { getrusage(whose, &mut usage) };
    let cpu = clock(its);
    Spent { pages: usage[8], aside: usage[17], cpu, others: clock(all) - cpu }
}

#[cfg(not(all(any(target_os = "linux", target_os = "macos"), target_pointer_width = "64")))]
fn spent() -> Spent {
    Spent::default()
}

/// One block: when it began, its number, how long it took, what it cost, and whether a
/// change came in.
struct Took {
    began: Instant,
    block: usize,
    seconds: f64,
    cost: Spent,
    changed: bool,
}

struct Blocks {
    all: usize,
    /// Those that took longer than they last. (Not those that this thread was woken too
    /// late for: that is the machine's doing.)
    late: usize,
    /// The longest one took, seconds.
    worst: f64,
    busy: f64,
    each: Vec<Took>,
}

fn main() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| {
        let i = args.iter().position(|a| a == flag)?;
        args.remove(i);
        (i < args.len()).then(|| args.remove(i))
    };
    let number = |text: Option<String>, or: f64| text.map_or(Ok(or), |t| t.parse::<f64>().map_err(|e| format!("{t}: {e}")));
    let (from, lasts) = (number(take("--from"), 0.0)?, number(take("--for"), 60.0)?);
    let (every, hands) = (number(take("--every"), 3.0)?, number(take("--hands"), 1.0)? as usize);
    let block = number(take("--block"), 512.0)? as usize;
    let mut what = take("--what").unwrap_or_else(|| "notes".into());
    let mut texts_to_come = Vec::new();
    if let Some(folder) = take("--texts") {
        let all = std::fs::read_dir(&folder).map_err(|e| format!("{folder}: {e}"))?.flatten().map(|it| it.path());
        let mut all: Vec<_> = all.filter(|p| p.extension().is_some_and(|e| e == "song")).collect();
        all.sort();
        what = format!("the {} texts in {folder}", all.len());
        args = all.iter().take(1).map(|p| p.display().to_string()).collect();
        texts_to_come = all.iter().skip(1).rev().filter_map(|p| std::fs::read_to_string(p).ok()).collect();
    }
    let (path, text) = match args.first() {
        Some(path) => (path.clone(), std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?),
        None => ("eight-bars.song".to_string(), EIGHT_BARS.to_string()),
    };

    let mut song = read_song(&path, &text)?;
    let relay = watch::follow(&path, None, None, &song, &[], RATE, VOICES);
    let line = relay.line();
    let mut vm = VoiceManager::new(RATE, VOICES);
    let player = Player::new(&mut vm, song.copy_to_play());
    line.play(song, Some(from));

    let stop = Arc::new(AtomicBool::new(false));
    let (say, hear) = mpsc::channel();
    let sound = std::thread::spawn({
        let stop = Arc::clone(&stop);
        move || play(vm, player, relay, block, &say, &stop)
    });
    // (the song has to be where it was sent)
    while line.answer().is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    while hear.try_recv().is_ok() {}
    std::thread::sleep(Duration::from_secs(1));

    let mut hand = Hand::read(&text, Path::new(&path).parent())?;
    let mut said: Vec<(String, Instant)> = Vec::new();
    // (which text each change that was heard had, and when)
    let (mut texts, mut heard) = (Vec::new(), Vec::new());
    let mut refused = Vec::new();
    let mut dice = 1u32;
    let began = Instant::now();
    let mut next = 0.0;
    loop {
        let now = began.elapsed().as_secs_f64();
        if every > 0.0 && now >= next && now < lasts {
            let text = match texts_to_come.pop() {
                Some(text) => text,
                None if what.starts_with("the ") => break,
                None => {
                    hand = changed(hand, &what, said.len(), &mut dice)?;
                    hand.text.clone()
                }
            };
            said.push((text.clone(), Instant::now()));
            line.say(text, None);
            next += every / hands as f64;
        }
        texts.extend(line.song().map(|it| (it.0, Instant::now())));
        heard.extend(hear.try_iter());
        refused.extend(line.answer().and_then(Result::err));
        if now > lasts + 3.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    stop.store(true, Ordering::Relaxed);
    let mut blocks = sound.join().map_err(|_| "the sound thread broke")?;

    println!(
        "{path}, {what}, every {every} s from {hands}, blocks of {block}: {} blocks, {} late, the longest {:.1} ms of {:.1}, busy {:.0} %",
        blocks.all,
        blocks.late,
        1e3 * blocks.worst,
        1e3 * block as f64 / RATE as f64,
        100.0 * blocks.busy
    );
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        // (while it starts, everything is touched for the first time)
        blocks.each.retain(|b| b.block as f64 * block as f64 > 2.0 * RATE as f64);
        let since = |b: &Took| {
            let last = said.iter().rev().find(|it| it.1 <= b.began)?;
            Some((b.began - last.1).as_secs_f64())
        };
        let lasts = block as f64 / RATE as f64;
        println!("  since a change: blocks, middle and longest ms, over 0.4 of their time, what other threads worked meanwhile (ms), new pages");
        for (from, to) in [(0.0, 0.05), (0.05, 0.1), (0.1, 0.2), (0.2, 0.4), (0.4, 0.8), (0.8, 1.6), (1.6, 9.0)] {
            let mut took: Vec<&Took> = blocks.each.iter().filter(|b| since(b).is_some_and(|s| (from..to).contains(&s))).collect();
            took.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
            let (Some(middle), Some(longest)) = (took.get(took.len() / 2), took.last()) else { continue };
            let sum = |of: &dyn Fn(&Took) -> f64| took.iter().map(|b| of(b)).sum::<f64>();
            println!(
                "    {from:.2} to {to:.2} s: {:5}  {:5.1} {:5.1}  {:4}  {:7.0}  {:7.0}",
                took.len(),
                1e3 * middle.seconds,
                1e3 * longest.seconds,
                took.iter().filter(|b| b.seconds > 0.4 * lasts).count(),
                1e3 * sum(&|b| b.cost.others),
                sum(&|b| b.cost.pages as f64),
            );
        }
        for changed in [true, false] {
            let such = || blocks.each.iter().filter(|b| b.changed == changed);
            let (most, all) = such().fold((0, 0), |(most, all), b| (b.cost.pages.max(most), all + b.cost.pages));
            println!("  {} blocks {} a change: {all} new pages, at most {most} in one", such().count(), if changed { "with" } else { "without" });
        }
        blocks.each.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
        for b in blocks.each.iter().take(10) {
            let Spent { pages, aside, cpu, others } = b.cost;
            let news = if b.changed { ", a change came in" } else { "" };
            let ago = since(b).map_or("before the first change".into(), |s| format!("{s:.2} s after one was said"));
            println!(
                "  block {}: {:.1} ms, {:.1} of a processor, others {:.1}, {pages} new pages, put aside {aside} times, {ago}{news}",
                b.block,
                1e3 * b.seconds,
                1e3 * cpu,
                1e3 * others
            );
        }
    }
    if said.is_empty() {
        return Ok(());
    }
    // The text of a change is told right after it. (So is one that was given up, with
    // no change before it.) Every text is heard with the first that took over and is
    // no older.
    let mut waits = Vec::new();
    let which = |heard: &Heard| {
        let (text, _) = texts.iter().find(|(_, told)| *told >= heard.made)?;
        Some((said.iter().rposition(|it| it.0 == *text)?, heard.at))
    };
    let taken: Vec<(usize, Instant)> = heard.iter().filter_map(which).collect();
    for (k, (_, at)) in said.iter().enumerate() {
        if let Some(there) = taken.iter().find(|t| t.0 >= k) {
            waits.push(there.1.saturating_duration_since(*at).as_secs_f64());
        }
    }
    let never = said.len() - waits.len();
    waits.sort_by(f64::total_cmp);
    let last = taken.last().is_some_and(|t| t.0 + 1 == said.len());
    let gap = taken.windows(2).map(|w| (w[1].1 - w[0].1).as_secs_f64()).fold(0.0, f64::max);
    let at = |share: f64| waits.get(((waits.len() as f64 - 1.0) * share).round() as usize).copied().unwrap_or(f64::NAN);
    println!(
        "  {} said, {} took over, {never} never heard; the last text plays: {last}; longest without news {gap:.2} s",
        said.len(),
        taken.len()
    );
    println!("  until heard: middle {:.0} ms, 9 of 10 within {:.0} ms, worst {:.0} ms", 1e3 * at(0.5), 1e3 * at(0.9), 1e3 * at(1.0));
    refused.dedup();
    refused.iter().take(3).for_each(|why| println!("  refused: {why}"));
    Ok(())
}

/// Ask for a block when a sound card would.
fn play(
    mut vm: VoiceManager,
    mut player: Player,
    mut relay: watch::Relay,
    block: usize,
    say: &mpsc::Sender<Heard>,
    stop: &AtomicBool,
) -> Blocks {
    let seconds = |frames: usize| Duration::from_secs_f64(frames as f64 / RATE as f64);
    let mut out = Blocks { all: 0, late: 0, worst: 0.0, busy: 0.0, each: Vec::with_capacity(100_000) };
    let (began, mut known, mut sum) = (Instant::now(), 0, 0.0f32);
    while !stop.load(Ordering::Relaxed) {
        let asked = began + seconds(out.all * block);
        std::thread::sleep(asked.saturating_duration_since(Instant::now()));
        let (start, before) = (Instant::now(), spent());
        let mut news = None;
        for k in 0..block {
            player.step(&mut vm);
            let x = vm.render_next();
            sum += relay.cross(&mut player, &mut vm, x).0.abs();
            if relay.changes() != known {
                (known, news) = (relay.changes(), Some(k));
            }
        }
        let (took, after) = (start.elapsed().as_secs_f64(), spent());
        let cost = Spent {
            pages: after.pages - before.pages,
            aside: after.aside - before.aside,
            cpu: after.cpu - before.cpu,
            others: after.others - before.others,
        };
        out.each.push(Took { began: start, block: out.all, seconds: took, cost, changed: news.is_some() });
        out.all += 1;
        out.late += usize::from(took > seconds(block).as_secs_f64());
        out.worst = out.worst.max(took);
        out.busy += took;
        if let Some(k) = news {
            say.send(Heard { at: asked + seconds(block + k), made: start }).ok();
        }
    }
    assert!(sum.is_finite(), "the engine broke");
    out.busy /= began.elapsed().as_secs_f64();
    out
}

/// The song after one more change.
fn changed(hand: Hand, what: &str, count: usize, dice: &mut u32) -> Result<Hand, String> {
    let mut roll = |sides: usize| {
        *dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*dice >> 8) as usize % sides
    };
    match what {
        "notes" => {
            for _ in 0..1000 {
                let step = roll(hand.steps.len());
                let by = [-12, -5, -2, 2, 5, 12][roll(6)];
                if let Ok(moved) = hand.edit(step, Edit::Pitch { note: 0, by }) {
                    return Ok(moved.hand);
                }
            }
            Err("no note can be moved".into())
        }
        // (the last line of that name counts)
        "knobs" => {
            let name = hand.song.tracks[roll(hand.song.tracks.len())].0.clone();
            hand.again(&format!("{}\nautomate {name}.gain\n{:.2}\n", hand.text, 0.4 + 0.01 * roll(50) as f64))
        }
        "tracks" => {
            let key = ["A4", "C5", "E5", "G5"][roll(4)];
            // (six at most: the oldest goes)
            let old = format!("track new{} ", count.wrapping_sub(6));
            let text = hand.text.trim_end().split("\n\n").filter(|part| !part.starts_with(&old)).collect::<Vec<_>>().join("\n\n");
            hand.again(&format!("{text}\n\ntrack new{count} patch=heartbass gain=0.3\n({key}:0.5 R:0.5)x64"))
        }
        _ => Err(format!("--what {what}: notes, knobs or tracks")),
    }
}
