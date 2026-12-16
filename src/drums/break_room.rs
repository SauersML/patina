// The break kit's air and dirt: one small dry room, two overheads, and the
// tape and sampler the record went through afterwards.
//
// All the drums stand in one room. A single ring of samples per overhead is
// written AHEAD of the read position, every drum by its own distance, so what
// arrives there is already the kit in its places. The overhead hears it, the
// walls repeat it (they read the same ring further back), and a short dense
// tail grows out of it. Then, if DUST is up: a slow hand on the whole kit,
// soft saturation with the top rolled off, and 12 bits at 26 kHz.

use super::knob;
use crate::adaa::AdaaTanh;
use crate::rng::{range, seed};
use crate::smoothing::{approach, flush, one_pole, KNOB_SMOOTH_S};

const SOUND_M_PER_S: f32 = 343.0;
/// Kick, snare, hats, cymbals: metres to the left and the right overhead,
/// and how loud each arrives.
const PLACES: [([f32; 2], f32); 4] =
    [([1.65, 1.60], 0.55), ([1.05, 1.22], 0.8), ([0.95, 1.50], 0.8), ([0.75, 0.85], 0.8)];
/// Floor, ceiling and walls, about 4.2 x 3.4 x 2.5 m: ms after the sound
/// itself, and gain. Left, right.
const WALLS: [[(f32, f32); 6]; 2] = [
    [(2.9, 0.62), (6.1, -0.50), (8.3, 0.46), (11.9, 0.37), (15.7, -0.31), (19.4, 0.26)],
    [(3.4, 0.60), (5.3, -0.52), (9.6, 0.43), (12.8, -0.36), (16.9, 0.29), (21.3, 0.24)],
];
/// The tail: two diffusers a side, then eight lines fed back through a
/// Householder matrix, ms.
const DIFFUSERS_MS: [[f32; 2]; 2] = [[3.7, 6.1], [4.3, 7.3]];
const DIFFUSION: f32 = 0.6;
const LINES_MS: [f32; 8] = [17.3, 19.9, 22.7, 25.1, 28.9, 32.3, 36.7, 41.3];
/// Seconds to -60 dB in the lows; the walls take the highs sooner.
const T60_S: f32 = 0.33;
const WALLS_HZ: f32 = 4200.0;
/// What an old ribbon microphone in a small room picks up.
const MIC_HZ: [f32; 2] = [110.0, 9000.0];
/// Overheads, walls and tail with ROOM at 1, and how far the close
/// microphones step back by then.
const OVERHEADS: f32 = 1.4;
const EARLY: f32 = 0.8;
const TAIL: f32 = 0.6;
const STEP_BACK: f32 = 0.45;
/// The whole room at 1 against the close microphones: keeps the loudness.
const ROOM_WEIGHT: f32 = 0.74;

/// Volts where the compressor begins to hold, its attack and release.
const KNEE_V: f32 = 1.5;
const HOLD_S: (f32, f32) = (0.004, 0.09);
/// Full scale of the tape and of the sampler's converter, volts.
const FULL_V: f32 = 8.0;
const TOP_HZ: (f32, f32) = (16000.0, 6500.0);
const SAMPLER_HZ: f32 = 26040.0;
/// One of 4096 steps.
const BIT_V: f32 = FULL_V / 2048.0;
/// Below this much DUST the clean kit is blended back in, down to a wire.
const FULLY_DIRTY: f32 = 0.1;

pub(super) struct BreakRoom {
    room: Glide,
    dust: Glide,
    /// Samples until the last echo is 140 dB down, counted from the last sound.
    awake: u32,
    rest: u32,
    air: Air,
    dirt: Dirt,
}

impl BreakRoom {
    /// `board` moves the walls a little: two kits are not in the same room.
    pub(super) fn new(sample_rate: f32, board: u32) -> Self {
        let glide = Glide { now: 0.0, to: 0.0, k: approach(KNOB_SMOOTH_S, sample_rate) };
        Self {
            room: glide,
            dust: glide,
            awake: 0,
            rest: (0.9 * sample_rate) as u32,
            air: Air::new(sample_rate, board),
            dirt: Dirt::new(sample_rate),
        }
    }

    /// ROOM and DUST, 0..1. Both glide, so a lane may write every sample. With
    /// nothing ringing they are there at once: a song's first hit is in the room.
    pub(super) fn set(&mut self, room: f32, dust: f32) {
        self.room.to = knob(self.room.to, room);
        self.dust.to = knob(self.dust.to, dust);
        if self.awake == 0 {
            (self.room.now, self.dust.now) = (self.room.to, self.dust.to);
        }
    }

    /// Something may still be heard after the drums themselves are done. True
    /// of a wire as well: `awake` must run out, or `set` takes the next hit
    /// for one that still rings.
    pub(super) fn is_ringing(&self) -> bool {
        self.awake > 0
    }

    /// One sample of every drum's close microphone, in volts, to one of the kit.
    #[inline]
    pub(super) fn step(&mut self, kick: f32, snare: f32, hats: (f32, f32), cymbals: (f32, f32)) -> (f32, f32) {
        let close = [kick + snare + hats.0 + cymbals.0, kick + snare + hats.1 + cymbals.1];
        self.room.step();
        self.dust.step();
        if [kick, snare, hats.0, hats.1, cymbals.0, cymbals.1].iter().any(|v| v.abs() > 1e-6) {
            self.awake = self.rest;
        } else if self.awake == 0 {
            return (close[0], close[1]);
        } else {
            self.awake -= 1;
        }
        let mut out = close;
        if self.room.now > 0.0 {
            if !self.air.open {
                self.air.clear();
            }
            out = self.air.step(self.room.now, close, [[kick; 2], [snare; 2], hats.into(), cymbals.into()]);
        }
        if self.dust.now > 0.0 {
            if self.dirt.dust == 0.0 {
                self.dirt.begin(out);
            }
            if self.dirt.dust != self.dust.now {
                self.dirt.set(self.dust.now);
            }
            out = self.dirt.step(out);
        }
        self.air.open = self.room.now > 0.0;
        self.dirt.dust = self.dust.now;
        (out[0], out[1])
    }
}

/// A knob on its way to where it was turned.
#[derive(Clone, Copy)]
struct Glide {
    now: f32,
    to: f32,
    k: f32,
}

impl Glide {
    #[inline]
    fn step(&mut self) {
        if self.now != self.to {
            self.now += (self.to - self.now) * self.k;
            if (self.to - self.now).abs() < 1e-4 {
                self.now = self.to;
            }
        }
    }
}

struct Air {
    /// In the signal path since the last sample; if not, what it holds is old.
    open: bool,
    /// Per overhead: the kit as it will arrive, and as it did. Read at `at`.
    ears: [Vec<f32>; 2],
    at: usize,
    reach: [[usize; 2]; 4],
    furthest: usize,
    walls: [[(usize, f32); 6]; 2],
    rumble: [f32; 2],
    ribbon: [f32; 2],
    mic_k: [f32; 2],
    diffusers: [[Line; 2]; 2],
    lines: [Line; 8],
    keep: [f32; 8],
    damp: [f32; 8],
    damp_k: f32,
}

impl Air {
    fn new(sample_rate: f32, board: u32) -> Self {
        let mut rng = seed(500 + board);
        let samples = |ms: f32| ((ms * 0.001 * sample_rate).round() as usize).max(1);
        let reach = PLACES.map(|(metres, _)| metres.map(|m| samples(1000.0 * m / SOUND_M_PER_S)));
        let furthest = reach.iter().flatten().copied().max().unwrap_or(1);
        let mut moved = |ms: f32| if board == 0 { ms } else { ms * range(&mut rng, 0.95, 1.05) };
        let walls = WALLS.map(|side| side.map(|(ms, gain)| (samples(moved(ms)), gain)));
        let back = walls.iter().flatten().map(|w| w.0).max().unwrap_or(1);
        let lines = LINES_MS.map(|ms| Line::new(samples(moved(ms))));
        let size = (furthest + back + 2).next_power_of_two();
        Self {
            open: false,
            ears: [vec![0.0; size], vec![0.0; size]],
            at: 0,
            reach,
            furthest,
            walls,
            rumble: [0.0; 2],
            ribbon: [0.0; 2],
            mic_k: MIC_HZ.map(|hz| one_pole(hz, sample_rate)),
            diffusers: DIFFUSERS_MS.map(|side| side.map(|ms| Line::new(samples(ms)))),
            keep: std::array::from_fn(|i| 10f32.powf(-3.0 * lines[i].ring.len() as f32 / (sample_rate * T60_S))),
            lines,
            damp: [0.0; 8],
            damp_k: one_pole(WALLS_HZ, sample_rate),
        }
    }

    /// An empty room: what was in it when the knob went to 0 is long gone.
    fn clear(&mut self) {
        self.ears.iter_mut().for_each(|ear| ear.fill(0.0));
        self.diffusers.iter_mut().flatten().chain(&mut self.lines).for_each(|line| line.ring.fill(0.0));
        (self.rumble, self.ribbon, self.damp) = ([0.0; 2], [0.0; 2], [0.0; 8]);
    }

    #[inline]
    fn step(&mut self, room: f32, close: [f32; 2], drums: [[f32; 2]; 4]) -> [f32; 2] {
        let mask = self.ears[0].len() - 1;
        let (mut wet, mut feed) = ([0.0; 2], [0.0; 2]);
        for side in 0..2 {
            let ear = &mut self.ears[side];
            // The slot the furthest drum is about to reach still holds old echoes
            ear[(self.at + self.furthest) & mask] = 0.0;
            for ((drum, reach), (_, gain)) in drums.iter().zip(&self.reach).zip(&PLACES) {
                ear[(self.at + reach[side]) & mask] += drum[side] * gain;
            }
            let x = ear[self.at];
            self.rumble[side] = flush(self.rumble[side] + self.mic_k[0] * (x - self.rumble[side]));
            self.ribbon[side] = flush(self.ribbon[side] + self.mic_k[1] * (x - self.rumble[side] - self.ribbon[side]));
            let heard = self.ribbon[side];
            ear[self.at] = heard;
            let early: f32 =
                self.walls[side].iter().map(|&(back, gain)| gain * ear[self.at.wrapping_sub(back) & mask]).sum();
            wet[side] = OVERHEADS * heard + EARLY * early;
            let [first, second] = &mut self.diffusers[side];
            feed[side] = second.diffuse(first.diffuse(heard));
        }
        self.at = (self.at + 1) & mask;

        let mut d = [0.0; 8];
        for i in 0..8 {
            self.damp[i] = flush(self.damp[i] + self.damp_k * (self.lines[i].oldest() - self.damp[i]));
            d[i] = self.damp[i] * self.keep[i];
        }
        let shared = 0.25 * d.iter().sum::<f32>();
        for (i, line) in self.lines.iter_mut().enumerate() {
            let fed = if i < 4 { feed[i % 2] } else { -feed[i % 2] };
            line.push(flush(d[i] - shared + fed));
        }
        wet[0] += TAIL * (d[0] - d[3] + d[4] - d[7]);
        wet[1] += TAIL * (d[1] - d[2] + d[5] - d[6]);

        let near = 1.0 - STEP_BACK * room;
        let even = 1.0 / (near * near + (ROOM_WEIGHT * room).powi(2)).sqrt();
        [0, 1].map(|side| even * (near * close[side] + room * wet[side]))
    }
}

/// A delay as long as its ring.
struct Line {
    ring: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(samples: usize) -> Self {
        Self { ring: vec![0.0; samples], at: 0 }
    }

    #[inline]
    fn oldest(&self) -> f32 {
        self.ring[self.at]
    }

    #[inline]
    fn push(&mut self, v: f32) {
        self.ring[self.at] = v;
        self.at = if self.at + 1 == self.ring.len() { 0 } else { self.at + 1 };
    }

    /// Schroeder's all-pass: the same colour, spread out in time.
    #[inline]
    fn diffuse(&mut self, x: f32) -> f32 {
        let old = self.oldest();
        let new = flush(x + DIFFUSION * old);
        self.push(new);
        old - DIFFUSION * new
    }
}

struct Dirt {
    sample_rate: f32,
    /// The DUST it is set for; 0 while it is out of the path.
    dust: f32,
    /// How loud the kit is, as the compressor sees it.
    level: f32,
    hold_k: (f32, f32),
    slope: f32,
    /// Into the tape, and out of it at the loudness of the clean kit.
    drive: f32,
    makeup: f32,
    blend: f32,
    tape: [AdaaTanh; 2],
    top: [[f32; 2]; 2],
    top_k: f32,
    tick: f32,
    tick_step: f32,
    before: [f32; 2],
    held: [f32; 2],
}

impl Dirt {
    fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            dust: 0.0,
            level: 0.0,
            hold_k: (approach(HOLD_S.0, sample_rate), approach(HOLD_S.1, sample_rate)),
            slope: 0.0,
            drive: 1.0,
            makeup: 1.0,
            blend: 0.0,
            tape: [AdaaTanh::new(), AdaaTanh::new()],
            top: [[0.0; 2]; 2],
            top_k: 1.0,
            tick: 0.0,
            tick_step: (SAMPLER_HZ / sample_rate).min(1.0),
            before: [0.0; 2],
            held: [0.0; 2],
        }
    }

    /// Take up the signal where it is, after having been out of the path.
    fn begin(&mut self, x: [f32; 2]) {
        self.level = 0.0;
        (self.before, self.held, self.top) = (x, x, x.map(|v| [v; 2]));
        for (tape, v) in self.tape.iter_mut().zip(x) {
            tape.seed(v / FULL_V);
        }
    }

    fn set(&mut self, dust: f32) {
        self.slope = 0.5 * dust;
        self.drive = 1.0 + 2.5 * dust;
        // Measured on a beat: what all of this takes away, in dB
        self.makeup = 10f32.powf(5.2 * dust.powf(0.8) / 20.0);
        self.top_k = one_pole(TOP_HZ.0 * (TOP_HZ.1 / TOP_HZ.0).powf(dust), self.sample_rate);
        self.blend = (dust / FULLY_DIRTY).min(1.0);
    }

    #[inline]
    fn step(&mut self, x: [f32; 2]) -> [f32; 2] {
        // Both sides share one gain, so the kit never leans
        let peak = x[0].abs().max(x[1].abs());
        let k = if peak > self.level { self.hold_k.0 } else { self.hold_k.1 };
        self.level = flush(self.level + k * (peak - self.level));
        let gain = (1.0 + (self.level / KNEE_V).powi(2)).powf(-0.5 * self.slope);

        // The sampler's clock ticks between two samples: it takes the sound
        // there and changes its output there, so every rate sounds alike
        self.tick += self.tick_step;
        let late = if self.tick >= 1.0 {
            self.tick -= 1.0;
            Some(self.tick / self.tick_step)
        } else {
            None
        };
        let mut out = x;
        for side in 0..2 {
            let taped = self.tape[side].process(self.drive * gain * x[side] / FULL_V);
            let taped = taped * FULL_V / self.drive * self.makeup;
            let top = &mut self.top[side];
            top[0] = flush(top[0] + self.top_k * (taped - top[0]));
            top[1] = flush(top[1] + self.top_k * (top[0] - top[1]));
            let mut dirty = self.held[side];
            if let Some(late) = late {
                let there = top[1] - late * (top[1] - self.before[side]);
                self.held[side] = (there / BIT_V).round() * BIT_V;
                dirty += late * (self.held[side] - dirty);
            }
            self.before[side] = top[1];
            out[side] += self.blend * (dirty - x[side]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::bipolar;

    /// A bar of thumps, cracks and ticks: peaks near 5, 4.5 and 1.2 V.
    fn bar(sample_rate: f32) -> Vec<[f32; 3]> {
        let mut noise = seed(9);
        let step = (0.15 * sample_rate) as usize;
        let since = |n: usize, hits: &[usize]| {
            hits.iter().rev().find(|&&h| h * step <= n).map_or(9.0, |&h| (n - h * step) as f32 / sample_rate)
        };
        // Noise of the same colour at every rate: new values 24,000 times a second
        let (mut clock, mut hiss) = (0.0, 0.0);
        (0..16 * step)
            .map(|n| {
                clock += 24000.0 / sample_rate;
                if clock >= 1.0 {
                    clock -= 1.0;
                    hiss = bipolar(&mut noise);
                }
                let (k, s, h) = (since(n, &[0, 2, 10]), since(n, &[4, 12]), since(n, &[0, 2, 4, 6, 8, 10, 12, 14]));
                let thump = 5.0 * (std::f32::consts::TAU * 60.0 * k).sin() * (-k / 0.08).exp();
                let crack = (1.8 * (std::f32::consts::TAU * 190.0 * s).sin() + 2.7 * hiss) * (-s / 0.05).exp();
                [thump, crack, 1.2 * hiss * (-h / 0.015).exp()]
            })
            .collect()
    }

    fn play(sample_rate: f32, room: f32, dust: f32) -> Vec<(f32, f32)> {
        let mut it = BreakRoom::new(sample_rate, 0);
        it.set(room, dust);
        // the knobs arrive before the band does
        for _ in 0..(0.5 * sample_rate) as usize {
            it.step(0.0, 0.0, (0.0, 0.0), (0.0, 0.0));
        }
        bar(sample_rate).iter().map(|&[k, s, h]| it.step(k, s, (0.8 * h, h), (0.0, 0.0))).collect()
    }

    fn level_db(x: &[(f32, f32)]) -> f32 {
        10.0 * (x.iter().map(|v| v.0 * v.0 + v.1 * v.1).sum::<f32>() / x.len() as f32).log10()
    }

    /// The same, hearing as little of the bass as an ear does.
    fn loudness(x: &[(f32, f32)], sample_rate: f32) -> f32 {
        let (k, mut low) = (one_pole(150.0, sample_rate), (0.0, 0.0));
        let rest = |&(l, r): &(f32, f32)| {
            low.0 += k * (l - low.0);
            low.1 += k * (r - low.1);
            (l - low.0, r - low.1)
        };
        level_db(&x.iter().map(rest).collect::<Vec<_>>())
    }

    #[test]
    fn with_both_knobs_down_it_is_a_wire() {
        let clean: Vec<_> = bar(48000.0).iter().map(|&[k, s, h]| (k + s + 0.8 * h + 0.0, k + s + h + 0.0)).collect();
        assert_eq!(play(48000.0, 0.0, 0.0), clean);
    }

    #[test]
    fn neither_knob_is_a_volume_knob() {
        let clean = loudness(&play(48000.0, 0.0, 0.0), 48000.0);
        for (room, dust) in [(0.35, 0.0), (1.0, 0.0), (0.0, 0.25), (0.0, 0.6), (0.0, 1.0), (0.35, 0.25), (1.0, 1.0)] {
            let change = loudness(&play(48000.0, room, dust), 48000.0) - clean;
            assert!(change.abs() < 2.5, "room {room} dust {dust}: {change} dB");
        }
    }

    /// Half a second after a click the room is 60 dB down, a second after it
    /// silent, and then it stops working.
    #[test]
    fn the_room_is_small_and_dry() {
        let mut it = BreakRoom::new(48000.0, 0);
        it.set(1.0, 0.0);
        for _ in 0..24000 {
            it.step(0.0, 0.0, (0.0, 0.0), (0.0, 0.0));
        }
        let click = |n| if n < 24 { 5.0 } else { 0.0 };
        let x: Vec<_> = (0..72000).map(|n| it.step(0.0, click(n), (0.0, 0.0), (0.0, 0.0))).collect();
        let at = |ms: usize| level_db(&x[48 * ms..48 * (ms + 40)]);
        let t60 = 60.0 * 0.15 / (at(60) - at(210));
        assert!((0.2..0.4).contains(&t60), "{t60} s");
        assert!(at(500) < at(30) - 60.0, "{} after {} dB", at(500), at(30));
        assert!(!it.is_ringing());
        assert!(x[60000..].iter().all(|&v| v == (0.0, 0.0)));
    }

    #[test]
    fn it_sounds_the_same_at_every_rate() {
        for (room, dust) in [(0.35, 0.25), (1.0, 1.0)] {
            let at_48 = loudness(&play(48000.0, room, dust), 48000.0);
            for rate in [44100.0, 96000.0, 192000.0] {
                let change = loudness(&play(rate, room, dust), rate) - at_48;
                assert!(change.abs() < 0.5, "{rate} Hz, room {room} dust {dust}: {change} dB");
            }
        }
    }

    /// A low note through both knobs thrown from end to end and back. The
    /// note itself moves 0.013 V a sample.
    #[test]
    fn a_thrown_knob_does_not_click() {
        let mut it = BreakRoom::new(48000.0, 0);
        let mut last = 0.0;
        for n in 0..96000 {
            let up = if (n / 12000) % 2 == 1 { 1.0 } else { 0.0 };
            it.set(up, if n < 48000 { 0.0 } else { up });
            let v = it.step((std::f32::consts::TAU * 100.0 * n as f32 / 48000.0).sin(), 0.0, (0.0, 0.0), (0.0, 0.0)).0;
            assert!((v - last).abs() < 0.12, "{} V in one sample, at {n}", v - last);
            last = v;
        }
    }

    /// Both knobs may move while nothing sounds, and an echo from before the
    /// room was shut must not come back with it.
    #[test]
    fn knobs_turned_in_silence_count() {
        let wait = |it: &mut BreakRoom, samples: usize| {
            (0..samples).map(|_| it.step(0.0, 0.0, (0.0, 0.0), (0.0, 0.0))).fold(0.0f32, |top, v| top.max(v.0.abs()))
        };
        let mut it = BreakRoom::new(48000.0, 0);
        it.set(1.0, 0.0);
        wait(&mut it, 24000);
        it.step(0.0, 5.0, (0.0, 0.0), (0.0, 0.0));
        it.set(0.0, 0.0);
        wait(&mut it, 72000);
        it.set(1.0, 1.0);
        wait(&mut it, 24000);
        it.step(0.0, 1e-3, (0.0, 0.0), (0.0, 0.0));
        assert_eq!(it.dirt.drive, 3.5, "dust came up in silence");
        assert!(wait(&mut it, 9600) < 0.02, "an old echo");
    }

    /// The kit only calls `step` while something rings.
    #[test]
    fn the_first_hit_after_a_dry_one_is_in_the_room() {
        let mut it = BreakRoom::new(48000.0, 0);
        it.step(5.0, 0.0, (0.0, 0.0), (0.0, 0.0));
        while it.is_ringing() {
            it.step(0.0, 0.0, (0.0, 0.0), (0.0, 0.0));
        }
        it.set(1.0, 1.0);
        it.step(5.0, 0.0, (0.0, 0.0), (0.0, 0.0));
        assert_eq!((it.room.now, it.dirt.dust), (1.0, 1.0));
    }

    #[test]
    fn it_holds_at_every_rate_and_two_boards_differ() {
        for rate in [8000.0, 11025.0, 768000.0] {
            let mut it = BreakRoom::new(rate, 1);
            it.set(1.0, 1.0);
            for n in 0..(0.5 * rate) as usize {
                let v = it.step(if n % 400 < 200 { 8.0 } else { -8.0 }, 0.0, (0.0, 0.0), (0.0, 0.0));
                assert!(v.0.abs() < 40.0 && v.1.abs() < 40.0, "{rate} Hz: {v:?}");
            }
        }
        let click = |board| {
            let mut it = BreakRoom::new(48000.0, board);
            it.set(1.0, 0.0);
            let snare = |n| if n == 2400 { 5.0 } else { 0.0 };
            (0..4800).map(|n| it.step(0.0, snare(n), (0.0, 0.0), (0.0, 0.0)).0).collect::<Vec<_>>()
        };
        assert_ne!(click(0), click(1));
    }
}
