// The break kit (`kit=break`, `dr_kit 1`): a small acoustic kit, dry and
// close, as on a funk record around 1969. For breaks that get cut up.
//
//   KICK    Two heads and a soft beater. Little sub, most of it wood
//           between 160 and 400 Hz, over in a quarter of a second.
//   SNARE   Tuned high. The stick, the ring of the head, and the wires,
//           which answer some ten milliseconds after the stick.
//   Hats, ride and crash are in break_hats.rs and break_cymbals.rs, the
//   air they all share and the dirt on the tape in break_room.rs.
//
// A quiet hit is another sound, not a smaller one: the stick stays on the
// head longer, so its crack goes first; the head goes next; and the wires
// go last, which is what makes a ghost note. No two hits are alike: each
// lands somewhere else on the head, a little harder or softer. The kick
// makes the snare's wires buzz, as in any room with both.
//
// Fitted band by band to recordings of a played kit (Virtuosity Drums,
// CC0), then tuned higher, drier and shorter: CHOICE. The knobs are the
// 909's (`bd_`, `sd_`), and the resting positions are the kit as meant.

use super::break_cymbals::BreakCymbals;
use super::break_hats::BreakHats;
use super::break_room::BreakRoom;
use super::hats::Hats;
use super::kick::Kick;
use super::snare::Snare;
use super::{accent_of, rc_coef, white, DrumVoice, Ring};
use crate::smoothing::flush;
use std::f32::consts::TAU;

/// A full hit's peak at the pads' stock levels.
const PEAK_V: f32 = crate::oscillator::PROGRAM_V;

/// One way a drum rings: Hz, dB, seconds to -60 dB, and how many dB it
/// gains from the middle of the head to its edge.
type Mode = (f32, f32, f32, f32);

const KICK_HEAD: Mode = (70.0, 0.0, 0.26, -1.0);
const KICK_MODES: [Mode; 9] = [
    (113.0, -14.0, 0.20, 3.0),
    (163.0, -9.0, 0.19, 4.0),
    (212.0, -10.0, 0.17, -2.0),
    (304.0, -17.0, 0.13, 4.0),
    (386.0, -16.0, 0.13, 3.0),
    (545.0, -12.0, 0.20, -2.0),
    (760.0, -12.0, 0.18, 3.0),
    (1120.0, -13.0, 0.14, 3.0),
    (1510.0, -15.0, 0.07, -2.0),
];

const SNARE_HEAD: Mode = (228.0, 0.0, 0.085, -3.0);
const SNARE_MODES: [Mode; 12] = [
    (181.0, -24.0, 0.34, 3.0),
    (335.0, -11.0, 0.20, 5.0),
    (385.0, -10.0, 0.10, 4.0),
    (487.0, -18.0, 0.30, 4.0),
    (552.0, -10.0, 0.21, -2.0),
    (671.0, -17.0, 0.09, 5.0),
    (837.0, -14.0, 0.24, -3.0),
    (885.0, -18.0, 0.24, 4.0),
    (992.0, -20.0, 0.14, 5.0),
    (1190.0, -20.0, 0.07, -2.0),
    (1490.0, -18.0, 0.04, 3.0),
    (1930.0, -18.0, 0.03, 3.0),
];

fn gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

/// How much a hand holds back between its softest and its hardest hit, on top
/// of what each part of a drum does by itself. It follows the loudness of a
/// snare recorded at sixteen strengths, and only ever takes away.
pub(super) fn held(strength: f32) -> f32 {
    (((strength + 0.2) / 1.2).powf(2.3) / strength.powf(1.46)).min(1.0)
}

/// A head's lowest mode, a point going round a circle. The further a skin
/// swings, the tighter it is: a hard hit starts sharp and settles.
#[derive(Clone, Copy, Default)]
struct Skin {
    re: f32,
    im: f32,
    turn: f32,
    keep: f32,
    tight: f32,
}

impl Skin {
    #[inline]
    fn step(&mut self, push: f32) -> f32 {
        let swing = (self.re * self.re + self.im * self.im).min(4.0);
        let (s, c) = (self.turn * (1.0 + self.tight * swing)).sin_cos();
        (self.re, self.im) =
            (self.keep * (self.re * c - self.im * s) + push, self.keep * (self.re * s + self.im * c));
        self.im
    }
}

/// How a drum is struck, once the knobs and the strength are known.
struct Strike {
    level: f32,
    /// Seconds the stick or beater stays on the head: the longer, the darker
    contact: f32,
    /// How much of the push comes in half that time: it fills the notch that
    /// one smooth push leaves in the sound, 0..1
    quick: f32,
    /// 0 the middle of the head, 1 its edge
    place: f32,
    tune: f32,
    long: f32,
    tight: f32,
}

/// A head and the rest of the drum ringing with it.
struct Drum<const N: usize> {
    skin: Skin,
    skin_in: f32,
    rings: [Ring; N],
    ring_in: [f32; N],
    push: f32,
    quick: f32,
    push_at: u32,
    push_len: u32,
}

impl<const N: usize> Drum<N> {
    fn new() -> Self {
        Self {
            skin: Skin::default(),
            skin_in: 0.0,
            rings: [Ring::default(); N],
            ring_in: [0.0; N],
            push: 0.0,
            quick: 0.0,
            push_at: 0,
            push_len: 0,
        }
    }

    /// A new push on whatever still rings, as on a real drum.
    fn strike(&mut self, head: Mode, modes: &[Mode; N], hit: Strike, rng: &mut u32, sr: f32) {
        let mut mode = |(hz, db, t60, edge): Mode, spread: f32| {
            let hz = hz * hit.tune * (1.0 + 0.002 * white(rng));
            (hz, gain(db + edge * (hit.place - 0.35) * 2.0 + spread * white(rng)), t60 * hit.long)
        };
        let (hz, level, t60) = mode(head, 0.3);
        self.skin.turn = TAU * (hz / sr).min(0.4);
        self.skin.keep = rc_coef(t60 / 6.91, sr);
        self.skin.tight = hit.tight;
        self.skin_in = level;
        for ((ring, level), &m) in self.rings.iter_mut().zip(&mut self.ring_in).zip(modes) {
            let (hz, g, t60) = mode(m, 1.5);
            // the same bell goes on ringing, at its new pitch and length
            *ring = Ring { y: ring.y, old: ring.old, ..Ring::new(sr, hz, t60) };
            *level = g;
        }
        self.push = hit.level;
        self.quick = hit.quick;
        self.push_at = 0;
        self.push_len = ((hit.contact * sr) as u32).max(2);
    }

    #[inline]
    fn step(&mut self) -> f32 {
        let mut push = 0.0;
        if self.push_at < self.push_len {
            let (at, len) = (self.push_at as f32 + 0.5, self.push_len as f32);
            let hump = |len: f32| (1.0 - (TAU * at / len).cos()) / len;
            let quick = if 2.0 * at < len { hump(0.5 * len) } else { 0.0 };
            push = self.push * (hump(len) + self.quick * (quick - hump(len)));
            self.push_at += 1;
        }
        let mut out = self.skin.step(push * self.skin_in);
        for (ring, level) in self.rings.iter_mut().zip(&self.ring_in) {
            out += ring.step(push * level);
        }
        out
    }

    /// Whether the drum is over, 100 dB down. A mode that is done long before
    /// the others stops here, 200 dB down, before it turns denormal.
    fn settle(&mut self) -> bool {
        let mut left = self.skin.re.powi(2) + self.skin.im.powi(2);
        if left < 1e-20 {
            (self.skin.re, self.skin.im) = (0.0, 0.0);
        }
        for ring in &mut self.rings {
            let bell = ring.y * ring.y + ring.old * ring.old;
            if bell < 1e-20 {
                (ring.y, ring.old) = (0.0, 0.0);
            }
            left += bell;
        }
        self.push_at >= self.push_len && left < 1e-10
    }

    fn rest(&mut self) {
        self.skin = Skin::default();
        self.rings = [Ring::default(); N];
    }
}

/// A burst or a rattle: it dies away, and can be fed again while it sounds.
#[derive(Clone, Copy, Default)]
struct Fade {
    now: f32,
    keep: f32,
}

impl Fade {
    fn feed(&mut self, more: f32, t60: f32, sr: f32) {
        self.now = (self.now + more).min(1.5);
        self.keep = rc_coef(t60 / 6.91, sr);
    }

    #[inline]
    fn step(&mut self) -> f32 {
        let now = self.now;
        self.now = flush(now * self.keep);
        now
    }
}

/// Noise between two corners, 12 dB per octave beyond each. State-variable
/// filters, so a corner may move while they sound.
struct Band {
    g: [f32; 2],
    held: [[f32; 2]; 2],
}

impl Band {
    fn new(low_hz: f32, high_hz: f32, sr: f32) -> Self {
        Self { g: [low_hz, high_hz].map(|hz| Self::g(hz, sr)), held: [[0.0; 2]; 2] }
    }

    fn g(hz: f32, sr: f32) -> f32 {
        (0.5 * TAU * (hz / sr).min(0.45)).tan()
    }

    fn top(&mut self, hz: f32, sr: f32) {
        self.g[1] = Self::g(hz, sr);
    }

    #[inline]
    fn step(&mut self, x: f32) -> f32 {
        let damp = std::f32::consts::SQRT_2;
        let mut cut = |n: usize, x: f32| {
            let (g, [a, b]) = (self.g[n], self.held[n]);
            let band = (a + g * (x - b)) / (1.0 + g * (g + damp));
            let low = b + g * band;
            self.held[n] = [flush(2.0 * band - a), flush(2.0 * low - b)];
            (x - damp * band - low, low)
        };
        let above = cut(0, x).0;
        cut(1, above).1
    }
}

/// How often a ringing drum looks whether it is over, in samples.
const LOOK: u32 = 256;

struct BreakKick {
    drum: Drum<9>,
    click: Fade,
    click_band: Band,
    awake: bool,
    look: u32,
}

struct BreakSnare {
    drum: Drum<12>,
    crack: Fade,
    crack_band: Band,
    /// The wires rattle in two speeds, and only once the head has thrown
    /// them off and they come back: `rise`
    wires: [Fade; 2],
    rise: [f32; 2],
    rise_k: f32,
    wire_band: Band,
    tilt: f32,
    tilt_k: f32,
    awake: bool,
    look: u32,
}

pub(super) struct BreakKit {
    sample_rate: f32,
    rng: u32,
    /// Brings `white` to an rms of 1 at 48 kHz, and to as much per Hz at
    /// every other rate.
    hiss: f32,
    kick: BreakKick,
    snare: BreakSnare,
    hats: BreakHats,
    pub(super) cymbals: BreakCymbals,
    pub(super) room: BreakRoom,
}

impl BreakKit {
    pub(super) fn new(sample_rate: f32, board: u32) -> Self {
        let sr = sample_rate;
        Self {
            sample_rate,
            rng: crate::rng::seed(0x51A9_0D3B_u32.wrapping_add(board)),
            hiss: (3.0 * sr / 48000.0).sqrt(),
            kick: BreakKick {
                drum: Drum::new(),
                click: Fade::default(),
                click_band: Band::new(700.0, 3000.0, sr),
                awake: false,
                look: 0,
            },
            snare: BreakSnare {
                drum: Drum::new(),
                crack: Fade::default(),
                crack_band: Band::new(900.0, 4200.0, sr),
                wires: [Fade::default(); 2],
                rise: [0.0; 2],
                rise_k: 1.0,
                wire_band: Band::new(1100.0, 5600.0, sr),
                tilt: 0.0,
                tilt_k: crate::smoothing::one_pole(2300.0, sr),
                awake: false,
                look: 0,
            },
            hats: BreakHats::new(sr, board),
            cymbals: BreakCymbals::new(sr, board),
            room: {
                let mut room = BreakRoom::new(sr, board);
                room.set(super::BR_ROOM, super::BR_DUST);
                room
            },
        }
    }

    /// Strike `voice` if this kit has one of its own for it.
    pub(super) fn trigger(&mut self, voice: DrumVoice, velocity: f32, bd: &Kick, sd: &Snare, hh: &Hats) -> bool {
        // no hand hits twice the same
        let strength = (accent_of(velocity) * (1.0 + 0.06 * white(&mut self.rng))).min(1.0);
        let (sr, rng) = (self.sample_rate, &mut self.rng);
        match voice {
            DrumVoice::Kick => {
                self.kick.trigger(strength, bd, rng, sr);
                self.snare.buzz(0.03 * strength, sd, sr);
            }
            DrumVoice::Snare => self.snare.trigger(strength, sd, rng, sr),
            DrumVoice::ClosedHat | DrumVoice::PedalHat => {
                self.hats.strike(voice, strength, hh.tune, (hh.ch_decay + 0.15).min(1.0))
            }
            DrumVoice::OpenHat => self.hats.strike(voice, strength, hh.tune, hh.oh_decay),
            DrumVoice::Ride | DrumVoice::Crash => self.cymbals.strike(voice, strength),
            _ => return false,
        }
        true
    }

    pub(super) fn is_active(&self) -> bool {
        self.kick.awake
            || self.snare.awake
            || self.hats.is_awake()
            || self.cymbals.is_awake()
            || self.room.is_ringing()
    }

    /// The pad's light.
    pub(super) fn voice_env(&self, voice: DrumVoice) -> f32 {
        match voice {
            DrumVoice::Kick => self.kick.drum.skin.re.hypot(self.kick.drum.skin.im).min(1.0),
            DrumVoice::Snare => {
                let wires = self.snare.wires[0].now;
                self.snare.drum.skin.re.hypot(self.snare.drum.skin.im).max(wires).min(1.0)
            }
            DrumVoice::ClosedHat | DrumVoice::OpenHat | DrumVoice::PedalHat => self.hats.level(voice),
            DrumVoice::Ride | DrumVoice::Crash => self.cymbals.level(voice),
            _ => 0.0,
        }
    }

    /// One sample, left and right, in volts. Only called while it rings.
    #[inline]
    pub(super) fn render(&mut self, bd: &Kick, sd: &Snare, hh: &Hats) -> (f32, f32) {
        let mut noise = || white(&mut self.rng) * self.hiss;
        // (the divisors: the peak of a full hit, and the stock level)
        let kick = if self.kick.awake { self.kick.step(noise()) * PEAK_V / 1.35 / 0.8 * bd.level } else { 0.0 };
        let snare = if self.snare.awake { self.snare.step(noise()) * PEAK_V / 1.88 / 0.75 * sd.level } else { 0.0 };
        let brass = hh.level / 0.7;
        let (hats, cymbals) = (self.hats.step(), self.cymbals.step());
        self.room.step(
            kick,
            snare,
            (hats.0 * brass, hats.1 * brass),
            (cymbals.0 * brass, cymbals.1 * brass),
        )
    }
}

impl BreakKick {
    fn trigger(&mut self, strength: f32, knobs: &Kick, rng: &mut u32, sr: f32) {
        let hit = Strike {
            level: strength.powf(1.3),
            contact: 0.0016 + 0.0036 * (1.0 - strength),
            quick: 0.4,
            place: 0.35 + 0.15 * white(rng),
            tune: (knobs.tune - 0.35).exp2(),
            long: 6.0f32.powf(knobs.decay - 0.45),
            tight: 0.18 * knobs.sweep,
        };
        self.drum.strike(KICK_HEAD, &KICK_MODES, hit, rng, sr);
        self.click.feed(0.10 * strength.powf(1.8) * knobs.attack / 0.5, 0.021, sr);
        (self.awake, self.look) = (true, LOOK);
    }

    #[inline]
    fn step(&mut self, noise: f32) -> f32 {
        self.look -= 1;
        if self.look == 0 {
            self.look = LOOK;
            if self.drum.settle() && self.click.now < 1e-5 {
                self.drum.rest();
                self.awake = false;
            }
        }
        self.drum.step() + self.click_band.step(noise) * self.click.step()
    }
}

impl BreakSnare {
    fn trigger(&mut self, strength: f32, knobs: &Snare, rng: &mut u32, sr: f32) {
        let held = held(strength);
        let hit = Strike {
            level: held * strength.powf(1.4),
            contact: 0.0009 + 0.0013 * (1.0 - strength),
            quick: 0.0,
            // ghost notes are played nearer to the edge
            place: 0.3 + 0.15 * (1.0 - strength) + 0.2 * white(rng),
            tune: (knobs.tune - 0.4).exp2(),
            long: 4.0f32.powf(knobs.decay - 0.5),
            tight: 0.03,
        };
        let (long, bright) = (hit.long, 4.0f32.powf(knobs.tone - 0.5));
        // the wires hold on to a head that hardly moves
        let head = (SNARE_HEAD.0, SNARE_HEAD.1, SNARE_HEAD.2 + 0.03 * strength, SNARE_HEAD.3);
        self.drum.strike(head, &SNARE_MODES, hit, rng, sr);
        self.crack_band.top(4200.0 * bright, sr);
        self.crack.feed(held * 0.35 * strength.powf(1.9), 0.0152, sr);
        self.wire_band.top((3000.0 + 2600.0 * strength) * bright, sr);
        self.rattle(strength, held * 0.42 * strength * knobs.snappy / 0.6, long, sr);
    }

    /// The kick goes through the wires too. Wires that ring already get a
    /// push and go on for as long as they would have.
    fn buzz(&mut self, level: f32, knobs: &Snare, sr: f32) {
        let level = level * knobs.snappy / 0.6;
        if self.awake {
            self.wires[0].now += 0.9 * level;
            self.wires[1].now += 0.1 * level;
        } else {
            self.wire_band.top(3500.0, sr);
            self.rattle(0.5, level, 1.0, sr);
        }
    }

    fn rattle(&mut self, strength: f32, level: f32, long: f32, sr: f32) {
        self.wires[0].feed(0.9 * level, (0.15 + 0.12 * strength) * long, sr);
        self.wires[1].feed(0.1 * level, 0.42 * long, sr);
        self.rise_k = 1.0 - rc_coef(0.009 - 0.003 * strength, sr);
        (self.awake, self.look) = (true, LOOK);
    }

    #[inline]
    fn step(&mut self, noise: f32) -> f32 {
        self.look -= 1;
        if self.look == 0 {
            self.look = LOOK;
            let wires = self.wires[0].now + self.wires[1].now + self.rise[1];
            if self.drum.settle() && self.crack.now + wires < 1e-5 {
                self.drum.rest();
                (self.rise, self.tilt, self.awake) = ([0.0; 2], 0.0, false);
            }
        }
        let fed = self.wires[0].step() + self.wires[1].step();
        self.rise[0] += self.rise_k * (fed - self.rise[0]);
        self.rise[1] += self.rise_k * (self.rise[0] - self.rise[1]);
        let rattle = self.wire_band.step(noise);
        self.tilt += self.tilt_k * (rattle - self.tilt);
        self.drum.step()
            + self.crack_band.step(noise) * self.crack.step()
            + (0.35 * rattle + self.tilt) * self.rise[1]
    }
}
