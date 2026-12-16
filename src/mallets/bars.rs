// src/mallets/bars.rs
//
// The engine: one bar per key, the stroke, the way out. See mod.rs.
//
// A mode is one complex number z turning at w and shrinking by its loss:
// its deflection is Re z, and a force F for one sample moves it by
// -i F dt shape / (m w). What it sends into the air follows its
// acceleration, F shape / m - w^2 Re z, so a bar being pushed slowly is
// silent and one let go is not.

use super::makes::{at, at_log, Make, Pickup};
use super::MalletParams;
use crate::hammer::{Anvil, Blow, Head, Mode};
use crate::oscillator::PROGRAM_V;
use crate::rng::{self, Rng};
use crate::song::Param;
use std::f64::consts::PI;

/// Modes of one bar.
const N: usize = 16;
/// Resonances of the frame or case.
const CASE: usize = 4;
/// Samples between looks at what has died and what has to turn.
const TICK: usize = 32;
/// A mode is let go this far, 100 dB, under a hard stroke.
const STILL: f32 = 1e-5;

/// A tine drawn aside, then let go in a fraction of a millisecond.
#[derive(Clone, Copy, Default)]
struct Pull {
    force: f64,
    /// samples it takes, those of them for the slip, and how many are over
    n: usize,
    slip: f64,
    t: usize,
}

impl Pull {
    fn push(&mut self, out: &mut [f32]) {
        for o in out.iter_mut().take(self.n - self.t) {
            let up = 0.5 - 0.5 * (PI * self.t as f64 / self.n as f64).cos();
            let left = ((self.n - self.t) as f64 / self.slip).min(1.0);
            *o += (self.force * up * (0.5 - 0.5 * (PI * left).cos())) as f32;
            self.t += 1;
        }
    }
}

struct Bar {
    key: usize,
    hz: f64,
    n: usize,
    /// one sample's turn and shrink of each mode, and where it is
    wr: [f32; N],
    wi: [f32; N],
    zr: [f32; N],
    zi: [f32; N],
    /// a newton for one sample, into each mode, for the stroke in flight
    hit: [f32; N],
    /// into the air (or toward the pickup): per metre, and per newton
    out: [f32; N],
    push: f32,
    /// the tube: turn, state, what the bar feeds it
    tube: [f32; 5],
    /// the same modes as a mallet meets them
    modes: Vec<Mode>,
    pan: [f32; 2],
    /// the stroke in flight, and the one before it if that still touches
    blows: [Blow; 2],
    pull: Pull,
    /// the force of the coming samples, N
    force: [f32; TICK],
    at: usize,
    end: usize,
    noise: f32,
    /// whether the key is down, and what the damper leaves a sample
    held: bool,
    choke: f32,
    /// the flux the pickup's circuit has settled to
    flux: f32,
    bend: [f32; 3],
}

pub struct MalletInstrument {
    sr: f64,
    make: &'static Make,
    pub p: MalletParams,
    bars: Vec<Bar>,
    live: Vec<usize>,
    anvil: Anvil,
    rng: Rng,
    /// turn, state (left and right alike) and gain of each case mode
    case: [[f32; 5]; CASE],
    case_on: usize,
    /// the fan: its phase and how open the tubes are
    fan: f64,
    open: f32,
    tick: usize,
    /// how fast the pickup's circuit forgets, a sample
    leak: f32,
}

impl Bar {
    fn new(make: &Make, key: usize, sr: f64) -> Self {
        let x = (key - make.lo) as f32 / (make.hi - make.lo) as f32 * 2.0 - 1.0;
        let a = (x * make.spread + 1.0) * PI as f32 / 4.0;
        Bar {
            key,
            hz: 0.0,
            n: 0,
            wr: [0.0; N],
            wi: [0.0; N],
            zr: [0.0; N],
            zi: [0.0; N],
            hit: [0.0; N],
            out: [0.0; N],
            push: 0.0,
            tube: [0.0; 5],
            modes: Vec::with_capacity(N),
            pan: [a.cos() * std::f32::consts::SQRT_2, a.sin() * std::f32::consts::SQRT_2],
            blows: Default::default(),
            pull: Pull::default(),
            force: [0.0; TICK],
            at: 0,
            end: 0,
            noise: 0.0,
            held: false,
            choke: 1.0,
            flux: 0.0,
            bend: [0.0; 3],
        }
    }

    /// Cut the bar to `hz`: every mode's turn and loss, and the tube's.
    fn tune(&mut self, make: &Make, hz: f64, decay: f64, sr: f64) {
        self.hz = hz;
        let (k, dt) = (self.key as f64, 1.0 / sr);
        let x = (k - make.lo as f64) / (make.hi - make.lo) as f64;
        let (t60, mass) = (at_log(make.ring, k) * decay, at_log(make.mass, k));
        // no two bars are cut alike: the overtones miss their marks by a
        // little, each bar its own way
        let mut r = Rng::new(rng::seed(7100 + self.key as u32));
        self.modes.clear();
        let level = 10f64.powf(at(make.loud, k) / 20.0);
        self.n = 0;
        for (q, line) in make.lines.iter().enumerate().take(N) {
            let scatter = 1.0 + if q == 0 { 0.0 } else { make.scatter * r.bipolar() as f64 };
            let f = hz * line.ratio(x) * scatter;
            if f > 0.45 * sr {
                self.zr[q] = 0.0;
                self.zi[q] = 0.0;
                self.wr[q] = 0.0;
                self.wi[q] = 0.0;
                self.out[q] = 0.0;
                self.hit[q] = 0.0;
                self.modes.push(Mode { w: 1e6, shape: 0.0, loss: 1e3, mass });
                continue;
            }
            self.n = q + 1;
            let w = 2.0 * PI * f;
            let [a, b, c] = make.loss;
            let loss = if q == 0 { 6.91 / t60 } else { (a + b * (f / 1000.0).powf(c)) / decay };
            let e = (-loss * dt).exp();
            self.wr[q] = (e * (w * dt).cos()) as f32;
            self.wi[q] = (e * (w * dt).sin()) as f32;
            // seen by a pickup the modes count by their deflection, seen
            // by the air by their acceleration
            let g = 10f64.powf(line.db / 20.0) * level;
            self.out[q] = (if make.pickup.is_some() { g } else { -g * w * w }) as f32;
            self.modes.push(Mode { w, shape: 0.0, loss, mass });
        }
        if let Some(t) = &make.tube {
            let w = 2.0 * PI * hz;
            let sig = w / (2.0 * at(t.q, k));
            let e = (-sig * dt).exp();
            // driven on its resonance it settles at `gain` times the bar
            self.tube[0] = (e * (w * dt).cos()) as f32;
            self.tube[1] = (e * (w * dt).sin()) as f32;
            self.tube[4] = (2.0 * (1.0 - e) * 10f64.powf(at(t.db, k) / 20.0)) as f32;
        }
    }

    /// Whether something still pushes it.
    fn touched(&self) -> bool {
        self.blows[0].on() || self.blows[1].on() || self.pull.t < self.pull.n
    }

    /// The force of the next samples, after `have` that are known already.
    fn feel(&mut self, anvil: &Anvil, have: usize) {
        self.force[have..].fill(0.0);
        for blow in &mut self.blows {
            blow.push(anvil, &mut self.force[have..]);
        }
        self.pull.push(&mut self.force[have..]);
        self.at = 0;
        self.end = TICK;
    }

    /// Let go of every mode that has died, before its numbers grow too
    /// small to turn cheaply. True when nothing is left.
    fn settle(&mut self, still: f32) -> bool {
        let mut left = self.at < self.end || self.touched();
        for q in 0..self.n {
            if (self.zr[q].abs() + self.zi[q].abs()) * self.out[q].abs() < still {
                self.zr[q] = 0.0;
                self.zi[q] = 0.0;
            } else {
                left = true;
            }
        }
        if self.tube[2].abs() + self.tube[3].abs() < STILL {
            self.tube[2] = 0.0;
            self.tube[3] = 0.0;
        } else {
            left = true;
        }
        !left
    }
}

impl MalletInstrument {
    pub fn new(make: &'static Make, sr: f32) -> Self {
        let sr = sr as f64;
        let p = make.knobs;
        let anvil = Anvil::new(sr);
        let bars = (make.lo..=make.hi)
            .map(|k| {
                let mut b = Bar::new(make, k, sr);
                // (room for its modes, taken before the music starts)
                let any = [Mode { w: 1e3, shape: 0.0, loss: 0.0, mass: 1.0 }; N];
                b.blows.iter_mut().for_each(|blow| blow.aim(&anvil, &any, 0.0));
                b.tune(make, 440.0 * ((k as f64 - 69.0) / 12.0).exp2(), p.decay as f64, sr);
                b
            })
            .collect::<Vec<_>>();
        let mut case = [[0.0f32; 5]; CASE];
        for (c, &[hz, q, db]) in case.iter_mut().zip(make.case) {
            let (w, e) = (2.0 * PI * hz / sr, (-PI * hz / q / sr).exp());
            // a newton's tap answers with a wave of this height
            *c = [(e * w.cos()) as f32, (e * w.sin()) as f32, 0.0, 0.0, (10f64.powf(db / 20.0) * 2.0 * PI * hz / sr) as f32];
        }
        MalletInstrument {
            sr,
            make,
            p,
            live: Vec::with_capacity(bars.len()),
            bars,
            anvil,
            rng: Rng::new(rng::seed(7001)),
            case,
            case_on: 0,
            fan: 0.0,
            open: 1.0,
            tick: 0,
            leak: make.pickup.as_ref().map_or(0.0, |k| 1.0 - (-2.0 * PI * k.corner / sr).exp() as f32),
        }
    }

    pub fn note_on(&mut self, key: u8, hz: f64, vel: f32) {
        let (make, sr, p) = (self.make, self.sr, self.p);
        let key = key as usize;
        if !(make.lo..=make.hi).contains(&key) || vel <= 0.0 {
            return;
        }
        let i = key - make.lo;
        let (r1, r2, r3) = (self.rng.bipolar() as f64, self.rng.bipolar() as f64, self.rng.bipolar() as f64);
        let b = &mut self.bars[i];
        if b.hz != hz {
            b.tune(make, hz, p.decay as f64, sr);
        }
        b.held = true;
        b.choke = 1.0;
        b.bend = [0.0; 3];
        if let (Some(k), false) = (&make.pickup, self.live.contains(&i)) {
            b.flux = k.flux(0.0, p.pickup);
        }
        // the stroke: nobody lands twice on the same spot or at one speed
        let k = key as f64;
        let place = make.place + if p.pos < 0.5 { (0.5 - p.pos as f64) * 2.0 * (make.end - make.place) } else { (p.pos as f64 - 0.5) * 2.0 * (make.middle - make.place) };
        let place = (place + make.aim * r1).clamp(0.02, 0.98);
        let speed = make.speed * 10f64.powf((vel.min(1.0) as f64 - 1.0) * make.span / 20.0) * (1.0 + 0.04 * r2);
        let hard = 10f64.powf(2.4 * (p.hard as f64 - 0.5) + 0.05 * r3);
        let dt = 1.0 / sr;
        let mut push = 0.0;
        for (q, (m, line)) in b.modes.iter_mut().zip(make.lines).enumerate() {
            if b.out[q] == 0.0 {
                continue; // too high for this rate
            }
            m.shape = make.beam.shape(line.wave, place) * make.beam.blunt(line.wave, make.patch);
            b.hit[q] = (-dt * m.shape / (m.mass * m.w)) as f32;
            push += b.out[q] as f64 * -m.shape / (m.mass * m.w * m.w);
        }
        b.push = if make.pickup.is_some() { 0.0 } else { push as f32 };
        // what is known of the last stroke, then both from here on
        let have = b.end - b.at;
        b.force.copy_within(b.at..b.end, 0);
        b.feel(&self.anvil, have);
        if let Some(pull) = make.pluck {
            b.pull = Pull { force: make.head.k * speed, n: (pull * sr) as usize, slip: (0.00045 / hard.sqrt() * sr).max(2.0), t: 0 };
            b.pull.push(&mut b.force);
        } else {
            for q in 0..N {
                self.anvil.start[0][q] = b.zr[q] as f64;
                self.anvil.start[1][q] = b.zi[q] as f64;
            }
            let head = Head { k: at_log(make.felt, k) * hard, mass: make.head.mass, p: make.head.p, relax: make.head.relax };
            b.blows.swap(0, 1);
            let blow = &mut b.blows[0];
            blow.aim(&self.anvil, &b.modes[..b.n], 0.0);
            blow.land(&self.anvil, head, speed, 0);
            blow.push(&self.anvil, &mut b.force);
        }
        if !self.live.contains(&i) {
            self.live.push(i);
        }
    }

    pub fn note_off(&mut self, key: u8) {
        if let Some(b) = (key as usize).checked_sub(self.make.lo).and_then(|i| self.bars.get_mut(i)) {
            b.held = false;
        }
    }

    pub fn bend(&mut self, key: u8, semitones: f32, seconds: f32) {
        if let Some(b) = (key as usize).checked_sub(self.make.lo).and_then(|i| self.bars.get_mut(i)) {
            let ticks = (seconds as f64 * self.sr / TICK as f64).max(1.0) as f32;
            b.bend[1] = semitones;
            b.bend[2] = (semitones - b.bend[0]) / ticks;
        }
    }

    pub fn set_param(&mut self, param: Param, v: f32) -> bool {
        let p = &mut self.p;
        let slot = match param {
            Param::MalHard => &mut p.hard,
            Param::MalPos => &mut p.pos,
            Param::MalDecay => &mut p.decay,
            Param::MalPedal => &mut p.pedal,
            Param::MalDamp => &mut p.damp,
            Param::MalTube => &mut p.tube,
            Param::MalMotor => &mut p.motor,
            Param::MalDepth => &mut p.depth,
            Param::MalPickup => &mut p.pickup,
            Param::MalNoise => &mut p.noise,
            Param::MalWidth => &mut p.width,
            _ => return false,
        };
        if *slot == v {
            return true;
        }
        *slot = v;
        if param == Param::MalDecay {
            for b in &mut self.bars {
                b.tune(self.make, b.hz, v as f64, self.sr);
            }
        }
        true
    }

    pub fn is_silent(&self) -> bool {
        self.live.is_empty() && self.case_on == 0
    }

    /// Dampers, bends, the fan, and who has stopped.
    fn look(&mut self) {
        let (make, p, sr) = (self.make, self.p, self.sr);
        let span = TICK as f64 / sr;
        // what a pickup sees counts against its own reach
        let still = STILL * make.pickup.as_ref().map_or(1.0, |k| k.gap);
        self.fan = (self.fan + p.motor as f64 * span).fract();
        let s = (0.5 + 0.5 * (2.0 * PI * self.fan).cos()) as f32;
        self.open = if p.motor > 0.0 { 1.0 - p.depth * (1.0 - s) } else { 1.0 };
        let mut i = 0;
        while i < self.live.len() {
            let b = &mut self.bars[self.live[i]];
            let rest = if b.held { 0.0 } else { p.damp as f64 * (1.0 - p.pedal as f64) };
            let want = (-6.91 * rest * rest / (at_log(make.damper, b.key as f64) * sr)).exp() as f32;
            // felt settles in a few milliseconds and leaves at once
            b.choke = if want > b.choke { want } else { b.choke + 0.15 * (want - b.choke) };
            if b.bend[0] != b.bend[1] {
                let (d, left) = (b.bend[2], b.bend[1] - b.bend[0]);
                let step = if d.abs() >= left.abs() { left } else { d };
                b.bend[0] += step;
                b.tune(make, b.hz * (step as f64 / 12.0).exp2(), p.decay as f64, sr);
            }
            if b.settle(still) {
                self.live.swap_remove(i);
            } else {
                i += 1;
            }
        }
        if self.live.is_empty() && self.case.iter().all(|c| c[2].abs() + c[3].abs() < STILL) {
            self.case.iter_mut().for_each(|c| (c[2], c[3]) = (0.0, 0.0));
            self.case_on = 0;
        }
    }

    #[inline]
    pub fn render(&mut self) -> (f32, f32) {
        if self.live.is_empty() && self.case_on == 0 {
            return (0.0, 0.0);
        }
        self.tick += 1;
        if self.tick == TICK {
            self.tick = 0;
            self.look();
        }
        let (make, p) = (self.make, &self.p);
        let (mut l, mut r, mut knock) = (0.0f32, 0.0f32, 0.0f32);
        for &i in &self.live {
            let b = &mut self.bars[i];
            let mut y = 0.0;
            if b.at == b.end && b.touched() {
                b.feel(&self.anvil, 0);
            }
            if b.at < b.end {
                let f = b.force[b.at];
                b.at += 1;
                for q in 0..N {
                    b.zi[q] += f * b.hit[q];
                }
                // yarn and wood rub while they touch
                b.noise += make.grit.1 * (self.rng.bipolar() - b.noise);
                y = f * (b.push + p.noise * make.grit.0 * b.noise);
                knock += f;
            }
            let mut heard = [0.0f32; N];
            for q in 0..N {
                let (zr, zi) = (b.zr[q], b.zi[q]);
                let nr = (zr * b.wr[q] - zi * b.wi[q]) * b.choke;
                b.zi[q] = (zr * b.wi[q] + zi * b.wr[q]) * b.choke;
                b.zr[q] = nr;
                heard[q] = nr * b.out[q];
            }
            y += sum(&heard);
            if let Some(k) = &make.pickup {
                // the coil or plate hears the flux change, not the flux
                let d = k.flux(y, p.pickup) - b.flux;
                b.flux += self.leak * d;
                y = k.gain * d;
            } else if make.tube.is_some() {
                let [wr, wi, zr, zi, g] = b.tube;
                // the bar's own swing pumps the tube, the overtones pass it by
                b.tube[2] = zr * wr - zi * wi + g * heard[0] * self.open;
                b.tube[3] = zr * wi + zi * wr;
                y += p.tube * self.open * b.tube[2];
            }
            l += y * b.pan[0];
            r += y * b.pan[1];
        }
        if knock != 0.0 {
            self.case_on = 1;
        }
        let mut thud = 0.0;
        if self.case_on != 0 {
            for c in &mut self.case {
                let [wr, wi, zr, zi, g] = *c;
                c[2] = zr * wr - zi * wi;
                c[3] = zr * wi + zi * wr + g * knock;
                thud += c[2];
            }
        }
        let (m, s) = (0.5 * (l + r) + p.noise * thud, 0.5 * (l - r) * p.width);
        let (mut l, mut r) = (m + s, m - s);
        if make.pickup.is_some() && p.motor > 0.0 {
            // two amplifiers, one lamp: the sound walks across
            l *= self.open;
            r *= 1.0 + (1.0 - p.depth) - self.open;
        }
        (l * PROGRAM_V, r * PROGRAM_V)
    }
}

/// In fours, so the compiler can.
#[inline(always)]
fn sum(x: &[f32; N]) -> f32 {
    let mut a = [0.0f32; 4];
    for c in x.chunks_exact(4) {
        for (a, c) in a.iter_mut().zip(c) {
            *a += c;
        }
    }
    (a[0] + a[1]) + (a[2] + a[3])
}

impl Pickup {
    /// The field where a tine `x` metres from its rest stands. `place`: how
    /// far off the pole's axis it rests. On the axis a swing either way is
    /// the same to the coil, so it sings the octave; to one side it sings
    /// its own note until it swings far enough to cross.
    #[inline]
    fn flux(&self, x: f32, place: f32) -> f32 {
        let u = x / self.gap - 1.4 * place;
        1.0 / (1.0 + u * u)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physical::tests::{level_at, measure_hz};

    const SR: f32 = 48000.0;

    /// `secs` of one key, struck at 0 and released at `off`.
    fn play(m: &mut MalletInstrument, key: u8, vel: f32, off: f64, secs: f64) -> Vec<f32> {
        m.note_on(key, 440.0 * ((key as f64 - 69.0) / 12.0).exp2(), vel);
        (0..(secs * SR as f64) as usize)
            .map(|i| {
                if i == (off * SR as f64) as usize {
                    m.note_off(key);
                }
                let (l, r) = m.render();
                0.5 * (l + r)
            })
            .collect()
    }

    fn make(name: &str) -> MalletInstrument {
        MalletInstrument::new(Make::named(name).unwrap(), SR)
    }

    fn rms(x: &[f32], a: f64, b: f64) -> f64 {
        let x = &x[(a * SR as f64) as usize..(b * SR as f64) as usize];
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// Every make is in tune, holds together at the loudest and leaves
    /// nothing running when it has rung out. (Chimes have no mode at their
    /// pitch: the one an octave up is.)
    #[test]
    fn every_make_is_in_tune_and_comes_to_rest() {
        for m in super::super::makes::MAKES {
            let key = 72u8;
            let mut i = MalletInstrument::new(m, SR);
            i.set_param(Param::MalMotor, 0.0);
            i.set_param(Param::MalDecay, 0.2);
            let x = play(&mut i, key, 1.0, 9.0, 1.0);
            let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!((0.8..14.0).contains(&peak), "{} peaks at {peak} V", m.names[0]);
            let hz = 523.2511 * if m.names[0] == "chimes" { 2.0 } else { 1.0 };
            let got = measure_hz(&x, SR, hz, 0.05, 0.25);
            assert!((1200.0 * (got / hz).log2()).abs() < 6.0, "{}: {got} for {hz}", m.names[0]);
            play(&mut i, key, 0.3, 0.1, 12.0);
            assert!(i.is_silent(), "{} still rings", m.names[0]);
            assert_eq!(i.render(), (0.0, 0.0));
        }
    }

    /// A marimba's C3 rings about three seconds and its C5 one, and the low
    /// one swells for a few hundredths of a second while its tube fills.
    #[test]
    fn a_marimba_rings_and_blooms_as_measured() {
        for (key, hz, t60) in [(48u8, 130.81, 3.0), (72, 523.25, 1.0)] {
            let x = play(&mut make("marimba"), key, 0.8, 9.0, 1.2);
            let fall = 20.0 * (level_at(&x, SR, hz, 0.3) / level_at(&x, SR, hz, 0.8)).log10();
            assert!((30.0 / fall / t60 - 1.0).abs() < 0.2, "key {key}: T60 {}", 30.0 / fall);
        }
        let x = play(&mut make("marimba"), 48, 0.4, 9.0, 0.5);
        assert!(rms(&x, 0.06, 0.1) > 1.2 * rms(&x, 0.0, 0.03), "no bloom");
    }

    /// Harder strokes are brighter, the edge of a bar brighter than its
    /// middle, and no two strokes are the same.
    #[test]
    fn strokes_have_a_hand_behind_them() {
        let edge = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).powi(2) as f64).sum::<f64>() / x.iter().map(|v| (*v * *v) as f64).sum::<f64>();
        for name in ["marimba", "vibraphone", "celesta", "epiano", "epiano=reed"] {
            let soft = play(&mut make(name), 60, 0.2, 9.0, 0.3);
            let loud = play(&mut make(name), 60, 1.0, 9.0, 0.3);
            assert!(edge(&loud) > 1.3 * edge(&soft), "{name}: {} {}", edge(&soft), edge(&loud));
        }
        let mut m = make("marimba");
        m.set_param(Param::MalPos, 0.0);
        let end = play(&mut m, 60, 0.8, 9.0, 0.3);
        assert!(edge(&end) > 1.5 * edge(&play(&mut make("marimba"), 60, 0.8, 9.0, 0.3)));
        let mut m = make("marimba");
        let (a, b) = (play(&mut m, 60, 0.8, 9.0, 4.0), play(&mut m, 60, 0.8, 9.0, 4.0));
        let apart: f64 = a.iter().zip(&b).map(|(a, b)| (a - b).powi(2) as f64).sum::<f64>() / a.iter().map(|v| (*v * *v) as f64).sum::<f64>();
        assert!((1e-4..0.5).contains(&apart), "{apart}");
    }

    /// A released vibraphone stops unless the pedal is down; a marimba has
    /// nothing to stop it with.
    #[test]
    fn dampers_and_the_pedal() {
        let left = |name: &str, pedal: f32| {
            let mut m = make(name);
            m.set_param(Param::MalMotor, 0.0);
            m.set_param(Param::MalPedal, pedal);
            let x = play(&mut m, 65, 0.7, 0.3, 0.9);
            20.0 * (rms(&x, 0.7, 0.8) / rms(&x, 0.2, 0.3)).log10()
        };
        assert!(left("vibraphone", 0.0) < -40.0 && left("vibraphone", 1.0) > -6.0);
        assert!(left("marimba", 0.0) > -30.0);
    }

    /// Setting a knob to what it already is changes nothing.
    #[test]
    fn an_unchanged_knob_is_free() {
        let (mut a, mut b) = (make("vibraphone"), make("vibraphone"));
        let d = b.p.decay;
        a.note_on(65, 349.23, 0.7);
        b.note_on(65, 349.23, 0.7);
        for _ in 0..4800 {
            b.set_param(Param::MalDecay, d);
            assert_eq!(a.render(), b.render());
        }
    }
}
