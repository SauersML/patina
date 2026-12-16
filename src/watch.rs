// `patina --play x.song --watch`: save the file, and the music goes on from
// the place it is at, with the new text.
//
// A thread of its own looks at the song's file, not at the patches and
// recordings it names. When the text has changed it builds a
// second engine, starts it a few seconds before the place that is playing
// (audition.rs, as `--range` does) and runs it, faster than time, until it is
// AHEAD_S in front of the music. Then it hands engine and player to the audio
// callback, with the first FADE_S already rendered. The callback plays the old
// engine up to the very sample where the new one stands, crosses over and
// swaps the two. So it never runs two engines at once, and asks for no memory
// and waits for no lock; the old engine goes back to the thread to be freed.
//
// The place is a beat, not a second: a new tempo does not jump. A text that
// does not parse is reported, and the song plays on as it was. What `--range`
// approximates is approximate here too: a note held for longer than the
// pre-roll is struck afresh, free-running oscillators start elsewhere. Notes
// held on a keyboard end with the old engine, and knobs turned in the window
// go back to where the song has them.

use crate::audition::{channel_of, Audition};
use crate::song::{load_song_with_patch, Player, Song, SongClock};
use crate::voice_manager::VoiceManager;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// How often the file is looked at. A text counts once two looks agree.
const LOOK_EVERY: Duration = Duration::from_millis(40);
/// How far in front of the music a new engine is when it is handed over: more
/// than a buffer of the sound card and the time FADE_S takes to render.
const AHEAD_S: f64 = 0.12;
const FADE_S: f64 = 0.03;
/// An engine that has not caught up by then never will.
const GIVE_UP: Duration = Duration::from_secs(20);

/// An engine at its place in a song.
struct Take {
    vm: VoiceManager,
    player: Player,
    /// The sample of the song now playing where this one comes in, and what it
    /// plays from there while the other fades out.
    at: u64,
    fade: Vec<(f32, f32)>,
    /// It arrived after that sample and has not been heard.
    late: bool,
}

/// What the thread and the audio callback hand each other.
#[derive(Default)]
struct Handover {
    /// How many samples of the song have been played.
    played: AtomicU64,
    /// Nobody plays any more.
    over: AtomicBool,
    to_callback: Mutex<Option<Box<Take>>>,
    to_thread: Mutex<Option<Box<Take>>>,
}

/// The callback's side.
pub struct Relay {
    handover: Arc<Handover>,
    coming: Option<Box<Take>>,
    done: Option<Box<Take>>,
}

/// A file as it was at one moment.
pub struct Seen {
    stamp: Option<(SystemTime, u64)>,
    text: Option<Vec<u8>>,
}

/// Look at the file before its song is loaded: what is saved while it loads is
/// then news.
pub fn look(path: &str) -> Seen {
    // (the stamp first, for the same reason)
    Seen { stamp: stamp(path), text: std::fs::read(path).ok() }
}

fn stamp(path: &str) -> Option<(SystemTime, u64)> {
    let about = std::fs::metadata(path).ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// Follow the song at `path`, which was `seen`, then read as `song`, and is
/// about to be played on an engine with `voices` voices.
pub fn follow(path: &str, seen: Seen, patch: Option<&str>, song: &Song, sample_rate: f32, voices: usize) -> Relay {
    let handover = Arc::new(Handover::default());
    let watcher = Watcher {
        path: path.to_string(),
        patch: patch.map(str::to_string),
        clock: song.clock.clone(),
        score: score(song),
        sample_rate,
        voices,
        handover: Arc::clone(&handover),
        since: Instant::now(),
    };
    std::thread::spawn(move || watcher.run(seen));
    Relay::new(handover)
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.handover.over.store(true, Ordering::Relaxed);
    }
}

impl Relay {
    fn new(handover: Arc<Handover>) -> Self {
        Self { handover, coming: None, done: None }
    }

    /// What to play instead of `out`, the sample `player` and `vm` have just
    /// made; in time, `player` and `vm` become the new ones.
    #[inline]
    pub fn cross(&mut self, player: &mut Player, vm: &mut VoiceManager, out: (f32, f32)) -> (f32, f32) {
        let played = player.frame();
        self.handover.played.store(played, Ordering::Relaxed);
        if self.coming.is_none() {
            if played % 64 == 0 {
                self.trade(played);
            }
            return out;
        }
        let Some(take) = &mut self.coming else { return out };
        // (this sample is number `played - 1`)
        let Some(k) = played.checked_sub(take.at + 1).map(|k| k as usize) else { return out };
        let Some(new) = take.fade.get(k) else { return out };
        let up = 0.5 - 0.5 * (std::f32::consts::PI * (k + 1) as f32 / take.fade.len() as f32).cos();
        let mixed = (out.0 + up * (new.0 - out.0), out.1 + up * (new.1 - out.1));
        if k + 1 == take.fade.len() {
            std::mem::swap(vm, &mut take.vm);
            std::mem::swap(player, &mut take.player);
            self.done = self.coming.take();
        }
        mixed
    }

    /// Give back what is done with, and see whether something has come.
    fn trade(&mut self, played: u64) {
        if self.done.is_some() {
            if let Some(mut to) = self.handover.to_thread.try_lock().filter(|to| to.is_none()) {
                *to = self.done.take();
            }
            return;
        }
        let Some(mut take) = self.handover.to_callback.try_lock().and_then(|mut from| from.take()) else { return };
        take.late = take.at < played;
        let place = if take.late { &mut self.done } else { &mut self.coming };
        *place = Some(take);
    }
}

struct Watcher {
    path: String,
    patch: Option<String>,
    /// The time map of the song that plays, and what its tracks do.
    clock: SongClock,
    score: Score,
    sample_rate: f32,
    voices: usize,
    handover: Arc<Handover>,
    /// When the instrument was switched on.
    since: Instant,
}

impl Watcher {
    fn run(mut self, first: Seen) {
        let Seen { stamp: mut seen, text: mut known } = first;
        let mut settled = true;
        while !self.over() {
            std::thread::sleep(LOOK_EVERY);
            let stamp = stamp(&self.path);
            if stamp != seen {
                (seen, settled) = (stamp, false);
                continue;
            }
            if settled {
                continue;
            }
            settled = true;
            // (an editor may be putting a new file in its place just now)
            let Ok(text) = std::fs::read(&self.path) else { continue };
            if known.as_ref() == Some(&text) {
                continue;
            }
            known = Some(text);
            let saved = Instant::now();
            match self.change() {
                Ok((beat, what)) => {
                    println!("{what}. Plays from beat {beat:.0} on ({:.1} s)", saved.elapsed().as_secs_f32())
                }
                Err(e) => eprintln!("{}: {e}\n(the song plays on as it was)", self.path),
            }
        }
    }

    fn over(&self) -> bool {
        self.handover.over.load(Ordering::Relaxed)
    }

    /// Put the file's song in the place of the one that plays. Says on which
    /// beat, and what is new.
    fn change(&mut self) -> Result<(f64, String), String> {
        let song = load_song_with_patch(&self.path, self.patch.as_deref())?;
        let (clock, new) = (song.clock.clone(), score(&song));
        let what = differences(&self.score, &new, &clock);
        let rate = self.sample_rate as f64;
        let handover = Arc::clone(&self.handover);
        let now = || handover.played.load(Ordering::Relaxed) as f64 / rate;
        let mut take = self.start(song, now())?;
        let mut ahead = AHEAD_S;
        loop {
            self.catch_up(&mut take, &clock, || now() + ahead)?;
            let beat = beat_at(&clock, take.player.frame() as f64 / rate);
            *handover.to_callback.lock() = Some(take);
            let back = loop {
                if self.over() {
                    return Ok((beat, what));
                }
                std::thread::sleep(Duration::from_millis(5));
                if let Some(back) = handover.to_thread.lock().take() {
                    break back;
                }
            };
            if !back.late {
                (self.clock, self.score) = (clock, new);
                return Ok((beat, what));
            }
            (take, ahead) = (back, 2.0 * ahead);
        }
    }

    /// An engine for `song`, a pre-roll before the place that is `now` seconds
    /// into the song that plays.
    fn start(&self, mut song: Song, now: f64) -> Result<Box<Take>, String> {
        let from = same_place(&self.clock, &song.clock, now);
        let there = Audition { range: Some(format!("{from}s..")), ..Audition::default() };
        let cut = there.cut(&mut song)?;
        let mut vm = VoiceManager::new(self.sample_rate, self.voices);
        vm.on_for(self.since.elapsed().as_secs_f64());
        let player = Player::cut_in(&mut vm, song, from - cut.preroll_s);
        Ok(Box::new(Take { vm, player, at: 0, fade: Vec::new(), late: false }))
    }

    /// Run `take` to the place `until` seconds into the song that plays, which
    /// moves, and let it play its first FADE_S there.
    fn catch_up(&self, take: &mut Take, clock: &SongClock, until: impl Fn() -> f64) -> Result<(), String> {
        let rate = self.sample_rate as f64;
        let began = Instant::now();
        let Take { vm, player, .. } = take;
        while (player.frame() as f64) < rate * same_place(&self.clock, clock, until()) {
            for _ in 0..64 {
                player.step(vm);
                vm.render_next();
            }
            if began.elapsed() > GIVE_UP {
                return Err("the new text takes too long to render to catch up with the music".into());
            }
        }
        let at = (rate * same_place(clock, &self.clock, player.frame() as f64 / rate)).round() as u64;
        let fade = (0..(FADE_S * rate) as usize).map(|_| {
            player.step(vm);
            vm.render_next()
        });
        take.fade = fade.collect();
        take.at = at;
        Ok(())
    }
}

/// What every track plays: when, and a hash of what. Its notes, knobs, patch
/// and instrument; not a recording's settings, nor how the buses are wired.
type Score = BTreeMap<String, Vec<(f64, u64)>>;

fn score(song: &Song) -> Score {
    let mut out = Score::new();
    let hash = |text: &str| {
        let mut h = DefaultHasher::new();
        h.write(text.as_bytes());
        h.finish()
    };
    let name = |channel: u16| song.tracks.iter().find(|t| t.1 == channel).map_or("the whole song", |t| t.0.as_str());
    for (i, kind) in song.instruments.iter().enumerate() {
        let channel = crate::physical::INSTRUMENT_CHANNEL_BASE + i as u16;
        out.entry(name(channel).into()).or_default().push((0.0, hash(&format!("{kind:?}"))));
    }
    for (i, patch) in song.channels.iter().enumerate() {
        out.entry(name(i as u16 + 1).into()).or_default().push((0.0, hash(&format!("{patch:?}"))));
    }
    for e in &song.events {
        let channel = channel_of(&e.kind);
        // (a track may have another number now)
        let what = format!("{:?}", e.kind).replace(&format!("channel: {channel}"), "");
        out.entry(name(channel).into()).or_default().push((e.time, hash(&what)));
    }
    out
}

/// `bass and lead changed from beat 32`, in words.
fn differences(old: &Score, new: &Score, clock: &SongClock) -> String {
    let none = Vec::new();
    let mut tracks: Vec<&str> = Vec::new();
    let mut first = f64::INFINITY;
    for name in old.keys().chain(new.keys().filter(|k| !old.contains_key(*k))) {
        let (a, b) = (old.get(name).unwrap_or(&none), new.get(name).unwrap_or(&none));
        if a != b {
            let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
            let at = |x: &Vec<(f64, u64)>| x.get(same).map_or(f64::INFINITY, |e| e.0);
            first = first.min(at(a)).min(at(b));
            tracks.push(name);
        }
    }
    match tracks.as_slice() {
        [] => "No track has new notes, knobs or patches".into(),
        [some @ .., last] if some.len() < 5 => {
            let some = if some.is_empty() { String::new() } else { format!("{} and ", some.join(", ")) };
            format!("{some}{last} changed from beat {:.0} on", beat_at(clock, first))
        }
        all => format!("{} tracks changed from beat {:.0} on", all.len(), beat_at(clock, first)),
    }
}

/// The beat of a song `seconds` in (of a MIDI file, the second).
fn beat_at(clock: &SongClock, seconds: f64) -> f64 {
    let Some(time_of) = &clock.time_of else { return seconds };
    let (mut lo, mut hi) = (0.0, 16.0);
    while time_of(hi) < seconds && hi < 1e6 {
        (lo, hi) = (hi, 2.0 * hi);
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        *(if time_of(mid) < seconds { &mut lo } else { &mut hi }) = mid;
    }
    hi
}

/// Where in `to` the place `seconds` into `from` is.
fn same_place(from: &SongClock, to: &SongClock, seconds: f64) -> f64 {
    match &to.time_of {
        Some(time_of) if from.time_of.is_some() => time_of(beat_at(from, seconds)),
        _ => seconds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48000.0;
    /// Two sines. (With the panel's three detuned oscillators two takes of the
    /// same text beat differently: up to 4 dB in half a second.)
    const SONG: &str = "bpm 120\ntail 1\ntrack a\n(A3:1.5 R:0.5)x8\ntrack b gain=0.5\n(E4:4)x4\n\
        automate a.waveform\n0\nautomate a.osc2_level\n0\nautomate a.osc3_level\n0\n\
        automate b.waveform\n0\nautomate b.osc2_level\n0\nautomate b.osc3_level\n0\n";

    fn song(text: &str) -> Song {
        crate::song::parse_song_text(text).unwrap()
    }

    fn watcher(text: &str) -> Watcher {
        Watcher {
            path: String::new(),
            patch: None,
            clock: song(text).clock,
            score: score(&song(text)),
            sample_rate: RATE,
            voices: 10,
            handover: Arc::default(),
            since: Instant::now(),
        }
    }

    /// `SONG` for `seconds`, with `new` handed over while second 5 plays.
    fn play(new: Option<&str>, seconds: f64) -> (Vec<f32>, u64, Relay, Player) {
        let watcher = watcher(SONG);
        let mut relay = Relay::new(Arc::clone(&watcher.handover));
        let mut at = 0;
        if let Some(new) = new {
            let new = song(new);
            let clock = new.clock.clone();
            let mut take = watcher.start(new, 5.0).unwrap();
            watcher.catch_up(&mut take, &clock, || 5.0 + AHEAD_S).unwrap();
            at = take.at;
            *watcher.handover.to_callback.lock() = Some(take);
        }
        let mut vm = VoiceManager::new(RATE, 10);
        let mut player = Player::cut_in(&mut vm, song(SONG), 0.0);
        let out = (0..(seconds * RATE as f64) as usize)
            .map(|_| {
                player.step(&mut vm);
                let out = vm.render_next();
                relay.cross(&mut player, &mut vm, out).0
            })
            .collect();
        (out, at, relay, player)
    }

    fn level(x: &[f32]) -> f32 {
        10.0 * (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).log10()
    }

    fn steepest(x: &[f32]) -> f32 {
        x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    /// The same text again: every half second is as loud as without it,
    /// and the crossing has no step in it.
    #[test]
    fn the_same_text_plays_on() {
        let ((plain, ..), (crossed, at, relay, player)) = (play(None, 8.0), play(Some(SONG), 8.0));
        let at = at as usize;
        assert!((5.1 * RATE as f64..5.2 * RATE as f64).contains(&(at as f64)), "{at}");
        assert_eq!(plain[..at], crossed[..at]);
        assert_ne!(plain[at + 2000..], crossed[at + 2000..], "it never changed over");
        assert_eq!(player.frame(), 8 * RATE as u64);
        for (k, (a, b)) in plain.chunks(24000).zip(crossed.chunks(24000)).enumerate() {
            let (a, b) = (level(a), level(b));
            assert!((a - b).abs() < 1.5 || a.max(b) < -60.0, "half second {k}: {a} dB, then {b}");
        }
        let around = &crossed[at - 100..at + 2000];
        assert!(steepest(around) < 1.3 * steepest(&plain), "{} {}", steepest(around), steepest(&plain));
        // and the old engine went back to be freed
        assert!(relay.done.is_none() && relay.handover.to_thread.lock().as_ref().is_some_and(|t| !t.late));
    }

    /// A new tempo takes over on the same beat, and new notes are heard.
    #[test]
    fn a_new_tempo_keeps_its_beat() {
        let new = SONG.replace("bpm 120", "bpm 60").replace("A3", "R");
        let (_, at, _, player) = play(Some(&new), 6.0);
        // beat 10.24 is second 5.12 at 120 and 10.24 at 60
        let left = 6.0 - at as f64 / RATE as f64;
        let place = player.frame() as f64 / RATE as f64;
        assert!((place - (2.0 * at as f64 / RATE as f64 + left)).abs() < 1e-3, "{place}");
    }

    /// One that comes after its moment goes back unheard.
    #[test]
    fn a_late_take_goes_back() {
        let watcher = watcher(SONG);
        let clock = watcher.clock.clone();
        let mut take = watcher.start(song(SONG), 0.0).unwrap();
        watcher.catch_up(&mut take, &clock, || 0.01).unwrap();
        let mut relay = Relay::new(Arc::clone(&watcher.handover));
        *watcher.handover.to_callback.lock() = Some(take);
        relay.trade(48000);
        relay.trade(48064);
        assert!(watcher.handover.to_thread.lock().as_ref().is_some_and(|t| t.late));
    }

    /// The window closes while a take waits: the thread ends too.
    #[test]
    fn it_ends_with_the_music() {
        let path = std::env::temp_dir().join(format!("patina-watch-{}.song", std::process::id()));
        std::fs::write(&path, SONG).unwrap();
        let mut watcher = watcher(SONG);
        watcher.path = path.to_str().unwrap().into();
        let relay = Relay::new(Arc::clone(&watcher.handover));
        let seen = look(&watcher.path);
        std::fs::write(&path, SONG.replace("A3", "F#3")).unwrap();
        let handover = Arc::clone(&watcher.handover);
        let thread = std::thread::spawn(move || watcher.run(seen));
        // what was saved after the first look has come
        let began = Instant::now();
        while handover.to_callback.lock().is_none() {
            assert!(began.elapsed() < GIVE_UP, "nothing came");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(relay);
        thread.join().unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn it_says_what_changed() {
        let said = |new: &str| {
            let (old, new) = (song(SONG), song(new));
            differences(&score(&old), &score(&new), &new.clock)
        };
        assert_eq!(said(SONG), "No track has new notes, knobs or patches");
        assert_eq!(said(&SONG.replace("(E4:4)x4", "(E4:4)x2 (F4:4)x2")), "b changed from beat 8 on");
        assert_eq!(said(&SONG.replace("gain=0.5", "gain=0.6").replace("A3", "B3")), "a and b changed from beat 0 on");
        // a track in front gives the others new numbers, no more
        assert_eq!(said(&SONG.replace("track a", "track c\nC5:4\ntrack a")), "c changed from beat 0 on");
    }

    #[test]
    fn beats_and_seconds_go_both_ways() {
        let clock = song("bpm 60\nautomate bpm\n60 120:8\ntrack a\n(C4:4)x8\n").clock;
        let time_of = clock.time_of.clone().unwrap();
        for beat in [0.0, 0.5, 7.0, 31.0, 100.0] {
            assert!((beat_at(&clock, time_of(beat)) - beat).abs() < 1e-6, "{beat}");
        }
    }
}
