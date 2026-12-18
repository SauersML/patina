// src/piano/instrument.rs
//
// The whole piano: a hundred keys, three pedals' worth of felt, the noises
// a real action makes, and the song's knobs. See mod.rs for the order of a
// block.

use super::board::{room, voicing, zone_of, Board, Convolver, BLOCK, ZONES};
use super::scale::{hammer_speed, key_scale, stretch_cents, KEYS, KEY_HI, KEY_LO};
use super::string::{Desk, Key, Setup};
use super::{PianoSpec, PnoParams, Preset};
use crate::hammer::{Anvil, Blow};
use crate::oscillator::PROGRAM_V;
use crate::rng::{self, Rng};
use crate::song::Param;

/// Volts on the bus per newton through a unit response: a middle C at full
/// velocity peaks about where one oscillator does.
const LEVEL: f32 = 0.05 * PROGRAM_V;
/// Share of the bridge's motion that reaches a string standing elsewhere on
/// it (a transfer mobility is smaller than a driving-point one).
fn across(preset: Preset) -> f32 {
    if preset == Preset::Felt { 0.45 } else { 0.6 }
}
/// Noises under way at once: every key struck and let go within a tenth of a
/// second makes about as many.
const NOISES: usize = 512;
/// Below this force, N, the bridge is still.
const STILL: f32 = 2e-5;

#[derive(Clone, Copy, Debug)]
enum Do {
    On { key: usize, cents: f32, vel: f32 },
    Off { key: usize },
}

/// A burst of noise, shaped and filtered.
#[derive(Clone, Copy)]
struct Burst {
    /// seconds of rise and fall
    rise: f64,
    fall: f64,
    /// one-pole low pass and high pass, Hz
    low: f64,
    high: f64,
    gain: f64,
}

/// What a noise is made of.
#[derive(Clone, Copy)]
enum Stuff {
    /// a burst, its gain, the poles of its filters and where they are
    Hiss { b: Burst, r: Rng, norm: f64, a: f64, h: f64, l1: f64, l2: f64, dc: f64 },
    /// one raised cosine this high
    Thump(f64),
}

/// A noise on its way into the bridge, made as it sounds.
#[derive(Clone, Copy)]
struct Noise {
    /// samples until it starts, samples of it made, and of how many
    wait: usize,
    at: usize,
    len: usize,
    /// where it goes in
    x: f64,
    stuff: Stuff,
}

impl Noise {
    /// Add its next block to the driving points either side of it.
    fn render(&mut self, sr: f64, bus: &mut [[f32; BLOCK]; ZONES]) {
        let (z, t) = zone_of(self.x);
        let from = self.wait.min(BLOCK);
        self.wait -= from;
        for j in from..(from + self.len - self.at).min(BLOCK) {
            let v = match &mut self.stuff {
                Stuff::Hiss { b, r, norm, a, h, l1, l2, dc } => {
                    let ts = self.at as f64 / sr;
                    *l1 += *a * (r.bipolar() as f64 - *l1);
                    *l2 += *a * (*l1 - *l2);
                    *dc += *h * (*l2 - *dc);
                    let env = (1.0 - (-ts / b.rise).exp()) * (-ts / b.fall).exp();
                    (*norm * env * (*l2 - *dc)) as f32
                }
                Stuff::Thump(gain) => {
                    (*gain * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * self.at as f64 / self.len as f64).cos())) as f32
                }
            };
            bus[z][j] += v * (1.0 - t) as f32;
            bus[z + 1][j] += v * t as f32;
            self.at += 1;
        }
    }
}

pub struct PianoInstrument {
    sr: f64,
    preset: Preset,
    pub p: PnoParams,
    board: Board,
    keys: Vec<Key>,
    /// gain of each key into the board (board.rs, `voicing`)
    voiced: Vec<f32>,
    anvil: Anvil,
    desk: Desk,
    stretch: [f32; 128],
    /// cents each key is tuned to now, from its last note or the temperament
    cents: Vec<f32>,
    todo: Vec<(usize, Do)>,
    out: [[f32; BLOCK]; 2],
    pos: usize,
    body: Convolver,
    room: Convolver,
    /// force on each driving point this block
    bus: Vec<[f32; BLOCK]>,
    /// the action's noises under way, oldest first
    noises: Vec<Noise>,
    /// where the foot is, following `p.pedal` at a foot's speed
    foot: f32,
    /// blocks the dampers stay down for, whatever the foot does (`stop`)
    stopped: usize,
    /// blocks of quiet still owed to the responses' tails
    tail: usize,
    shelf: [f32; 2],
    air: f32,
    strikes: u32,
}

impl PianoInstrument {
    pub fn new(spec: &PianoSpec, sr: f32) -> Self {
        let sr = sr as f64;
        let board = Board::new(spec.preset, (0.46 * sr).min(18_000.0));
        let p = PnoParams::new(spec.preset);
        let stretch = stretch_cents(spec.preset);
        let cents: Vec<f32> =
            (0..128).map(|k| spec.temper.as_ref().and_then(|t| t.get(k)).copied().unwrap_or(0.0)).collect();
        let h = board.responses(sr, spec.preset);
        let (anvil, mut desk) = (Anvil::new(sr), Desk::default());
        let keys: Vec<Key> = (KEY_LO..=KEY_HI)
            .map(|k| Key::new(k, key_scale(k, spec.preset), setup(k, cents[k], &stretch, &p), spec.preset, &board, &anvil, &mut desk, sr))
            .collect();
        let seat: Vec<_> = keys.iter().map(|k| (k.scale.bridge, k.setup.hz, k.scale.strike)).collect();
        PianoInstrument {
            voiced: voicing(&h, &seat, sr, spec.preset),
            sr,
            preset: spec.preset,
            p,
            keys,
            anvil,
            desk,
            stretch,
            cents,
            // (all notes off is one for every key)
            todo: Vec::with_capacity(4 * KEYS),
            out: [[0.0; BLOCK]; 2],
            pos: 0,
            body: Convolver::new(&h),
            room: Convolver::new(&room(sr, spec.preset)),
            board,
            bus: vec![[0.0; BLOCK]; ZONES],
            noises: Vec::with_capacity(NOISES),
            foot: 0.0,
            stopped: 0,
            tail: 0,
            shelf: [0.0; 2],
            air: 0.0,
            strikes: 0,
        }
    }

    pub fn note_on(&mut self, key: u8, cents: f32, vel: f32) {
        let key = key as usize;
        if (KEY_LO..=KEY_HI).contains(&key) && vel > 0.0 {
            self.todo.push((self.pos, Do::On { key, cents, vel }));
        }
    }

    pub fn note_off(&mut self, key: u8) {
        let key = key as usize;
        if (KEY_LO..=KEY_HI).contains(&key) {
            self.todo.push((self.pos, Do::Off { key }));
        }
    }

    /// Every key up and every damper down for half a second, also under a
    /// pedal. The pedal itself stays where the song has it.
    pub fn stop(&mut self) {
        let pos = self.pos;
        // (a strike still waiting goes too, and any number of panics fits)
        self.todo.clear();
        self.todo.extend((KEY_LO..=KEY_HI).map(|key| (pos, Do::Off { key })));
        self.stopped = (0.5 * self.sr) as usize / BLOCK;
    }

    /// No piano bends; a song may ask all the same (`C4:2>G3`).
    pub fn bend_key(&mut self, key: u8, semitones: f32, seconds: f32) {
        let key = key as usize;
        if (KEY_LO..=KEY_HI).contains(&key) {
            let blocks = (seconds as f64 * self.sr / BLOCK as f64).max(1.0) as f32;
            let k = &mut self.keys[key - KEY_LO];
            k.bend[1] = semitones;
            k.bend[2] = (semitones - k.bend[0]) / blocks;
        }
    }

    pub fn set_param(&mut self, param: Param, v: f32) -> bool {
        let p = &mut self.p;
        match param {
            Param::PnoTone => p.tone = v,
            Param::PnoLid => p.lid = v,
            Param::PnoDetune => p.detune = v,
            Param::PnoPedal => p.pedal = v,
            Param::PnoCorda => p.corda = v,
            Param::PnoRes => p.res = v,
            Param::PnoNoise => p.noise = v,
            Param::PnoWidth => p.width = v,
            Param::PnoMic => p.mic = v,
            Param::PnoDecay => p.decay = v,
            Param::PnoStretch => p.stretch = v,
            _ => return false,
        }
        true
    }

    #[inline]
    pub fn render(&mut self) -> (f32, f32) {
        let o = (self.out[0][self.pos], self.out[1][self.pos]);
        self.pos += 1;
        if self.pos == BLOCK {
            self.pos = 0;
            self.block();
        }
        o
    }

    pub fn is_silent(&self) -> bool {
        self.tail == 0 && self.todo.is_empty() && (self.foot - self.p.pedal).abs() < 1e-3
    }

    /// Modes turning now, for the checks.
    pub fn modes_live(&self) -> usize {
        self.keys.iter().map(|k| k.modes_live()).sum()
    }

    /// The last blow on a key: peak force and contact time.
    pub fn last_blow(&self, key: usize) -> &Blow {
        &self.keys[key - KEY_LO].blow
    }

    fn retune(&mut self, i: usize) {
        let k = &self.keys[i];
        let want = setup(k.midi, self.cents[k.midi], &self.stretch, &self.p);
        if want != k.setup {
            self.keys[i].build(want, &self.board, &self.anvil, &mut self.desk);
        }
    }

    /// Start a noise `wait` samples from now at bridge position `x`.
    fn noise(&mut self, wait: usize, x: f64, len: usize, stuff: Stuff) {
        if self.noises.len() < NOISES {
            self.noises.push(Noise { wait, at: 0, len, x, stuff });
        }
    }

    fn burst(&mut self, at: usize, x: f64, b: Burst, seed: u32) {
        let pole = |hz: f64| 1.0 - (-2.0 * std::f64::consts::PI * hz / self.sr).exp();
        let (a, h) = (pole(b.low), pole(b.high));
        // (so a burst is as strong whatever band it is given)
        let norm = b.gain / (b.low / self.sr * 1.6).sqrt().min(1.0);
        let r = Rng::new(rng::seed(seed));
        let len = ((b.rise + 6.0 * b.fall) * self.sr) as usize;
        self.noise(at, x, len, Stuff::Hiss { b, r, norm, a, h, l1: 0.0, l2: 0.0, dc: 0.0 });
    }

    /// A blunt push on the frame: a raised cosine `width` seconds long.
    fn thump(&mut self, at: usize, x: f64, width: f64, gain: f64) {
        self.noise(at, x, ((width * self.sr) as usize).max(2), Stuff::Thump(gain));
    }

    fn strike(&mut self, at: usize, key: usize, cents: f32, vel: f32) {
        let i = key - KEY_LO;
        self.cents[key] = cents;
        self.retune(i);
        self.strikes = self.strikes.wrapping_add(1);
        let seed = self.strikes.wrapping_mul(977) ^ (key as u32) << 16;
        let mut r = Rng::new(rng::seed(seed));
        // no two blows are the same blow: a few hundredths of speed
        let speed = hammer_speed(vel) * (1.0 + 0.03 * r.bipolar() as f64);
        let p = self.p;
        // felt: a decade either way in stiffness; the shifted hammer meets
        // the strings with fresh, softer felt between its grooves
        let hard = 10f64.powf(2.0 * (p.tone as f64 - 0.5)) * (1.0 - 0.55 * p.corda as f64);
        let k = &mut self.keys[i];
        k.down = true;
        k.damper = 0.0;
        k.bend = [0.0; 3];
        k.strike(at, speed, hard, &mut self.anvil);
        // The action. The hammer's blow shakes the rail and frame, and the
        // key lands on its bed: well after a soft note, about with a
        // moderate one, just ahead of a loud one (Askenfelt and Jansson).
        let x = k.scale.bridge;
        let felt = self.preset == Preset::Felt;
        let g = p.noise as f64 * if felt { 1.5 } else { 1.0 };
        if g > 0.0 {
            let v = speed / 5.0;
            let sr = self.sr;
            let late = (0.018 * (1.0 - vel as f64).powf(1.5)).max(0.0);
            let bed = at + (late * sr) as usize;
            let wob = 1.0 + 0.25 * r.bipolar() as f64;
            self.thump(bed, 0.5 * x + 0.2, 0.0055 * wob, g * 1.7 * v.powf(0.9));
            self.burst(bed, 0.5 * x + 0.2, Burst { rise: 0.0012, fall: 0.011 * wob, low: 520.0, high: 130.0, gain: g * 2.6 * v.powf(0.9) }, seed ^ 0x51);
            // wood and felt at the moment of contact
            self.burst(at, x, Burst { rise: 0.0004, fall: 0.0048, low: 2400.0, high: 600.0, gain: g * (3.0 + 16.0 * x.powi(3)) * v.powf(1.15) }, seed ^ 0xa7);
            if felt {
                // the strip brushing the strings
                self.burst(at, x, Burst { rise: 0.004, fall: 0.022, low: 1500.0, high: 300.0, gain: g * 0.20 * v.powf(0.7) }, seed ^ 0x33);
            }
        }
    }

    fn lift(&mut self, at: usize, key: usize) {
        let k = &mut self.keys[key - KEY_LO];
        if !k.down {
            return;
        }
        k.down = false;
        let (x, felted) = (k.scale.bridge, k.has_damper());
        let g = self.p.noise as f64 * if self.preset == Preset::Felt { 1.6 } else { 1.0 };
        if g > 0.0 {
            self.strikes = self.strikes.wrapping_add(1);
            let seed = self.strikes.wrapping_mul(1499) ^ key as u32;
            // the key comes home, the damper settles on the wire
            self.burst(at + (0.012 * self.sr) as usize, 0.5 * x + 0.2, Burst { rise: 0.002, fall: 0.012, low: 380.0, high: 90.0, gain: g * 0.10 }, seed);
            if felted && self.foot < 0.5 {
                self.burst(at, x, Burst { rise: 0.006, fall: 0.022, low: 900.0, high: 200.0, gain: g * 0.030 }, seed ^ 0x77);
            }
        }
    }

    fn block(&mut self) {
        let mut todo = std::mem::take(&mut self.todo);
        for &(at, what) in &todo {
            match what {
                Do::On { key, cents, vel } => self.strike(at, key, cents, vel),
                Do::Off { key } => self.lift(at, key),
            }
        }
        let woken = !todo.is_empty();
        todo.clear();
        self.todo = todo;

        // the foot: full travel in about 90 ms down, a little faster up
        let block_s = BLOCK as f64 / self.sr;
        let was = self.foot;
        let go = (self.p.pedal - was).clamp(-(block_s / 0.07) as f32, (block_s / 0.09) as f32);
        self.foot = was + go;
        let g = self.p.noise as f64;
        if g > 0.0 && (was < 0.35) != (self.foot < 0.35) {
            self.strikes = self.strikes.wrapping_add(1);
            let seed = self.strikes.wrapping_mul(2203);
            // eighty dampers leaving (a breath) or coming down (a sigh)
            let down = self.foot >= 0.35;
            let gain = if down { 0.055 } else { 0.075 };
            self.burst(0, 0.35, Burst { rise: 0.018, fall: 0.05, low: 700.0, high: 120.0, gain: g * gain }, seed);
            self.burst(0, 0.25, Burst { rise: 0.004, fall: 0.03, low: 150.0, high: 40.0, gain: g * gain * 1.6 }, seed ^ 0x99);
        }
        // the dampers' weight on the strings against the foot: all of it
        // until a third of the way, gone at seven tenths, light between
        let mut rest = 1.0 - ((self.foot - 0.3) / 0.4).clamp(0.0, 1.0);
        if self.stopped > 0 {
            self.stopped -= 1;
            rest = 1.0;
        }
        let settle = (block_s / 0.022) as f32;

        for b in &mut self.bus {
            *b = [0.0; BLOCK];
        }
        // what the keys sound like, taken for their push on the bridge: an
        // aftersound drives the open strings somewhat harder than it really
        // would, though by then it is some 25 dB under the blow
        let mut total = [0.0f32; BLOCK];
        let mut busy = woken;
        for (k, &voiced) in self.keys.iter_mut().zip(&self.voiced) {
            let want = if k.down || !k.has_damper() { 0.0 } else { rest };
            k.damper = if want < k.damper { want } else { (k.damper + settle).min(want) };
            if k.bend[0] != k.bend[1] {
                let (d, left) = (k.bend[2], k.bend[1] - k.bend[0]);
                k.bend[0] = if d.abs() >= left.abs() { k.bend[1] } else { k.bend[0] + d };
            }
            if k.sounding {
                busy = true;
                k.render(k.damper.powi(3), &self.anvil);
                let (z, t) = zone_of(k.scale.bridge);
                let t = t as f32;
                for i in 0..BLOCK {
                    let o = k.own[i];
                    total[i] += o;
                    self.bus[z][i] += voiced * o * (1.0 - t);
                    self.bus[z + 1][i] += voiced * o * t;
                }
            }
        }
        if !self.noises.is_empty() {
            busy = true;
            let mut heard = [[0.0f32; BLOCK]; ZONES];
            for n in &mut self.noises {
                n.render(self.sr, &mut heard);
            }
            self.noises.retain(|n| n.at < n.len);
            for (b, h) in self.bus.iter_mut().zip(&heard) {
                for i in 0..BLOCK {
                    b[i] += h[i];
                    total[i] += h[i];
                }
            }
        }

        // the strings nobody struck
        let push = self.p.res * across(self.preset);
        let stirred = push > 0.0 && total.iter().any(|v| v.abs() > STILL);
        for t in &mut total {
            *t *= push;
        }
        for k in &mut self.keys {
            let open = k.damper < 0.98;
            if !(k.answering() || stirred && open) {
                continue;
            }
            let mut out = [0.0f32; BLOCK];
            if stirred && open {
                if k.sounding {
                    // a string does not answer itself: that is already in
                    // the way its unison decays
                    let mut x = total;
                    for (x, o) in x.iter_mut().zip(&k.own) {
                        *x -= push * o;
                    }
                    k.answer(Some(&x), k.damper.powi(3), &mut out);
                } else {
                    k.answer(Some(&total), k.damper.powi(3), &mut out);
                }
            } else {
                k.answer(None, k.damper.powi(3), &mut out);
            }
            busy = true;
            let (z, t) = zone_of(k.scale.bridge);
            let t = t as f32;
            for i in 0..BLOCK {
                self.bus[z][i] += out[i] * (1.0 - t);
                self.bus[z + 1][i] += out[i] * t;
            }
        }

        if busy {
            self.tail = (self.body.len + self.room.len) / BLOCK + 80;
        } else if self.tail > 0 {
            self.tail -= 1;
        } else {
            self.out = [[0.0; BLOCK]; 2];
            return;
        }
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        self.body.process(&self.bus, &mut l, &mut r);
        // the lid: a shelf over 2.5 kHz, 8 dB either way
        let shelf = 10f32.powf(16.0 * (self.p.lid - 0.5) / 20.0) - 1.0;
        let a = 1.0 - (-2.0 * std::f32::consts::PI * 2500.0 / self.sr as f32).exp();
        for (ch, lp) in [&mut l, &mut r].into_iter().zip(&mut self.shelf) {
            for v in ch.iter_mut() {
                *lp += a * (*v - *lp);
                *v += shelf * (*v - *lp);
            }
        }
        let (mut wl, mut wr) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        self.room.process(&[l, r], &mut wl, &mut wr);
        // away from the strings the room takes over from the wood
        let air = 10f32.powf((-27.0 + 27.0 * self.p.mic) / 20.0);
        let step = (air - self.air) / BLOCK as f32;
        let near = 1.0 - 0.35 * self.p.mic;
        let side = self.p.width;
        for i in 0..BLOCK {
            self.air += step;
            let (x, y) = (near * l[i] + self.air * wl[i], near * r[i] + self.air * wr[i]);
            let (m, s) = (0.5 * (x + y), 0.5 * (x - y) * side);
            self.out[0][i] = LEVEL * (m + s);
            self.out[1][i] = LEVEL * (m - s);
        }
        self.air = air;
    }
}

fn setup(key: usize, cents: f32, stretch: &[f32; 128], p: &PnoParams) -> Setup {
    let c = cents as f64 + (stretch[key] * p.stretch) as f64;
    Setup {
        hz: 440.0 * ((key as f64 - 69.0 + c / 100.0) / 12.0).exp2(),
        detune: p.detune as f64,
        decay: p.decay as f64,
        corda: p.corda as f64,
    }
}
const _: () = assert!(KEYS == KEY_HI - KEY_LO + 1);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{piano::is_piano_param, song::PARAM_DEFS};

    const SR: f32 = 48000.0;

    fn piano(preset: Preset) -> PianoInstrument {
        PianoInstrument::new(&PianoSpec { preset, temper: None }, SR)
    }

    /// `secs` of a piano, notes as (key, vel, on, off).
    fn play(p: &mut PianoInstrument, notes: &[(u8, f32, f64, f64)], secs: f64) -> Vec<f32> {
        (0..(secs * SR as f64) as usize)
            .map(|i| {
                for n in notes {
                    if i == (n.2 * SR as f64) as usize {
                        p.note_on(n.0, 0.0, n.1);
                    }
                    if i == (n.3 * SR as f64) as usize {
                        p.note_off(n.0);
                    }
                }
                let (l, r) = p.render();
                0.5 * (l + r)
            })
            .collect()
    }

    fn db(x: &[f32]) -> f64 {
        10.0 * (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64 + 1e-30).log10()
    }

    /// Energy-weighted mean frequency, from the slope's energy against the
    /// signal's (no transform needed).
    fn brightness(x: &[f32]) -> f64 {
        let d: f64 = x.windows(2).map(|w| (w[1] as f64 - w[0] as f64).powi(2)).sum();
        let e: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum();
        (d / e).sqrt() * SR as f64 / (2.0 * std::f64::consts::PI)
    }

    /// @0.1 to @1 spans what a pianist's hands do, and the tone opens with
    /// the blow while the felt lets go sooner.
    #[test]
    fn velocity_is_loudness_and_timbre() {
        for key in [36u8, 60, 84] {
            let mut last = (-200.0, 0.0, 1.0);
            let mut ends = Vec::new();
            for vel in [0.1f32, 0.4, 0.7, 1.0] {
                let mut p = piano(Preset::Grand);
                p.set_param(Param::PnoNoise, 0.0);
                let x = play(&mut p, &[(key, vel, 0.01, 1.0)], 0.6);
                let y = &x[600..];
                let now = (db(y), brightness(y), p.last_blow(key as usize).contact);
                assert!(now.0 > last.0 + 8.0, "key {key} vel {vel}: {now:?} after {last:?}");
                assert!(now.1 > last.1 * if key > 72 { 0.7 } else { 1.0 }, "key {key} vel {vel} brighter: {now:?} after {last:?}");
                assert!(now.2 < last.2, "key {key} vel {vel} shorter: {now:?} after {last:?}");
                ends.push(now.0);
                last = now;
            }
            let span = ends[3] - ends[0];
            // (the top strings are so light that a soft hammer smothers them)
            let most = if key > 72 { 53.0 } else { 43.0 };
            assert!((31.0..most).contains(&span), "key {key}: {span} dB");
        }
    }

    /// Early on a unison falls much faster than later: strings together,
    /// then strings against each other. (Median of seven keys: any one note
    /// also beats, and may be caught on a swell.)
    #[test]
    fn a_unison_decays_twice() {
        let mut rates: Vec<(f64, f64)> = (57..64)
            .map(|key| {
                let mut p = piano(Preset::Grand);
                p.set_param(Param::PnoNoise, 0.0);
                let x = play(&mut p, &[(key, 0.7, 0.0, 9.0)], 6.0);
                let at = |t: f64| db(&x[(t * SR as f64) as usize..((t + 0.4) * SR as f64) as usize]);
                // dB a second, over the first second and over the fourth to sixth
                (at(0.05) - at(1.05), (at(3.1) - at(5.6)) / 2.5)
            })
            .collect();
        rates.sort_by(|a, b| a.0.total_cmp(&b.0));
        let early = rates[3].0;
        rates.sort_by(|a, b| a.1.total_cmp(&b.1));
        let late = rates[3].1;
        println!("dB/s, early {early:.1} late {late:.1}: {rates:.1?}");
        assert!(early > 2.0 * late && late > 0.5, "early {early} late {late}");
    }

    /// A held note of the grand sings on: after four seconds its middle keys
    /// are still there, as a real grand's are, 23 to 38 dB down.
    #[test]
    fn a_held_note_sings_on() {
        for key in [53u8, 60, 65, 72] {
            let mut p = piano(Preset::Grand);
            p.set_param(Param::PnoNoise, 0.0);
            let x = play(&mut p, &[(key, 0.7, 0.0, 9.0)], 4.3);
            let at = |t: f64| db(&x[(t * SR as f64) as usize..((t + 0.4) * SR as f64) as usize]);
            let down = at(0.0) - at(3.8);
            assert!((15.0..42.0).contains(&down), "key {key}: {down} dB down after four seconds");
        }
    }

    /// `piano=brief` is the grand films/water is mixed on: struck as hard, and
    /// its C5 is gone long before the grand's.
    #[test]
    fn a_brief_grand_says_goodbye_early() {
        let [grand, brief] = [Preset::Grand, Preset::Brief].map(|preset| {
            let mut p = piano(preset);
            p.set_param(Param::PnoNoise, 0.0);
            let x = play(&mut p, &[(72, 0.7, 0.0, 9.0)], 4.3);
            [0.0, 3.8].map(|t| db(&x[(t * SR as f64) as usize..((t + 0.4) * SR as f64) as usize]))
        });
        assert!((grand[0] - brief[0]).abs() < 3.0, "struck: grand {grand:.1?} brief {brief:.1?}");
        assert!(grand[1] > brief[1] + 6.0, "after four seconds: grand {grand:.1?} brief {brief:.1?}");
    }

    /// The pedal keeps a released note, half of it lets it down slowly,
    /// none stops it; and an unplayed string answers only when it is free.
    #[test]
    fn pedal_and_dampers() {
        let after = |pedal: f32| {
            let mut p = piano(Preset::Grand);
            p.set_param(Param::PnoPedal, pedal);
            p.set_param(Param::PnoNoise, 0.0);
            let x = play(&mut p, &[(57, 0.6, 0.3, 0.6)], 2.2);
            db(&x[(1.6 * SR) as usize..(2.0 * SR) as usize])
        };
        let (none, half, full) = (after(0.0), after(0.5), after(1.0));
        assert!(full > half + 6.0 && half > none + 6.0, "{none} {half} {full}");
        // hold C3 silently struck long ago, strike and stop C4: its octave
        // rings on in the open string
        let ghost = |held: bool| {
            let mut p = piano(Preset::Grand);
            p.set_param(Param::PnoNoise, 0.0);
            if held {
                p.keys[48 - KEY_LO].down = true;
            }
            let x = play(&mut p, &[(60, 0.9, 0.1, 0.4)], 2.6);
            db(&x[(2.0 * SR) as usize..(2.5 * SR) as usize])
        };
        assert!(ghost(true) > ghost(false) + 10.0);
    }

    /// Whichever knob was turned last, a key as it is struck is the key that
    /// would be built from nothing at those settings, to the bit: what it
    /// kept from before is never stale. (Every knob the piano has, so the
    /// next one added is asked too.)
    #[test]
    fn a_struck_key_is_as_good_as_new() {
        let knobs = PARAM_DEFS.iter().map(|d| d.param).filter(|k| is_piano_param(*k));
        let mut p = piano(Preset::Grand);
        let mut changed = 0;
        for (n, knob) in knobs.enumerate() {
            let (lo, hi, _) = knob.range();
            // up, down with the pitch moved, and down again without
            for (part, cents) in [(0.9, 0.0), (0.2, 35.0), (0.4, 35.0)] {
                p.set_param(knob, lo + (hi - lo) * part);
                for key in [21usize, 60, 108] {
                    let was = p.keys[key - KEY_LO].built();
                    p.strike(0, key, cents, 0.6);
                    let k = &p.keys[key - KEY_LO];
                    let now = setup(key, cents, &p.stretch, &p.p);
                    let new = Key::new(key, k.scale, now, p.preset, &p.board, &p.anvil, &mut Desk::default(), p.sr);
                    assert!(k.built() == new.built(), "key {key} is stale after knob {n}, {knob:?}, at {part} and {cents} cents");
                    changed += (was != new.built()) as usize;
                }
            }
        }
        assert!(changed > 0, "the knobs must have moved something");
    }

    /// At the highest rate a host may ask for, every key is built and voiced,
    /// and sounds.
    #[test]
    fn all_keys_play_at_the_highest_rate() {
        let sr = crate::MAX_SAMPLE_RATE as f32;
        let mut p = PianoInstrument::new(&PianoSpec { preset: Preset::Felt, temper: None }, sr);
        for key in KEY_LO..=KEY_HI {
            p.note_on(key as u8, 0.0, 0.7);
        }
        let peak = (0..sr as usize / 50).fold(0.0f32, |peak, _| {
            let (l, r) = p.render();
            assert!(l.is_finite() && r.is_finite());
            peak.max(l.abs()).max(r.abs())
        });
        assert!(peak > 1e-3, "peak {peak}");
    }

    /// Left alone it falls silent and stops costing anything.
    #[test]
    fn it_comes_to_rest() {
        let mut p = piano(Preset::Felt);
        play(&mut p, &[(60, 0.5, 0.0, 0.5), (108, 0.9, 0.0, 0.5)], 12.0);
        assert!(p.is_silent(), "{} modes", p.modes_live());
        assert_eq!(p.render(), (0.0, 0.0));
    }
}
