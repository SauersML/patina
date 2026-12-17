// The first 909 (`kit=909-first`): the kick, snare, clap and hats Patina had
// before they were modelled anew. Songs that were mixed on them keep them, so
// nothing here may change by a bit. The knobs are those of the voices that
// came after; toms, rim, cymbals and bus are the board's own.
// `kit=909-first-kick` takes only the kick from here. As a knob: `dr_909`.

use super::{accent_of, performance_gain, rc_coef, white, Clap, DrumVoice, Hats, Kick, Kit, Ring, Snare};
use crate::adaa::AdaaTanh;
use crate::hpf::HighPassLadder;
use crate::smoothing::one_pole;
use std::f32::consts::{PI, TAU};

/// Where the knobs of the four are.
type Knobs<'a> = (&'a Kick, &'a Snare, &'a Clap, &'a Hats);

pub(super) struct FirstKit {
    /// Which kit the board's next 909 hit is from: one without a drum here
    /// plays the board's own.
    pub(super) kit: Kit,
    sample_rate: f32,
    kick: Bd,
    snare: Sd,
    clap: Cp,
    hats: Hh,
}

impl FirstKit {
    pub(super) fn new(sample_rate: f32, board: u32) -> Self {
        Self {
            kit: Kit::Tr909,
            sample_rate,
            kick: Bd { seed: 0x4daf_7183, ..Bd::default() },
            snare: Sd::default(),
            clap: Cp { air: Ring::new(sample_rate, 2260.0, 0.0035), ..Cp::default() },
            hats: Hh {
                phases: [0.13, 0.41, 0.71, 0.02, 0.55, 0.87],
                rng: if board == 0 { HAT_SEED } else { crate::rng::seed(HAT_SEED.wrapping_add(board)) },
                hpf: HighPassLadder::new(sample_rate),
                post_hp: 0.0,
                lp: 0.0,
                closed: Vca::default(),
                open: Vca::default(),
                sizzle: 0.0,
            },
        }
    }

    /// Strike `voice` if this kit has one of its own for it.
    pub(super) fn trigger(&mut self, voice: DrumVoice, velocity: f32, (bd, sd, cp, hh): Knobs) -> bool {
        let (accent, sr) = (accent_of(velocity), self.sample_rate);
        match (self.kit, voice) {
            (Kit::First | Kit::FirstKick, DrumVoice::Kick) => {
                self.kick.trigger(accent, bd, sr);
                return true;
            }
            (Kit::First, _) => {}
            _ => return false,
        }
        match voice {
            DrumVoice::Snare => self.snare.trigger(accent, sd, sr),
            DrumVoice::Clap => self.clap.trigger(accent, cp, sr),
            // (these hats have no pedal)
            DrumVoice::ClosedHat | DrumVoice::PedalHat => self.hats.trigger_closed(accent, hh, sr),
            DrumVoice::OpenHat => self.hats.trigger_open(accent, hh, sr),
            _ => return false,
        }
        true
    }

    pub(super) fn is_awake(&self) -> bool {
        !(self.kick.rests() && self.snare.rests() && self.clap.rests() && self.hats.rests())
    }

    /// The pad's light.
    pub(super) fn voice_env(&self, voice: DrumVoice) -> f32 {
        match voice {
            DrumVoice::Kick => (self.kick.amp + self.kick.click).min(1.0),
            DrumVoice::Snare => self.snare.amp.max(self.snare.noise_env),
            DrumVoice::Clap => (self.clap.burst + self.clap.tail).min(1.0),
            DrumVoice::ClosedHat | DrumVoice::PedalHat => self.hats.closed.env,
            DrumVoice::OpenHat => self.hats.open.env,
            _ => 0.0,
        }
    }

    /// One sample of the kick, the snare, the clap and the hats, in volts.
    #[inline]
    pub(super) fn render(&mut self, noise: f32, (bd, sd, cp, hh): Knobs) -> [f32; 4] {
        let sr = self.sample_rate;
        [
            self.kick.render(bd, sr),
            self.snare.render(noise, sd, sr),
            self.clap.render(noise, cp, sr),
            self.hats.render(hh, sr),
        ]
    }
}

/// A resonator swept by two discharges, 4 and 45 ms, into a waveshaper.
#[derive(Default)]
struct Bd {
    accent: f32,
    since: f32, // seconds since the trigger
    phase: f32,
    amp: f32,
    amp_coef: f32,
    sweep_fast: f32,
    sweep_slow: f32,
    sweep_x: f32, // the continuous glide's progress, 0..1
    click: f32,
    beater: [Ring; 3],
    felt_lp: f32,
    seed: u32,
    shaper: AdaaTanh,
}

impl Bd {
    fn rests(&self) -> bool {
        self.amp < 1e-5 && self.click < 1e-5
    }

    fn trigger(&mut self, accent: f32, knobs: &Kick, sr: f32) {
        self.accent = accent;
        self.phase = 0.0;
        self.amp = 0.55 + 0.45 * accent;
        let t60 = 0.10 * 25.0f32.powf(knobs.decay);
        self.amp_coef = rc_coef(t60 / 6.91, sr);
        self.sweep_fast = 1.0;
        self.sweep_slow = 1.0;
        self.sweep_x = 0.0;
        self.click = knobs.attack * (0.12 + 0.88 * accent * accent);
        let base = 42.0 * (88.0f32 / 42.0).powf(knobs.tune);
        self.beater = [
            Ring::new(sr, base * 2.14, 0.081),
            Ring::new(sr, base * 4.23, 0.041),
            Ring::new(sr, 840.0 + 320.0 * accent, 0.014),
        ];
        for mode in &mut self.beater {
            mode.step(self.click);
        }
        self.felt_lp = 0.0;
        self.since = 0.0;
    }

    #[inline]
    fn render(&mut self, knobs: &Kick, sr: f32) -> f32 {
        if self.rests() {
            return 0.0;
        }
        self.since += 1.0 / sr;
        let f0 = 42.0 * (88.0f32 / 42.0).powf(knobs.tune);
        let f = if knobs.sweep_time <= 0.0 {
            let depth = knobs.sweep * 2.0;
            self.sweep_fast *= rc_coef(0.004, sr);
            self.sweep_slow *= rc_coef(0.045, sr);
            f0 * (1.0 + depth * (2.2 * self.sweep_fast + 0.55 * self.sweep_slow))
        } else if self.sweep_x < 1.0 {
            let off = 4.0 * knobs.sweep * (1.0 - self.sweep_x).powf(knobs.sweep_power);
            let inc = 1.0 / (knobs.sweep_time.max(1e-4) * sr);
            self.sweep_x = (self.sweep_x + inc).min(1.0);
            (f0 * off.exp2()).min(0.45 * sr)
        } else {
            f0
        };
        self.phase += f / sr;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.amp *= self.amp_coef;
        let ramp = (self.since / 0.0004).min(1.0);
        let shell = (self.phase * TAU).sin() * self.amp * ramp;

        self.click *= rc_coef(0.0021, sr);
        let knock = 0.39 * self.beater[0].step(0.0)
            + 0.32 * self.beater[1].step(0.0)
            + 0.22 * self.beater[2].step(0.0);
        let felt = white(&mut self.seed);
        self.felt_lp += (1.0 - rc_coef(0.00009, sr)) * (felt - self.felt_lp);
        let click = (knock + self.felt_lp * self.click * (0.6 + self.accent)) * ramp;

        let gain = 0.55 * 16.0f32.powf(knobs.drive) * (0.8 + 0.4 * self.accent);
        let bias = 0.06 * gain.min(3.0);
        let shaped = self.shaper.process((shell + click * 0.7) * gain + bias) - bias.tanh();
        let v = shaped * 8.0 / gain.max(1.0).sqrt() / gain.min(1.0).max(0.25);
        v * knobs.level * performance_gain(self.accent)
    }
}

/// Two sines a fixed ratio apart, three modes of the head and three of the
/// wires, and noise.
#[derive(Default)]
struct Sd {
    accent: f32,
    phase1: f32,
    phase2: f32,
    head: [Ring; 3],
    wires: [Ring; 3],
    wire_rise: f32,
    amp: f32,
    amp_coef: f32,
    rise: f32,
    stroke: usize,
    bend: f32,
    noise_env: f32,
    noise_coef: f32,
    noise_lp: f32,
    noise_hp: f32,
    shaper: AdaaTanh,
}

/// The upper shell's pitch over the lower one's.
const SHELLS: f32 = 0.01 / 0.0068;

impl Sd {
    fn rests(&self) -> bool {
        self.amp < 1e-5 && self.noise_env < 1e-5
    }

    fn trigger(&mut self, accent: f32, knobs: &Snare, sr: f32) {
        self.accent = accent;
        self.phase1 = 0.0;
        // Small, repeatable differences between the strokes of a roll
        self.phase2 = [0.31, 0.277, 0.339, 0.294, 0.322][self.stroke];
        self.stroke = (self.stroke + 1) % 5;
        self.rise = 0.0;
        self.wire_rise = 0.0;
        let f0 = 150.0 * (1.0 + 0.5 * knobs.tune);
        let decay = 0.75 + 0.50 * knobs.decay;
        self.head = [
            Ring::new(sr, 2.14 * f0, 0.087 * decay),
            Ring::new(sr, 2.65 * f0, 0.060 * decay),
            Ring::new(sr, 3.60 * f0, 0.038 * decay),
        ];
        let contact = self.phase2 - 0.31;
        for (mode, weight) in self.head.iter_mut().zip([0.40 + contact, 0.31, 0.24 - contact]) {
            mode.step(weight * (0.36 + accent * 0.64));
        }
        self.wires = [Ring::new(sr, 1180.0, 0.011), Ring::new(sr, 2190.0, 0.007), Ring::new(sr, 3670.0, 0.005)];
        self.amp = 0.55 + 0.45 * accent;
        self.amp_coef = rc_coef((0.06 + 0.12 * knobs.decay) / 6.91, sr);
        self.bend = 0.50 + 0.50 * accent;
        self.noise_env = (0.5 + 0.5 * accent) * knobs.snappy;
        self.noise_coef = rc_coef((0.09 + 0.33 * knobs.decay) / 6.91, sr);
    }

    #[inline]
    fn render(&mut self, noise: f32, knobs: &Snare, sr: f32) -> f32 {
        if self.rests() {
            return 0.0;
        }
        self.bend *= rc_coef(0.006, sr);
        let f1 = 150.0 * (1.0 + 0.5 * knobs.tune) * (1.0 + 0.34 * self.bend);
        let f2 = f1 * SHELLS;
        self.phase1 += f1 / sr;
        self.phase1 -= self.phase1.floor();
        self.phase2 += f2 / sr;
        self.phase2 -= self.phase2.floor();
        self.amp *= self.amp_coef;
        let shell = ((self.phase1 * TAU).sin() + 0.6 * (self.phase2 * TAU).sin()) * self.amp;

        self.noise_env *= self.noise_coef;
        let tone = knobs.tone * (0.5 + 0.5 * self.accent);
        self.noise_lp += one_pole(1800.0 * (10000.0f32 / 1800.0).powf(tone), sr) * (noise - self.noise_lp);
        self.noise_hp += one_pole(400.0, sr) * (self.noise_lp - self.noise_hp);
        self.wire_rise += (1.0 - self.wire_rise) * (1.0 - rc_coef(0.0018, sr));
        let body = self.head[0].step(0.0) + self.head[1].step(0.0) + self.head[2].step(0.0);
        let brush = self.noise_lp - self.noise_hp;
        let feed = brush * (0.38 + 0.62 * shell.abs().min(1.0)) * (48000.0 / sr).sqrt();
        let shimmer = self.wires[0].step(feed) + self.wires[1].step(feed) + self.wires[2].step(feed);
        let snap = (brush * 0.82 + shimmer * 0.092) * self.noise_env * self.wire_rise;

        let gain = 0.91 + 1.12 * tone + 0.30 * self.accent;
        let contact = 0.0011 - 0.00065 * self.accent;
        self.rise = (self.rise + 1.0 / (contact * sr)).min(1.0);
        let shaped = self.shaper.process((shell * 0.72 + body + snap * 1.35) * gain * self.rise);
        shaped * 6.0 / gain.sqrt() * knobs.level * performance_gain(self.accent)
    }
}

/// Noise through one band, three palms 10 ms apart and a tail.
#[derive(Default)]
struct Cp {
    accent: f32,
    since: f32, // seconds since the trigger
    burst: f32,
    tail: f32,
    tail_coef: f32,
    bursts_left: u32,
    next_burst: f32,
    band: f32,
    low: f32,
    air: Ring,
}

impl Cp {
    fn rests(&self) -> bool {
        self.burst < 1e-5 && self.tail < 1e-5 && self.bursts_left == 0
    }

    fn trigger(&mut self, accent: f32, knobs: &Clap, sr: f32) {
        self.accent = accent;
        self.since = 0.0;
        self.burst = 0.7 + 0.3 * accent;
        self.bursts_left = 2;
        self.next_burst = 0.010;
        self.tail = 0.0;
        self.tail_coef = rc_coef((0.09 + 0.41 * knobs.decay) / 6.91, sr);
    }

    #[inline]
    fn render(&mut self, noise: f32, knobs: &Clap, sr: f32) -> f32 {
        if self.rests() {
            return 0.0;
        }
        self.since += 1.0 / sr;
        if self.bursts_left > 0 && self.since >= self.next_burst {
            self.burst = 0.7 + 0.3 * self.accent;
            self.bursts_left -= 1;
            self.next_burst += 0.010;
            if self.bursts_left == 0 {
                self.tail = 0.55 * (0.7 + 0.3 * self.accent);
            }
        }
        self.burst *= rc_coef(0.007, sr);
        self.tail *= self.tail_coef;
        let env = self.burst * (if self.bursts_left == 0 { 0.72 } else { 1.0 }) + self.tail;

        let f = 2.0 * (PI * 1100.0 / sr).sin();
        self.low += f * self.band;
        let high = noise - self.low - 0.5 * self.band;
        self.band += f * high;
        let air = self.air.step(noise) * (48000.0 / sr).sqrt();
        (self.band * 0.82 + air * 0.054) * env * 6.3 * knobs.level * performance_gain(self.accent)
    }
}

/// Six square waves and noise, high-passed, into two VCAs. A closed hit
/// chokes the open one.
struct Hh {
    phases: [f32; 6],
    rng: u32,
    hpf: HighPassLadder,
    post_hp: f32,
    lp: f32,
    closed: Vca,
    open: Vca,
    sizzle: f32, // the open hat's first moment
}

#[derive(Default)]
struct Vca {
    env: f32,
    coef: f32,
    accent: f32,
}

/// Hz at mid TUNE. No two are in a simple ratio.
const HAT_BANK: [f32; 6] = [325.7, 447.8, 615.6, 812.3, 1214.9, 1618.2];
const HAT_SEED: u32 = 0x9E37_79B1;

/// What to add to a square wave so that its edge at phase 0 doesn't alias.
#[inline]
fn edge(t: f32, dt: f32) -> f32 {
    if t < dt {
        -(1.0 - t / dt).powi(2)
    } else if t > 1.0 - dt {
        (1.0 + (t - 1.0) / dt).powi(2)
    } else {
        0.0
    }
}

impl Hh {
    fn rests(&self) -> bool {
        self.closed.env < 1e-5 && self.open.env < 1e-5
    }

    fn trigger_closed(&mut self, accent: f32, knobs: &Hats, sr: f32) {
        self.closed = Vca {
            env: (0.6 + 0.4 * accent) * performance_gain(accent),
            coef: rc_coef((0.025 + 0.115 * knobs.ch_decay) / 6.91, sr),
            accent,
        };
        if self.open.env > 1e-4 {
            self.open.coef = rc_coef(0.008 / 6.91, sr);
        }
    }

    fn trigger_open(&mut self, accent: f32, knobs: &Hats, sr: f32) {
        self.open = Vca {
            env: (0.55 + 0.45 * accent) * performance_gain(accent),
            coef: rc_coef((0.15 + 0.85 * knobs.oh_decay) / 6.91, sr),
            accent,
        };
        self.sizzle = 0.5;
    }

    #[inline]
    fn render(&mut self, knobs: &Hats, sr: f32) -> f32 {
        if self.rests() {
            return 0.0;
        }
        let tune = 0.75 + 0.6 * knobs.tune;
        let mut bank = 0.0;
        for (phase, f) in self.phases.iter_mut().zip(HAT_BANK) {
            let dt = f * tune / sr;
            let t = (*phase + dt).fract();
            *phase = t;
            let square = if t < 0.5 { 1.0 } else { -1.0 };
            bank += square + edge(t, dt) - edge((t + 0.5).fract(), dt);
        }
        bank /= 6.0;
        let source = bank * knobs.metal + white(&mut self.rng) * (1.0 - knobs.metal);

        self.hpf.set_cutoff(5200.0 * (0.7 + 0.6 * knobs.tune));
        let bright = self.hpf.process(source);
        self.post_hp += one_pole(2500.0, sr) * (bright - self.post_hp);
        let bright = bright - self.post_hp;
        // Soft hats are duller, and so is what follows the stick
        let (closed, open) = (&mut self.closed, &mut self.open);
        let accent = (closed.env * closed.accent + open.env * open.accent) / (closed.env + open.env).max(1e-9);
        let glint = (closed.env + self.sizzle * 2.0).min(1.0);
        let top = (8200.0 + 5000.0 * glint) * (0.43 + 0.57 * accent);
        self.lp += one_pole(top, sr) * (bright - self.lp);

        closed.env *= closed.coef;
        open.env *= open.coef;
        self.sizzle *= rc_coef(0.030, sr);
        self.lp * (closed.env + open.env * (1.0 + self.sizzle)) * 6.65 * knobs.level
    }
}

#[cfg(test)]
mod tests {
    use crate::drums::{DrumMachine, SAVED_909};
    use crate::song::PARAM_DEFS;
    use crate::voice_manager::turn_knob;

    /// Kick, snare, clap and hats (44, the pedal, is a closed hat here).
    const NOTES: [&[u8]; 4] = [&[36], &[38], &[39], &[42, 46, 44]];
    /// What they gave when they were the board's only drums.
    const WAS: [[f64; 2]; 4] =
        [[91692.342, 2223847.1], [13776.107, 409033.72], [842.43141, 27593.01], [128.85228, 12242.277]];

    /// A bar of each drum: the energy of its first half on the left, and of
    /// its second, with the knobs turned up, on the right. If this fails,
    /// songs that were mixed on the first 909 sound different.
    #[test]
    fn the_first_909_stays_as_it_was() {
        let is = NOTES.map(|notes| {
            let mut board = DrumMachine::new(48000.0);
            board.set_909(SAVED_909);
            let mut sums = [0.0f64; 2];
            for hit in 0..16 {
                if hit == 8 {
                    let own = |name: &str| ["bd_", "sd_", "cp_", "hh_", "ch_", "oh_"].iter().any(|k| name.starts_with(k));
                    for def in PARAM_DEFS.iter().filter(|d| own(d.name)) {
                        let (lo, hi, _) = def.param.range();
                        turn_knob(&mut board, def.param, lo + 0.8 * (hi - lo));
                    }
                }
                board.trigger_note(notes[hit % notes.len()], [1.0, 0.3, 0.7, 0.5][hit % 4]);
                for _ in 0..6000 {
                    let (l, r) = board.render_next();
                    let heard = if hit < 8 { l } else { r };
                    sums[hit / 8] += (heard as f64).powi(2);
                }
            }
            sums
        });
        println!("{is:?}");
        for (i, (is, was)) in is.iter().flatten().zip(WAS.iter().flatten()).enumerate() {
            assert!((is / was - 1.0).abs() < 1e-4, "drum {}, half {}: {is}, and it was {was}", i / 2, i % 2);
        }
    }
}
