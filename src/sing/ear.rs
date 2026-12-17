// The microphone, open for one breath, and which second of the song it heard.
//
// Two streams run side by side, and nobody says how they lie to each other: what the
// loudspeakers play (`Played`, filled by the sound's callback) and what the microphone
// hears (`Tape`). Each block says when its first sample is in the air, as far as the
// system knows. A block can be handled late, but never early, so the earliest of all is
// the one to believe (`Began`). What the system doesn't know, the way through the sound
// card and the air, is the same for a whole take, and sing/sung.rs finds it in the notes.
//
// Nobody waits for a lock in a callback, and nobody asks for memory there. A block that
// finds the lock taken stays in the callback's hand and goes with the next one.

use super::leave::{self, Leave};
use super::Take;
use crate::tune::resynth::read;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Nobody has a longer breath. What comes after that is not kept.
const LONGEST_S: f32 = 120.0;
/// A headset on Bluetooth has a microphone like a telephone's.
const TELEPHONE: u32 = 32000;

/// When the first sample of a stream was in the air.
#[derive(Clone, Copy, Debug, Default)]
struct Began(Option<Instant>);

impl Began {
    /// A block is in the air from `now` on, and so many seconds came before it.
    fn block(&mut self, now: Instant, before: f64) {
        let first = now.checked_sub(Duration::from_secs_f64(before.max(0.0)));
        self.0 = match (self.0, first) {
            (Some(known), Some(first)) => Some(known.min(first)),
            (known, first) => known.or(first),
        };
    }

    /// Seconds from the other one's first sample to this one's.
    fn after(&self, other: &Began) -> Option<f64> {
        let (own, other) = (self.0?, other.0?);
        let later = |a: Instant, b: Instant| a.saturating_duration_since(b).as_secs_f64();
        Some(later(own, other) - later(other, own))
    }
}

/// While macOS waits for their answer, it is looked up so often.
const ASKED_AGAIN: Duration = Duration::from_millis(300);

/// They said no when macOS asked, perhaps long ago, and it doesn't ask again.
const REFUSED: &str = "macOS doesn't let Patina listen. You can allow it in System Settings, \
     Privacy & Security, Microphone; then open Patina once more";

/// What the loudspeakers play while the microphone is open.
pub struct Played {
    rate: f32,
    sides: [Vec<f32>; 2],
    began: Began,
    /// The song's second at a block, and how many samples came before that.
    song: Option<(f64, usize)>,
}

impl Played {
    pub fn new(rate: f32) -> Played {
        let room = || Vec::with_capacity((LONGEST_S * rate) as usize);
        Played { rate, sides: [room(), room()], began: Began::default(), song: None }
    }

    /// The next samples are in the air from `now` on, and are the song's from this second on.
    pub fn block(&mut self, now: Instant, song: Option<f64>) {
        let count = self.sides[0].len();
        if count < self.sides[0].capacity() {
            self.began.block(now, count as f64 / self.rate as f64);
            self.song = song.map(|secs| (secs, count)).or(self.song);
        }
    }

    /// Nobody has played into it yet.
    pub fn is_new(&self) -> bool {
        self.sides[0].is_empty()
    }

    pub fn push(&mut self, (left, right): (f32, f32)) {
        if self.sides[0].len() < self.sides[0].capacity().min(self.sides[1].capacity()) {
            self.sides[0].push(left);
            self.sides[1].push(right);
        }
    }
}

/// What the microphone has heard.
#[derive(Default)]
pub struct Tape {
    x: Vec<f32>,
    rate: u32,
    began: Began,
}

/// A take, and what was played meanwhile, sample for sample.
pub struct Recording {
    pub x: Vec<f32>,
    pub rate: u32,
    pub played: [Vec<f32>; 2],
    /// The second of the song on which it begins.
    pub from: f64,
}

impl Tape {
    /// Lay it beside what was played, from the song's beginning on.
    pub fn beside(mut self, played: &Played) -> Result<Recording, String> {
        if self.x.is_empty() {
            return Err("the microphone wasn't open yet: once more, please".into());
        }
        // (a system that doesn't let anybody listen says nothing, and gives silence)
        if self.x.iter().all(|x| *x == 0.0) {
            return Err("the microphone gives only silence: may Patina use it? Then sing again, or open Patina once more".into());
        }
        let ahead = self.began.after(&played.began).zip(played.song);
        let (mut ahead, (secs, count)) = ahead.ok_or("the song has to play while you sing")?;
        let mut from = secs - count as f64 / played.rate as f64 + ahead;
        let early = ((-from).max(0.0) * self.rate as f64).ceil() as usize;
        self.x.drain(..early.min(self.x.len()));
        (from, ahead) = (from + early as f64 / self.rate as f64, ahead + early as f64 / self.rate as f64);
        let at = |i: usize| (ahead + i as f64 / self.rate as f64) * played.rate as f64;
        let side = |x: &Vec<f32>| (0..self.x.len()).map(|i| read(x, at(i))).collect();
        let played = [side(&played.sides[0]), side(&played.sides[1])];
        Ok(Recording { played, from, rate: self.rate, x: self.x })
    }
}

impl Recording {
    pub fn take(&self, late: f64) -> Take<'_> {
        let played = Some([self.played[0].as_slice(), self.played[1].as_slice()]);
        Take { x: &self.x, rate: self.rate, played, from: self.from, late }
    }
}

/// The microphone. It closes when this goes.
///
/// A headset takes its time to open, and so does a system that asks first whether it may.
/// So a thread opens it, keeps it and closes it, and the window doesn't wait.
pub struct Ear {
    tape: Arc<Mutex<Tape>>,
    lost: Arc<AtomicBool>,
    /// Why it can't be opened.
    why: Arc<OnceLock<String>>,
    since: Instant,
    /// The thread keeps it open as long as this is here.
    _open: Option<Sender<()>>,
}

impl Ear {
    fn new(open: Option<Sender<()>>) -> Ear {
        Ear { tape: Arc::default(), lost: Arc::default(), why: Arc::default(), since: Instant::now(), _open: open }
    }

    pub fn open() -> Ear {
        Ear::open_with(leave::to_listen)
    }

    pub(crate) fn open_with(leave: fn() -> Leave) -> Ear {
        let (open, gone) = channel();
        let ear = Ear::new(Some(open));
        let (tape, lost, why) = (Arc::clone(&ear.tape), Arc::clone(&ear.lost), Arc::clone(&ear.why));
        std::thread::spawn(move || {
            if let Err(e) = keep(&tape, &lost, &gone, leave) {
                let _ = why.set(e);
            }
        });
        ear
    }

    /// Why nobody can be heard.
    pub fn trouble(&self) -> Option<String> {
        self.why.get().cloned()
    }

    /// It is gone, unplugged for example, or nobody has thought of it for so long.
    pub fn is_over(&self) -> bool {
        self.lost.load(Ordering::Relaxed) || self.since.elapsed().as_secs_f32() >= LONGEST_S - 1.0
    }

    /// The last `secs` seconds, and the second of the take on which they begin.
    pub fn lately(&self, secs: f64) -> (Vec<f32>, u32, f64) {
        let tape = self.tape.lock();
        let from = tape.x.len().saturating_sub((secs * tape.rate as f64) as usize);
        (tape.x[from..].to_vec(), tape.rate, from as f64 / tape.rate.max(1) as f64)
    }

    /// Seconds heard so far.
    pub fn len(&self) -> f64 {
        let tape = self.tape.lock();
        tape.x.len() as f64 / tape.rate.max(1) as f64
    }

    /// Close it. While it does, nothing more is kept.
    pub fn close(self) -> Tape {
        let mut tape = self.tape.lock();
        std::mem::take(&mut *tape)
    }
}

/// Open the microphone, and close it when nobody holds the other end any more.
fn keep(
    tape: &Arc<Mutex<Tape>>,
    lost: &Arc<AtomicBool>,
    gone: &Receiver<()>,
    leave: fn() -> Leave,
) -> Result<(), String> {
    let refused = || if leave() == Leave::Refused { Err(REFUSED) } else { Ok(()) };
    refused()?;
    let device = microphone().ok_or("there is no microphone")?;
    let config = device.default_input_config().map_err(|e| format!("the microphone can't be used: {e}"))?;
    let rate = config.sample_rate().0;
    // (they may have let go already)
    if gone.try_recv() == Err(TryRecvError::Disconnected) {
        return Ok(());
    }
    *tape.lock() = Tape { x: Vec::with_capacity((LONGEST_S * rate as f32) as usize), rate, began: Began::default() };
    let stream = match config.sample_format() {
        SampleFormat::F32 => listen::<f32>(&device, &config, tape, lost),
        SampleFormat::I32 => listen::<i32>(&device, &config, tape, lost),
        SampleFormat::I16 => listen::<i16>(&device, &config, tape, lost),
        SampleFormat::U16 => listen::<u16>(&device, &config, tape, lost),
        SampleFormat::I8 => listen::<i8>(&device, &config, tape, lost),
        SampleFormat::U8 => listen::<u8>(&device, &config, tape, lost),
        format => return Err(format!("the microphone speaks {format:?}, and nobody here does")),
    };
    let stream = stream.map_err(|e| format!("the microphone can't be opened: {e}"))?;
    stream.play().map_err(|e| format!("the microphone can't be opened: {e}"))?;
    // (a Mac may ask only now, and gives silence until they have answered)
    while leave() == Leave::Open {
        if gone.recv_timeout(ASKED_AGAIN) != Err(RecvTimeoutError::Timeout) {
            return Ok(());
        }
    }
    refused()?;
    let _ = gone.recv();
    Ok(())
}

/// The system's microphone. But a headset on Bluetooth plays like a telephone too as soon
/// as its microphone is open, and then another one is better.
fn microphone() -> Option<cpal::Device> {
    let host = cpal::default_host();
    let own = host.default_input_device()?;
    let output = host.default_output_device().and_then(|device| device.name().ok());
    let poor = own.default_input_config().is_ok_and(|config| config.sample_rate().0 < TELEPHONE);
    if !poor || own.name().ok() != output {
        return Some(own);
    }
    let better = host.input_devices().ok().and_then(|mut all| all.find(|device| device.name().ok() != output));
    Some(better.unwrap_or(own))
}

fn listen<T>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    tape: &Arc<Mutex<Tape>>,
    lost: &Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: Sample + SizedSample,
    f32: FromSample<T>,
{
    let config = config.config();
    let (channels, rate) = (config.channels.max(1) as usize, config.sample_rate.0 as f64);
    let (tape, lost) = (Arc::clone(tape), Arc::clone(lost));
    // What no lock was free for yet, and how many samples have come so far
    let (mut hand, mut count, mut began) = (Vec::with_capacity(rate as usize), 0usize, Began::default());
    device.build_input_stream(
        &config,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            let time = info.timestamp();
            let old = time.callback.duration_since(&time.capture).unwrap_or_default();
            if let Some(first) = Instant::now().checked_sub(old) {
                began.block(first, count as f64 / rate);
            }
            count += data.len() / channels;
            for frame in data.chunks_exact(channels).take(hand.capacity() - hand.len()) {
                hand.push(frame.iter().map(|x| f32::from_sample(*x)).sum::<f32>() / channels as f32);
            }
            if let Some(mut tape) = tape.try_lock() {
                let room = tape.x.capacity() - tape.x.len();
                tape.x.extend_from_slice(&hand[..hand.len().min(room)]);
                tape.began = began;
                hand.clear();
            }
        },
        move |_| lost.store(true, Ordering::Relaxed),
        None,
    )
}

#[cfg(test)]
impl Ear {
    /// One that has heard this already, and began `after` seconds after `began`.
    pub(crate) fn has_heard(x: Vec<f32>, rate: u32, began: Instant, after: f64) -> Ear {
        let mut start = Began::default();
        start.block(began + Duration::from_secs_f64(after), 0.0);
        let tape = Tape { x, rate, began: start };
        Ear { tape: Arc::new(Mutex::new(tape)), ..Ear::new(None) }
    }

    /// One that isn't open yet.
    pub(crate) fn is_opening() -> Ear {
        Ear::new(None)
    }

    /// One that can't be opened.
    pub(crate) fn cannot(why: &str) -> Ear {
        Ear { why: Arc::new(OnceLock::from(why.to_string())), ..Ear::new(None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loudspeakers are at the song's second 10 when they begin, the microphone opens
    /// half a second later, and blocks are handled late now and then.
    #[test]
    fn a_take_knows_its_second_of_the_song() {
        let began = Instant::now();
        let at = |secs: f64| began + Duration::from_secs_f64(secs);
        let mut played = Played::new(1000.0);
        for block in 0..20 {
            let late = [0.004, 0.0, 0.009, 0.002][block % 4];
            played.block(at(0.1 * block as f64 + late), Some(10.0 + 0.1 * block as f64));
            (0..100).for_each(|i| played.push(((100 * block + i) as f32, 0.0)));
        }
        let mut tape = Tape { x: vec![0.1; 800], rate: 500, began: Began::default() };
        for block in 0..16 {
            let late = [0.007, 0.003, 0.0][block % 3];
            tape.began.block(at(0.5 + 0.1 * block as f64 + late), 0.1 * block as f64);
        }
        let take = tape.beside(&played).unwrap();
        assert!((take.from - 10.5).abs() < 1e-6, "{}", take.from);
        // and its first sample was heard with the 500th that was played
        assert!((take.played[0][0] - 500.0).abs() < 0.5 && (take.played[0][100] - 700.0).abs() < 0.5);
    }

    #[test]
    fn without_a_song_there_is_no_second() {
        let mut played = Played::new(1000.0);
        played.block(Instant::now(), None);
        let tape = |x: f32| Tape { x: vec![x; 10], rate: 500, began: Began(Some(Instant::now())) };
        assert!(tape(0.1).beside(&played).is_err_and(|why| why.contains("has to play")));
        assert!(tape(0.0).beside(&played).is_err_and(|why| why.contains("silence")));
    }

    /// Whoever sings before the song has begun isn't on any beat of it.
    #[test]
    fn a_take_begins_with_the_song() {
        let began = Instant::now();
        let mut played = Played::new(1000.0);
        played.block(began, None);
        (0..400).for_each(|i| played.push((i as f32, 0.0)));
        played.block(began + Duration::from_millis(400), Some(0.0));
        (0..1000).for_each(|i| played.push(((400 + i) as f32, 0.0)));
        let x = (0..500).map(|i| 1.0 + i as f32).collect();
        let take = Tape { x, rate: 500, began: Began(Some(began)) }.beside(&played).unwrap();
        assert!((0.0..0.003).contains(&take.from), "{}", take.from);
        assert!((take.played[0][0] - 400.0).abs() < 3.0 && (take.x[0] - 201.0).abs() < 1.5, "{}", take.x[0]);
        assert_eq!(take.x.len(), take.played[0].len());
    }
}
