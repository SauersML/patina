// `drops(pitch, burst, rain, top)`: what stands above a drum's lowest tone,
// from one stroke to rain.
//
// A drum is a tone that falls onto its note. A drop of water is the same
// tone, but it rises onto it (a bubble rings higher as it nears the
// surface). And a drop that breaks into eight equal ones sounds an octave
// higher, because a bubble's pitch goes with one over its radius. So a
// stroke's overtones and rain are the same water: with `burst` at 0 every
// drop lands in one instant and that is a drum, at 1 each falls for itself.
//
// Rain goes on for `rain` seconds. The drops begin large, an octave over the
// note, and keep breaking: smaller, higher and more of them, up to `top`. All
// end on the note's root, fifth or ninth, so what is left hanging in the air
// is a chord that suits major and minor. The rain's power is the same
// whatever its drops, so it neither swells nor sags as they get finer, and
// strokes that rain together share the drops, so that single ones are still
// heard after a fast groove.
//
// `burst` is read all the time: turned up, it brings down strokes that were
// struck dry and have long been silent.

use super::math::{exp2, floor, fract, log2, pick, sine, sqrt};
use super::play::BLOCK;
use crate::rng;

/// Drops one stroke has in the air at once.
const MOST: usize = 96;
/// The overtones a dry stroke has.
const DRUM: [f32; 9] = [2.0, 3.0, 4.0, 6.0, 8.0, 9.0, 12.0, 16.0, 18.0];
/// Where a drop may land inside its octave: root, fifth, ninth.
const LAND: [f32; 5] = [1.0, 1.5, 1.0, 1.125, 1.5];
/// How far the stroke's own overtones scatter, s.
const SCATTER: f32 = 0.22;
/// How fast the water breaks: octaves for each doubling of the time, s.
const BREAKS: f32 = 1.15;
const BREAK_S: f32 = 0.16;
/// Drops a second at first, and at most.
const FEW: f32 = 12.0;
const MANY: f32 = 15.0;
/// The loudest a drop may be against the mean one, so that none sticks out of
/// the rain like a stroke.
const LOUDEST: f32 = 1.1;
/// The rain's mean square against a full sine's half.
const POWER: f32 = 0.12;

#[derive(Clone, Copy, Default)]
struct Drop {
    /// Blocks until it lands.
    wait: u32,
    /// The note times this is where it ends; it begins `bend` away.
    ratio: f32,
    bend: f32,
    settle: f32,
    /// Its loudness, what a block leaves of it, and what is left of its rise.
    loud: f32,
    fade: f32,
    rise: f32,
    phase: f32,
    ears: [f32; 2],
}

/// The knobs, as they are at a block's end.
#[derive(Clone, Copy)]
pub(super) struct Rain {
    pub hz: f32,
    pub burst: f32,
    pub rain: f32,
    pub top: f32,
    /// How many strokes rain now, this one among them.
    pub crowd: f32,
}

/// The drops of one stroke.
pub(super) struct Pool {
    drops: Vec<Drop>,
    dice: u32,
    /// How much rain has to fall until the next drop.
    next: f32,
    /// How hard it rains, 0 to 1.
    pub falling: f32,
}

/// e^-x.
fn fall(x: f32) -> f32 {
    exp2(-1.442_695_1 * x)
}

fn mix(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p
}

impl Pool {
    pub fn new() -> Self {
        Pool { drops: Vec::with_capacity(MOST), dice: 1, next: 0.0, falling: 0.0 }
    }

    /// A new stroke.
    pub fn strike(&mut self, luck: f32, place: usize, k: Rain, rate: f32) {
        self.drops.clear();
        self.dice = rng::seed(luck.to_bits().rotate_left(7) ^ ((place as u32) << 5) ^ 0x5eed);
        rng::next_u32(&mut self.dice);
        self.next = 0.3;
        let burst = k.burst.clamp(0.0, 1.0);
        for m in DRUM {
            let u = rng::unipolar(&mut self.dice);
            let wait = burst * SCATTER * u * u * rate / BLOCK as f32;
            let high = k.hz * m / k.top;
            let loud = exp2(-0.8 * log2(m)) * mix(1.4, 0.9, burst) / (1.0 + high * high);
            let ring = mix(0.21, 0.15, burst) * exp2(-0.3 * log2(m / 3.0));
            self.add(k, m, loud, ring, wait as u32, rate);
        }
    }

    fn add(&mut self, k: Rain, ratio: f32, loud: f32, ring: f32, wait: u32, rate: f32) {
        let hz = k.hz * ratio;
        if self.drops.len() == MOST || hz > 2.0 * k.top || hz > 0.4 * rate {
            return;
        }
        let burst = k.burst.clamp(0.0, 1.0);
        let block = BLOCK as f32 / rate;
        // a small drop is quicker than a large one
        let small = exp2(-0.3 * log2(hz.max(40.0) / 600.0));
        let far = 0.7 + 0.6 * rng::unipolar(&mut self.dice);
        // (what is low stays in the middle)
        let side = burst * 0.95 * ((hz - 120.0) / 250.0).clamp(0.0, 1.0) * rng::bipolar(&mut self.dice);
        self.drops.push(Drop {
            wait,
            ratio,
            bend: far * mix(0.7, -0.36, burst),
            settle: fall(block / mix(0.008, 0.007 * small, burst)),
            loud,
            fade: fall(block / ring),
            rise: 1.0,
            phase: 0.0,
            ears: [sqrt(1.0 - side), sqrt(1.0 + side)],
        });
    }

    /// Whatever falls in this block, `t` seconds after the stroke.
    fn rain(&mut self, t: f32, k: Rain, rate: f32) {
        let burst = k.burst.clamp(0.0, 1.0);
        let far = t / (1.3 * k.rain.max(0.05));
        // (squared, so that half way up it is a drum in a few drops)
        self.falling = burst * burst * fall(far * far);
        if self.falling < 1e-4 {
            return;
        }
        let highest = log2(k.top.max(100.0) / k.hz.max(10.0)).max(1.0);
        let octave = (1.0 + BREAKS * log2(1.0 + t / BREAK_S)).min(highest);
        let crowd = log2(k.crowd.max(1.0));
        let many = (FEW * exp2(1.6 * (octave - 1.0))).min(MANY) * exp2(-0.9 * crowd);
        self.next -= self.falling * many * BLOCK as f32 / rate;
        let share = POWER * exp2(-0.5 * crowd);
        while self.next < 0.0 {
            let mut dice = || rng::unipolar(&mut self.dice);
            self.next -= 0.693_147_2 * log2(dice().max(1e-6));
            // most are small; the few large ones are loud and low. Together they
            // have the rain's power
            let size = dice().powi(5);
            let about = octave + 1.1 * (dice() + dice() - 1.0) - 2.0 * size;
            let up = floor(about + 0.5).clamp(1.0, floor(highest).max(1.0));
            let ratio = exp2(up) * LAND[(5.0 * dice()) as usize];
            let ratio = pick(ratio * k.hz > k.top && up > 1.0, 0.5 * ratio, ratio);
            let ring = (0.08 * exp2(-0.4 * log2((ratio * k.hz).max(40.0) / 600.0))).min(0.3) * (0.7 + 0.6 * dice());
            let loud = ((0.2 + 2.2 * size) / 0.791).min(LOUDEST) * sqrt(4.0 * share / (many * ring));
            self.add(k, ratio, loud, ring, 0, rate);
        }
    }

    /// Add up a block, both ears.
    pub fn fill(&mut self, t: f32, k: Rain, rate: f32, out: &mut [[f32; BLOCK]; 2]) {
        self.rain(t, k, rate);
        let rising = fall(BLOCK as f32 / rate / 0.0012);
        let part = 1.0 / BLOCK as f32;
        let mut i = 0;
        while i < self.drops.len() {
            let d = &mut self.drops[i];
            if d.wait > 0 {
                d.wait -= 1;
                i += 1;
                continue;
            }
            let hz = k.hz * d.ratio / rate;
            let from = hz * (1.0 + d.bend);
            d.bend *= d.settle;
            d.bend = pick(d.bend.abs() > 1e-6, d.bend, 0.0);
            let turn = hz * (1.0 + d.bend) - from;
            let loud = d.loud * (1.0 - d.rise);
            d.loud *= d.fade;
            d.rise = pick(d.rise > 1e-6, d.rise * rising, 0.0);
            let grow = d.loud * (1.0 - d.rise) - loud;
            let mut one = [0.0f32; BLOCK];
            for (j, o) in one.iter_mut().enumerate() {
                let j = j as f32;
                *o = sine(d.phase + j * (from + 0.5 * turn * part * j)) * (loud + grow * part * j);
            }
            for (ear, by) in out.iter_mut().zip(d.ears) {
                ear.iter_mut().zip(&one).for_each(|(o, x)| *o += by * x);
            }
            d.phase = fract(d.phase + BLOCK as f32 * (from + 0.5 * turn));
            if d.loud < 3e-5 {
                self.drops.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
}
