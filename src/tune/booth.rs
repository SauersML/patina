// src/tune/booth.rs
//
// The singer's booth: the phrase around one note is sung again and played
// alone and dry, so an edit is heard a moment after the hand lets go.
//
// `Part` is a phrase cut out of a take, on the take's own frame grid, with
// all that `correct` needs. Every voiced run starts at its own place in the
// output, so the phrase alone comes out as it does in the whole take. It is
// sung on a thread of its own. `Booth` hands the finished clip to the audio
// callback, whose end is the `Speaker`: it only ever tries the lock, nobody
// sleeps on it (splice.rs), and clips are made and freed on the window's side.

use super::notes::{Curves, Note};
use super::pyin::PitchTrack;
use super::splice::{wait_for, Tray};
use super::{correct, resynth, Analysis, Plan};
use crate::sing::ear::Played;
use crate::sampler::SampleData;
use crate::song::Player;
use crate::voice_manager::VoiceManager;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A rest this long ends a phrase, seconds.
const REST_S: f64 = 0.15;
/// What is kept on each side of a phrase: the first consonant and the last
/// breath, but never more than half the rest.
const AROUND_S: f64 = 0.25;
/// Clips start and end over this long, and so does the silence around them.
const FADE_S: f32 = 0.005;

/// The notes sung in one breath with note `k`: the first and the last.
pub(super) fn phrase(notes: &[Note], k: usize) -> (usize, usize) {
    let rest = |i: usize| notes[i].start - notes[i - 1].end >= REST_S;
    let first = (1..=k).rev().find(|&i| rest(i)).unwrap_or(0);
    let last = (k + 1..notes.len()).find(|&i| rest(i)).unwrap_or(notes.len()) - 1;
    (first, last)
}

/// A phrase cut out of a take.
pub struct Part {
    left: Vec<f32>,
    right: Vec<f32>,
    an: Analysis,
    plans: Vec<Plan>,
    /// The take's second at the first sample.
    from: f64,
}

impl Part {
    /// The phrase that note `k` is sung in.
    pub fn of(take: &SampleData, an: &Analysis, plans: &[Plan], k: usize) -> Option<Part> {
        let notes = &an.notes;
        if k >= notes.len() || plans.len() != notes.len() {
            return None;
        }
        let (first, last) = phrase(notes, k);
        let before = match first {
            0 => AROUND_S,
            i => 0.5 * (notes[i].start - notes[i - 1].end),
        };
        let after = match notes.get(last + 1) {
            None => AROUND_S,
            Some(next) => 0.5 * (next.start - notes[last].end),
        };
        let hop = an.track.hop;
        let a = ((notes[first].start - before.min(AROUND_S)) / hop).floor().max(0.0) as usize;
        let b = ((notes[last].end + after.min(AROUND_S)) / hop).ceil() as usize;
        let b = b.min(an.track.len());
        // (a frame is a whole number of samples)
        let step = (hop * an.rate as f64).round() as usize;
        let (from, to) = (a * step, (b * step).min(take.frames()));
        if from >= to {
            return None;
        }
        let secs = a as f64 * hop;
        let cut = |v: &Vec<f64>| v[a..b].to_vec();
        let track = &an.track;
        let shifted = |n: &Note| Note {
            a: n.a - a,
            b: n.b - a,
            start: n.start - secs,
            end: n.end - secs,
            ..n.clone()
        };
        let moved = |p: &Plan| Plan {
            out_start: p.out_start - secs,
            out_end: p.out_end - secs,
            ..p.clone()
        };
        let runs = an.runs.iter().map(|&(x, y)| (x.max(a), y.min(b))).filter(|r| r.0 < r.1);
        Some(Part {
            left: take.left[from..to].to_vec(),
            right: take.right[from..to].to_vec(),
            an: Analysis {
                rate: an.rate,
                track: PitchTrack {
                    hop,
                    f0: cut(&track.f0),
                    voiced_prob: cut(&track.voiced_prob),
                    aperiodicity: cut(&track.aperiodicity),
                    level_db: cut(&track.level_db),
                },
                notes: notes[first..=last].iter().map(shifted).collect(),
                curves: Curves { pitch: cut(&an.curves.pitch), slow: cut(&an.curves.slow) },
                runs: runs.map(|(x, y)| (x - a, y - a)).collect(),
                warnings: Vec::new(),
            },
            plans: plans[first..=last].iter().map(moved).collect(),
            from: secs,
        })
    }

    /// Sing it, for a device that runs at `rate`.
    fn sing(&self, rate: f32) -> Clip {
        let sung = correct(&self.left, &self.right, &self.an, &self.plans);
        let step = self.an.rate as f64 / rate as f64;
        let len = (sung.left.len() as f64 / step) as usize;
        let fade = (FADE_S * rate).max(1.0);
        let sample = |i: usize| {
            let level = (i.min(len - 1 - i) as f32 / fade).min(1.0);
            let at = i as f64 * step;
            (level * resynth::read(&sung.left, at), level * resynth::read(&sung.right, at))
        };
        Clip {
            samples: (0..len).map(sample).collect(),
            from: self.from - sung.lead as f64 / self.an.rate as f64,
        }
    }
}

/// A sung phrase at the device's rate.
struct Clip {
    samples: Vec<(f32, f32)>,
    /// The second of the tuned take that its first sample is.
    from: f64,
}

/// Where the window hands clips to the audio callback.
pub struct Booth {
    rate: f32,
    slot: Mutex<Slot>,
    /// How many phrases were asked for, and the last one that is through: a
    /// phrase nobody waits for any more is not played.
    asked: AtomicU64,
    through: AtomicU64,
    /// What is heard now, in seconds of the tuned take (the bits of an f64,
    /// NaN in silence).
    now: AtomicU64,
    /// Where the song is, in its own seconds (NaN without one).
    song: AtomicU64,
    /// Whole takes for the song.
    tray: Arc<Tray>,
    /// The speaker is gone, and with it the device: nobody would play a clip.
    closed: AtomicBool,
    /// Somebody sings: what is played meanwhile is kept. An empty one waits here for the
    /// speaker, and comes back full.
    listens: AtomicBool,
    played: Mutex<Option<Played>>,
}

#[derive(Default)]
struct Slot {
    clip: Option<Clip>,
    fresh: bool,
}

/// A booth and the audio callback's end of it, for a device at `rate` and the
/// engine that `tray` belongs to.
pub fn open(rate: f32, tray: Arc<Tray>) -> (Arc<Booth>, Speaker) {
    let booth = Arc::new(Booth {
        rate,
        slot: Mutex::default(),
        asked: AtomicU64::new(0),
        through: AtomicU64::new(0),
        now: AtomicU64::new(f64::NAN.to_bits()),
        song: AtomicU64::new(f64::NAN.to_bits()),
        tray,
        closed: AtomicBool::new(false),
        listens: AtomicBool::new(false),
        played: Mutex::default(),
    });
    let speaker = Speaker {
        booth: Arc::clone(&booth),
        clip: None,
        at: 0,
        level: 1.0,
        leaving: false,
        song: 1.0,
        step: 1.0 / (FADE_S * rate).max(1.0),
        played: None,
        sounds: None,
    };
    (booth, speaker)
}

impl Booth {
    /// Sing a phrase and play it as soon as it is ready, in place of
    /// whatever plays then. Without a speaker nothing is sung.
    pub fn sing(self: &Arc<Self>, part: Part) {
        if self.closed.load(Ordering::Relaxed) {
            return;
        }
        let turn = self.asked.fetch_add(1, Ordering::Relaxed) + 1;
        let booth = Arc::clone(self);
        std::thread::spawn(move || {
            let clip = part.sing(booth.rate);
            if booth.asked.load(Ordering::Relaxed) == turn {
                booth.put(Some(clip));
            }
            booth.through.fetch_max(turn, Ordering::Relaxed);
        });
    }

    /// Silence, and nothing that is still being sung.
    pub fn stop(&self) {
        let turn = self.asked.fetch_add(1, Ordering::Relaxed) + 1;
        self.through.fetch_max(turn, Ordering::Relaxed);
        self.put(None);
    }

    fn put(&self, clip: Option<Clip>) {
        let mut slot = wait_for(&self.slot);
        let old = std::mem::replace(&mut slot.clip, clip);
        slot.fresh = true;
        drop(slot);
        drop(old); // the callback may have the slot meanwhile
    }

    /// The second of the tuned take that is heard now.
    pub fn now(&self) -> Option<f64> {
        let now = f64::from_bits(self.now.load(Ordering::Relaxed));
        (!now.is_nan()).then_some(now)
    }

    /// The song's second, if one is playing here.
    pub fn song(&self) -> Option<f64> {
        let song = f64::from_bits(self.song.load(Ordering::Relaxed));
        (!song.is_nan()).then_some(song)
    }

    /// Keep what is played from now on.
    pub fn listen(&self) {
        let old = wait_for(&self.played).replace(Played::new(self.rate));
        self.listens.store(true, Ordering::Relaxed);
        drop(old);
    }

    /// Nobody sings any more: the speaker gives the tape back with its next block.
    pub fn hush(&self) {
        self.listens.store(false, Ordering::Relaxed);
    }

    /// What was played since `listen`.
    pub fn heard(&self) -> Option<Played> {
        const PATIENCE: usize = 500;
        self.hush();
        for _ in 0..PATIENCE {
            let full = wait_for(&self.played).take_if(|played| !played.is_new());
            if full.is_some() || self.closed.load(Ordering::Relaxed) {
                return full;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    #[cfg(test)]
    pub(crate) fn has_played(&self, played: Played) {
        *self.played.lock() = Some(played);
    }

    #[cfg(test)]
    pub(crate) fn song_is_at(&self, second: f64) {
        self.song.store(second.to_bits(), Ordering::Relaxed);
    }

    /// Does a phrase wait for the speaker, once all that was asked is sung?
    #[cfg(test)]
    pub(super) fn has_clip(&self) -> bool {
        while self.through.load(Ordering::Relaxed) < self.asked.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.slot.lock().clip.is_some()
    }

    pub fn tray(&self) -> &Arc<Tray> {
        &self.tray
    }

    /// Is a phrase being sung or played?
    pub fn busy(&self) -> bool {
        !self.closed.load(Ordering::Relaxed)
            && (self.now().is_some()
                || self.through.load(Ordering::Relaxed) < self.asked.load(Ordering::Relaxed)
                || self.slot.try_lock().map_or(true, |slot| slot.fresh))
    }
}

/// The audio callback's end of the booth.
pub struct Speaker {
    booth: Arc<Booth>,
    clip: Option<Clip>,
    at: usize,
    /// The clip's level: it goes down before another one takes its place.
    level: f32,
    leaving: bool,
    /// The song's level: a phrase is heard alone.
    song: f32,
    step: f32,
    /// What is played while somebody sings, and when the next block is in the air.
    played: Option<Played>,
    sounds: Option<Instant>,
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.booth.closed.store(true, Ordering::Relaxed);
        self.booth.now.store(f64::NAN.to_bits(), Ordering::Relaxed);
        self.booth.song.store(f64::NAN.to_bits(), Ordering::Relaxed);
    }
}

impl Speaker {
    fn playing(&self) -> bool {
        self.clip.as_ref().map_or(false, |c| self.at < c.samples.len())
    }

    /// The next block is in the air from this moment on.
    pub fn sounds_at(&mut self, moment: Instant) {
        self.sounds = Some(moment);
    }

    /// Take an empty tape when somebody begins to sing, and give it back at the end.
    fn pass_played(&mut self) {
        let Some(mut slot) = self.booth.played.try_lock() else { return };
        let new = slot.as_ref().is_some_and(Played::is_new);
        let done = !self.booth.listens.load(Ordering::Relaxed) && self.played.is_some() && slot.is_none();
        if new || done {
            std::mem::swap(&mut self.played, &mut *slot);
        }
    }

    /// Before the samples of each callback: take what the window has left.
    pub fn start_block(&mut self) {
        self.pass_played();
        let playing = self.playing();
        if let Some(mut slot) = self.booth.slot.try_lock() {
            self.leaving = slot.fresh && playing && self.level > 0.0;
            if slot.fresh && !self.leaving {
                // (the old clip goes back, to be freed by the window)
                std::mem::swap(&mut self.clip, &mut slot.clip);
                slot.fresh = false;
                (self.at, self.level) = (0, 1.0);
            }
        }
        let now = match &self.clip {
            Some(c) if self.at < c.samples.len() => {
                c.from + self.at as f64 / self.booth.rate as f64
            }
            _ => f64::NAN,
        };
        self.booth.now.store(now.to_bits(), Ordering::Relaxed);
    }

    /// Then the song, if there is one: it gets the takes that were edited.
    pub fn meet(&mut self, vm: &mut VoiceManager, song: &mut Player) {
        self.booth.tray.pass(vm, song);
        self.booth.song.store(song.place().to_bits(), Ordering::Relaxed);
        if let Some((played, moment)) = self.played.as_mut().zip(self.sounds) {
            played.block(moment, Some(song.place()).filter(|place| place.is_finite()));
        }
    }

    /// The next sample, given the song's.
    #[inline]
    pub fn mix(&mut self, song: (f32, f32)) -> (f32, f32) {
        let out = self.with_clip(song);
        if let Some(played) = &mut self.played {
            played.push(out);
        }
        out
    }

    #[inline]
    fn with_clip(&mut self, (left, right): (f32, f32)) -> (f32, f32) {
        if !self.playing() {
            if self.song >= 1.0 {
                return (left, right);
            }
            self.song = (self.song + self.step).min(1.0);
            return (self.song * left, self.song * right);
        }
        self.song = (self.song - self.step).max(0.0);
        if self.leaving {
            self.level = (self.level - self.step).max(0.0);
        }
        let (l, r) = match &self.clip {
            Some(c) => c.samples[self.at],
            None => (0.0, 0.0),
        };
        self.at += 1;
        (self.song * left + self.level * l, self.song * right + self.level * r)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::sing;
    use super::super::{analyze, plan, PitchSet, Request, Select};
    use super::*;

    const RATE: f32 = 44100.0;

    /// Two phrases, half a second apart: A3 into C4, then G3.
    fn take() -> SampleData {
        let mut x = sing(&|t| if t < 0.6 { 5665.0 } else { 6020.0 }, 1.2, RATE);
        x.extend(vec![0.0; (0.5 * RATE) as usize]);
        x.extend(sing(&|_| 5530.0, 0.8, RATE));
        x.extend(vec![0.0; (0.3 * RATE) as usize]);
        SampleData { left: x.clone(), right: x, rate: RATE as u32 }
    }

    fn planned(take: &SampleData, edits: &[(&str, f64)]) -> (Analysis, Vec<Plan>) {
        let an = analyze(&take.left, take.rate);
        assert_eq!(an.notes.len(), 3, "{:?}", an.notes);
        let mut req = Request::default();
        for &(name, cents) in edits {
            let mut set = super::super::NoteSettings::default();
            set.pitch = Some(PitchSet::To(cents));
            req.edits.push((Select::parse(name).unwrap(), set));
        }
        let (plans, _) = plan(&an, &req, &|_| 0.5);
        (an, plans)
    }

    #[test]
    fn a_phrase_alone_is_sung_as_in_the_whole_take() {
        let take = take();
        let (an, plans) = planned(&take, &[("2", 6200.0), ("3", 5700.0)]);
        let whole = correct(&take.left, &take.right, &an, &plans);
        for (k, notes) in [(0, 0..2), (1, 0..2), (2, 2..3)] {
            let part = Part::of(&take, &an, &plans, k).unwrap();
            assert_eq!(part.plans.len(), notes.len(), "note {}", k + 1);
            let clip = part.sing(RATE);
            let from = (clip.from * RATE as f64).round() as usize;
            let (mut off, mut all) = (0.0f64, 0.0f64);
            // without the clip's fades
            for i in 300..clip.samples.len() - 300 {
                let want = whole.left[from + i];
                off += (clip.samples[i].0 - want).powi(2) as f64;
                all += want.powi(2) as f64;
            }
            assert!(all > 1.0, "note {}: silence", k + 1);
            let db = 10.0 * (off / all).log10();
            assert!(db < -50.0, "note {}: {:.1} dB from the whole take", k + 1, db);
        }
    }

    #[test]
    fn a_booth_without_a_speaker_is_never_busy() {
        let (booth, mut speaker) = open(1000.0, Arc::default());
        booth.put(Some(Clip { samples: vec![(0.5, 0.5); 100], from: 2.0 }));
        speaker.start_block();
        assert!(booth.busy() && booth.now() == Some(2.0));
        // the device goes away in the middle of a phrase
        drop(speaker);
        assert!(!booth.busy() && booth.now().is_none());
        let take = take();
        let (an, plans) = planned(&take, &[]);
        booth.sing(Part::of(&take, &an, &plans, 0).unwrap());
        assert!(!booth.busy());
        assert_eq!(booth.asked.load(Ordering::Relaxed), 0, "sung for nobody");
    }

    #[test]
    fn a_phrase_is_heard_alone_and_the_song_comes_back() {
        let (booth, mut speaker) = open(1000.0, Arc::default()); // fades of 5 samples
        let song = (0.5, -0.5);
        speaker.start_block();
        assert_eq!(speaker.mix(song), song, "the song is touched while nothing plays");
        assert!(booth.now().is_none() && !booth.busy());

        let clip = |v: f32| Clip { samples: vec![(v, v); 100], from: 2.0 };
        booth.put(Some(clip(0.25)));
        assert!(booth.busy());
        speaker.start_block();
        assert_eq!(booth.now(), Some(2.0));
        let first: Vec<f32> = (0..20).map(|_| speaker.mix(song).0).collect();
        assert!(first[19] == 0.25 && first[0] > 0.25, "{:?}", first);
        speaker.start_block();
        assert!((booth.now().unwrap() - 2.02).abs() < 1e-9);

        // another one takes its place, without a jump
        booth.put(Some(clip(-0.25)));
        speaker.start_block();
        let left: Vec<f32> = (0..10).map(|_| speaker.mix(song).0).collect();
        assert!(left.windows(2).all(|w| (w[1] - w[0]).abs() < 0.06), "{:?}", left);
        assert_eq!(left[9], 0.0);
        speaker.start_block();
        assert_eq!(speaker.mix(song).0, -0.25);

        // and at its end the song is back as it was
        let rest: Vec<(f32, f32)> = (0..120).map(|_| speaker.mix(song)).collect();
        assert_eq!(rest[119], song);
        speaker.start_block();
        assert!(booth.now().is_none() && !booth.busy());
    }
}
