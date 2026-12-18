// src/worn.rs
//
// A worn cassette for one track, or for a bus: `wow=`, `flutter=`, `age=` and
// `hiss=`, each 0..1 and out at 0. The master's tape (tape.rs) is a good
// machine with the whole mix on it. This is the cheap one a part was once
// recorded on, so it comes first on the strip: the EQ, the duck, the fader and
// the sends all work on what comes off the tape. A bus with it is one machine
// for all its tracks; two tracks with it are two machines, and no two drift
// alike.
//
//   wow      the reel (0.43 Hz) and the pinch roller (1.13 Hz), each with a
//            pace and a strength that wander, over a slow drift with no
//            period at all. Every ten seconds or so the tape slips: for a
//            tenth of a second it drags, then it takes two to catch up. At 1
//            the pitch is out by 15 cents rms and by 80 in a slip; it scales
//            straight down from there.
//   flutter  the capstan (6.1 Hz), its motor (11.7 Hz) and a roughness: 5
//            cents rms at 1.
//   age      the tape no longer lies flat on the head. A gap of d takes
//            54.6 d / wavelength dB (Wallace), so the treble goes first; now
//            and then it lifts off for some tens of milliseconds, which takes
//            level and treble together, and the coating is uneven.
//   hiss     a floor, and on top of it noise that follows the signal. The
//            machine stops 2.5 s after the last sound, and the hiss with it.
//
// The tape has to be late to be able to be early: it plays from the middle of
// its travel. How late follows from the largest `wow` and `flutter` the song
// asks of it, and `even_out` sends the notes of its tracks that much earlier,
// so everything stays on the beat. Only a note in the song's first instant
// cannot be sent earlier, and comes up to 27 ms late. Whoever wants to know
// where a note was written, and not when it is sent, asks `written`.
//
// What listens to the track ahead of its tape hears it that much early: a strip
// ducked by its notes, a string excited by it. What reaches it ahead of the
// tape from outside comes that much late: another track's FM, ring or feed, and
// on a taped bus a track's own duck and shape. Behind the tape all is on time:
// the taped strip's duck and shape, and what it lends as a route's source.

use crate::rng::{seed, Rng};
use crate::smoothing::{approach, flush, one_pole};
use crate::song::{EventKind, Param, Song, SongEvent, SongMix};
use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

// How far the place on the tape strays with the knob at 1, seconds.
const REEL_S: f32 = 0.0038;
const ROLLER_S: f32 = 0.0014;
const DRIFT_S: f32 = 0.019;
/// (only ever late)
const SLIP_S: f32 = 0.0022;
const CAPSTAN_S: f32 = 0.00012;
const MOTOR_S: f32 = 0.00003;
const ROUGH_S: f32 = 0.00009;
/// The strength of a wheel wanders up to this.
const STRONGEST: f32 = 1.2;
const WOW_REACH_S: f32 = STRONGEST * (REEL_S + ROLLER_S) + DRIFT_S;
const FLUTTER_REACH_S: f32 = STRONGEST * CAPSTAN_S + MOTOR_S + ROUGH_S;
/// Room for the interpolator.
const MARGIN_S: f32 = 0.0005;

/// The delay is a whole number of these: whole samples at 44.1, 48, 88.2 and
/// 96 kHz, so a note sent earlier by it lands on the sample it had.
const STEPS_PER_S: f64 = 300.0;

const TAPE_UM_S: f32 = 47_600.0;
/// Between tape and head at `age` 1, and more where the tape lifts off.
const WORN_UM: f32 = 2.2;
const LIFT_UM: f32 = 6.0;

/// The hiss at 1, of full scale: its floor, rms, and how much of the signal's
/// peak level comes on top.
const FLOOR: f32 = 0.0016;
const BREATH: f32 = 0.05;
const HISS_LOW_HZ: f32 = 900.0;
const HISS_HIGH_HZ: f32 = 8000.0;
const STOP_AFTER_S: f32 = 2.5;

/// How fast a turned knob takes effect, per second. (The wow may be 25 ms
/// from its middle: brought in any faster, that would be a glide.)
const GLIDE: [f32; 4] = [0.35, 3.0, 2.0, 5.0];
const WOW: usize = 0;
const FLUTTER: usize = 1;
const AGE: usize = 2;
const HISS: usize = 3;

const TAPS: usize = 8;
const PHASES: usize = 256;

/// The delay, in steps, that a machine needs for this much wow and flutter.
pub fn steps(wow: f32, flutter: f32) -> u32 {
    if wow <= 0.0 && flutter <= 0.0 {
        return 0;
    }
    let reach = wow * WOW_REACH_S + flutter * FLUTTER_REACH_S + MARGIN_S;
    (reach as f64 * STEPS_PER_S).ceil() as u32
}

pub fn seconds(steps: u32) -> f64 {
    steps as f64 / STEPS_PER_S
}

/// Noise as slow as you like and without corners: a cubic B-spline through
/// random points, one every so many seconds. Never leaves -1..1.
#[derive(Clone)]
struct Sway {
    points: [f32; 4],
    at: f32,
    step: f32,
}

impl Sway {
    fn new(every_s: f32, sample_rate: f32, rng: &mut Rng) -> Self {
        Self { points: [0; 4].map(|_| rng.bipolar()), at: rng.unipolar(), step: 1.0 / (every_s * sample_rate) }
    }

    #[inline]
    fn next(&mut self, rng: &mut Rng) -> f32 {
        self.at += self.step;
        if self.at >= 1.0 {
            self.at -= 1.0;
            self.points.rotate_left(1);
            self.points[3] = rng.bipolar();
        }
        let (u, v) = (self.at, 1.0 - self.at);
        let [a, b, c, d] = self.points;
        (a * v * v * v
            + b * (3.0 * u * u * u - 6.0 * u * u + 4.0)
            + c * (3.0 * v * v * v - 6.0 * v * v + 4.0)
            + d * u * u * u)
            / 6.0
    }
}

/// Seconds until the next of something that comes by chance: `least`, and
/// `more` on average after that.
fn chance(rng: &mut Rng, least: f32, more: f32) -> f32 {
    least - more * (1.0 - rng.unipolar()).ln()
}

/// A wait of so many seconds, to be counted down by one a sample. (From 2^24
/// on, one less is the same float, and the wait would never end.)
fn wait(seconds: f32, sample_rate: f32) -> f32 {
    (seconds * sample_rate).clamp(1.0, 16e6)
}

fn ease(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

/// The tape drags, and catches up again.
#[derive(Clone, Default)]
struct Slip {
    wait: f32,
    at: f32,
    drag: f32,
    recover: f32,
    depth: f32,
}

impl Slip {
    #[inline]
    fn next(&mut self, rng: &mut Rng, sample_rate: f32) -> f32 {
        if self.wait > 0.0 {
            self.wait -= 1.0;
            if self.wait <= 0.0 {
                self.at = 0.0;
                self.drag = rng.range(0.07, 0.13) * sample_rate;
                self.recover = rng.range(1.4, 2.6) * sample_rate;
                self.depth = rng.range(0.5, 1.0);
            }
            return 0.0;
        }
        self.at += 1.0;
        if self.at < self.drag {
            self.depth * ease(self.at / self.drag)
        } else if self.at < self.drag + self.recover {
            self.depth * (1.0 - ease((self.at - self.drag) / self.recover))
        } else {
            self.wait = wait(chance(rng, 4.0, 8.0), sample_rate);
            0.0
        }
    }
}

/// What moves the tape past the head, badly.
#[derive(Clone)]
struct Transport {
    rng: Rng,
    sample_rate: f32,
    /// Reel, roller, capstan, motor: turns, and turns a sample.
    turn: [f32; 4],
    pace: [f32; 4],
    sway: [Sway; 7],
    slip: Slip,
}

impl Transport {
    fn new(sample_rate: f32, mut rng: Rng) -> Self {
        let turn = [0; 4].map(|_| rng.unipolar());
        let sway = [3.1, 2.3, 1.9, 0.73, 1.3, 0.9, 0.055].map(|s| Sway::new(s, sample_rate, &mut rng));
        let slip = Slip { wait: rng.range(2.0, 9.0) * sample_rate, ..Slip::default() };
        let pace = [0.43, 1.13, 6.1, 11.7].map(|hz| hz / sample_rate);
        Self { rng, sample_rate, turn, pace, sway, slip }
    }

    /// How far off its middle the place on the tape is, seconds, for `wow` 1
    /// and for `flutter` 1.
    #[inline]
    fn next(&mut self) -> (f32, f32) {
        for (turn, pace) in self.turn.iter_mut().zip(self.pace) {
            *turn += pace;
            if *turn >= 1.0 {
                *turn -= 1.0;
            }
        }
        let rng = &mut self.rng;
        let [a, b, c, d, e, f, g] = &mut self.sway;
        let (a, b, c, d) = (a.next(rng), b.next(rng), c.next(rng), d.next(rng));
        let (e, f, g) = (e.next(rng), f.next(rng), g.next(rng));
        let wheel = |turn: f32, late: f32| (TAU * turn + late).sin();
        let wow = REEL_S * wheel(self.turn[0], 1.6 * a) * (0.7 + 0.5 * b)
            + ROLLER_S * wheel(self.turn[1], 1.3 * b) * (0.6 + 0.6 * e)
            + DRIFT_S * (0.7 * c + 0.3 * d)
            + SLIP_S * self.slip.next(rng, self.sample_rate);
        let flutter = CAPSTAN_S * wheel(self.turn[2], 1.3 * e) * (0.6 + 0.6 * f)
            + MOTOR_S * wheel(self.turn[3], 0.0)
            + ROUGH_S * g;
        (wow, flutter)
    }
}

/// One machine.
#[derive(Clone)]
pub struct Worn {
    sample_rate: f32,
    /// Full scale in the strip's volts.
    full: f32,
    knob: [f32; 4],
    heard: [f32; 4],
    /// Samples since the last sound went in.
    quiet: usize,

    /// The middle of the tape's travel, samples; 0: it doesn't travel.
    middle: f64,
    line: Vec<[f32; 2]>,
    write: usize,
    kernel: Vec<[f32; TAPS]>,
    transport: Transport,

    rng: Rng,
    coat: Sway,
    gap_um: f32,
    loss_k: [f32; 2],
    loss: [[f32; 2]; 2],
    /// How far the tape is off the head, where it is going, and for how many
    /// samples; or how many until the next time.
    lift: f32,
    lift_to: f32,
    lift_left: f32,
    lift_k: f32,

    noise: Rng,
    noise_k: [f32; 2],
    noise_low: [f32; 2],
    noise_out: [f32; 2],
    noise_unit: f32,
    follow: f32,
    follow_k: [f32; 2],
    running: f32,
    running_k: f32,
}

impl Worn {
    /// The machine of `channel`, with room for `steps` of delay. `full` is
    /// full scale in the units it is fed.
    pub fn new(sample_rate: f32, channel: u16, steps: u32, full: f32) -> Self {
        let mut own = Rng::new(seed(0x7A9E + channel as u32));
        let transport = Transport::new(sample_rate, Rng::new(own.next_u32()));
        let mut rng = Rng::new(own.next_u32());
        let middle = (seconds(steps) * sample_rate as f64).round();
        let longest = 2.0 * middle + (SLIP_S * sample_rate) as f64 + 2.0 * TAPS as f64;
        let noise_k = [HISS_LOW_HZ, HISS_HIGH_HZ].map(|hz| one_pole(hz, sample_rate));
        Self {
            sample_rate,
            full,
            knob: [0.0; 4],
            heard: [0.0; 4],
            quiet: usize::MAX,
            middle,
            line: vec![[0.0; 2]; (longest as usize).next_power_of_two()],
            write: 0,
            kernel: kernel(),
            transport,
            coat: Sway::new(0.35, sample_rate, &mut rng),
            gap_um: 0.0,
            loss_k: [1.0; 2],
            loss: [[0.0; 2]; 2],
            lift: 0.0,
            lift_to: 0.0,
            lift_left: wait(chance(&mut rng, 0.5, 6.0), sample_rate),
            lift_k: approach(0.004, sample_rate),
            rng,
            noise: Rng::new(own.next_u32()),
            noise_k,
            noise_low: [0.0; 2],
            noise_out: [0.0; 2],
            noise_unit: 1.0 / noise_rms(noise_k),
            follow: 0.0,
            follow_k: [approach(0.008, sample_rate), approach(0.45, sample_rate)],
            running: 0.0,
            running_k: approach(0.3, sample_rate),
        }
    }

    /// Turn a knob. (One of another machine is not turned.)
    pub fn set(&mut self, param: Param, value: f32) {
        let knob = match param {
            Param::TrackWow => WOW,
            Param::TrackFlutter => FLUTTER,
            Param::TrackAge => AGE,
            Param::TrackHiss => HISS,
            _ => return,
        };
        self.knob[knob] = value.clamp(0.0, 1.0);
        if self.stands_still() {
            self.heard = self.knob;
        }
    }

    /// Nothing is on the tape between the heads, and the hiss has stopped.
    #[inline]
    fn stands_still(&self) -> bool {
        self.quiet > self.line.len() + self.sample_rate as usize / 8 && (self.running == 0.0 || self.heard[HISS] == 0.0)
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        // (one bad sample would stay in the follower for good)
        let x = [l, r].map(|x| if x.is_finite() { x } else { 0.0 });
        self.quiet = if x == [0.0; 2] { self.quiet.saturating_add(1) } else { 0 };
        if self.stands_still() {
            self.heard = self.knob;
            self.running = 0.0;
            self.follow = 0.0;
            return (0.0, 0.0);
        }
        for ((heard, knob), glide) in self.heard.iter_mut().zip(self.knob).zip(GLIDE) {
            if *heard != knob {
                let step = glide / self.sample_rate;
                *heard = if knob > *heard { (*heard + step).min(knob) } else { (*heard - step).max(knob) };
            }
        }
        let mut y = self.travel(x);
        if self.heard[AGE] > 0.0 {
            y = self.wear(y);
        }
        if self.heard[HISS] > 0.0 {
            y = self.hiss(y);
        }
        (y[0], y[1])
    }

    /// Record `x`, and play from wherever the head is now.
    #[inline]
    fn travel(&mut self, x: [f32; 2]) -> [f32; 2] {
        let last = self.line.len() - 1;
        let now = self.write;
        self.line[now] = x;
        self.write = (now + 1) & last;
        if self.middle == 0.0 {
            return x;
        }
        let (wow, flutter) = self.transport.next();
        let off = (self.heard[WOW] * wow + self.heard[FLUTTER] * flutter) as f64 * self.sample_rate as f64;
        let ago = (self.middle + off).clamp(4.0, (self.line.len() - TAPS) as f64);
        let whole = ago as usize;
        let phase = (ago - whole as f64) as f32 * PHASES as f32;
        let row = (phase as usize).min(PHASES - 1);
        let between = phase - row as f32;
        let (a, b) = (&self.kernel[row], &self.kernel[row + 1]);
        // (tap k is the sample `whole - 3 + k` ago)
        let newest = now + self.line.len() + 3 - whole;
        let mut y = [0.0f32; 2];
        for k in 0..TAPS {
            let w = a[k] + (b[k] - a[k]) * between;
            let s = self.line[(newest - k) & last];
            y[0] += w * s[0];
            y[1] += w * s[1];
        }
        y
    }

    /// What a worn tape loses on the way to the head.
    #[inline]
    fn wear(&mut self, x: [f32; 2]) -> [f32; 2] {
        let age = self.heard[AGE];
        self.lift_left -= 1.0;
        if self.lift_left <= 0.0 {
            let seconds = if self.lift_to > 0.0 {
                self.lift_to = 0.0;
                chance(&mut self.rng, 0.5, 7.0 / (0.35 + age))
            } else {
                self.lift_to = age.sqrt() * self.rng.range(0.15, 0.7);
                self.rng.range(0.01, 0.07)
            };
            self.lift_left = wait(seconds, self.sample_rate);
        }
        self.lift = flush(self.lift + self.lift_k * (self.lift_to - self.lift));
        // (a tape in the air comes down before the knob is at 0, or it would be cut short)
        let lift = self.lift * (20.0 * age).min(1.0);
        let gap = age * WORN_UM + lift * LIFT_UM;
        if (gap - self.gap_um).abs() > 1e-3 {
            self.gap_um = gap;
            // Two poles, one either side of v / 2 pi d, where 8.7 dB are gone
            let f = TAPE_UM_S / (TAU * gap);
            self.loss_k = [0.55, 2.2].map(|at| one_pole(at * f, self.sample_rate));
        }
        let level = (1.0 - 0.75 * lift) * (1.0 + 0.06 * age * self.coat.next(&mut self.rng));
        let mut y = x;
        for (stage, k) in self.loss.iter_mut().zip(self.loss_k) {
            for (state, y) in stage.iter_mut().zip(&mut y) {
                *state = flush(*state + k * (*y - *state));
                *y = *state;
            }
        }
        y.map(|y| y * level)
    }

    #[inline]
    fn hiss(&mut self, x: [f32; 2]) -> [f32; 2] {
        let loud = x[0].abs().max(x[1].abs()) / self.full;
        self.follow = flush(self.follow + self.follow_k[(loud < self.follow) as usize] * (loud - self.follow));
        let on = (self.quiet as f32) < STOP_AFTER_S * self.sample_rate;
        self.running += self.running_k * (on as u8 as f32 - self.running);
        if !on && self.running < 1e-4 {
            self.running = 0.0;
        }
        let level = self.heard[HISS] * (FLOOR * self.running + BREATH * self.follow) * self.noise_unit * self.full;
        let mut y = x;
        for c in 0..2 {
            let white = self.noise.bipolar();
            self.noise_low[c] += self.noise_k[0] * (white - self.noise_low[c]);
            self.noise_out[c] += self.noise_k[1] * (white - self.noise_low[c] - self.noise_out[c]);
            y[c] += level * self.noise_out[c];
        }
        y
    }
}

/// A windowed sinc for every 256th of a sample. On the sample itself it is
/// that sample and nothing else.
fn kernel() -> Vec<[f32; TAPS]> {
    let row = |phase: usize| {
        let mut h = [0.0f64; TAPS];
        for (k, h) in h.iter_mut().enumerate() {
            let at = (k as f64 - 3.0) - phase as f64 / PHASES as f64;
            let pi = std::f64::consts::PI;
            *h = if at.fract() == 0.0 {
                (at == 0.0) as u8 as f64
            } else {
                (pi * at).sin() / (pi * at) * (pi * at / TAPS as f64).cos().powi(2)
            };
        }
        let sum: f64 = h.iter().sum();
        h.map(|h| (h / sum) as f32)
    };
    (0..=PHASES).map(row).collect()
}

/// The level of the hiss's own noise, before any knob.
fn noise_rms([low, high]: [f32; 2]) -> f32 {
    const N: usize = 256;
    let power = |w: f32| {
        let pole = |k: f32| 1.0 - 2.0 * (1.0 - k) * w.cos() + (1.0 - k) * (1.0 - k);
        let cut = (1.0 - low) * (1.0 - low) * (2.0 - 2.0 * w.cos()) / pole(low);
        cut * high * high / pole(high)
    };
    // (white noise in -1..1 has a third of a unit of power)
    ((0..N).map(|k| power(PI * (k as f32 + 0.5) / N as f32)).sum::<f32>() / (3 * N) as f32).sqrt()
}

/// The machine's own knobs.
pub(crate) fn is_worn(param: Param) -> bool {
    matches!(param, Param::TrackWow | Param::TrackFlutter | Param::TrackAge | Param::TrackHiss)
}

/// A control of the strip from the tape on, as against what plays onto it.
fn is_behind(param: Param) -> bool {
    use Param as P;
    let glitch = matches!(param, P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve);
    let desk = param.is_strip() || param.is_strip_comp_knob() || param.is_strip_insert();
    (desk || glitch) && crate::xmod::Dest::of_param(param).is_none()
}

/// The channel an event plays on, if it is a note or part of one.
fn plays(kind: &EventKind) -> Option<u16> {
    match *kind {
        EventKind::NoteOn { channel, .. }
        | EventKind::NoteOff { channel, .. }
        | EventKind::Bend { channel, .. }
        | EventKind::Tune { channel, .. }
        | EventKind::Length { channel, .. }
        | EventKind::SliceOn { channel, .. }
        | EventKind::Guitar { channel, .. }
        | EventKind::Violin { channel, .. } => Some(channel),
        EventKind::VoxLead { .. } => Some(crate::vox::VOX_CHANNEL),
        EventKind::Param { .. } | EventKind::DuckHit { .. } | EventKind::Clock { .. } => None,
    }
}

/// How late the machine on `channel` plays, seconds.
fn late(mix: &SongMix, channel: u16) -> f64 {
    mix.worn.iter().find(|w| w.0 == channel).map_or(0.0, |w| seconds(w.1))
}

/// How late the one on its bus does.
fn bus_late(mix: &SongMix, channel: u16) -> f64 {
    let buses = mix.buses.iter().filter(|b| b.1.contains(&channel));
    buses.map(|b| late(mix, b.0)).fold(0.0, f64::max)
}

/// How much earlier than written `even_out` sends such an event.
pub(crate) fn early(mix: &SongMix, kind: &EventKind) -> f64 {
    match *kind {
        EventKind::Param { param, channel, .. } if is_behind(param) => bus_late(mix, channel),
        EventKind::Param { channel, .. } => late(mix, channel) + bus_late(mix, channel),
        EventKind::DuckHit { channel } => bus_late(mix, channel),
        EventKind::Clock { .. } => 0.0,
        _ => plays(kind).map_or(0.0, |channel| late(mix, channel) + bus_late(mix, channel)),
    }
}

/// When `e` would be sent if no tape were late: `e.time`, but for what goes through
/// one. (A hair later than written and not before it, so that a note on a bar line
/// doesn't count as the bar before. A strip's knobs set by the time of its first note
/// went out with that note, and stay there.)
pub(crate) fn written(mix: &SongMix, e: &SongEvent) -> f64 {
    match early(mix, &e.kind) {
        early if early > 0.0 && e.time > 0.0 => e.time + early + 1e-9,
        _ => e.time,
    }
}

/// The song's events in the order they are written in, each with its time, for
/// whatever reads a song instead of playing it.
pub(crate) fn as_written(song: &Song) -> Vec<(f64, &SongEvent)> {
    let mut events: Vec<_> = song.events.iter().map(|e| (written(&song.mix, e), e)).collect();
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    events
}

/// Find the song's machines, and send what plays on each earlier by as much as
/// it plays late: the track's notes and its instrument's knobs, and for a bus
/// everything its tracks do. The strip behind the tape stays where it is, but
/// for the knobs set by the time of its first note: those stay ahead of the
/// note, so that they land at once and don't glide under it (`ChannelMix::fresh`).
/// (A strip without notes of its own, a body rung by another track, keeps them all
/// on the beat.)
pub(crate) fn even_out(song: &mut Song) {
    let turned = |e: &SongEvent| match e.kind {
        EventKind::Param { param, value, channel } if is_worn(param) => Some((channel, param, value)),
        _ => None,
    };
    let mut turns: Vec<(u16, Param, f32)> = song.events.iter().filter_map(turned).collect();
    // (a macro takes its knob on from where the events have it, and no event
    // says how far)
    let tracks = song.channels.iter().enumerate().map(|(i, p)| (i as u16 + 1, &p.wiring));
    let others = song.mix.macros.iter().map(|(channel, wiring)| (*channel, wiring));
    for (channel, wiring) in tracks.chain(others) {
        for param in [Param::TrackWow, Param::TrackFlutter, Param::TrackAge, Param::TrackHiss] {
            if wiring.has(param) {
                let own = turns.iter().filter(|t| (t.0, t.1) == (channel, param));
                let stands = own.map(|t| t.2).fold(0.0, f32::max);
                turns.push((channel, param, wiring.highest(param, stands)));
            }
        }
    }
    let mut most: BTreeMap<u16, [f32; 2]> = BTreeMap::new();
    for (channel, param, value) in turns {
        if channel == 0 || value <= 0.0 {
            continue;
        }
        let m = most.entry(channel).or_default();
        match param {
            Param::TrackWow => m[0] = m[0].max(value.min(1.0)),
            Param::TrackFlutter => m[1] = m[1].max(value.min(1.0)),
            _ => {}
        }
    }
    song.mix.worn = most.iter().map(|(&channel, &[wow, flutter])| (channel, steps(wow, flutter))).collect();
    if song.mix.worn.iter().all(|w| w.1 == 0) {
        return;
    }
    let last = |song: &Song| song.events.iter().map(SongEvent::at).fold(0.0, f64::max);
    let end = last(song) + song.tail_seconds;
    // When each strip first hears something, as written
    let mut first: BTreeMap<u16, f64> = BTreeMap::new();
    for e in &song.events {
        let Some(channel) = plays(&e.kind) else { continue };
        let buses = song.mix.buses.iter().filter(|(_, tracks)| tracks.contains(&channel));
        for strip in buses.map(|b| b.0).chain([channel]) {
            let at = first.entry(strip).or_insert(e.time);
            *at = at.min(e.time);
        }
    }
    for e in &mut song.events {
        let mut earlier = early(&song.mix, &e.kind);
        if let EventKind::Param { param, channel, .. } = e.kind {
            if is_behind(param) && first.get(&channel).is_some_and(|first| e.time <= *first) {
                earlier += late(&song.mix, channel);
            }
        }
        e.time = (e.time - earlier).max(0.0);
    }
    // (stable: what one track does at one moment keeps its order)
    song.events.sort_by(|a, b| a.time.total_cmp(&b.time));
    // The song is as long as it was, also when its last note went out early
    let sent = last(song);
    song.tail_seconds = end - sent;
    if sent + song.tail_seconds < end {
        song.tail_seconds += end * f64::EPSILON;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{parse_song_text, render_offline};

    const SR: f32 = 48_000.0;

    fn machine(channel: u16, knobs: &[(Param, f32)]) -> Worn {
        let of = |p: Param| knobs.iter().find(|k| k.0 == p).map_or(0.0, |k| k.1);
        let mut m = Worn::new(SR, channel, steps(of(Param::TrackWow), of(Param::TrackFlutter)), 1.0);
        knobs.iter().for_each(|&(p, v)| m.set(p, v));
        m
    }

    /// The pitch a machine plays a steady tone at, in cents off, one value
    /// every 5 ms.
    fn pitch(channel: u16, knobs: &[(Param, f32)], seconds: usize) -> Vec<f64> {
        let mut m = machine(channel, knobs);
        let w = std::f64::consts::TAU * 1000.0 / SR as f64;
        // a sine and a cosine: their angle is the place on the tape
        let mut angles = (0..seconds * SR as usize).map(|n| {
            let (s, c) = (w * n as f64).sin_cos();
            let (s, c) = m.process(s as f32, c as f32);
            (s as f64).atan2(c as f64)
        });
        let mut before: Option<f64> = None;
        let mut out = Vec::new();
        // (the first moments are the tape's leader)
        for _ in 0..4800 {
            angles.next();
        }
        while let Some(a) = angles.nth(239) {
            if let Some(b) = before.replace(a) {
                let full = std::f64::consts::TAU;
                // 240 samples of 1 kHz are five whole turns
                let more = (a - b + full / 2.0).rem_euclid(full) - full / 2.0;
                out.push(1200.0 * (1.0 + more / (240.0 * w)).log2());
            }
        }
        out
    }

    fn rms(x: &[f64]) -> f64 {
        (x.iter().map(|x| x * x).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn a_tape_at_rest_only_waits() {
        let mut waits = Worn::new(SR, 3, 3, 1.0);
        let mut gone = Worn::new(SR, 3, 0, 1.0);
        let mut rng = Rng::new(5);
        let x: Vec<(f32, f32)> = (0..9600).map(|_| (rng.bipolar(), rng.bipolar())).collect();
        let late: Vec<_> = x.iter().map(|x| waits.process(x.0, x.1)).collect();
        assert_eq!(late[480..], x[..9120], "three steps are 480 samples at 48 kHz");
        assert!(late[..480].iter().all(|y| *y == (0.0, 0.0)));
        assert!(x.iter().all(|x| gone.process(x.0, x.1) == *x), "no step, no wait");
        for rate in [44_100.0f64, 48_000.0, 88_200.0, 96_000.0] {
            let n = seconds(steps(1.0, 1.0)) * rate;
            assert!((n - n.round()).abs() < 1e-6, "{rate}: {n} samples");
        }
    }

    /// Fifteen cents or so, never a clean sine, and once in a while a slip.
    #[test]
    fn the_wow_wanders_and_sometimes_slips() {
        for channel in 1..=3 {
            let cents = pitch(channel, &[(Param::TrackWow, 1.0)], 60);
            let all = rms(&cents);
            assert!((9.0..24.0).contains(&all), "channel {channel}: {all} cents rms");
            // the strongest single frequency, of those the wheels could make
            let line = (5..200)
                .map(|k| {
                    let w = std::f64::consts::TAU * k as f64 * 0.01 * 0.005;
                    let (s, c) = cents.iter().enumerate().fold((0.0, 0.0), |(s, c), (n, x)| {
                        (s + x * (w * n as f64).sin(), c + x * (w * n as f64).cos())
                    });
                    2.0 * (s * s + c * c) / (cents.len() as f64).powi(2)
                })
                .fold(0.0, f64::max);
            assert!(line < 0.6 * all * all, "channel {channel}: one sine holds {} of the wow", line / (all * all));
            let far = cents.iter().filter(|c| c.abs() > 50.0).count();
            assert!(far < cents.len() / 25, "channel {channel}: {far} of {} beyond 50 cents", cents.len());
        }
        let half = rms(&pitch(1, &[(Param::TrackWow, 0.5)], 60)) / rms(&pitch(1, &[(Param::TrackWow, 1.0)], 60));
        assert!((0.45..0.55).contains(&half), "half the knob is {half} of it");
        let flutter = rms(&pitch(1, &[(Param::TrackFlutter, 1.0)], 20));
        assert!((2.0..9.0).contains(&flutter), "{flutter} cents rms of flutter");
    }

    #[test]
    fn a_slip_is_rare_and_the_tape_catches_up() {
        let (mut rng, mut slip) = (Rng::new(9), Slip::default());
        slip.wait = 1.0;
        let late: Vec<f32> = (0..600_000).map(|_| slip.next(&mut rng, 1000.0)).collect();
        assert!(late.iter().all(|l| (0.0..=1.0).contains(l)));
        let slips = late.windows(2).filter(|w| w[0] == 0.0 && w[1] > 0.0).count();
        assert!((25..70).contains(&slips), "{slips} in ten minutes");
        assert!(late.windows(2).all(|w| (w[1] - w[0]).abs() < 0.03), "it never jumps");
    }

    #[test]
    fn no_two_machines_drift_alike() {
        let knobs = [(Param::TrackWow, 1.0), (Param::TrackFlutter, 0.5)];
        let (a, b) = (pitch(4, &knobs, 60), pitch(5, &knobs, 60));
        let alike = a.iter().zip(&b).map(|(a, b)| a * b).sum::<f64>() / a.len() as f64 / (rms(&a) * rms(&b));
        assert!(alike.abs() < 0.4, "{alike}");
        assert_eq!(a, pitch(4, &knobs, 60), "but each the same every time");
    }

    /// One tape under both channels: a part in the middle stays there, and in
    /// mono it loses nothing to the machine.
    #[test]
    fn both_channels_come_off_one_tape() {
        let mut m = machine(8, &[(Param::TrackWow, 1.0), (Param::TrackFlutter, 1.0), (Param::TrackAge, 1.0)]);
        let mut rng = Rng::new(11);
        for _ in 0..10 * SR as usize {
            let x = rng.bipolar();
            let (l, r) = m.process(x, x);
            assert_eq!(l, r);
        }
    }

    #[test]
    fn age_takes_the_treble_and_drops_out() {
        let level = |age: f32, hz: f32| -> Vec<f64> {
            let mut m = machine(6, &[(Param::TrackAge, age)]);
            let x: Vec<f64> = (0..60 * SR as usize)
                .map(|n| {
                    // (whole seconds taken off, or the phase runs out of digits)
                    let s = (TAU * (hz / SR * (n % SR as usize) as f32).fract()).sin();
                    m.process(s, s).0 as f64
                })
                .collect();
            x.chunks(480).map(|c| 20.0 * (rms(c) * 2f64.sqrt()).log10()).collect()
        };
        let middle = |mut x: Vec<f64>| {
            x.sort_by(f64::total_cmp);
            x[x.len() / 2]
        };
        for (age, treble) in [(0.4, -11.0..-4.0), (1.0, -26.0..-13.0)] {
            let (low, high) = (middle(level(age, 200.0)), middle(level(age, 8000.0)));
            assert!(low.abs() < 0.8, "age {age}: 200 Hz at {low} dB");
            assert!(treble.contains(&high), "age {age}: 8 kHz at {high} dB");
        }
        let low = level(1.0, 200.0);
        let holes = low.windows(2).filter(|w| w[0] > -1.5 && w[1] <= -1.5).count();
        assert!((2..25).contains(&holes), "{holes} drop-outs in a minute");
        assert!(low.iter().all(|l| *l > -9.0), "none of them is a gap");
    }

    /// Louder under a note than after it, and gone when the machine stops.
    #[test]
    fn the_hiss_breathes_and_stops() {
        let mut m = machine(7, &[(Param::TrackHiss, 1.0)]);
        let mut second = |tone: f32| -> f64 {
            let n = SR as usize;
            let y: Vec<f64> = (0..n)
                .map(|k| {
                    let s = tone * (TAU * (200.0 * k as f32 / SR).fract()).sin();
                    let y = m.process(s, 0.0);
                    y.1 as f64
                })
                .collect();
            20.0 * rms(&y[n / 2..]).max(1e-9).log10()
        };
        let before = second(0.0);
        let under = second(0.25);
        let after: Vec<f64> = (0..6).map(|_| second(0.0)).collect();
        assert!(before < -170.0, "a machine nobody has started hisses: {before}");
        assert!((-42.0..-35.0).contains(&under), "{under} dB under the note");
        assert!((-58.0..-50.0).contains(&after[1]), "{} dB after it", after[1]);
        assert!(after[5] < -170.0, "it never stops: {after:?}");
        assert!(m.stands_still());
    }

    const SONG: &str = "bpm 120\ntail 0.5\ntrack beat kit=909\nBD:1 BD BD BD\n\
        track pad gain=0.5\nC4:1 R:1 E4:1\nautomate pad.cutoff\n800 R:1 2000\nautomate pad.gain\n0.5 R:1 0.4\n";

    fn times(text: &str) -> Vec<(f64, String)> {
        let song = parse_song_text(text).unwrap();
        song.events.iter().map(|e| (e.time, format!("{:?}", e.kind))).collect()
    }

    /// The pad's notes and its filter go out earlier; the drums, and the
    /// fader behind the tape, stay.
    #[test]
    fn what_goes_through_the_tape_is_sent_earlier() {
        let worn = SONG.replace("gain=0.5", "gain=0.5 wow=0.5");
        let late = seconds(steps(0.5, 0.0));
        let (plain, worn) = (times(SONG), times(&worn));
        let mut moved = 0;
        for (time, what) in &plain {
            let now = worn.iter().filter(|w| w.1 == *what).map(|w| w.0).collect::<Vec<_>>();
            let of_pad = ["channel: 1 ", "channel: 2 "].iter().any(|c| what.contains(c));
            let through = of_pad && !what.contains("TrackGain");
            let want = if through { (time - late).max(0.0) } else { *time };
            assert!(now.iter().any(|t| (t - want).abs() < 1e-9), "{what} at {time}: now {now:?}");
            moved += (through && want != *time) as usize;
        }
        assert!(moved >= 4, "{moved} moved");
        assert_eq!(times(&SONG.replace("gain=0.5", "gain=0.5 wow=0 age=0")).len(), plain.len() + 2);
        let song = parse_song_text(&SONG.replace("gain=0.5", "gain=0.5 wow=0 age=0")).unwrap();
        assert!(song.mix.worn.is_empty(), "a knob at 0 brings no machine");
    }

    /// A synth's sound can ask how far its note is (`p`). The note's length is
    /// sent just before it, so it has to go out as early as the note does.
    #[test]
    fn a_note_takes_its_length_along() {
        let lengths = |wow: &str| -> Vec<(f64, f64)> {
            let text = format!("synth it\nout = sine(pitch)*(1 - p)\ntrack lead synth=it{wow}\nR:1 C3:2 R:1 E3:1\n");
            let song = parse_song_text(&text).unwrap();
            let pairs = song.events.windows(2).filter_map(|w| match (&w[0].kind, &w[1].kind) {
                (&EventKind::Length { channel: a, seconds }, &EventKind::NoteOn { channel: b, .. }) => {
                    (a == b && w[0].time == w[1].time).then_some((w[0].time, seconds))
                }
                _ => None,
            });
            pairs.collect()
        };
        let (plain, worn) = (lengths(""), lengths(" wow=0.5"));
        assert_eq!((plain.len(), worn.len()), (2, 2), "{plain:?} {worn:?}");
        let late = seconds(steps(0.5, 0.0));
        for (a, b) in plain.iter().zip(&worn) {
            assert!((a.0 - late - b.0).abs() < 1e-9 && a.1 == b.1, "{a:?} became {b:?}");
        }
    }

    /// The first note finds its fader where the song has put it on that beat:
    /// not 14 dB up and gliding down.
    #[test]
    fn a_first_note_comes_in_at_its_level() {
        for on_bus in [false, true] {
            let render = |tape: &str| -> Vec<f32> {
                let (track, bus) = if on_bus { ("", tape) } else { (tape, "") };
                let strip = if on_bus { "old" } else { "pad" };
                let text = format!(
                    "bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack pad {track}\nset pad.attack=0.001\nR:4 C3:2\n\
                     bus old tracks=pad {bus}\nautomate {strip}.gain\n1 R:4 0.2\n"
                );
                render_offline(&parse_song_text(&text).unwrap(), SR).map(|s| s.0).collect()
            };
            // (from where the note is heard, 30 ms)
            let level = |x: &[f32]| {
                let start = x.iter().position(|x| x.abs() > 1e-4).unwrap();
                20.0 * rms(&x[start..start + 1440].iter().map(|x| *x as f64).collect::<Vec<_>>()).log10()
            };
            let (plain, taped) = (level(&render("")), level(&render("wow=0.02")));
            assert!((plain - taped).abs() < 1.0, "bus {on_bus}: {plain:.1} dB, and off the tape {taped:.1} dB");
        }
    }

    /// A drum on a taped bus still falls on its beat.
    #[test]
    fn a_taped_bus_keeps_the_beat() {
        let song = "bpm 120\ntail 0.5\nautomate reverb_wet\n0\ntrack beat kit=909\nR:1 RS R RS\n";
        let hits = |text: &str| -> Vec<usize> {
            let x: Vec<f32> = render_offline(&parse_song_text(text).unwrap(), SR).map(|s| s.0.abs()).collect();
            let top = x.iter().fold(0.0f32, |a, b| a.max(*b));
            let mut out: Vec<usize> = Vec::new();
            for (n, x) in x.iter().enumerate() {
                if *x > 0.3 * top && out.last().map_or(true, |l| n > l + 9600) {
                    out.push(n);
                }
            }
            out
        };
        let plain = hits(song);
        // (hardly any wow, so that the tape's own wander doesn't count)
        let taped = hits(&format!("{song}bus old tracks=beat wow=0.02 flutter=0.01\n"));
        assert_eq!((plain.len(), taped.len()), (2, 2));
        for (a, b) in plain.iter().zip(&taped) {
            assert!(a.abs_diff(*b) < 30, "{plain:?} {taped:?}");
        }
    }

    /// The hit on the bar line a render starts at is sent before it, and still
    /// belongs to it; the one on the line where it stops doesn't.
    #[test]
    fn a_part_of_the_song_keeps_its_first_hit() {
        let song = "bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack beat kit=909\n(BD:1 RS CH RS)x3\n\
                    track pad duck=0.5 duck_at=0,4,8\nC3:12\n";
        let part = |tape: &str, bus: &str, range: &str, preroll: f64| -> (Vec<(i64, String)>, f64) {
            let text = song.replace("kit=909", &format!("kit=909 {tape}")) + bus;
            let mut song = parse_song_text(&text).unwrap();
            let part = crate::audition::Audition { range: Some(range.into()), preroll, ..Default::default() };
            part.cut(&mut song).unwrap();
            let hits = song.events.iter().filter(|e| {
                matches!(e.kind, EventKind::DuckHit { .. } | EventKind::NoteOn { channel: crate::drums::DRUM_CHANNEL, .. })
            });
            // (milliseconds; at the start they are sent as soon as they can be)
            let mut hits: Vec<_> = hits
                .map(|e| ((written(&song.mix, e) * 1e3).round() as i64, format!("{:?}", e.kind)))
                .collect();
            hits.sort();
            let last = song.events.iter().map(SongEvent::at).fold(0.0, f64::max);
            (hits, last + song.tail_seconds)
        };
        for (range, preroll) in [("4..8", 0.0), ("4..8", 1.0), ("0..4", 0.0), ("8..", 0.0), ("4..8", 0.75)] {
            let (plain, length) = part("", "", range, preroll);
            assert!(plain.len() >= 5, "{plain:?}");
            for (tape, bus) in [("wow=0.4", ""), ("", "bus old tracks=beat,pad wow=0.4\n")] {
                let (taped, long) = part(tape, bus, range, preroll);
                assert_eq!(plain, taped, "{range} after {preroll} s, {tape} {bus}");
                assert!((length - long).abs() < 1e-9, "{range}: {length} s, taped {long}");
            }
        }
    }

    /// Four bars stay four bars, to the sample, also when a taped note ends them.
    #[test]
    fn a_taped_song_is_as_long_as_before() {
        for bpm in [97, 120, 133, 156, 171] {
            let frames = |tape: &str| {
                let text = format!("bpm {bpm}\ntail 0\ntrack pad {tape}\n(C4 E4 G4 E4)x4\n");
                crate::song::offline_frames(&parse_song_text(&text).unwrap(), SR)
            };
            assert_eq!(frames(""), frames("wow=0.6 flutter=0.2"), "at {bpm} bpm");
        }
    }

    /// `age` goes to 0 while the tape is off the head: it comes down on the way.
    #[test]
    fn age_turned_out_in_a_drop_out_makes_no_step() {
        let mut m = machine(6, &[(Param::TrackAge, 0.5)]);
        (m.lift, m.lift_to, m.lift_left) = (0.5, 0.5, 1e6);
        let mut before = (0..4800).map(|_| m.process(1.0, 1.0).0).last().unwrap();
        assert!(before < 0.7, "the tape is not off the head: {before}");
        m.set(Param::TrackAge, 0.0);
        for n in 0..24_000 {
            let now = m.process(1.0, 1.0).0;
            assert!((now - before).abs() < 2e-3, "a step from {before} to {now} after {n} samples");
            before = now;
        }
        assert_eq!(before, 1.0);
    }

    /// At every rate the longest wait ends.
    #[test]
    fn a_wait_can_be_counted_down() {
        for rate in [8_000.0, 48_000.0, 192_000.0, 768_000.0f32] {
            for seconds in [0.0, 0.01, 12.0, 500.0] {
                let wait = wait(seconds, rate);
                assert!(wait >= 1.0 && wait - 1.0 < wait, "{seconds} s at {rate} Hz");
            }
        }
    }

    #[test]
    fn a_song_with_knobs_at_zero_is_the_song_without_them() {
        let render = |text: &str| render_offline(&parse_song_text(text).unwrap(), SR).collect::<Vec<_>>();
        let plain = render(SONG);
        assert!(plain == render(&SONG.replace("gain=0.5", "gain=0.5 wow=0 flutter=0 age=0 hiss=0")));
        assert!(plain != render(&SONG.replace("gain=0.5", "gain=0.5 age=0.5")));
    }
}
