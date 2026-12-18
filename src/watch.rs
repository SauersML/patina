// `patina --play x.song --watch`: save the file, and the music goes on from
// the place it is at, with the new text.
//
// A thread of its own looks at the song's file, not at the patches and
// recordings it names. The engine that plays goes on with the new notes and knobs,
// and new tracks join it (watch/turn.rs): one hears nothing but the change.
//
// Where that can't be, the thread builds a
// second engine, starts it a few seconds before the place that is playing
// (audition.rs, as `--range` does) and runs it, faster than time, until it is
// AHEAD_S in front of the music. Then it hands engine and player to the audio
// callback, with the first FADE_S already rendered. The callback plays the old
// engine up to the very sample where the new one stands, crosses over and
// swaps the two. So it never runs two engines at once, and asks for no memory
// and waits for no lock; the old engine goes back to the thread to be freed.
//
// Texts may come faster than engines can be built. What is under way is finished
// then, and the last text comes next: so none waits for ever.
//
// The place is a beat, not a second: a new tempo does not jump. A text that
// does not parse is reported, and the song plays on as it was. What `--range`
// approximates is approximate here too: a note held for longer than the
// pre-roll is struck afresh, free-running oscillators start elsewhere. A knob
// that neither text sets stays where the window has it, and a sound picked
// there keeps its macros, unless a text has macros for all tracks.
//
// What a player holds goes on. The callback leaves word of the keys, the pedal
// and the wheels; the thread presses each key on the new engine at the moment
// it was really pressed, if that is in the pre-roll, else at its start. What
// the hands do after that, in the last tenth of a second, the callback makes up
// for as it swaps: such a key is heard twice. A key let go before the swap ends
// with the old engine, its release too. A synth block that the window has put
// under the keys goes over to the new engine as it sounds, with a gap of FADE_S.
//
// The window can ask for something else on the same way (`Line::play`): a song
// from one of its seconds on, or silence. That place stands still, so the new
// engine comes in as soon as it is ready, after the end of a song as well. Or it
// has a text of its own (`Line::say`), which takes over as a saved one does. A song
// that is opened at rest (`at_rest`) is over before it has begun, so it waits for
// the window.

use crate::audition::{channel_of, Audition, PREROLL_S, RING_S};
use crate::drums::kit_for_channel;
use crate::keys::{self, HeldKey, Offer, Wheels};
use crate::physical::{instrument_for_channel, InstrumentKind};
use crate::sampler::slot_for_channel;
use crate::song::recordings::Recordings;
use crate::song::{
    end_seconds, load_song_with_patch, read_song_on, EventKind, Param, Player, Song, SongClock, PARAM_DEFS,
};
use crate::voice_manager::{ParamValues, VoiceManager};
use parking_lot::{Condvar, Mutex};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use turn::Turn;

mod numbers;
mod turn;

/// How often the file is looked at. A text counts once two looks agree.
const LOOK_EVERY: Duration = Duration::from_millis(40);
/// And how often, without a file, whether anybody still plays.
const REST: Duration = Duration::from_secs(1);
/// How far in front of the music a new engine is when it is handed over: more
/// than a buffer of the sound card and the time FADE_S takes to render.
const AHEAD_S: f64 = 0.12;
/// The same for a song that goes on in the engine that plays, where nothing is
/// rendered: a buffer or two.
const TURN_AHEAD_S: f64 = 0.02;
const FADE_S: f64 = 0.03;
/// The pre-roll where the window sends a song: somebody waits for it, and with a
/// second less it is as close to the whole song (docs/performance.md).
const BEFORE_S: f64 = 2.0;
/// An engine that has not caught up by then never will.
const GIVE_UP: Duration = Duration::from_secs(20);
/// One that the window waits for and that is not fetched by then: there is no output.
const NO_OUTPUT: Duration = Duration::from_secs(1);
const SOMETHING_ELSE: &str = "something else is to be played";
/// How long after its key went down a hit on a drum may be made up for: a later
/// one would be heard as a second hit. And the start of a recording, which has
/// gone on since.
const HIT_S: f64 = 0.005;
const REEL_S: f64 = 0.3;

/// What the player's hands do.
struct Grip {
    /// The keys held, the longest first, and when each went down: on which
    /// sample since the sound was switched on.
    keys: Vec<(i64, HeldKey)>,
    wheels: Wheels,
    /// Where the knobs in the window stand.
    knobs: ParamValues,
    /// What the next key plays.
    channel: u16,
    /// Which of those samples this was, and how far the song is ahead of them.
    now: i64,
    song: i64,
}

impl Default for Grip {
    /// Idle hands, with room for every key there is.
    fn default() -> Self {
        Self {
            keys: Vec::with_capacity(256),
            wheels: Wheels::default(),
            knobs: ParamValues::default(),
            channel: 0,
            now: 0,
            song: 0,
        }
    }
}

impl Grip {
    /// See what the hands do on `vm`, on sample `now`, when `played` samples of
    /// the song have been played. Asks for no memory.
    fn look(&mut self, vm: &VoiceManager, now: i64, played: u64) {
        self.keys.clear();
        self.keys.extend(vm.keys_held().map(|key| (now - key.age as i64, key)));
        self.keys.sort_unstable_by_key(|k| k.0);
        (self.wheels, self.knobs) = (vm.wheels(), vm.params);
        (self.channel, self.now, self.song) = (vm.keys_channel(), now, played as i64 - now);
    }
}

/// A sound the keyboard has: its channel on the old engine and on the new one,
/// and how long after its key went down a note may still be struck, seconds.
struct Reach {
    old: u16,
    new: u16,
    late: f64,
}

/// The tracks the keyboard can play (`--keys`), and where they are; None: the
/// text has no such track now.
type Named = Vec<(String, Option<u16>)>;

/// An engine at its place in a song.
struct Take {
    vm: VoiceManager,
    player: Player,
    /// The sample of the song now playing where this one comes in (None: at
    /// once), and what it plays from there while the other fades out.
    at: Option<u64>,
    fade: Vec<(f32, f32)>,
    keys: Named,
    reach: Vec<Reach>,
    /// The knobs that neither text sets: they are the player's.
    free: Vec<Param>,
    /// What this engine knows of the hands.
    told: Grip,
}

impl Take {
    /// Do on this engine what the hands have done, up to the sample that `until`
    /// says. The audio callback calls it too: it asks for no memory.
    fn follow(&mut self, hands: &Grip, until: impl Fn() -> i64) {
        let Self { vm, reach, free, told, .. } = self;
        let rate = vm.sample_rate() as f64;
        let up = |t: &(i64, HeldKey)| !hands.keys.iter().any(|h| h.1.note == t.1.note);
        if told.keys.iter().any(up) {
            // A key let go while the pedal was down would still be held, so the
            // pedal has been up since, wherever it is now
            vm.set_sustain_pedal(false);
            told.wheels.pedal = false;
            told.keys.iter().filter(|t| up(t)).for_each(|t| vm.note_off(t.1.note));
            told.keys.retain(|t| !up(t));
        }
        if told.knobs != hands.knobs {
            // (a saved patch has no pitch shift, so `read` below doesn't know it, and
            // new macros put it to their start)
            let own = free.contains(&Param::PitchShift);
            let shift = if own { hands.knobs.pitch_shift } else { vm.params.pitch_shift };
            if vm.params.wiring != hands.knobs.wiring && free.contains(&Param::Macro1) {
                vm.set_macros(0, hands.knobs.wiring);
            }
            if vm.params.pitch_shift != shift {
                vm.set(Param::PitchShift, shift);
            }
            // (`waveform` turns osc2_wave and osc3_wave too, and comes before them)
            for knob in free.iter() {
                let to = knob.read(&hands.knobs);
                if let Some(to) = to.filter(|_| to != knob.read(&vm.params)) {
                    vm.set(knob, to);
                }
            }
            told.knobs = hands.knobs;
        }
        if told.wheels != hands.wheels {
            vm.set_wheels(hands.wheels);
            told.wheels = hands.wheels;
        }
        for &(at, key) in &hands.keys {
            let known = told.keys.iter().position(|t| t.1.note == key.note);
            if let Some(i) = known.filter(|&i| told.keys[i].0 == at) {
                if key.on_pedal && !told.keys[i].1.on_pedal {
                    vm.note_off(key.note);
                }
                told.keys[i].1 = key;
                continue;
            }
            let now = until();
            if at > now {
                break;
            }
            match known {
                Some(i) => told.keys[i] = (at, key),
                None => told.keys.push((at, key)),
            }
            let sound = reach.iter().find(|r| r.old == key.channel);
            if let Some(r) = sound.filter(|r| (now - at) as f64 <= r.late * rate) {
                vm.play_keys_on(r.new);
                vm.note_on(key.note, key.velocity);
                if key.on_pedal {
                    vm.note_off(key.note);
                }
            }
        }
        if let Some(r) = reach.iter().find(|r| r.old == hands.channel) {
            vm.play_keys_on(r.new);
        }
    }
}

/// What puts another song in the place of the one that plays.
enum Change {
    Take(Box<Take>),
    Turn(Box<Turn>),
}

impl Change {
    /// It came after its moment, and nobody has heard it.
    fn is_late(&self, played: u64) -> bool {
        match self {
            Change::Take(take) => take.at.is_some_and(|at| at < played),
            Change::Turn(turn) => turn.at <= played,
        }
    }
}

/// What the thread and the audio callback hand each other.
#[derive(Default)]
struct Handover {
    /// How many samples of the song have been played.
    played: AtomicU64,
    /// Nobody plays any more.
    over: AtomicBool,
    grip: Mutex<Grip>,
    to_callback: Mutex<Option<Change>>,
    /// What is done with, and whether it was heard.
    to_thread: Mutex<Option<(Change, bool)>>,
    /// The song goes on with new texts: its file's, or the window's.
    follows: AtomicBool,
    /// The text that took over last and its song, until somebody fetches them.
    song: Mutex<Option<(String, Song)>>,
    /// Between the window and the thread; the bell rings for a new wish.
    asked: Mutex<Asked>,
    bell: Condvar,
    /// `Line::channel`.
    numbers: Mutex<HashMap<u16, u16>>,
}

/// What the window wants to hear, and what became of it.
#[derive(Default)]
struct Asked {
    wish: Option<Wish>,
    /// Where the window has sent the song, until it is there.
    place: Place,
    /// The tracks that are to be heard. None: all of them.
    only: Vec<String>,
    /// `Line::has_read`.
    read: Option<(String, Song)>,
    answer: Option<Result<(), String>>,
}

struct Wish {
    what: What,
    place: Place,
    /// It goes elsewhere. (A text alone goes on where the song is, or is on its way to.)
    sent: bool,
}

enum What {
    Song(Box<Song>),
    Text(String),
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Place {
    /// Where the song is.
    #[default]
    Here,
    /// From this second on.
    From(f64),
    /// Nowhere: nothing but its sounds, for the keyboard.
    Silent,
}

impl Place {
    fn second(self) -> Option<f64> {
        if let Place::From(second) = self { Some(second) } else { None }
    }
}

/// The window's side.
pub struct Line(Arc<Handover>);

impl Line {
    /// Does the song that plays go on with new texts: with its file (`--watch`), or
    /// with what the window has said?
    pub fn follows(&self) -> bool {
        self.0.follows.load(Ordering::Relaxed)
    }

    /// The song's new text and its song, once after each change of the text: it is
    /// heard, or the window has said it. (The file may have another one by then.)
    pub fn song(&self) -> Option<(String, Song)> {
        self.0.song.lock().take()
    }

    /// Play `song` from this second on in the place of what plays now. Without
    /// one, be silent: its sounds are there for the keyboard. Of two wishes the
    /// later counts. (`song.vocals` must still say which tracks are tuned takes,
    /// with or without their results.)
    pub fn play(&self, song: Song, from: Option<f64>) {
        self.ask(What::Song(Box::new(song)), Some(from.map_or(Place::Silent, Place::From)));
    }

    /// Go on with this text as with one that is saved under `--watch`: at the place
    /// where the song is, or from this second on. Where `play` has sent the song and
    /// it is not there yet, it goes there with this text. A song that is over or
    /// stopped stays so without a second. The same text in the file is no news then.
    pub fn say(&self, text: String, from: Option<f64>) {
        self.ask(What::Text(text), from.map(Place::From));
    }

    /// Only these tracks are heard from what plays next on, until the choice is
    /// another one; an empty list is all of them. What hands play is heard too, and a
    /// track that is no longer there doesn't count.
    pub fn only(&self, tracks: Vec<String>) {
        self.0.asked.lock().only = tracks;
    }

    /// This text has been read already, and this is its song: said now, it is heard
    /// without its vocals being tuned and its bounces rendered once more. `song`
    /// won't say it, because the window has it.
    pub fn has_read(&self, text: String, song: Song) {
        self.0.asked.lock().read = Some((text, song));
    }

    fn ask(&self, what: What, place: Option<Place>) {
        let mut asked = self.0.asked.lock();
        // (a text for where the song is on its way to changes nothing about the way; and
        // a wish that nobody has begun with yet still says where)
        let elsewhere = place.is_some_and(|place| matches!(what, What::Song(_)) || place != asked.place);
        let sent = elsewhere || asked.wish.as_ref().is_some_and(|wish| wish.sent);
        let place = place.unwrap_or(asked.place);
        (asked.wish, asked.place, asked.answer) = (Some(Wish { what, place, sent }), place, None);
        drop(asked);
        self.0.bell.notify_one();
    }

    /// Where the engine has the track that is on this channel of the text it plays.
    pub fn channel(&self, channel: u16) -> u16 {
        self.0.numbers.lock().get(&channel).copied().unwrap_or(channel)
    }

    /// What became of the last wish, once: it is heard now, or why it isn't.
    pub fn answer(&self) -> Option<Result<(), String>> {
        self.0.asked.lock().answer.take()
    }
}

#[cfg(all(test, feature = "app"))]
impl Line {
    /// One with nobody at the other end.
    pub(crate) fn idle(follows: bool) -> Line {
        Line(Arc::new(Handover { follows: AtomicBool::new(follows), ..Default::default() }))
    }
    /// As if this text had just taken over.
    pub(crate) fn has_changed(&self, text: &str, song: Song) {
        *self.0.song.lock() = Some((text.to_string(), song));
    }
    /// What was asked for, once, and what became of it.
    pub(crate) fn wished(&self) -> Option<(Song, Option<f64>)> {
        let Wish { what, place, .. } = self.0.asked.lock().wish.take()?;
        match what {
            What::Song(song) => Some((*song, place.second())),
            What::Text(text) => panic!("a text: {text}"),
        }
    }
    pub(crate) fn said(&self) -> Option<(String, Option<f64>)> {
        let Wish { what, place, .. } = self.0.asked.lock().wish.take()?;
        match what {
            What::Text(text) => Some((text, place.second())),
            What::Song(_) => panic!("a song, from {:?}", place.second()),
        }
    }
    pub(crate) fn chosen(&self) -> Vec<String> {
        self.0.asked.lock().only.clone()
    }
    pub(crate) fn say_became(&self, answer: Result<(), String>) {
        let mut asked = self.0.asked.lock();
        (asked.place, asked.answer) = (Place::Here, Some(answer));
    }
}

/// The callback's side.
pub struct Relay {
    handover: Arc<Handover>,
    coming: Option<Change>,
    done: Option<(Change, bool)>,
    /// Samples since the sound was switched on, which of them the last take came
    /// on, and what the hands do at the moment of a change.
    now: i64,
    came: i64,
    grip: Grip,
    /// The song was opened at rest, and no hand has struck a note yet.
    still: bool,
    changes: usize,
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

pub(crate) fn stamp(path: &str) -> Option<(SystemTime, u64)> {
    #[cfg(windows)]
    if let Some(about) = listed(path) {
        return Some(about);
    }
    let about = std::fs::metadata(path).ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// What its folder says of a file. Windows opens a file to ask the file itself,
/// and may refuse an editor that puts a new one in its place at that moment. The
/// folder knows of a change once whoever wrote the file has closed it.
#[cfg(windows)]
fn listed(path: &str) -> Option<(SystemTime, u64)> {
    const TAGGED: u32 = 0x400;
    const A_LINK: u32 = 0x2000_0000;
    /// From 1601 to 1970, in steps of 100 ns.
    const TO_1970: u64 = 116_444_736_000_000_000;
    // (no file is called that, and Windows would look for a pattern)
    let name = std::path::Path::new(path).file_name()?.to_str()?;
    if name.contains(['*', '?', '<', '>', '"']) {
        return None;
    }
    let found = find(path)?;
    // (a link says nothing of the file it leads to)
    if found.kind & TAGGED != 0 && found.tag & A_LINK != 0 {
        return None;
    }
    let long = |upper: u32, lower: u32| u64::from(upper) << 32 | u64::from(lower);
    let [lower, upper] = found.times[2];
    let steps = long(upper, lower).checked_sub(TO_1970)?;
    let since = Duration::new(steps / 10_000_000, (steps % 10_000_000) as u32 * 100);
    Some((SystemTime::UNIX_EPOCH + since, long(found.size[0], found.size[1])))
}

/// (`WIN32_FIND_DATAW`)
#[cfg(windows)]
#[repr(C)]
struct Found {
    kind: u32,
    /// Made, read, written: of each time the lower half first.
    times: [[u32; 2]; 3],
    /// The upper half first.
    size: [u32; 2],
    tag: u32,
    _names: [u32; 138],
}

/// Ask a folder for one name. The standard library can only read the whole
/// list, which takes too long 25 times a second in a folder with thousands of
/// files.
#[cfg(windows)]
fn find(path: &str) -> Option<Found> {
    const _: () = assert!(std::mem::size_of::<Found>() == 592);
    #[link(name = "kernel32")]
    extern "system" {
        fn FindFirstFileW(path: *const u16, into: *mut Found) -> isize;
        fn FindClose(search: isize) -> i32;
    }
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: the path ends with a zero. `Found` is all numbers and as large as
    // what Windows writes there. A search that began is closed at once.
    unsafe {
        let mut found = std::mem::zeroed();
        let search = FindFirstFileW(path.as_ptr(), &mut found);
        if search == -1 {
            return None;
        }
        FindClose(search);
        Some(found)
    }
}

/// Leave nothing of `song` but its sounds, for the keyboard. Given to `follow` and
/// to a `Player` like this, it is silent until the window plays it, whatever is saved
/// or said in the meantime. Until a hand strikes a note there is no sound at all, not
/// even a chorus that hisses.
pub fn at_rest(song: &mut Song) {
    song.events.retain(|e| e.time <= 0.0 && keys::is_a_setting(&e.kind));
    song.tail_seconds = 0.0;
    song.clock.round = None;
}

/// Follow the song at `path`, which was `seen`, then read as `song`, and is
/// about to be played on an engine with `voices` voices and these sounds of it
/// on the keyboard. Without `seen` its file is left alone, and only the window
/// changes what plays. (A song that goes round comes here as it was read, and is laid out
/// for its player for at least `GOES_ROUND_S`.)
pub fn follow(
    path: &str,
    seen: Option<Seen>,
    patch: Option<&str>,
    song: &Song,
    keys: &[Offer],
    sample_rate: f32,
    voices: usize,
) -> Relay {
    let handover = Arc::new(Handover { follows: AtomicBool::new(seen.is_some()), ..Default::default() });
    let watcher = Watcher {
        path: path.to_string(),
        patch: patch.map(str::to_string),
        // (the keyboard's copies are there already)
        plays: Text::of(song).laid_out(0.0, &Named::new()),
        kept: None,
        recordings: Recordings::default(),
        only: Vec::new(),
        keys: keys.iter().map(|o| (o.name.clone(), Some(o.channel))).collect(),
        sample_rate,
        voices,
        handover: Arc::clone(&handover),
        since: Instant::now(),
    };
    std::thread::spawn(move || watcher.run(seen));
    let mut relay = Relay::new(handover);
    relay.still = end_seconds(song) == 0.0;
    relay
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.handover.over.store(true, Ordering::Relaxed);
    }
}

impl Relay {
    fn new(handover: Arc<Handover>) -> Self {
        Self { handover, coming: None, done: None, now: 0, came: 0, grip: Grip::default(), still: false, changes: 0 }
    }

    /// For the window, before the audio callback has the relay.
    pub fn line(&self) -> Line {
        Line(Arc::clone(&self.handover))
    }

    /// How many changes have been heard: a new text, or another place.
    pub fn changes(&self) -> usize {
        self.changes
    }

    /// What to play instead of `out`, the sample `player` and `vm` have just
    /// made; in time, `player` and `vm` become the new ones.
    #[inline]
    pub fn cross(&mut self, player: &mut Player, vm: &mut VoiceManager, out: (f32, f32)) -> (f32, f32) {
        let played = player.frame();
        self.handover.played.store(played, Ordering::Relaxed);
        self.now += 1;
        self.still = self.still && !vm.has_sounded();
        let out = if self.still { (0.0, 0.0) } else { out };
        if self.coming.is_none() {
            if self.now % 64 == 0 {
                self.trade(vm, played);
            }
            return out;
        }
        let take = match &mut self.coming {
            Some(Change::Take(take)) => take,
            Some(Change::Turn(turn)) => {
                if played == turn.at {
                    turn.take_over(player, vm);
                    self.changes += 1;
                    self.done = self.coming.take().map(|turn| (turn, true));
                }
                return out;
            }
            None => return out,
        };
        // (this sample is number `played - 1`, and before a song that stands still)
        let k = take.at.map_or(self.now - self.came, |at| played as i64 - at as i64) - 1;
        let Ok(k) = usize::try_from(k) else { return out };
        let Some(new) = take.fade.get(k) else { return out };
        self.changes += usize::from(k == 0);
        let up = 0.5 - 0.5 * (std::f32::consts::PI * (k + 1) as f32 / take.fade.len() as f32).cos();
        let mixed = (out.0 + up * (new.0 - out.0), out.1 + up * (new.1 - out.1));
        if k + 1 == take.fade.len() {
            let now = self.now;
            self.grip.look(vm, now, played);
            take.follow(&self.grip, || now);
            take.vm.take_over_blocks(vm);
            std::mem::swap(vm, &mut take.vm);
            std::mem::swap(player, &mut take.player);
            self.still = false;
            self.done = self.coming.take().map(|take| (take, true));
        }
        mixed
    }

    /// Leave word of the hands, give back what is done with, and see whether
    /// something has come.
    fn trade(&mut self, vm: &VoiceManager, played: u64) {
        if let Some(mut grip) = self.handover.grip.try_lock() {
            grip.look(vm, self.now, played);
        }
        if self.done.is_some() {
            if let Some(mut to) = self.handover.to_thread.try_lock().filter(|to| to.is_none()) {
                *to = self.done.take();
            }
            return;
        }
        let Some(change) = self.handover.to_callback.try_lock().and_then(|mut from| from.take()) else { return };
        self.came = self.now;
        if change.is_late(played) {
            self.done = Some((change, false));
        } else {
            self.coming = Some(change);
        }
    }
}

/// What is remembered of a song.
struct Text {
    /// None: only the song is known.
    text: Option<String>,
    /// `Line::only`.
    only: Vec<String>,
    /// As the engine has it: with the keyboard's copies of its tracks, and the rounds
    /// laid out if it goes round.
    song: Song,
    /// One that goes round, as it was read; and the second at which more rounds are laid
    /// out.
    once: Option<Box<Song>>,
    lay_on_at: f64,
    /// `knobs_set`.
    sets: HashSet<Param>,
    /// When it is over, seconds.
    ends: f64,
}

impl Text {
    fn of(song: &Song) -> Self {
        Self {
            text: None,
            only: Vec::new(),
            song: song.clone(),
            once: song.clock.round.map(|_| Box::new(song.clone())),
            lay_on_at: f64::INFINITY,
            sets: knobs_set(song),
            ends: song.is_over_at(),
        }
    }

    /// The same text, about to be played from this second on, with these tracks on the
    /// keyboard.
    fn laid_out(mut self, from: f64, keys: &Named) -> Self {
        for (name, _) in keys {
            keys::twin(&mut self.song, name).ok();
        }
        let ahead = goes_round_s(&self.song, &self.only);
        self.song.go_round(from, from + ahead);
        if self.once.is_some() {
            self.lay_on_at = from + 0.5 * ahead;
        }
        self
    }
}

/// The knobs of the window that `song` sets or moves: those of the whole song,
/// and those a track can't have for itself (its drums, its voice), which
/// `set_channel_param` turns there too.
fn knobs_set(song: &Song) -> HashSet<Param> {
    let knob = |kind: &EventKind| match *kind {
        EventKind::Param { param, channel, .. } => {
            let its_own = param.is_strip_comp_knob() || param.is_voice();
            (channel == 0 || !its_own).then_some(param)
        }
        _ => None,
    };
    let mut sets: HashSet<Param> = song.events.iter().filter_map(|e| knob(&e.kind)).collect();
    // one knob turns all three
    let waves = [Param::WaveformSel, Param::Osc2Wave, Param::Osc3Wave];
    if waves.iter().any(|w| sets.contains(w)) {
        sets.extend(waves);
    }
    sets
}

/// The text that was read last and its song, so that it can be played from another
/// second at once: to tune its vocals again takes seconds.
struct Kept {
    text: String,
    song: Song,
    /// The window has had the song, and with it what came of the tuning.
    told: bool,
}

/// How far ahead a song that goes round is laid out, seconds. More is added in time. (All of
/// it is made anew with each change of the text, which is heard later the more there is. But
/// half of it has to last while a text is read, and that may mean tuning a take.)
const GOES_ROUND_S: f64 = 120.0;
/// Where more means a new engine.
const GOES_FAR_S: f64 = 600.0;

fn goes_round_s(song: &Song, only: &[String]) -> f64 {
    let tuned = song.samplers.iter().any(|slot| slot.cfg.placed.is_some());
    if tuned || !song.bounces.is_empty() || !only.is_empty() { GOES_FAR_S } else { GOES_ROUND_S }
}

struct Watcher {
    path: String,
    patch: Option<String>,
    /// The song that plays.
    plays: Text,
    kept: Option<Kept>,
    /// Those of the text that was read last.
    recordings: Recordings,
    /// `Line::only`, for what plays next.
    only: Vec<String>,
    keys: Named,
    sample_rate: f32,
    voices: usize,
    handover: Arc<Handover>,
    /// When the instrument was switched on.
    since: Instant,
}

impl Watcher {
    fn run(mut self, mut file: Option<Seen>) {
        // (missed: the text came when there was no place for it)
        let (mut settled, mut missed) = (true, false);
        while !self.over() {
            if let Some(wish) = self.wish(if file.is_some() { LOOK_EVERY } else { REST }) {
                let place = wish.place;
                let answer = self.grant(wish);
                let mut asked = self.handover.asked.lock();
                let there = answer.is_ok() && matches!(place, Place::From(_));
                match &mut asked.wish {
                    None => (asked.place, asked.answer) = (Place::Here, Some(answer)),
                    // (a text that came on the way there goes on from there)
                    Some(next) if there && !next.sent => (next.place, asked.place) = (Place::Here, Place::Here),
                    Some(_) => {}
                }
                drop(asked);
                if let Some(file) = file.as_mut().filter(|_| missed && !self.is_over()) {
                    (file.text, settled, missed) = (None, false, false);
                }
                continue;
            }
            if self.now() > self.plays.lay_on_at {
                self.lay_on();
            }
            let Some(file) = &mut file else { continue };
            let stamp = stamp(&self.path);
            if stamp != file.stamp {
                (file.stamp, settled) = (stamp, false);
                continue;
            }
            if settled {
                continue;
            }
            // (an editor may be putting a new file in its place just now, or hold
            // it locked: the next look tries again)
            let Ok(text) = std::fs::read(&self.path) else { continue };
            settled = true;
            // (the window may have said it already)
            let plays = self.plays.text.as_ref().is_some_and(|it| it.as_bytes() == text);
            let known = plays || file.text.as_ref() == Some(&text);
            file.text = Some(text);
            if known {
                continue;
            }
            let saved = Instant::now();
            let changed = self.change();
            missed = changed.is_err() && (self.asked() || self.is_over());
            match changed {
                Ok((beat, what)) => {
                    println!("{what}. Plays from beat {beat:.0} on ({:.1} s)", saved.elapsed().as_secs_f32())
                }
                // (it is next, or the window closes)
                Err(_) if self.asked() || self.over() => {}
                Err(e) if self.is_over() => eprintln!("{}: {e}", self.path),
                Err(e) => eprintln!("{}: {e}\n(the song plays on as it was)", self.path),
            }
        }
    }

    /// What the window asks for, if it does so within this time.
    fn wish(&mut self, within: Duration) -> Option<Wish> {
        let mut asked = self.handover.asked.lock();
        if asked.wish.is_none() {
            self.handover.bell.wait_for(&mut asked, within);
        }
        self.only.clone_from(&asked.only);
        if let Some((text, mut song)) = asked.read.take() {
            self.kept = Some(Kept { text, song: song.copy_to_play(), told: true });
        }
        asked.wish.take()
    }

    /// Does the window want to be somewhere else by now? A newer text alone waits
    /// until this one is heard, or none would be while they keep coming.
    fn asked(&self) -> bool {
        self.handover.asked.lock().wish.as_ref().is_some_and(|wish| wish.sent)
    }

    fn over(&self) -> bool {
        self.handover.over.load(Ordering::Relaxed)
    }

    /// The song's second.
    fn now(&self) -> f64 {
        self.handover.played.load(Ordering::Relaxed) as f64 / self.sample_rate as f64
    }

    /// Has the song played to its end?
    fn is_over(&self) -> bool {
        self.now() >= self.plays.ends
    }

    /// The song goes round and has played half of what is laid out: it goes on with as
    /// much again.
    fn lay_on(&mut self) {
        let Some(once) = self.plays.once.clone() else { return };
        let text = self.plays.text.clone();
        // (another choice of tracks waits for the next text)
        let only = std::mem::replace(&mut self.only, self.plays.only.clone());
        match self.go_on(*once, NO_OUTPUT) {
            Ok(_) => self.plays.text = text,
            Err(_) => self.plays.lay_on_at += 10.0,
        }
        self.only = only;
    }

    /// Do what the window wants.
    fn grant(&mut self, Wish { what, place, .. }: Wish) -> Result<(), String> {
        let text = match what {
            What::Song(song) => return self.play(*song, place.second()),
            What::Text(text) => text,
        };
        let here = place == Place::Here;
        let same = self.plays.text.as_ref() == Some(&text) && self.plays.only == self.only;
        if here && same && !self.is_over() {
            return Ok(()); // (it was in the file first)
        }
        let song = self.read(text.clone())?;
        self.handover.follows.store(true, Ordering::Relaxed);
        let done = if here { self.go_on(song, NO_OUTPUT).map(drop) } else { self.play(song, place.second()) };
        if done.is_ok() {
            self.plays.text = Some(text);
        }
        // (heard or not, it is the song's text now: what plays next has it)
        self.tell();
        done
    }

    /// Put the file's song in the place of the one that plays. Says on which
    /// beat, and what is new.
    fn change(&mut self) -> Result<(f64, String), String> {
        // (a MIDI file is no text)
        let text = std::fs::read_to_string(&self.path).ok();
        let song = match &text {
            Some(text) => self.read(text.clone())?,
            None => {
                let song = load_song_with_patch(&self.path, self.patch.as_deref())?;
                self.kept.insert(Kept { text: String::new(), song, told: false }).song.copy_to_play()
            }
        };
        let (beat, old) = self.go_on(song, Duration::MAX)?;
        self.plays.text = text;
        self.tell();
        let new = &self.plays.song;
        Ok((beat, differences(&score(&old.song), &score(new), &new.clock)))
    }

    /// The song of this text, to play.
    fn read(&mut self, text: String) -> Result<Song, String> {
        match &mut self.kept {
            Some(kept) if kept.text == text => Ok(kept.song.copy_to_play()),
            kept => {
                let song = read_song_on(&self.path, &text, &mut self.recordings)?;
                Ok(kept.insert(Kept { text, song, told: false }).song.copy_to_play())
            }
        }
    }

    /// The window gets the text that was read last and its song, once.
    fn tell(&mut self) {
        let Some(kept) = self.kept.as_mut().filter(|kept| !kept.told) else { return };
        let to_play = kept.song.copy_to_play();
        let song = std::mem::replace(&mut kept.song, to_play);
        *self.handover.song.lock() = Some((kept.text.clone(), song));
        kept.told = true;
    }

    /// Put `song` in the place of the one that plays, where that is, if the audio
    /// callback fetches it within this time. Says on which beat, and what played.
    fn go_on(&mut self, song: Song, patience: Duration) -> Result<(f64, Text), String> {
        if self.is_over() {
            return Err("nothing plays now; the new text is heard when the song is played".into());
        }
        let there = same_place(&self.plays.song.clock, &song.clock, self.now());
        let mut new = Text { only: self.only.clone(), ..Text::of(&song) }.laid_out(there, &self.keys);
        let rate = self.sample_rate as f64;
        let handover = Arc::clone(&self.handover);
        let now = || handover.played.load(Ordering::Relaxed) as f64 / rate;
        let no_output = "there is no sound output yet";

        let all = new.only.is_empty() && self.plays.only.is_empty();
        let mut settled = new.song.clone();
        if let Some(numbers) = numbers::settle(&self.plays.song, &mut settled).filter(|_| all) {
            let mut joining = numbers.joining(&settled, self.sample_rate);
            let mut ahead = TURN_AHEAD_S;
            loop {
                let at = away_from_events(&self.plays.song, ((now() + ahead) * rate) as u64, rate);
                let Some(turn) = Turn::between(&self.plays.song, &settled, &numbers, joining.take(), at, rate) else { break };
                let beat = beat_at(&settled.clock, turn.frame as f64 / rate);
                match self.hand_over(Change::Turn(Box::new(turn)), patience).ok_or(no_output)? {
                    (_, true) => {
                        *self.handover.numbers.lock() = numbers.of;
                        new.song = settled;
                        return Ok((beat, std::mem::replace(&mut self.plays, new)));
                    }
                    (Change::Turn(turn), _) => joining = turn.joining,
                    _ => {}
                }
                ahead *= 2.0;
            }
        }

        let clock = new.song.clock.clone();
        let from = same_place(&self.plays.song.clock, &clock, now());
        let mut take = self.start(song, Some(from), PREROLL_S)?;
        let mut ahead = AHEAD_S;
        loop {
            self.catch_up(&mut take, &clock, || now() + ahead)?;
            let beat = beat_at(&clock, take.player.frame() as f64 / rate);
            let (back, heard) = self.hand_over(Change::Take(take), patience).ok_or(no_output)?;
            let Change::Take(mut back) = back else { return Err(no_output.into()) };
            if heard {
                self.keys = std::mem::take(&mut back.keys);
                self.handover.numbers.lock().clear();
                return Ok((beat, std::mem::replace(&mut self.plays, new)));
            }
            (take, ahead) = (back, 2.0 * ahead);
        }
    }

    /// Put `song` in the place of the one that plays, from this second on, or
    /// only its sounds.
    fn play(&mut self, song: Song, from: Option<f64>) -> Result<(), String> {
        let mut new = Text { only: self.only.clone(), ..Text::of(&song) }.laid_out(from.unwrap_or(0.0), &self.keys);
        if from.is_none() {
            // (it is over: a new text in the file doesn't start it again)
            (new.ends, new.lay_on_at) = (0.0, f64::INFINITY);
        }
        let mut take = self.start(song, from, BEFORE_S)?;
        let there = self.sample_rate as f64 * from.unwrap_or(0.0);
        // (its pre-roll is the time that ends now)
        self.run_to(&mut take, || there, |here, hands| hands.now - (there - here) as i64, Duration::MAX)?;
        if let (Change::Take(mut back), _) = self.hand_over(Change::Take(take), NO_OUTPUT).ok_or("there is no sound output yet")? {
            self.keys = std::mem::take(&mut back.keys);
        }
        self.handover.numbers.lock().clear();
        self.plays = new;
        Ok(())
    }

    /// Give `change` to the audio callback, and get back what is done with, and
    /// whether the change was heard. None: it was not fetched within this time, or
    /// something else is wanted now.
    fn hand_over(&self, change: Change, patience: Duration) -> Option<(Change, bool)> {
        let began = Instant::now();
        *self.handover.to_callback.lock() = Some(change);
        while !self.over() {
            std::thread::sleep(Duration::from_millis(2));
            let back = self.handover.to_thread.lock().take();
            if back.is_some() {
                return back;
            }
            let in_vain = self.asked() || began.elapsed() > patience;
            // (one that has been fetched will be heard)
            if in_vain && self.handover.to_callback.lock().take().is_some() {
                return None;
            }
        }
        None
    }

    /// An engine for `song`, a pre-roll before this second of it. Without one,
    /// an engine with its sounds, and nothing that plays them.
    fn start(&self, mut song: Song, from: Option<f64>, preroll: f64) -> Result<Box<Take>, String> {
        if self.asked() {
            return Err(SOMETHING_ELSE.into()); // (the song may have been read for seconds)
        }
        if let Some(from) = from {
            song.go_round(from, from + goes_round_s(&song, &self.only));
        }
        let ends = end_seconds(&song);
        if from.is_some_and(|from| from >= ends) {
            return Err(format!("the new text is over after {ends:.1} s, before the place where the music is"));
        }
        let sets = knobs_set(&song);
        let knobs = PARAM_DEFS.iter().map(|d| d.param);
        let free = knobs.filter(|p| !sets.contains(p) && !self.plays.sets.contains(p)).collect();
        let start = if let Some(from) = from {
            let there = Audition { range: Some(format!("{from}s..")), preroll, ..Audition::default() };
            from - there.cut(&mut song)?.preroll_s
        } else {
            at_rest(&mut song);
            0.0
        };
        // (0 is the panel's own sound)
        let mut reach = vec![Reach { old: 0, new: 0, late: f64::INFINITY }];
        let (mut sounds, mut named) = (Vec::new(), Named::new());
        let tracks = song.tracks.len();
        for (name, old) in &self.keys {
            let sound = keys::twin(&mut song, name).map_err(|e| eprintln!("--keys {e}")).ok();
            let new = sound.as_ref().map(|s| s.offer.channel);
            if let (&Some(old), Some(new)) = (old, new) {
                reach.push(Reach { old, new, late: may_be_late(&song, new) });
            }
            named.push((name.clone(), new));
            sounds.extend(sound);
        }
        let (own, twins) = song.tracks.split_at(tracks);
        let there = |name: &&String| own.iter().any(|t| t.0 == **name);
        let mut solo: Vec<String> = self.only.iter().filter(there).cloned().collect();
        let mut heard = None;
        if from.is_some() && !solo.is_empty() {
            solo.extend(twins.iter().map(|t| t.0.clone()));
            heard = Audition { solo, ..Audition::default() }.cut(&mut song)?.heard;
        }
        let mut vm = VoiceManager::new(self.sample_rate, self.voices);
        vm.on_for(self.since.elapsed().as_secs_f64());
        let player = Player::cut_in(&mut vm, song, start);
        keys::open(sounds, &mut vm);
        vm.make_room_for_the_panel();
        // (what a heard track listens to plays as well, unheard)
        if let Some(mut heard) = heard {
            heard.push(0);
            vm.set_solo_set(heard);
        }
        Ok(Box::new(Take {
            vm,
            player,
            at: None,
            fade: Vec::new(),
            keys: named,
            reach,
            free,
            told: Grip::default(),
        }))
    }

    /// Run `take` to the place `until` seconds into the song that plays, which
    /// moves, and let it play its first FADE_S there.
    fn catch_up(&self, take: &mut Take, clock: &SongClock, until: impl Fn() -> f64) -> Result<(), String> {
        let rate = self.sample_rate as f64;
        // (the sample of the song now playing where the new one is `here`)
        let place = |here: f64| rate * same_place(clock, &self.plays.song.clock, here / rate);
        let until = || rate * same_place(&self.plays.song.clock, clock, until());
        let here = self.run_to(take, until, |here, hands| place(here) as i64 - hands.song, GIVE_UP)?;
        take.at = Some(place(here).round() as u64);
        Ok(())
    }

    /// Run `take` to its sample `until`, which may move, and let it play its
    /// first FADE_S there. `moment` says of a sample of it, and of the hands,
    /// which sample that is since the sound was switched on. Returns the sample
    /// it has come to.
    fn run_to(
        &self,
        take: &mut Take,
        until: impl Fn() -> f64,
        moment: impl Fn(f64, &Grip) -> i64,
        patience: Duration,
    ) -> Result<f64, String> {
        let began = Instant::now();
        let step = |take: &mut Take| {
            take.player.step(&mut take.vm);
            take.vm.render_next()
        };
        let here = loop {
            let here = take.player.frame() as f64;
            {
                let hands = self.handover.grip.lock();
                take.follow(&hands, || moment(here, &hands));
            }
            if here >= until() {
                break here;
            }
            for _ in 0..64 {
                step(take);
            }
            if self.over() || self.asked() {
                return Err(SOMETHING_ELSE.into());
            }
            if began.elapsed() > patience {
                return Err("the new text takes too long to render to catch up with the music".into());
            }
        };
        take.fade = (0..(FADE_S * self.sample_rate as f64) as usize).map(|_| step(take)).collect();
        Ok(here)
    }
}

/// How long after its key went down a note on `channel` may be struck, seconds.
/// What sounds for as long as it is held, at any time. What dies away, as long
/// as audition.rs does it with the song's plucks.
fn may_be_late(song: &Song, channel: u16) -> f64 {
    if kit_for_channel(channel).is_some() {
        return HIT_S;
    }
    if let Some(reel) = slot_for_channel(channel).and_then(|i| song.samplers.get(i)) {
        return if reel.cfg.loop_pts.is_some() { f64::INFINITY } else { REEL_S };
    }
    match instrument_for_channel(channel).map(|i| &song.instruments[i].kind) {
        // (a synth of the song's own may hold or die away: it is heard again
        // rather than missing)
        None | Some(InstrumentKind::Additive(_) | InstrumentKind::Violin(_) | InstrumentKind::Synth(_)) => f64::INFINITY,
        Some(_) => RING_S,
    }
}

/// What every track plays: when, and a hash of what. Its notes, knobs, patch
/// and instrument; not a recording's settings, nor how the buses are wired,
/// nor the keyboard's copies.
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
    out.retain(|name, _| !name.ends_with(keys::TWIN));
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
pub(crate) fn beat_at(clock: &SongClock, seconds: f64) -> f64 {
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

/// The first sample from `at` on with no event of `song` next to it. (A song that was
/// begun in its middle may be a last bit off, and send one a sample later than another.)
fn away_from_events(song: &Song, mut at: u64, rate: f64) -> u64 {
    let sent = |at: u64| (at as f64 - 1.0) / rate;
    let near = |at: u64| {
        let next = song.events.partition_point(|e| e.time < sent(at) - 0.5 / rate);
        song.events.get(next).is_some_and(|e| e.time < sent(at) + 0.5 / rate)
    };
    while near(at) {
        at += 1;
    }
    at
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
    /// Struck bars without reverb: a strike sounds the same in every engine.
    /// (An oscillator's cards drift, and the reverb moves: equal notes in it
    /// differ by 3 dB, depending on how long the engine has been running.)
    const SONG: &str = "bpm 120\ntail 1\ntrack a modal=bar\n(A3:1.5 R:0.5)x8\ntrack b modal=bar gain=0.5\n(E4:4)x4\nautomate reverb_wet\n0\n";

    fn song(text: &str) -> Song {
        crate::song::parse_song_text(text).unwrap()
    }

    fn watcher(text: &str) -> Watcher {
        Watcher {
            path: String::new(),
            patch: None,
            plays: Text::of(&song(text)).laid_out(0.0, &Named::new()),
            kept: None,
            recordings: Recordings::default(),
            only: Vec::new(),
            keys: Named::new(),
            sample_rate: RATE,
            voices: 10,
            handover: Arc::default(),
            since: Instant::now(),
        }
    }

    /// `SONG` for `seconds`, with `new` handed over while second 5 plays.
    fn play(new: Option<&str>, seconds: f64) -> (Vec<f32>, u64, Relay, Player) {
        let p = perform(SONG, "", new, seconds, &[]);
        (p.out, p.at, p.relay, p.player)
    }

    struct Played {
        out: Vec<f32>,
        at: u64,
        relay: Relay,
        player: Player,
        vm: VoiceManager,
    }

    /// `text` for `seconds` with its tracks `keys` on the keyboard, `new` handed
    /// over while second 5 plays, and hands that do something at some second.
    fn perform(text: &str, keys: &str, new: Option<&str>, seconds: f64, hands: &[(f64, fn(&mut VoiceManager))]) -> Played {
        let (mut watcher, mut first) = (watcher(text), song(text));
        let sounds = if keys.is_empty() { Vec::new() } else { keys::twins(&mut first, keys).unwrap() };
        watcher.keys = sounds.iter().map(|s| (s.offer.name.clone(), Some(s.offer.channel))).collect();
        let mut relay = Relay::new(Arc::clone(&watcher.handover));
        let mut vm = VoiceManager::new(RATE, 10);
        let mut player = Player::cut_in(&mut vm, first, 0.0);
        keys::open(sounds, &mut vm);
        // (somebody has chosen a patch in the window)
        crate::patch::load(&mut vm, crate::patch::FACTORY[0].1).unwrap();
        let (mut out, mut at, mut hands) = (Vec::new(), 0, hands.iter().peekable());
        for i in 0..(seconds * RATE as f64) as usize {
            if let Some(new) = new.filter(|_| i == 5 * RATE as usize) {
                let new = song(new);
                let clock = new.clock.clone();
                let from = same_place(&watcher.plays.song.clock, &clock, 5.0);
                let mut take = watcher.start(new, Some(from), PREROLL_S).unwrap();
                watcher.catch_up(&mut take, &clock, || 5.0 + AHEAD_S).unwrap();
                at = take.at.unwrap();
                *watcher.handover.to_callback.lock() = Some(Change::Take(take));
            }
            while let Some((_, act)) = hands.next_if(|h| h.0 <= i as f64 / RATE as f64) {
                act(&mut vm);
            }
            player.step(&mut vm);
            let x = vm.render_next();
            out.push(relay.cross(&mut player, &mut vm, x).0);
        }
        Played { out, at, relay, player, vm }
    }

    /// Nothing sounds but what hands play on it.
    const STAGE: &str = "bpm 120\ntail 1\nautomate reverb_wet\n0\ntrack a modal=bar\nR:30 A3:1\n\
                         track organ additive release=0.05\nR:30 A2:1\ntrack beat kit=909\nR:30 BD:1\n";

    /// The level from one second to another, dB.
    fn between(p: &Played, a: f64, b: f64) -> f32 {
        let at = |s: f64| (s * RATE as f64) as usize;
        level(&p.out[at(a)..at(b)])
    }

    fn held(vm: &VoiceManager) -> Vec<(u8, bool)> {
        vm.keys_held().map(|k| (k.note, k.on_pedal)).collect()
    }

    /// One key a finger holds, one that only the pedal holds, and the pitch
    /// wheel, from before the pre-roll: all of it goes on, until the player lets
    /// go. The new text has a track more, so the organ has another number.
    #[test]
    fn what_a_player_holds_sounds_on() {
        let new = STAGE.replace("track organ", "track bells additive\nR:30 C6:1\ntrack organ");
        let hands: [(f64, fn(&mut VoiceManager)); 4] = [
            (1.0, |vm| {
                vm.set_pitch_bend(1.0);
                vm.set_mod_wheel(0.2);
                vm.set_sustain_pedal(true);
                vm.note_on(45, 0.8);
                vm.note_on(52, 0.8);
            }),
            (1.2, |vm| vm.note_off(52)),
            (6.0, |vm| vm.set_sustain_pedal(false)),
            (7.0, |vm| vm.note_off(45)),
        ];
        let plain = perform(STAGE, "organ", None, 8.0, &hands);
        let crossed = perform(STAGE, "organ", Some(&new), 8.0, &hands);
        for (a, b) in [(4.0, 5.0), (5.1, 5.2), (5.2, 6.0), (6.5, 7.0)] {
            let (was, is) = (between(&plain, a, b), between(&crossed, a, b));
            assert!((was - is).abs() < 1.5, "{a}..{b} s: {was} dB, then {is}");
        }
        assert!(between(&crossed, 7.5, 8.0) < between(&crossed, 6.5, 7.0) - 40.0, "it sounds on");
        assert!(crossed.vm.keys_channel() == plain.vm.keys_channel() + 1, "{}", crossed.vm.keys_channel());
        assert_eq!(crossed.vm.wheels(), plain.vm.wheels());
        // the new engine sounded from its first sample on
        let back = crossed.relay.handover.to_thread.lock();
        let Some((Change::Take(take), true)) = back.as_ref() else { panic!("it never changed over") };
        let first: Vec<f32> = take.fade.iter().map(|x| x.0).collect();
        assert!((level(&first) - between(&plain, 4.0, 5.0)).abs() < 3.0, "it came in at {} dB", level(&first));
    }

    /// Between the handover and the change (5.0 and 5.15 s): a key goes up, one
    /// goes down, and the pedal goes up and down again.
    #[test]
    fn the_last_moment_counts_too() {
        let hands: [(f64, fn(&mut VoiceManager)); 5] = [
            (3.0, |vm| {
                vm.set_sustain_pedal(true);
                for note in [45, 47, 49] {
                    vm.note_on(note, 0.8);
                }
                vm.note_off(47);
            }),
            (5.02, |vm| vm.set_sustain_pedal(false)),
            (5.03, |vm| vm.note_off(45)),
            (5.04, |vm| vm.set_sustain_pedal(true)),
            (5.05, |vm| {
                vm.note_on(57, 0.8);
                vm.note_off(49);
            }),
        ];
        let p = perform(STAGE, "organ", Some(STAGE), 5.5, &hands);
        assert!(p.relay.handover.to_thread.lock().is_some());
        assert_eq!(held(&p.vm), [(49, true), (57, false)]);
        // before the change it is the other way round
        let p = perform(STAGE, "organ", Some(STAGE), 5.01, &hands);
        assert_eq!(held(&p.vm), [(45, false), (47, true), (49, false)]);
    }

    /// A synth block that the window has put under the keys sounds on after the
    /// change as before it, without a jump, until its key goes up.
    #[test]
    fn a_block_under_the_keys_goes_on() {
        let hands: [(f64, fn(&mut VoiceManager)); 2] = [
            (4.0, |vm| {
                let text = "synth tone\nout = sine(pitch)\nrelease = 20ms\n";
                vm.play_keys_on(0);
                assert!(vm.play_block(crate::stand::Block::read(text, RATE).unwrap().0).is_none());
                vm.note_on(69, 0.8);
            }),
            (6.0, |vm| vm.note_off(69)),
        ];
        let plain = perform(STAGE, "organ", None, 7.0, &hands);
        let crossed = perform(STAGE, "organ", Some(STAGE), 7.0, &hands);
        assert!(crossed.relay.handover.to_thread.lock().is_some(), "the new text came");
        assert_eq!(crossed.vm.block().unwrap().synth().name, "tone");
        for (a, b) in [(4.5, 5.1), (5.3, 6.0)] {
            let (was, is) = (between(&plain, a, b), between(&crossed, a, b));
            assert!((was - is).abs() < 0.5, "{a}..{b} s: {was} dB, then {is}");
        }
        let widest = |p: &Played| {
            let x = &p.out[(4.5 * RATE) as usize..(5.9 * RATE) as usize];
            x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()))
        };
        assert!(widest(&crossed) < 1.3 * widest(&plain), "{} after {}", widest(&crossed), widest(&plain));
        assert!(between(&crossed, 6.5, 7.0) < between(&crossed, 5.3, 6.0) - 40.0, "it sounds on");
        assert!(held(&crossed.vm).is_empty());
    }

    /// A drum hit just before the change is not hit again; and a track that is
    /// gone takes its keys with it.
    #[test]
    fn some_keys_do_not_go_on() {
        let hands: [(f64, fn(&mut VoiceManager)); 2] = [(4.0, |vm| vm.note_on(36, 0.9)), (5.05, |vm| vm.note_on(36, 0.9))];
        let p = perform(STAGE, "beat", Some(STAGE), 5.6, &hands);
        assert!(between(&p, 5.2, 5.4) < between(&p, 4.0, 4.2) - 20.0, "{}", between(&p, 5.2, 5.4));
        let hold: [(f64, fn(&mut VoiceManager)); 1] = [(4.0, |vm| vm.note_on(45, 0.8))];
        let p = perform(STAGE, "organ,a", Some(&STAGE.replace("track organ", "track harp")), 5.6, &hold);
        assert!(held(&p.vm).is_empty() && between(&p, 5.2, 5.6) < between(&p, 4.5, 5.0) - 40.0);
        assert_eq!(p.vm.keys_offers().iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["a"]);
    }

    /// A knob that no text sets is the player's, whenever it was turned; one that
    /// a text sets goes where the new text has it.
    #[test]
    fn a_knob_that_no_text_sets_stays() {
        use crate::oscillator::Waveform::{Sawtooth, Sine, Square};
        let turned: [(f64, fn(&mut VoiceManager)); 2] = [
            (1.0, |vm| {
                vm.set(Param::Volume, 0.3);
                vm.set(Param::WaveformSel, Square as u8 as f32);
                vm.set(Param::Osc2Wave, Sawtooth as u8 as f32);
            }),
            (5.05, |vm| vm.set(Param::Width, 0.6)),
        ];
        let after = |new: &str| {
            let p = perform(SONG, "", Some(new), 5.5, &turned);
            assert!(p.relay.handover.to_thread.lock().is_some(), "it never changed over");
            p.vm.params
        };
        let same = after(SONG);
        assert_eq!((same.volume, same.width), (0.3, 0.6));
        assert!((same.waveform, same.osc2_wave, same.osc3_wave) == (Square, Sawtooth, Square));
        let own = after(&SONG.replace("tail 1\n", "tail 1\nset volume=0.2 waveform=0\n"));
        assert_eq!((own.volume, own.width), (0.2, 0.6));
        assert!((own.waveform, own.osc2_wave, own.osc3_wave) == (Sine, Sine, Sine));
    }

    /// The macros of the window's sound, where the first is turned, where they
    /// have the filter, and the pitch shift under them.
    fn macros_of(vm: &VoiceManager) -> (crate::macros::Wiring, f32, Option<f32>, f32) {
        (vm.params.wiring, vm.params.macros[0], vm.macros_have(Param::Cutoff), vm.params.pitch_shift)
    }

    /// A sound picked in the window keeps its macros, what they move and its own
    /// pitch shift: picked long before the change, just before it, and while the
    /// two cross over.
    #[test]
    fn a_sound_from_the_window_keeps_its_macros() {
        const SOUND: &str = "macro growl=0.2 cutoff=200..6000 pitch_shift=0..12\ncutoff 300\npitch_shift 5\n";
        for picked in [1.0, 5.05, 5.14] {
            let turned: [(f64, fn(&mut VoiceManager)); 2] = [
                (picked, |vm| crate::patch::load(vm, SOUND).unwrap()),
                (5.145, |vm| vm.set_channel_param(0, Param::Macro1, 0.7)),
            ];
            let plain = macros_of(&perform(SONG, "", None, 5.5, &turned).vm);
            assert!(plain.1 == 0.7 && plain.2.is_some_and(|hz| hz > 600.0) && plain.3 == 5.0, "{plain:?}");
            let p = perform(SONG, "", Some(SONG), 5.5, &turned);
            assert!(p.relay.handover.to_thread.lock().is_some(), "it never changed over");
            assert_eq!(macros_of(&p.vm), plain, "picked at {picked} s");
        }
    }

    /// A pitch shift that a lane of the text moves is the text's, whatever macros
    /// the window's sound has: picked long before the change, and while the two
    /// cross over, when the lane has had its say.
    #[test]
    fn the_pitch_shift_of_a_text_is_its_own() {
        let text = format!("{SONG}automate pitch_shift\n3\n");
        for picked in [1.0, 5.14] {
            let turned: [(f64, fn(&mut VoiceManager)); 1] =
                [(picked, |vm| crate::patch::load(vm, "macro up=0.5 pitch_shift=0..12\npitch_shift 7\n").unwrap())];
            let p = perform(&text, "", Some(&text), 5.5, &turned);
            assert!(p.relay.handover.to_thread.lock().is_some(), "it never changed over");
            let is = p.vm.params.pitch_shift;
            assert!(!p.vm.params.wiring.is_empty() && is == 3.0, "picked at {picked} s: {is}");
        }
    }

    /// The macros a text has for all tracks are the text's, and beside them the
    /// volume is still the player's.
    #[test]
    fn the_macros_of_a_text_are_its_own() {
        let text = format!("{SONG}macro air=0.5 cutoff=400..800\nautomate air\n0.3\n");
        let new = text.replace("\n0.3\n", "\n0.6\n");
        let turned: [(f64, fn(&mut VoiceManager)); 1] = [(1.0, |vm| vm.set(Param::Volume, 0.3))];
        let p = perform(&text, "", Some(&new), 5.5, &turned);
        let is = macros_of(&p.vm);
        assert!((is.0, is.1) == (song(&new).mix.macros[0].1, 0.6) && is.2.is_some(), "{is:?}");
        assert_eq!(p.vm.params.volume, 0.3);
    }

    /// A drum kit's knobs show in the window too, and are still the text's: nobody
    /// turned them.
    #[test]
    fn a_drum_knob_of_the_text_is_not_the_players() {
        const DRUMS: &str = "bpm 120\ntail 1\ntrack beat kit=break\n(BD:4)x4\nautomate beat.bd_tune\n0.2\n";
        let new = DRUMS.replace("kit=break", "kit=909").replace("0.2", "0.8");
        let turned: [(f64, fn(&mut VoiceManager)); 1] = [(5.05, |vm| vm.set(Param::Volume, 0.3))];
        let p = perform(DRUMS, "", Some(&new), 5.5, &turned);
        assert!(p.relay.handover.to_thread.lock().is_some(), "it never changed over");
        let is = p.vm.params;
        assert_eq!((is.volume, is.bd_tune, is.dr_kit), (0.3, 0.8, 0.0));
    }

    /// A song that has ended, and a text that is over before the place where the
    /// music is.
    #[test]
    fn it_says_when_there_is_nothing_left_to_play() {
        let path = std::env::temp_dir().join(format!("patina-watch-over-{}.song", std::process::id()));
        let mut watcher = watcher(SONG);
        watcher.path = path.to_str().unwrap().into();
        let mut says = |text: &str, seconds: f64| {
            std::fs::write(&path, text).unwrap();
            watcher.handover.played.store((seconds * RATE as f64) as u64, Ordering::Relaxed);
            watcher.change().unwrap_err()
        };
        assert!(says(SONG, 9.5).starts_with("nothing plays now"));
        let short = SONG.replace("x8", "x2").replace("x4", "x1");
        assert!(says(&short, 5.0).contains("before the place where the music is"));
        std::fs::remove_file(&path).unwrap();
    }

    /// However long its key has been down, a sound that may hold goes on.
    #[test]
    fn a_sound_that_may_hold_is_never_too_old() {
        let late = |track: &str| {
            let song = song(&format!("bpm 120\nsynth hum\n  out = saw(pitch)\ntrack a {track}\nA3:1\n"));
            may_be_late(&song, song.tracks[0].1)
        };
        assert_eq!(["synth=hum", "additive", "modal=bar"].map(late), [f64::INFINITY, f64::INFINITY, RING_S]);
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
        assert_eq!(player.frame(), 8 * RATE as u64);
        for (k, (a, b)) in plain.chunks(24000).zip(crossed.chunks(24000)).enumerate() {
            let (a, b) = (level(a), level(b));
            assert!((a - b).abs() < 1.5 || a.max(b) < -60.0, "half second {k}: {a} dB, then {b}");
        }
        let around = |x: &[f32]| steepest(&x[at - 100..at + 2000]);
        assert!(around(&crossed) < 1.3 * around(&plain), "{} {}", around(&crossed), around(&plain));
        // it did change over: the old engine went back to be freed
        assert!(relay.done.is_none() && relay.handover.to_thread.lock().as_ref().is_some_and(|t| t.1));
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
        let clock = watcher.plays.song.clock.clone();
        let mut take = watcher.start(song(SONG), Some(0.0), PREROLL_S).unwrap();
        watcher.catch_up(&mut take, &clock, || 0.01).unwrap();
        let mut relay = Relay::new(Arc::clone(&watcher.handover));
        *watcher.handover.to_callback.lock() = Some(Change::Take(take));
        let vm = VoiceManager::new(RATE, 10);
        relay.trade(&vm, 48000);
        relay.trade(&vm, 48064);
        assert!(watcher.handover.to_thread.lock().as_ref().is_some_and(|t| !t.1));
    }

    /// The note page gets the song when the new text plays, and not while it
    /// waits. (This one has none, and that is news too.)
    #[test]
    fn the_song_comes_with_the_change() {
        let path = std::env::temp_dir().join(format!("patina-watch-page-{}.song", std::process::id()));
        std::fs::write(&path, SONG.replace("A3", "F#3")).unwrap();
        let mut watcher = watcher(SONG);
        watcher.path = path.to_str().unwrap().into();
        let handover = Arc::clone(&watcher.handover);
        let mut relay = Relay::new(Arc::clone(&handover));
        let line = relay.line();
        let mut vm = VoiceManager::new(RATE, 10);
        let mut player = Player::cut_in(&mut vm, song(SONG), 0.0);
        let thread = std::thread::spawn(move || watcher.change().map(|(_, what)| what));
        let began = Instant::now();
        while handover.to_callback.lock().is_none() {
            assert!(began.elapsed() < GIVE_UP, "nothing came");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(line.song().is_none(), "nobody has heard the new text yet");
        for _ in 0..RATE as usize / 2 {
            player.step(&mut vm);
            let x = vm.render_next();
            relay.cross(&mut player, &mut vm, x);
        }
        assert_eq!(thread.join().unwrap().unwrap(), "a changed from beat 0 on");
        let (text, new) = line.song().expect("the new text plays");
        assert!(text == SONG.replace("A3", "F#3") && new.vocals.is_empty() && line.song().is_none());
        std::fs::remove_file(&path).unwrap();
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
        let thread = std::thread::spawn(move || watcher.run(Some(seen)));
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

    /// A song as the window and the audio callback have it, with the thread
    /// between them.
    struct Live {
        vm: VoiceManager,
        player: Player,
        relay: Relay,
        line: Line,
    }

    impl Live {
        /// `text` with its tracks `keys` on the keyboard, following `path` if
        /// there is one.
        fn new(text: &str, keys: &str, path: Option<&str>) -> Live {
            Live::of(song(text), keys, path)
        }

        fn of(mut song: Song, keys: &str, path: Option<&str>) -> Live {
            let sounds = if keys.is_empty() { Vec::new() } else { keys::twins(&mut song, keys).unwrap() };
            let offers: Vec<_> = sounds.iter().map(|s| s.offer.clone()).collect();
            let relay = follow(path.unwrap_or(""), path.map(look), None, &song, &offers, RATE, 10);
            let mut vm = VoiceManager::new(RATE, 10);
            let player = Player::new(&mut vm, song);
            keys::open(sounds, &mut vm);
            Live { line: relay.line(), vm, player, relay }
        }

        fn hear(&mut self, seconds: f64) -> Vec<f32> {
            let mut next = || {
                self.player.step(&mut self.vm);
                let x = self.vm.render_next();
                self.relay.cross(&mut self.player, &mut self.vm, x).0
            };
            (0..(seconds * RATE as f64) as usize).map(|_| next()).collect()
        }

        /// Play on, as fast as a sound card does, until something is there.
        fn hear_until<T>(&mut self, there: impl Fn(&Line) -> Option<T>) -> T {
            let began = Instant::now();
            loop {
                if let Some(it) = there(&self.line) {
                    return it;
                }
                assert!(began.elapsed() < 2 * GIVE_UP, "it never came");
                self.hear(0.01);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// In the silence before the song, in its middle and after its end the window
    /// can send it to second 6: from there on it is as loud as without a jump.
    #[test]
    fn the_window_sends_the_song_elsewhere() {
        let mut straight = Live::new(SONG, "", None);
        let plain = straight.hear(9.5);
        let zero = plain.len() - straight.player.frame() as usize;
        for heard in [0.0, 4.0, 11.0] {
            let mut live = Live::new(SONG, "", None);
            live.hear(heard);
            live.line.play(song(SONG), Some(6.0));
            assert_eq!(live.hear_until(Line::answer), Ok(()));
            assert!(live.line.answer().is_none());
            let from = live.player.frame() as usize;
            assert!((6 * 48000 + 1440..7 * 48000).contains(&from), "after {heard} s it is at {from}");
            let (was, is) = (level(&plain[zero + from..][..48000]), level(&live.hear(1.0)));
            assert!((was - is).abs() < 1.5, "after {heard} s: {was} dB, then {is}");
        }
    }

    /// Of two wishes the later is heard, and what no text sets stays as the
    /// player turned it.
    #[test]
    fn the_later_wish_counts() {
        let mut live = Live::new(SONG, "", None);
        live.hear(2.0);
        live.vm.set(Param::Volume, 0.3);
        live.line.play(song(SONG), Some(6.0));
        live.line.play(song(SONG), Some(3.0));
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        assert!((3.03..4.0).contains(&live.player.place()), "{}", live.player.place());
        assert_eq!(live.vm.params.volume, 0.3);
    }

    /// Stopped, only what a hand holds is heard. A text saved then doesn't start
    /// the song again; it comes once the window has.
    #[test]
    fn a_stopped_song_stays_stopped() {
        let path = std::env::temp_dir().join(format!("patina-watch-stop-{}.song", std::process::id()));
        const LOUD: &str =
            "bpm 120\ntail 1\nautomate reverb_wet\n0\ntrack organ additive release=0.05\n(A3:4)x40\n";
        std::fs::write(&path, LOUD).unwrap();
        let mut live = Live::new(LOUD, "organ", path.to_str());
        live.hear(2.0);
        live.line.play(song(LOUD), None);
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        assert!(level(&live.hear(0.5)) < -80.0, "it plays on");
        live.vm.note_on(45, 0.8);
        live.hear(0.5);
        let by_hand = level(&live.hear(0.5));
        live.line.play(song(LOUD), None);
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        live.hear(0.2);
        let (is, keys) = (level(&live.hear(0.5)), held(&live.vm));
        assert!((is - by_hand).abs() < 1.5 && keys == [(45, false)], "{by_hand} dB, then {is}, with {keys:?}");
        live.vm.note_off(45);
        std::fs::write(&path, LOUD.replace("A3", "F#3")).unwrap();
        for _ in 0..50 {
            live.hear(0.01);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(live.line.song().is_none() && level(&live.hear(0.5)) < -80.0, "saving has started it");
        live.line.play(song(LOUD), Some(4.0));
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        let (text, _) = live.hear_until(Line::song);
        assert_eq!(text, LOUD.replace("A3", "F#3"));
        assert!((4.0..30.0).contains(&live.player.place()) && level(&live.hear(0.5)) > -60.0);
        std::fs::remove_file(&path).unwrap();
    }

    /// Without a sound output the wish is given up and doesn't come later; the
    /// next one is heard as soon as there is an output.
    #[test]
    fn without_an_output_it_says_so() {
        let mut live = Live::new(SONG, "", None);
        live.hear(2.0);
        let place = live.player.place();
        let wishes: [fn(&Line); 2] = [|line| line.play(song(SONG), Some(6.0)), |line| line.say(SONG.into(), None)];
        for wish in wishes {
            wish(&live.line);
            let began = Instant::now();
            let answer = loop {
                if let Some(answer) = live.line.answer() {
                    break answer;
                }
                assert!(began.elapsed() < GIVE_UP, "no answer");
                std::thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(answer, Err("there is no sound output yet".into()));
        }
        live.hear(0.5);
        assert!((live.player.place() - place - 0.5).abs() < 0.01 && live.relay.came == 0, "it came after all");
        live.line.play(song(SONG), Some(6.0));
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        assert!(live.player.place() > 6.0);
    }

    /// The window has a new text: the song goes on with it where it is, or from
    /// another second. Of two the later counts, and what plays already is not
    /// started again.
    #[test]
    fn the_window_says_a_text() {
        let (first, new) = (SONG.replace("A3", "C3"), SONG.replace("A3", "F#3"));
        let mut live = Live::new(SONG, "", None);
        live.hear(2.0);
        assert!(!live.line.follows());
        let ahead = |live: &Live| live.relay.now as f64 / RATE as f64 - live.player.place();
        let before = ahead(&live);
        live.line.say(first, None);
        live.line.say(new.clone(), None);
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        assert!((ahead(&live) - before).abs() < 0.001, "the music has moved by {} s", before - ahead(&live));
        let (text, its) = live.line.song().expect("the new text plays");
        assert!(text == new && score(&its) == score(&song(&new)) && live.line.follows());
        let came = live.relay.came;
        assert!(came > 0);
        live.line.say(new.clone(), None);
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        assert!(live.relay.came == came, "it was started again");
        live.line.say(new, Some(6.0));
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        assert!((6.03..7.0).contains(&live.player.place()), "{}", live.player.place());
        assert!(live.line.song().is_none(), "the window has this song");
    }

    /// Opened at rest, a song is silent until the window plays it, whether its file
    /// is saved or a text said. The text it was opened with isn't read again.
    #[test]
    fn a_song_at_rest_waits_for_the_window() {
        let path = std::env::temp_dir().join(format!("patina-watch-rest-{}.song", std::process::id()));
        std::fs::write(&path, SONG).unwrap();
        let mut at_first = song(SONG);
        at_rest(&mut at_first);
        let mut live = Live::of(at_first, "", path.to_str());
        live.line.has_read(SONG.into(), song(SONG));
        assert!(level(&live.hear(4.0)) < -80.0, "it has begun by itself");
        live.line.say(SONG.into(), Some(3.0));
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        assert!(level(&live.hear(0.5)) > -60.0 && live.player.place() > 3.03);
        assert!(live.line.song().is_none(), "it was read again");

        let mut at_first = song(SONG);
        at_rest(&mut at_first);
        let mut live = Live::of(at_first, "", path.to_str());
        let (saved, said) = (SONG.replace("A3", "F#3"), SONG.replace("A3", "C3"));
        std::fs::write(&path, &saved).unwrap();
        for _ in 0..50 {
            assert!(level(&live.hear(0.01)) < -80.0, "saving has started it");
            std::thread::sleep(Duration::from_millis(10));
        }
        live.line.say(said.clone(), None);
        assert!(live.hear_until(Line::answer).unwrap_err().starts_with("nothing plays now"));
        assert!(level(&live.hear(0.5)) < -80.0 && live.relay.came == 0, "the text has started it");
        assert_eq!(live.line.song().expect("the window has said it").0, said);
        std::fs::remove_file(&path).unwrap();
    }

    /// Some tracks play alone, where the song is, until the choice is another one:
    /// a track that ducks them isn't heard, but hands are.
    #[test]
    fn some_tracks_play_alone() {
        const TWO: &str = "bpm 120\ntail 1\nautomate reverb_wet\n0\ntrack a additive release=0.05\n(A3:4)x8\n\
                           track b additive release=0.05 duck=0.5 duck_from=a\nC3:1\n";
        let mut live = Live::new(TWO, "a", None);
        live.hear(2.0);
        let ahead = |live: &Live| live.relay.now as f64 / RATE as f64 - live.player.place();
        let before = ahead(&live);
        let say = |live: &mut Live, text: &str, from: Option<f64>| {
            live.line.say(text.into(), from);
            assert_eq!(live.hear_until(Line::answer), Ok(()));
            live.hear(0.2);
            level(&live.hear(0.5))
        };
        // (it has nothing to play here, and the song goes on)
        live.line.only(vec!["b".into()]);
        assert!(say(&mut live, TWO, None) < -80.0, "the other track is heard");
        assert!((ahead(&live) - before).abs() < 0.001, "the music has moved");
        live.vm.note_on(45, 0.8);
        assert!(level(&live.hear(0.5)) > -60.0, "the hand isn't heard");
        live.vm.note_off(45);
        let new = TWO.replace("A3", "F#3");
        assert!(say(&mut live, &new, None) < -80.0, "a new text has brought the other track back");
        live.line.only(Vec::new());
        assert!(say(&mut live, &new, None) > -60.0, "the other track hasn't come back");
        live.line.only(vec!["c".into()]);
        assert!(say(&mut live, TWO, Some(3.0)) > -60.0, "there is no such track, and nothing plays");
    }

    /// The song is on its way to another place, or to silence, when a text comes:
    /// it arrives there all the same, with that text.
    #[test]
    fn a_text_goes_where_the_song_was_sent() {
        let new = SONG.replace("A3", "F#3");
        for from in [Some(6.0), None] {
            let mut live = Live::new(SONG, "", None);
            live.hear(2.0);
            live.line.play(song(SONG), from);
            live.line.say(new.clone(), None);
            assert_eq!(live.hear_until(Line::answer), Ok(()));
            assert_eq!(live.line.song().expect("the new text plays").0, new);
            let place = live.player.place();
            match from {
                Some(_) => assert!((6.03..7.0).contains(&place), "{place}"),
                None => assert!(level(&live.hear(0.5)) < -80.0, "it plays on"),
            }
        }
    }

    /// The window writes its text into the file too, before or after it has said
    /// it: it is heard once. What somebody else saves then is news as ever.
    #[test]
    fn a_text_that_is_in_the_file_too_comes_once() {
        let (new, theirs) = (SONG.replace("A3", "F#3"), SONG.replace("A3", "D3"));
        for file_first in [true, false] {
            let path = std::env::temp_dir().join(format!("patina-watch-both-{}.song", std::process::id()));
            std::fs::write(&path, SONG).unwrap();
            let mut live = Live::new(SONG, "", path.to_str());
            live.hear(1.0);
            if file_first {
                std::fs::write(&path, &new).unwrap();
            }
            live.line.say(new.clone(), None);
            if !file_first {
                std::fs::write(&path, &new).unwrap();
            }
            assert_eq!(live.hear_until(Line::answer), Ok(()));
            assert_eq!(live.line.song().expect("the new text plays").0, new);
            let came = live.relay.came;
            for _ in 0..80 {
                live.hear(0.01);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(live.relay.came == came && live.line.song().is_none(), "it was started again");
            std::fs::write(&path, &theirs).unwrap();
            assert_eq!(live.hear_until(Line::song).0, theirs);
            std::fs::remove_file(&path).unwrap();
        }
    }

    /// A text with a mistake, and one for a song that was stopped: the window hears
    /// why it is not played. The second is the song's text all the same, for
    /// whoever plays it next.
    #[test]
    fn a_text_that_cannot_be_played_says_why() {
        let mut live = Live::new(SONG, "", None);
        live.hear(2.0);
        live.line.say(format!("{SONG}track\n"), None);
        assert!(live.hear_until(Line::answer).is_err() && live.relay.came == 0);
        assert!(live.line.song().is_none() && !live.line.follows(), "it is no song");
        live.line.play(song(SONG), None);
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        let new = SONG.replace("A3", "F#3");
        live.line.say(new.clone(), None);
        assert!(live.hear_until(Line::answer).unwrap_err().starts_with("nothing plays now"));
        assert!(level(&live.hear(0.5)) < -80.0, "it has started");
        assert!(live.line.song().is_some_and(|it| it.0 == new));
        live.line.say(new, Some(3.0));
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        assert!(live.line.song().is_none() && live.player.place() > 3.03);
    }

    /// The same text is not read again, whose vocals would be tuned again too.
    #[test]
    fn the_text_that_was_read_last_is_kept() {
        let mut watcher = watcher(SONG);
        let mut tail = |text: &str| watcher.read(text.into()).map(|song| song.tail_seconds);
        assert_eq!(tail(SONG), Ok(1.0));
        assert!(tail("track").is_err());
        watcher.kept.as_mut().unwrap().song.tail_seconds = 7.0;
        let mut tail = |text: &str| watcher.read(text.into()).map(|song| song.tail_seconds);
        assert_eq!((tail(SONG), tail(&SONG.replace("A3", "C3")), tail(SONG)), (Ok(7.0), Ok(1.0), Ok(1.0)));
    }

    /// A text from the window finds what lies next to its song, as the file does.
    #[test]
    fn a_text_finds_the_files_next_to_its_song() {
        let folder = std::env::temp_dir().join(format!("patina-watch-next-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("ours.scl"), "ours\n2\n3/2\n2/1\n").unwrap();
        let mut watcher = watcher(SONG);
        watcher.path = folder.join("it.song").to_str().unwrap().into();
        let read = watcher.read("tuning mine scl=ours.scl\ntrack a tuning=mine\nC4\n".into());
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(read.err(), None);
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
        assert_eq!(said(&SONG.replace("track a", "track c modal=bar\nC5:4\ntrack a")), "c changed from beat 0 on");
    }

    /// A look sees a text written over the old one, a file put in its place, and
    /// that there is none; and it finds one that is named without a folder.
    #[test]
    fn a_look_sees_what_was_saved() {
        let path = std::env::temp_dir().join(format!("patina-watch-look-{}.song", std::process::id()));
        let fresh = path.with_extension("new");
        let size = || stamp(path.to_str().unwrap()).map(|s| s.1);
        let mut sizes = vec![size()];
        for text in ["a", "ab"] {
            std::fs::write(&path, text).unwrap();
            sizes.push(size());
        }
        std::fs::write(&fresh, "abc").unwrap();
        std::fs::rename(&fresh, &path).unwrap();
        sizes.push(size());
        std::fs::remove_file(&path).unwrap();
        sizes.push(size());
        assert_eq!(sizes, [None, Some(1), Some(2), Some(3), None]);
        let about = std::fs::metadata("Cargo.toml").unwrap();
        let itself = Some((about.modified().unwrap(), about.len()));
        assert_eq!(stamp("Cargo.toml"), itself);
        #[cfg(windows)]
        {
            assert_eq!(listed("Cargo.toml"), itself, "the folder says something else");
            assert!(listed("Cargo.tom?").is_none() && listed("Cargo.*").is_none(), "a pattern");
        }
    }

    #[test]
    fn beats_and_seconds_go_both_ways() {
        let clock = song("bpm 60\nautomate bpm\n60 120:8\ntrack a\n(C4:4)x8\n").clock;
        let time_of = clock.time_of.clone().unwrap();
        for beat in [0.0, 0.5, 7.0, 31.0, 100.0] {
            assert!((beat_at(&clock, time_of(beat)) - beat).abs() < 1e-6, "{beat}");
        }
    }

    /// A song that goes round is laid out further while it plays, and changes come in in
    /// a later round as in the first; what nobody touched plays on.
    #[test]
    fn a_song_that_goes_round_does_not_end() {
        const ROUND: &str = "bpm 240\nround 1 bar\ntrack a modal=bar\nA3:1 R:3\ntrack pad additive gain=0.3\nC3:4\nautomate reverb_wet\n0\n";
        let mut first = song(ROUND);
        let relay = follow("", None, None, &first, &[], RATE, 10);
        first.go_round(0.0, GOES_ROUND_S);
        let mut vm = VoiceManager::new(RATE, 10);
        let player = Player::new(&mut vm, first);
        let mut live = Live { line: relay.line(), vm, player, relay };
        live.hear(20.0);
        live.line.say(ROUND.replace("R:3", "R:1 E4:1 R:1"), None);
        assert_eq!(live.hear_until(Line::answer), Ok(()));
        let laid_out = |live: &Live| live.player.ends_at() - live.player.place();
        assert!((110.0..125.0).contains(&laid_out(&live)), "{} s", laid_out(&live));
        // (more is laid on once half of it has played)
        live.hear(65.0);
        while laid_out(&live) < 60.0 {
            assert!(laid_out(&live) > 30.0, "nothing is laid on");
            live.hear(0.01);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(level(&live.hear(2.0)) > -50.0);
    }

    /// A song without a note goes round too: the first one is heard as soon as it is
    /// there, and with the last one gone the song is silent and goes on.
    #[test]
    fn an_empty_song_waits_for_its_first_note() {
        const EMPTY: &str = "bpm 240\nround 1 bar\n";
        let full = format!("{EMPTY}track a additive\n(A3:1)x4\n");
        let mut at_first = song(EMPTY);
        at_rest(&mut at_first);
        let mut live = Live::of(at_first, "", None);
        let mut heard = Vec::new();
        for (text, from) in [(EMPTY, Some(0.0)), (&full, None), (EMPTY, None), (&full, None)] {
            live.line.say(text.into(), from);
            assert_eq!(live.hear_until(Line::answer), Ok(()), "{text}");
            live.hear(6.0);
            heard.push(level(&live.hear(1.0)));
        }
        let [none, some, gone, back] = heard[..] else { unreachable!() };
        assert!(some > -50.0 && (back - some).abs() < 3.0 && none.max(gone) < some - 30.0, "{heard:?}");
    }
}
