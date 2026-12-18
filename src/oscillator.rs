// Oscillator modeled on the 901B / ARP 2600 architecture: ONE physical core
// (a bandlimited sawtooth ramp) with every other waveform DERIVED from it,
// the way the converter circuits do it — not four unrelated ideal generators.
//
//   ramp core ── sawtooth output
//       ├─ fold ──────────── triangle (slight asymmetry, like the trim
//       │                    adjustments the service manual provides)
//       ├─ fold + rounding ─ sine ("Q3's nonlinearity rounds the peaks of
//       │                    the triangle to approximate a sine wave")
//       └─ comparator ────── pulse (per-unit duty error inside the 901B's
//                            48–52% service window)
//
// Output amplitudes follow the 901B alignment targets (saw 0.50 Vac,
// sine 0.50, triangle 0.65, pulse 1.2) converted to peak ratios rather than
// normalizing every wave to the same level — switching waveforms changes
// how hard the filter is driven, exactly as on the hardware.

use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Waveform {
    Sine,
    Square,
    Sawtooth,
    Triangle,
}

/// Which hardware's converter circuits shape the waveforms. The Moog 901-B
/// and ARP 4027 use genuinely different circuits — the service documents
/// say to pick a profile, not average them into one vague "analog".
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CircuitModel {
    /// 901-B: pulse swings between the +11.5/-6 rails (bipolar,
    /// asymmetric); sine from the 1N34 diode-ladder with its soft knee.
    Moog,
    /// 4027-1: pulse rectified positive-going-only (CR7/CR8/CR14), so PWM
    /// shifts the filter's operating point; sine from a single transistor
    /// rounding ("Q3's nonlinearity"), smoother than the diode ladder.
    Arp,
    /// An ideal digital (virtual-analog) voice, the way software synths
    /// and DSP keyboards build one: exact pitch (no drift walk, no
    /// tracking residue, no V/oct error), every waveform at the same
    /// level and perfectly symmetric (no duty error, skew or integrator
    /// sag), a true sine, a bipolar pulse, no output-stage clipping; a
    /// linear zero-delay-feedback ladder that steps out of the path at
    /// the top of its range; a VCA that closes to silence.
    Digital,
}

impl CircuitModel {
    /// The `circuit` selector's positions: 0 Moog, 1 ARP, 2 digital.
    pub fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => CircuitModel::Moog,
            1 => CircuitModel::Arp,
            _ => CircuitModel::Digital,
        }
    }
}

// The oscillator speaks VOLTS. Both service manuals put program level at
// 10 V peak-to-peak ("R50 and R51 reduce the amplitude of the pulse wave to
// about 10 volts, peak to peak"; "most oscillator waveforms are
// approximately 10 V p-p"), so the saw is +/-5 V and the other waves carry
// the 901-B alignment ratios relative to it.
pub const PROGRAM_V: f32 = 5.0;
const AMP_SAW: f32 = PROGRAM_V;
const AMP_SINE: f32 = 0.82 * PROGRAM_V;
const AMP_TRI: f32 = 1.3 * PROGRAM_V;
const AMP_PULSE: f32 = 1.38 * PROGRAM_V;

/// What a step does about the core's sub square.
#[derive(Clone, Copy, PartialEq)]
pub enum Sub {
    /// Nobody ever asks this core for one: its phase stands still.
    Unused,
    /// Turned down for now: its phase keeps up.
    Muted,
    Heard,
}

pub struct Oscillator {
    phase: f64,
    frequency: AtomicU32,
    /// Fixed frequency ratio for unison detune (2^(cents/1200)).
    freq_mult: f32,
    /// The rate one `step` advances by: the card's sample rate, times the
    /// oversampling factor while a card runs oversampled.
    sample_rate: f32,
    /// The card's own sample rate.
    base_rate: f32,
    /// The drift walk's step and leak per `step`, rescaled while
    /// oversampled so the walk keeps its size and speed in seconds.
    drift_walk_scale: f32,
    drift_leak: f32,
    waveform: Waveform,
    model: CircuitModel,
    drift: f32,
    rng: u32,
    /// Effective comparator threshold this sample (base width + unit error).
    duty: f32,
    /// This unit's fixed comparator error: duty sits near, not at, center.
    duty_error: f32,
    /// Waveshaper asymmetry for the triangle fold / sine rounding.
    skew: f32,
    /// Integrator sag: a real ramp core charging against finite source
    /// impedance bows slightly instead of rising linearly. The quadratic
    /// bend adds low-order even harmonics that soften the ideal saw's buzz.
    curvature: f32,
    /// Sub-oscillator, per the Juno-106's MC5534 ("divided by two
    /// rectangular"): a square one octave down, phase-locked to the core by
    /// construction — its phase advances at exactly half the core rate.
    sub_phase: f64,
    last_sub: f32,
    /// The SOURCE MIXER: per-core levels for [saw, pulse, triangle,
    /// sine]. All four converters run in parallel off the ONE ramp core —
    /// exactly as on the hardware (901-B and 4027 converter boards, the
    /// SH-101 mixer) — so mixed waveforms are phase-locked by
    /// construction. All zeros = classic selector mode (`waveform`).
    mix: [f32; 4],
    /// Where in a cycle the Moog sine's second diode pair starts and stops
    /// conducting (`diode_knees`).
    knees: [f32; 4],
    settled: Settled,
    /// Half of an FM pair, the one that is bent or the one that bends it:
    /// edges and corners are rounded over one sample then (`lacks`).
    in_fm: bool,
    /// The width the pulse last fell at, and how far the output jumped
    /// (`fall_jump`).
    fall: (f32, f32),
    /// 901-B residual tuning error, ADDITIVE IN HERTZ: the tracking
    /// resistors "lower the oscillator frequency by a given number of
    /// cycles, REGARDLESS of the magnitude of the control voltage"
    /// (service manual, retracking procedure). This instrument models a
    /// closely serviced bank: enough residue for a slow beat, not enough
    /// for low stacked notes to lose their center. The 4027-1's V/oct trim
    /// is multiplicative instead, so this offset applies to Moog only.
    hz_offset: f32,
    /// If this core wrapped during the last step: fraction of the sample
    /// period elapsed SINCE the wrap (for slaving another core to it).
    last_wrap_frac: Option<f32>,
    /// The frequency the core actually ran at on its last step (drift,
    /// modulation and tolerances included) — what the supersaw bank
    /// tracks so its seven saws stay locked to this oscillator.
    last_hz: f32,
    /// Under hard sync: the two samples that still wait for edges, the older
    /// one first, and what the edges so far will add to the next one.
    held: [Held; 2],
    owed: f32,
}

/// What an edge that is rounded over two samples on either side still lacks
/// of a jump by 1, `x` samples after it. Before it the same is there too
/// early. The curve is two fifths of a cubic B-spline, which folds least but
/// is dull, and three fifths of a cubic Lagrange, which is bright. That mix
/// has the treble of rounding over one sample on either side (0.2 dB up to
/// 16 kHz at 48), lets less through at every frequency that folds, and
/// nothing at the sample rate, whose neighbours fold down to the bass.
#[inline]
fn lacking(x: f32) -> f32 {
    if x < 1.0 {
        let w = 1.0 - x;
        -1.0 / 120.0 + w * (1.0 / 15.0 + w * (2.0 / 5.0 + w * (1.0 / 6.0 - w / 8.0)))
    } else if x < 2.0 {
        let w = 2.0 - x;
        w * w * (w * w / 24.0 - 1.0 / 20.0)
    } else {
        0.0
    }
}

/// The integral of `lacking`: what rounds off a corner whose slope rises by
/// 1 per sample, `x` samples to either side of it (as polyBLAMP does over
/// one sample; Esqueda, Valimaki and Bilbao 2016).
#[inline]
fn corner(x: f32) -> f32 {
    // (both before the question, so that several can be asked at once)
    let w = 1.0 - x;
    let w2 = 1.0 / 30.0 + w * (2.0 / 15.0 + w * (1.0 / 24.0 - w / 40.0));
    let near = -1.0 / 120.0 + w * (-1.0 / 120.0 + w * w2);
    let w = 2.0 - x;
    let far = w * w * w * (w * w / 120.0 - 1.0 / 60.0);
    if x < 1.0 {
        near
    } else if x < 2.0 {
        far
    } else {
        0.0
    }
}

/// `lacking` over one sample on either side (polyBLEP; Valimaki and
/// Huovilainen 2007), for FM.
#[inline]
fn short_lacking(x: f32) -> f32 {
    let w = (1.0 - x).max(0.0);
    0.5 * w * w
}

/// `corner` over one sample on either side (polyBLAMP), for FM.
#[inline]
fn short_corner(x: f32) -> f32 {
    let w = (1.0 - x).max(0.0);
    w * w * w / 6.0
}

/// Adds to `y` what rounds off corners at these places in a cycle, which turn
/// this much, for a sample at `t`. All of them at once: on high notes a
/// sample is seldom far from every one, and which one is near can't be
/// guessed. `dt` is how far the ramp goes in a sample.
#[inline(always)]
fn round_corners<const N: usize>(
    mut y: f32,
    t: f32,
    dt: f32,
    places: [f32; N],
    turns: [f32; N],
    corner: impl Fn(f32) -> f32,
) -> f32 {
    let mut round = [0.0; N];
    for n in 0..N {
        let far = (t - places[n]).abs();
        round[n] = corner(far.min(1.0 - far) / dt);
    }
    // (only past a quarter of a cycle a sample is it near on both sides)
    if dt > 0.25 {
        for n in 0..N {
            let far = (t - places[n]).abs();
            round[n] += corner(far.max(1.0 - far) / dt);
        }
    }
    for n in 0..N {
        round[n] = round[n] * dt * turns[n];
    }
    for round in round {
        y += round;
    }
    y
}

/// How far apart, in cycles, the output is compared to tell its slope.
const NEXT: f32 = 1.0 / 1024.0;

/// Where the second diode pair of the 901-B's sine converter starts to
/// conduct, on a unit without skew.
const DIODE_KNEE: f32 = 0.72;

/// The four places in a cycle where the sine of a unit with this skew
/// crosses that knee: `diode_sine` and `fold_triangle` backwards.
fn diode_knees(skew: f32) -> [f32; 4] {
    // x (3 - x^2) / 2 = knee, as sin 3a = 3 sin a - 4 sin^3 a
    let x = 2.0 * ((DIODE_KNEE + skew).asin() / 3.0).sin();
    let [low, high] = [-x, x].map(|x| {
        let over = x - skew;
        let triangle = 2.0 * over / (1.0 + (1.0 - 4.0 * skew * over).sqrt());
        0.25 * (triangle + 1.0)
    });
    [low, high, 1.0 - high, 1.0 - low]
}

/// What follows from the wave, the mix and the circuit alone (`settle`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Settled {
    /// The source mixer is on.
    mixed: bool,
    /// Which waves sound: saw, pulse, triangle, sine. Only the first two have
    /// edges of their own, and only the triangle and the Moog sine corners.
    sounds: [bool; 4],
    /// Where a pulse that sounds alone stands, down and up.
    levels: Option<[f32; 2]>,
    /// The output where a cycle starts, and `NEXT` of a cycle later.
    start: [f32; 2],
    /// `jump` where the ramp wraps.
    wrap: f32,
    /// `turn` of the triangle where the ramp wraps, and at a half with the
    /// pulse down and up.
    tips: [f32; 3],
    /// `turn` at the Moog sine's knees, with the pulse down and up.
    knees: [[f32; 4]; 2],
}

/// One sample before its last edges. Under hard sync an edge is known only
/// once the master has wrapped, too late to round the two samples before it;
/// so they wait here.
#[derive(Clone, Copy, Default)]
struct Held {
    t: f32,
    duty: f32,
    /// The pulse is up.
    high: bool,
    /// What its edges and corners add to it so far.
    round: f32,
}

impl Held {
    /// Round a jump by `height` on the four samples around it. It lies
    /// between the middle two, `x` samples before the later one. `short`: only
    /// those two (FM).
    #[inline]
    fn edge(height: f32, x: f32, short: bool, round: &mut [f32; 4]) {
        if short {
            round[1] += height * short_lacking(1.0 - x);
            round[2] -= height * short_lacking(x);
            return;
        }
        round[0] += height * lacking(2.0 - x);
        round[1] += height * lacking(1.0 - x);
        round[2] -= height * lacking(x);
        round[3] -= height * lacking(1.0 + x);
    }

    /// The same for a corner where the slope rises by `turn` a sample.
    #[inline]
    fn corner(turn: f32, x: f32, short: bool, round: &mut [f32; 4]) {
        if short {
            round[1] += turn * short_corner(1.0 - x);
            round[2] += turn * short_corner(x);
            return;
        }
        round[0] += turn * corner(2.0 - x);
        round[1] += turn * corner(1.0 - x);
        round[2] += turn * corner(x);
        round[3] += turn * corner(1.0 + x);
    }
}

use crate::rng::unipolar as rand01;

impl Oscillator {
    pub fn new(sample_rate: f32, frequency: f32, seed: u32) -> Self {
        let mut rng = seed.wrapping_mul(0x9E37_79B9) | 1;
        // Random start phase so unison oscillators never phase-lock
        let phase = rand01(&mut rng) as f64;
        // Component-tolerance constants, fixed for the life of the "board"
        let duty_error = (rand01(&mut rng) - 0.5) * 0.02; // within +/-1%
        let skew = (rand01(&mut rng) - 0.5) * 0.06;
        let curvature = 0.02 + rand01(&mut rng) * 0.05;
        // A musically serviced bank: slow additive-Hz residue remains, but
        // adjacent oscillators take several seconds to complete a beat.
        // The wider factory acceptance made bass stacks audibly wander and
        // turned large automated chord glides into unrelated pitch smears.
        let hz_offset = (rand01(&mut rng) - 0.5) * 0.12;
        let mut osc = Self {
            phase,
            frequency: AtomicU32::new(frequency.to_bits()),
            freq_mult: 1.0,
            sample_rate,
            base_rate: sample_rate,
            drift_walk_scale: 1.0,
            drift_leak: 0.9995,
            waveform: Waveform::Sawtooth,
            model: CircuitModel::Moog,
            drift: 0.0,
            rng,
            duty: 0.5 + duty_error,
            duty_error,
            skew,
            sub_phase: 0.0,
            last_sub: 0.0,
            last_wrap_frac: None,
            curvature,
            hz_offset,
            mix: [0.0; 4],
            knees: diode_knees(skew),
            settled: Settled::default(),
            in_fm: false,
            fall: (f32::NAN, 0.0),
            last_hz: frequency,
            held: [Held::default(); 2],
            owed: 0.0,
        };
        osc.settle();
        osc
    }

    /// Step `factor` times a sample from now on (1 = the card's rate): the
    /// phase, the polyBLEP corrections and the sub take the faster rate,
    /// the pitch stays put, and the drift walk keeps its size and speed.
    pub fn set_oversample(&mut self, factor: u32) {
        let k = factor.max(1) as f32;
        self.sample_rate = self.base_rate * k;
        self.drift_walk_scale = if factor > 1 { 1.0 / k.sqrt() } else { 1.0 };
        self.drift_leak = if factor > 1 { 0.9995f32.powf(1.0 / k) } else { 0.9995 };
    }

    /// Set the source-mixer levels [saw, pulse, tri, sine]. Any level
    /// above zero switches this core into mixer mode; all zeros returns
    /// it to the classic selector.
    pub fn set_mix(&mut self, mix: [f32; 4]) {
        let mix = mix.map(|m| m.clamp(0.0, 1.0));
        if mix != self.mix {
            self.mix = mix;
            self.settle();
        }
    }

    /// One of the four levels, the others as they are.
    pub fn set_mixed(&mut self, which: usize, level: f32) {
        let mut mix = self.mix;
        mix[which] = level;
        self.set_mix(mix);
    }

    /// Trim culture differs by maker: the 4027-1 converter boards carry a
    /// symmetry trimmer (R115) and a sine purity trimmer (R121), and the
    /// calibration procedure sets duty to "exactly 50%"; the 901B's
    /// service windows are wider (48-52% duty, "if symmetry is still not
    /// possible, R8 and R9 may have to be changed"). ARP units run closer
    /// to ideal.
    #[inline]
    fn trim(&self) -> f32 {
        match self.model {
            CircuitModel::Moog => 1.0,
            CircuitModel::Arp => 0.35,
            CircuitModel::Digital => 0.0,
        }
    }

    /// Fraction of the last sample period since this core's ramp wrapped,
    /// if it did — the sync signal a slave oscillator locks to.
    pub fn wrap_frac(&self) -> Option<f32> {
        self.last_wrap_frac
    }

    /// `common_drift` is the voice-shared component (the oscillators sit on
    /// one controller card and supply); each core adds its own smaller
    /// residual walk on top, so a bank beats slowly rather than wobbling.
    /// `pitch_mult` is the global modulation ratio (vibrato applied in CV
    /// space, so it is exponential — a frequency ratio, not added hertz).
    /// `pulse_width` is the comparator threshold; this unit's duty error
    /// rides on top of it.
    pub fn next_sample(
        &mut self,
        common_drift: f32,
        pitch_mult: f32,
        pulse_width: f32,
    ) -> f32 {
        self.step(common_drift, pitch_mult, pulse_width, true, Sub::Heard)
    }

    /// One sample of the core. The ramp and the drift walk always
    /// advance, exactly as in `next_sample`, so a silent converter stays
    /// phase- and drift-identical to an audible one; `wave` and `sub` only
    /// decide whether the (costly, stateless) output stages are evaluated.
    /// With `wave` false the return value is 0; unless `sub` is heard,
    /// `sub()` keeps its previous value.
    pub fn step(
        &mut self,
        common_drift: f32,
        pitch_mult: f32,
        pulse_width: f32,
        wave: bool,
        sub: Sub,
    ) -> f32 {
        let dt = self.tune(common_drift, pitch_mult);
        self.phase += dt;
        if self.phase >= 1.0 {
            // Subtracting a single cycle is not enough once dt >= 1 (a
            // core driven above the sample rate by exponential FM, a
            // performance-line CV, or the top of the keyboard): the
            // leftover accumulates and the phase walks off to infinity,
            // pinning the output stage at a rail. Drop ALL whole cycles.
            self.phase -= self.phase.floor();
            self.last_wrap_frac = Some((self.phase / dt.max(1e-12)) as f32);
        } else {
            self.last_wrap_frac = None;
        }

        // Sub square at half rate, sharing the core's increment so it can
        // never drift against it; bandlimited with its own polyBLEP
        if sub != Sub::Unused {
            self.sub_phase += dt * 0.5;
            if self.sub_phase >= 1.0 {
                self.sub_phase %= 1.0;
            }
        }
        if sub == Sub::Heard {
            let ts = self.sub_phase as f32;
            let dts = (dt * 0.5) as f32;
            // (level and distance from the falling edge from one comparison:
            // a rounded `% 1.0` can land on the other side of the edge)
            let (naive, from_fall) = if ts < 0.5 { (1.0, ts + 0.5) } else { (-1.0, ts - 0.5) };
            self.last_sub =
                PROGRAM_V * (naive + 2.0 * (self.polyblep(ts, dts) - self.polyblep(from_fall, dts)));
        }
        if !wave {
            return 0.0;
        }

        self.duty = self.threshold(pulse_width);
        let (t, hz) = (self.phase as f32, self.last_hz);
        let dt = hz / self.sample_rate;
        // Past half a cycle a sample all of the wave folds. It may, but it
        // must not fall silent: so edges are rounded less again, not more.
        let dt = if dt > 0.5 { 0.25 / dt } else { dt };
        let high = t < self.duty;
        let mut y = self.output(t, high);
        let [saw, pulse, triangle, sine] = self.settled.sounds;
        if saw || pulse {
            let wrap = self.polyblep(t, dt);
            if wrap != 0.0 {
                y += wrap * self.settled.wrap;
            }
        }
        if pulse {
            // (as in the sub: the level's comparison says which side of the edge)
            let from_fall = if high { t - self.duty + 1.0 } else { t - self.duty };
            let fall = self.polyblep(from_fall, dt);
            if fall != 0.0 {
                y += fall * self.fall_jump();
            }
        }
        if (triangle || sine) && self.near_a_corner(t, dt) {
            y += self.corners(t, dt);
        }
        y
    }

    /// A setting has changed: work out what follows from it.
    fn settle(&mut self) {
        use Waveform::*;
        let mixed = self.mix.iter().any(|&m| m > 0.0);
        let sounds = if mixed {
            self.mix.map(|m| m > 0.0)
        } else {
            [Sawtooth, Square, Triangle, Sine].map(|w| w == self.waveform)
        };
        // (first, because `convert` asks for it)
        self.settled = Settled { mixed, sounds, ..Settled::default() };
        self.fall = (f32::NAN, 0.0);
        let (end, start) = ((1.0, false), (0.0, true));
        self.settled.wrap = self.jump(end, start);
        self.settled.start = [0.0, NEXT].map(|t| self.convert(t, true));
        let [saw, pulse, triangle, sine] = sounds;
        if pulse && !(saw || triangle || sine) {
            self.settled.levels = Some([false, true].map(|high| self.convert(0.0, high)));
        }
        let corner = |at: f32, high: bool| self.turn((at, high), (at, high));
        let tips = if triangle { [self.turn(end, start), corner(0.5, false), corner(0.5, true)] } else { [0.0; 3] };
        let bent = sine && self.model == CircuitModel::Moog;
        let knees = [false, true].map(|high| self.knees.map(|at| if bent { corner(at, high) } else { 0.0 }));
        (self.settled.tips, self.settled.knees) = (tips, knees);
    }

    /// `convert`, unless it is known already.
    #[inline]
    fn output(&self, t: f32, high: bool) -> f32 {
        match self.settled.levels {
            Some(levels) => levels[high as usize],
            None => self.convert(t, high),
        }
    }

    /// `jump` where the pulse falls. In a mix it depends on the pulse's width.
    #[inline]
    fn fall_jump(&mut self) -> f32 {
        if let Some([down, up]) = self.settled.levels {
            return down - up;
        }
        if self.fall.0 != self.duty {
            self.fall = (self.duty, self.jump((self.duty, true), (self.duty, false)));
        }
        self.fall.1
    }

    /// Whether `corners` may have something to round at `t`. The second half
    /// of a cycle is the first one backwards, corners and all.
    #[inline]
    fn near_a_corner(&self, t: f32, dt: f32) -> bool {
        // (a hair more than the two samples `corner` reaches)
        let reach = 2.0 * dt + 1e-5;
        let t = if t < 0.5 { t } else { 1.0 - t };
        let [.., triangle, sine] = self.settled.sounds;
        let [low, high, ..] = self.knees;
        (triangle && t.min(0.5 - t) < reach)
            || (sine && self.model == CircuitModel::Moog && (t - low).abs().min((t - high).abs()) < reach)
    }

    /// What rounds off the corners of the triangle and the Moog sine, in
    /// volts, for a sample at `t`. `dt` is how far the ramp goes in a sample.
    #[inline(never)]
    fn corners(&self, t: f32, dt: f32) -> f32 {
        if self.in_fm {
            self.corners_by(t, dt, short_corner)
        } else {
            self.corners_by(t, dt, corner)
        }
    }

    #[inline(always)]
    fn corners_by(&self, t: f32, dt: f32, corner: impl Fn(f32) -> f32 + Copy) -> f32 {
        let mut y = 0.0;
        let Settled { sounds: [_, pulse, triangle, sine], tips: [wrap, down, up], knees, .. } = self.settled;
        if triangle {
            let half = if 0.5 < self.duty { up } else { down };
            y = round_corners(y, t, dt, [0.0, 0.5], [wrap, half], corner);
        }
        if sine && self.model == CircuitModel::Moog {
            let mut turns = knees[0];
            // (without a pulse in the mix it makes no difference where it is)
            if pulse {
                for n in 0..4 {
                    turns[n] = knees[(self.knees[n] < self.duty) as usize][n];
                }
            }
            y = round_corners(y, t, dt, self.knees, turns, corner);
        }
        y
    }

    /// How much steeper the output gets, in volts a cycle, where it goes from
    /// one state to another. Behind the output stage, like `jump`.
    #[inline(never)]
    fn turn(&self, from: (f32, bool), to: (f32, bool)) -> f32 {
        let before = self.convert(from.0, from.1) - self.convert(from.0 - NEXT, from.1);
        let after = self.convert(to.0 + NEXT, to.1) - self.convert(to.0, to.1);
        (after - before) / NEXT
    }

    /// How far the output jumps, in volts, where the ramp and the pulse go
    /// from one state to another. Taken behind the output stage: an edge
    /// rounded in front of it would be bent out of shape there, and whistle.
    #[inline(never)]
    fn jump(&self, from: (f32, bool), to: (f32, bool)) -> f32 {
        self.convert(to.0, to.1) - self.convert(from.0, from.1)
    }

    /// `jump` and, for waves that turn there, `turn` where hard sync takes the
    /// ramp from `t` down to 0. Where it arrives is always the same.
    #[inline(never)]
    fn reset(&self, t: f32, high: bool) -> (f32, f32) {
        let ([start, next], stood) = (self.settled.start, self.convert(t, high));
        let [.., triangle, sine] = self.settled.sounds;
        let turn = if triangle || sine {
            let before = stood - self.convert(t - NEXT, high);
            ((next - start) - before) / NEXT
        } else {
            0.0
        };
        (start - stood, turn)
    }

    /// Where the pulse's comparator flips, this unit's duty error included.
    #[inline]
    fn threshold(&self, pulse_width: f32) -> f32 {
        (pulse_width + self.duty_error * self.trim()).clamp(0.03, 0.97)
    }

    /// This step's pitch: drift, tolerances and modulation in. Returns the
    /// ramp's advance in cycles.
    #[inline]
    fn tune(&mut self, common_drift: f32, pitch_mult: f32) -> f64 {
        let frequency = f32::from_bits(self.frequency.load(Ordering::Relaxed));

        // Small individual drift; the larger, shared component comes in from
        // the voice so all three oscillators move together. The 4027-1 is
        // internally temperature-compensated (service manual 3.2.3, plus
        // the T.C. resistor in the expo converter); the 901 walks wider —
        // its own manual demands a 30-minute warm-up before adjusting.
        let walk = match self.model {
            CircuitModel::Moog => 1.2e-5,
            CircuitModel::Arp => 0.45e-5,
            CircuitModel::Digital => 0.0,
        };
        self.drift =
            (self.drift + (rand01(&mut self.rng) - 0.5) * (walk * self.drift_walk_scale)) * self.drift_leak;
        // The 901B's additive-Hz tracking residue (see hz_offset)
        let f_off = match self.model {
            CircuitModel::Moog => self.hz_offset,
            CircuitModel::Arp | CircuitModel::Digital => 0.0,
        };
        let detuned_frequency =
            (frequency * self.freq_mult * (1.0 + self.drift + common_drift) * pitch_mult + f_off)
                .max(0.01);
        self.last_hz = detuned_frequency;
        detuned_frequency as f64 / self.sample_rate as f64
    }

    /// Hard sync comes on: the next `step_synced` hands out what stands now.
    /// The pulse width comes along, because a core that was silent until now
    /// has only an old one.
    pub fn hold(&mut self, pulse_width: f32) {
        self.duty = self.threshold(pulse_width);
        let t = self.phase as f32;
        self.held = [Held { t, duty: self.duty, high: t < self.duty, round: 0.0 }; 2];
        self.owed = 0.0;
    }

    /// `step` for a core that another one resets (the 2600's VCO1->VCO2
    /// sync): `sync` is the master's `wrap_frac`. It returns the sample TWO
    /// BEFORE this one, whose edges and corners are all known by now, so each
    /// is rounded on both sides, at its own height, and none that a reset
    /// prevented. The first call follows `hold`.
    pub fn step_synced(
        &mut self,
        common_drift: f32,
        pitch_mult: f32,
        pulse_width: f32,
        sync: Option<f32>,
        wave: bool,
    ) -> f32 {
        // (over a cycle a sample there is nothing left to round)
        let dt = self.tune(common_drift, pitch_mult).min(0.999);
        self.duty = self.threshold(pulse_width);
        let [ready, last] = self.held;
        // what the edges add to those two, to this sample and to the next
        let mut round = [ready.round, last.round, self.owed, 0.0];
        // Walk from the last sample to this one. A leg ends where the ramp
        // wraps or is reset; `left` is how many samples are still to go.
        let mut left = 1.0f64;
        let mut reset = sync.filter(|x| x.is_finite()).map(|x| x.clamp(0.0, 1.0) as f64);
        let (from, to) = (last.duty as f64, self.duty as f64);
        let past_duty = |phase: f64, left: f64| phase - (to + (from - to) * left);
        let Settled { sounds: [_, pulse, triangle, sine], tips: [_, tip_down, tip_up], knees, .. } = self.settled;
        let bent = sine && self.model == CircuitModel::Moog;
        let high = loop {
            let wrap = left - (1.0 - self.phase) / dt;
            let stop = reset.unwrap_or(0.0);
            let end = wrap.max(stop);
            let phase = self.phase + (left - end) * dt;
            // The comparator flips where ramp and threshold cross
            let (a, b) = (past_duty(self.phase, left), past_duty(phase, end));
            let (was, high) = (a < 0.0, b < 0.0);
            if was != high && pulse {
                let x = end + (left - end) * b / (b - a);
                let t = (self.phase + (left - x) * dt) as f32;
                Held::edge(self.jump((t, was), (t, high)), x as f32, self.in_fm, &mut round);
            }
            // (`turns` with the pulse down and up)
            let mut pass = |at: f32, turns: [f32; 2]| {
                let far = at as f64 - self.phase;
                if far > 0.0 && at as f64 <= phase {
                    let turn = turns[(at < self.duty) as usize];
                    Held::corner(turn * dt as f32, (left - far / dt) as f32, self.in_fm, &mut round);
                }
            };
            if triangle {
                pass(0.5, [tip_down, tip_up]);
            }
            if bent {
                for (n, at) in self.knees.into_iter().enumerate() {
                    pass(at, [knees[0][n], knees[1][n]]);
                }
            }
            if wrap < stop && reset.take().is_none() {
                self.phase = phase;
                break high;
            }
            // Down to 0 from wherever the ramp stood; the pulse goes up,
            // unless it was
            let (jump, turn) = self.reset(phase as f32, high);
            Held::edge(jump, end as f32, self.in_fm, &mut round);
            if triangle || sine {
                Held::corner(turn * dt as f32, end as f32, self.in_fm, &mut round);
            }
            self.phase = 0.0;
            left = end;
        };
        self.last_wrap_frac = (left < 1.0).then_some(left as f32);
        let now = Held { t: self.phase as f32, duty: self.duty, high, round: round[2] };
        self.held = [Held { round: round[1], ..last }, now];
        self.owed = round[3];
        if !wave {
            return 0.0;
        }
        self.output(ready.t, ready.high) + round[0]
    }

    /// Under hard sync: the sample ONE before the last step, for FM, which
    /// can't wait for two. In FM nothing that comes later still adds to it.
    pub fn one_late(&self) -> f32 {
        let last = self.held[0];
        self.output(last.t, last.high) + last.round
    }

    /// The converters, the mixer and the output stage behind the ramp at `t`,
    /// with the pulse up or down. Nothing is rounded in here: a wave rounded
    /// in front of a bend comes out bent.
    #[inline(always)]
    fn convert(&self, t: f32, high: bool) -> f32 {
        // Output levels are a circuit fact per maker. Moog 901B alignment
        // targets are deliberately UNEQUAL (saw 0.50 Vac, sine 0.50, tri
        // 0.65, pulse 1.2 — peak ratios below), so switching waveforms
        // changes how hard the filter is driven. The 4027-1 converter
        // boards normalize EVERY output to "about 10 volts, peak to peak"
        // (2600 service manual 2.3.1-2.3.2): equal drive, pulse unipolar
        // 0..+10 V.
        let (amp_saw, amp_sine, amp_tri, amp_pulse) = match self.model {
            CircuitModel::Moog => (AMP_SAW, AMP_SINE, AMP_TRI, AMP_PULSE),
            CircuitModel::Arp => (PROGRAM_V, PROGRAM_V, PROGRAM_V, 2.0 * PROGRAM_V),
            // One level for every wave, the pulse swinging +/- like the saw
            CircuitModel::Digital => (PROGRAM_V, PROGRAM_V, PROGRAM_V, PROGRAM_V),
        };
        // The four converters, each computed only when audible. They all
        // read the SAME ramp (t), so every mixed combination is
        // phase-locked — one core, parallel converter boards, exactly the
        // hardware topology.
        let saw_out = |o: &Self| {
            let s = 2.0 * t - 1.0;
            // Integrator sag is a 901-era discrete-core trait; the
            // 4027-1 generation rides a cleaner, more linear ramp —
            // scaled by the same trim culture as skew and duty
            amp_saw * (s + o.curvature * o.trim() * (s * s - 1.0 / 3.0))
        };
        let pulse_out = |o: &Self| {
            let (hi, lo) = o.rails();
            amp_pulse * if high { hi } else { lo }
        };
        let tri_out = |o: &Self| amp_tri * o.fold_triangle(Self::triangle(t));
        let sine_out = |o: &Self| {
            // (both rounding networks lie flat at the triangle's tips, so
            // behind them no corner is left there)
            let shaped = match o.model {
                // 901-B: the 1N34 diode-ladder rounding network
                CircuitModel::Moog => o.diode_sine(o.fold_triangle(Self::triangle(t))),
                // 4027-1: single-transistor peak rounding, no diode knee
                CircuitModel::Arp => Self::transistor_round(o.fold_triangle(Self::triangle(t))),
                // A table-exact sine on the same ramp, in phase with the
                // triangle (rising zero crossing at t = 0.25)
                CircuitModel::Digital => -(std::f32::consts::TAU * t).cos(),
            };
            amp_sine * shaped
        };

        let raw_sample = if self.settled.mixed {
            let mut s = 0.0;
            if self.mix[0] > 0.0 {
                s += self.mix[0] * saw_out(self);
            }
            if self.mix[1] > 0.0 {
                s += self.mix[1] * pulse_out(self);
            }
            if self.mix[2] > 0.0 {
                s += self.mix[2] * tri_out(self);
            }
            if self.mix[3] > 0.0 {
                s += self.mix[3] * sine_out(self);
            }
            s
        } else {
            match self.waveform {
                Waveform::Sawtooth => saw_out(self),
                Waveform::Square => pulse_out(self),
                Waveform::Triangle => tri_out(self),
                Waveform::Sine => sine_out(self),
            }
        };

        self.soft_clip(raw_sample)
    }

    /// Slightly asymmetric triangle, as if the fold network's two halves
    /// aren't perfectly matched. Endpoints stay at +/-1. The asymmetry is
    /// scaled by the maker's trim culture (R115 symmetry trimmer on ARP).
    #[inline]
    fn fold_triangle(&self, tri: f32) -> f32 {
        tri + self.skew * self.trim() * (1.0 - tri * tri)
    }

    /// The sine shaper, per the 901-B schematic (drawing 1101): the triangle
    /// feeds a ladder of 1N34 germanium diode pairs (D3-D6 with the
    /// 120/18K/270/510-ohm string) that conduct progressively, flattening the
    /// crests piecewise — plus the Q4 transistor rounding. So: a soft cubic
    /// base with a gentle diode KNEE above ~0.7, whose position is this
    /// unit's "sine purity" trim (P5/P6 on the drawing).
    #[inline]
    fn diode_sine(&self, tri: f32) -> f32 {
        let x = tri.clamp(-1.0, 1.0);
        let rounded = x * (1.5 - 0.5 * x * x);
        // Second diode pair conducts above the knee, shaving the crest with
        // a slightly harder (piecewise) characteristic than the cubic
        let knee = DIODE_KNEE + self.skew;
        let over = (rounded.abs() - knee).max(0.0);
        (rounded - rounded.signum() * over * 0.35) * 1.06
    }

    /// ARP sine converter: "Q3's nonlinearity rounds the peaks of the
    /// triangle to approximate a sine wave" — one smooth transistor curve,
    /// its residue set by the R121 purity trimmer (the per-unit skew).
    #[inline]
    fn transistor_round(tri: f32) -> f32 {
        let x = tri.clamp(-1.0, 1.0);
        x * (1.5 - 0.5 * x * x)
    }

    pub fn set_model(&mut self, model: CircuitModel) {
        if model != self.model {
            self.model = model;
            self.settle();
        }
    }

    /// What rounds off a jump by 1 at phase 0 (polyBLEP; Valimaki and
    /// Huovilainen 2007, here over two samples on either side): add it where
    /// a wave jumps up, subtract it where it jumps down.
    fn polyblep(&self, t: f32, dt: f32) -> f32 {
        let mut y = 0.0;
        if t < 2.0 * dt {
            y -= self.lacks(t / dt);
        }
        if t > 1.0 - 2.0 * dt {
            y += self.lacks((1.0 - t) / dt);
        }
        y
    }

    /// `lacking`, but over one sample on either side in FM. The one that is
    /// bent guesses its next edge from the pitch of now, and two samples ahead
    /// that is too far off. The edges of the one that bends it are part of the
    /// FM: spread wider, they make it whistle.
    #[inline]
    fn lacks(&self, x: f32) -> f32 {
        if self.in_fm {
            short_lacking(x)
        } else {
            lacking(x)
        }
    }

    /// Where the pulse stands, up and down, against the saw's 1.
    /// MOOG (901-B/901-C): the comparator swings between the +11.5 V and
    /// -6 V rails (drawing 1101), so top and bottom are asymmetric mirror
    /// images — a little real DC moves with PWM.
    /// ARP (4027-1): "CR7 rectifies the output of A8 so the pulse wave is
    /// positive going only" — fully unipolar, so PWM shifts the ladder's
    /// operating point substantially and even harmonics track the width.
    /// Both models' DC is eliminated after the filter, in the voice
    /// (ARP R162; the 2.5 uF output coupling on Moog dwg #1149).
    #[inline]
    fn rails(&self) -> (f32, f32) {
        match self.model {
            CircuitModel::Moog => (1.0, -0.92),
            CircuitModel::Arp => (1.0, 0.0),
            CircuitModel::Digital => (1.0, -1.0),
        }
    }

    /// The ramp folded over at a half, corners and all.
    #[inline]
    fn triangle(t: f32) -> f32 {
        if t < 0.5 {
            4.0 * t - 1.0
        } else {
            3.0 - 4.0 * t
        }
    }

    fn soft_clip(&self, x: f32) -> f32 {
        match self.model {
            // 901-C output stage (drawing #1126), in volts: the push-pull
            // pair runs between +12 and -6 rails, so positive swings have
            // about twice the headroom of negative ones — hard-driven
            // waves flatten their lower lobe first (gentle even
            // harmonics). Cubic knees per side, transparent at the
            // alignment levels.
            CircuitModel::Moog => {
                if x >= 0.0 {
                    let x = x.min(12.0);
                    x * (1.0 - x * x / 432.0)
                } else {
                    let x = x.max(-9.5);
                    x * (1.0 - x * x / 270.75)
                }
            }
            // 4027-1 converter boards buffer through op-amps on +/-15 V
            // rails: LINEAR at the 10 V p-p program level (that is the
            // point of the design), with a short knee into the ~13.5 V
            // rail limit.
            CircuitModel::Arp => {
                let a = x.abs();
                if a <= 11.5 {
                    x
                } else {
                    x.signum() * (11.5 + 2.0 * ((a - 11.5) / 2.0).tanh())
                }
            }
            // Floating point has no rails
            CircuitModel::Digital => x,
        }
    }

    /// The sub square computed during the last `next_sample` call.
    pub fn sub(&self) -> f32 {
        self.last_sub
    }

    /// The frequency this core ran at on its last step, in Hz.
    pub fn last_hz(&self) -> f32 {
        self.last_hz
    }

    /// Restart the ramp (key sync): `phase` 0.25 puts the triangle and
    /// sine at their rising zero crossing, so a synced kick starts from
    /// silence the same way on every hit. The sub divider restarts with it.
    pub fn reset_phase(&mut self, phase: f64) {
        self.phase = phase.rem_euclid(1.0);
        self.sub_phase = 0.5 * self.phase;
        self.last_wrap_frac = None;
    }

    pub fn set_frequency(&self, frequency: f32) {
        self.frequency.store(frequency.to_bits(), Ordering::Relaxed);
    }

    pub fn set_freq_mult(&mut self, mult: f32) {
        self.freq_mult = mult;
    }

    /// Say when this one starts and stops being half of an FM pair.
    pub fn set_in_fm(&mut self, in_fm: bool) {
        self.in_fm = in_fm;
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        if waveform != self.waveform {
            self.waveform = waveform;
            self.settle();
        }
    }

    pub fn note_to_frequency(note: u8) -> f32 {
        440.0 * 2.0_f32.powf((note as f32 - 69.0) / 12.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(waveform: Waveform) -> f32 {
        let mut osc = Oscillator::new(44100.0, 220.0, 42);
        osc.set_waveform(waveform);
        let mut peak = 0.0f32;
        for _ in 0..44100 {
            peak = peak.max(osc.next_sample(0.0, 1.0, 0.5).abs());
        }
        peak
    }

    /// 901B alignment: outputs are NOT normalized to one level. Triangle and
    /// pulse run hotter than saw; sine runs a touch quieter.
    #[test]
    fn service_target_amplitude_ratios() {
        let saw = peak(Waveform::Sawtooth);
        let tri = peak(Waveform::Triangle);
        let sine = peak(Waveform::Sine);
        let pulse = peak(Waveform::Square);
        assert!(
            tri > saw * 1.1,
            "triangle should run hot: {tri} vs saw {saw}"
        );
        assert!(
            pulse > saw * 1.2,
            "pulse should run hot: {pulse} vs saw {saw}"
        );
        assert!(
            sine < saw,
            "sine should be slightly quieter: {sine} vs {saw}"
        );
    }

    /// Cycles in a window of `FOLD_N` samples at 48 kHz: C5, C6, C7, C8.
    const FOLD_CYCLES: [usize; 4] = [90, 178, 358, 714];
    const FOLD_N: usize = 8192;

    /// What folds back off the Nyquist frequency lands between the
    /// harmonics and whistles, the more the higher the note. A digital core
    /// holds its pitch exactly, so with `cycles` whole cycles in the window
    /// the harmonics are its multiples and all the rest has folded: dB
    /// against the harmonics.
    fn folded_db(mut next: impl FnMut() -> f32, cycles: usize) -> f64 {
        let n = FOLD_N;
        let x: Vec<f64> = (0..2 * n).map(|_| next() as f64).skip(n).collect();
        let mean = x.iter().sum::<f64>() / n as f64;
        let all = x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n as f64;
        let harmonics: f64 = (cycles..n / 2)
            .step_by(cycles)
            .map(|bin| {
                let (re, im) = x.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, v)| {
                    let a = std::f64::consts::TAU * (i * bin % n) as f64 / n as f64;
                    (re + v * a.cos(), im + v * a.sin())
                });
                2.0 * (re * re + im * im) / (n * n) as f64
            })
            .sum();
        10.0 * ((all - harmonics).max(1e-12) / harmonics).log10()
    }

    fn digital(wave: Waveform, hz: f32) -> Oscillator {
        let mut osc = Oscillator::new(48000.0, hz, 11);
        osc.set_model(CircuitModel::Digital);
        osc.set_waveform(wave);
        osc
    }

    #[test]
    fn high_notes_do_not_whistle() {
        use CircuitModel::*;
        // the most that may fold, in dB under the harmonics, C5 to C8
        let cases = [
            ("saw", Digital, Waveform::Sawtooth, 0.5, [37.0, 34.5, 30.5, 25.5]),
            ("pulse", Digital, Waveform::Square, 0.5, [39.0, 37.5, 35.0, 32.5]),
            ("narrow pulse", Digital, Waveform::Square, 0.2, [36.0, 36.0, 28.5, 26.0]),
            ("triangle", Digital, Waveform::Triangle, 0.5, [72.0, 65.0, 56.5, 49.5]),
            ("sub", Digital, Waveform::Sawtooth, 0.5, [42.0, 38.5, 34.0, 34.5]),
            ("Moog triangle", Moog, Waveform::Triangle, 0.5, [75.5, 68.5, 60.0, 52.0]),
            ("Moog sine", Moog, Waveform::Sine, 0.5, [81.0, 77.0, 68.0, 54.0]),
            ("ARP sine", Arp, Waveform::Sine, 0.5, [122.0, 103.0, 82.0, 65.5]),
        ];
        for (name, circuit, wave, width, limits) in cases {
            for (cycles, limit) in FOLD_CYCLES.into_iter().zip(limits) {
                let mut osc = digital(wave, 48000.0 * cycles as f32 / FOLD_N as f32);
                osc.set_model(circuit);
                // (whole cycles, so no drift)
                (osc.hz_offset, osc.drift_walk_scale) = (0.0, 0.0);
                let sub = name == "sub";
                let db = folded_db(
                    || {
                        let y = osc.next_sample(0.0, 1.0, width);
                        if sub { osc.sub() } else { y }
                    },
                    if sub { cycles / 2 } else { cycles },
                );
                assert!(db < -limit, "{name}, {cycles} cycles: folded {db:.1} dB, limit -{limit}");
            }
        }
    }

    /// Harmonics next to the sample rate fold down to a few hertz, where
    /// nothing masks them. They cancel if what the four samples around an
    /// edge lack adds up to a straight line, wherever between them it lies,
    /// and around a corner to the integral of that.
    #[test]
    fn what_lies_at_the_sample_rate_does_not_fold() {
        for k in 0..=100 {
            let x = k as f32 / 100.0;
            let edge = lacking(1.0 - x) + lacking(2.0 - x) - lacking(x) - lacking(1.0 + x);
            assert!((edge - (x - 0.5)).abs() < 1e-6, "an edge {x} before a sample: {edge}");
            let turn = corner(1.0 - x) + corner(2.0 - x) + corner(x) + corner(1.0 + x);
            assert!((turn - (0.5 * x * (x - 1.0) + 0.15)).abs() < 1e-6, "a corner {x} before a sample: {turn}");
        }
    }

    /// A last bit of the phase decides on which side of an edge a sample
    /// lands. Rounded edges pass through the middle there, so it must not
    /// matter; a jump here makes one flipped bit audible in a whole song.
    #[test]
    fn a_last_bit_does_not_tip_an_edge() {
        for hz in [55.0f32, 2093.0] {
            for width in [0.5f32, 0.37] {
                for edge in [0.0, width, 0.5] {
                    let around: Vec<[f32; 2]> = (-10..=10)
                        .map(|k| {
                            let mut osc = digital(Waveform::Square, hz);
                            let (at, dt) = (edge as f64 + k as f64 * 1e-8, hz as f64 / 48000.0);
                            osc.phase = (at - dt).rem_euclid(1.0);
                            osc.sub_phase = (at - 0.5 * dt).rem_euclid(1.0);
                            [osc.next_sample(0.0, 1.0, width), osc.sub()]
                        })
                        .collect();
                    for (which, name) in ["pulse", "sub"].into_iter().enumerate() {
                        let v = || around.iter().map(move |y| y[which]);
                        let spread = v().fold(f32::MIN, f32::max) - v().fold(f32::MAX, f32::min);
                        assert!(spread < 0.01, "{name}, {hz} Hz, width {width}, edge {edge}: {spread} V");
                    }
                }
            }
        }
    }

    /// A sample right on an edge stands halfway between the two sides of it,
    /// whatever the output stage has made of them.
    #[test]
    fn a_sample_on_an_edge_stands_halfway() {
        let dt = 55.0 / 48000.0;
        for circuit in [CircuitModel::Moog, CircuitModel::Arp, CircuitModel::Digital] {
            for (wave, edge) in [(Waveform::Sawtooth, 0.0), (Waveform::Square, 0.0), (Waveform::Square, 0.5)] {
                let at = |phase: f64| {
                    let mut osc = digital(wave, 55.0);
                    osc.set_model(circuit);
                    // one unit without drift, so that it lands where it is sent
                    (osc.hz_offset, osc.drift_walk_scale, osc.duty_error) = (0.0, 0.0, 0.0);
                    osc.phase = (phase - dt).rem_euclid(1.0);
                    osc.next_sample(0.0, 1.0, 0.5)
                };
                let (on, middle) = (at(edge), 0.5 * (at(edge - 2.0 * dt) + at(edge + 2.0 * dt)));
                assert!((on - middle).abs() < 0.02, "{circuit:?} {wave:?} at {edge}: {on} V, not {middle}");
            }
        }
    }

    /// The corners of the Moog sine lie where they are rounded, on every
    /// unit: that is where its diodes start to take something away.
    #[test]
    fn the_diode_knees_are_where_they_are_rounded() {
        for skew in [-0.03f32, -0.01, 0.0, 0.02, 0.03] {
            let mut osc = digital(Waveform::Sine, 440.0);
            osc.set_model(CircuitModel::Moog);
            osc.skew = skew;
            for at in diode_knees(skew) {
                let bent = osc.fold_triangle(Oscillator::triangle(at));
                let crest = (bent * (1.5 - 0.5 * bent * bent)).abs();
                assert!((crest - DIODE_KNEE - skew).abs() < 1e-5, "skew {skew}, {at} of a cycle: {crest}");
            }
        }
    }

    /// What is kept is what would come out fresh, whichever setting changed
    /// last.
    #[test]
    fn what_is_settled_follows_the_settings() {
        let mut osc = Oscillator::new(48000.0, 440.0, 9);
        let changes: [(&str, fn(&mut Oscillator)); 10] = [
            ("new", |_| ()),
            ("triangle", |o| o.set_waveform(Waveform::Triangle)),
            ("ARP triangle", |o| o.set_model(CircuitModel::Arp)),
            ("ARP mix", |o| o.set_mix([0.7, 0.0, 0.4, 0.0])),
            ("Moog mix", |o| o.set_model(CircuitModel::Moog)),
            ("a pulse alone in the mixer", |o| o.set_mix([0.0, 0.9, 0.0, 0.0])),
            ("a quieter pulse and a sine", |o| o.set_mix([0.0, 0.3, 0.0, 0.3])),
            ("mixer off", |o| o.set_mix([0.0; 4])),
            ("pulse", |o| o.set_waveform(Waveform::Square)),
            ("digital pulse", |o| o.set_model(CircuitModel::Digital)),
        ];
        for (name, change) in changes {
            change(&mut osc);
            let kept = osc.settled;
            osc.settle();
            assert_eq!(kept, osc.settled, "{name}");
            for (t, high) in [(0.0, true), (0.2, true), (0.6, false), (1.0, false)] {
                assert_eq!(osc.output(t, high), osc.convert(t, high), "{name}: {t} of a cycle");
                let (from, to) = ((t, high), (0.0, true));
                let [.., triangle, sine] = osc.settled.sounds;
                let turn = if triangle || sine { osc.turn(from, to) } else { 0.0 };
                assert_eq!(osc.reset(t, high), (osc.jump(from, to), turn), "{name}: a reset at {t} of a cycle");
            }
        }
    }

    /// A song sets every knob again at each step of a lane; only a change is
    /// work.
    #[test]
    fn a_setting_that_stays_is_not_worked_out_again() {
        let mut osc = Oscillator::new(48000.0, 440.0, 9);
        let set = |osc: &mut Oscillator| {
            osc.set_model(CircuitModel::Arp);
            osc.set_waveform(Waveform::Triangle);
            osc.set_mix([0.7, 0.0, 0.4, 0.0]);
        };
        set(&mut osc);
        // (`settle` would forget this)
        osc.fall = (0.5, 1.0);
        set(&mut osc);
        assert_eq!(osc.fall, (0.5, 1.0));
    }

    /// Where the pulse falls, the output jumps as far as the width, the mix
    /// and the circuit of this very sample say.
    #[test]
    fn the_fall_follows_the_width() {
        let mut osc = Oscillator::new(48000.0, 440.0, 9);
        for model in [CircuitModel::Moog, CircuitModel::Arp] {
            osc.set_model(model);
            for mix in [[0.0, 0.7, 0.0, 0.0], [0.6, 0.7, 0.0, 0.0], [0.0, 0.7, 0.9, 0.4]] {
                osc.set_mix(mix);
                for width in [0.3, 0.3, 0.4, 0.8] {
                    osc.duty = width;
                    let fresh = osc.jump((width, true), (width, false));
                    assert_eq!(osc.fall_jump(), fresh, "{model:?} {mix:?}, width {width}");
                }
            }
        }
    }

    /// `step` only asks for corners where one is near. It misses none, and on
    /// low notes it seldom asks.
    #[test]
    fn no_corner_is_passed_by() {
        for unit in 0..20 {
            for wave in [Waveform::Triangle, Waveform::Sine] {
                let mut osc = Oscillator::new(48000.0, 440.0, unit);
                osc.set_model(CircuitModel::Moog);
                osc.set_waveform(wave);
                for dt in [0.0005, 0.005, 0.05, 0.2, 0.5] {
                    let mut asked = 0;
                    for t in (0..=4000).map(|k| k as f32 / 4000.0) {
                        let (near, round) = (osc.near_a_corner(t, dt), osc.corners(t, dt));
                        assert!(near || round == 0.0, "unit {unit}, {wave:?}, {dt} a sample: {round} V missing at {t}");
                        asked += near as u32;
                    }
                    assert!(dt > 0.01 || asked < 500, "unit {unit}, {wave:?}, {dt} a sample: asked {asked} times");
                }
            }
        }
    }

    /// In FM an edge or a corner only touches the sample before it and the
    /// one after.
    #[test]
    fn in_fm_edges_and_corners_are_rounded_over_one_sample() {
        for wave in [Waveform::Sawtooth, Waveform::Square, Waveform::Triangle] {
            for (in_fm, reach) in [(true, 1.0), (false, 2.0)] {
                let mut osc = digital(wave, 1000.7);
                osc.set_in_fm(in_fm);
                let (dt, mut furthest) = (1000.7 / 48000.0, 0.0f32);
                for _ in 0..4800 {
                    let y = osc.step(0.0, 1.0, 0.5, true, Sub::Unused);
                    let t = osc.phase as f32;
                    if (y - osc.convert(t, t < osc.duty)).abs() > 1e-4 {
                        let from_half = if wave == Waveform::Sawtooth { 1.0 } else { (t - 0.5).abs() };
                        furthest = furthest.max(t.min(1.0 - t).min(from_half) / dt);
                    }
                }
                assert!(furthest < reach && furthest > reach - 0.4, "{wave:?}, FM {in_fm}: {furthest} samples away");
            }
        }
    }

    /// What FM gets under hard sync is what is handed out one step later.
    #[test]
    fn in_fm_one_late_is_the_next_sample_handed_out() {
        for wave in [Waveform::Sawtooth, Waveform::Square, Waveform::Triangle] {
            let mut master = digital(Waveform::Sawtooth, 3000.3);
            let mut slave = digital(wave, 3000.3 * 1.498);
            slave.set_in_fm(true);
            slave.hold(0.5);
            let mut early = None;
            for n in 0..4800 {
                master.next_sample(0.0, 1.0, 0.5);
                let y = slave.step_synced(0.0, 1.0, 0.5, master.wrap_frac(), true);
                assert!(early.is_none_or(|early| early == y), "{wave:?}, sample {n}: {early:?} V early, then {y} V");
                early = Some(slave.one_late());
            }
        }
    }

    /// `step` leaves out the jumps of waves that have none: they are zero,
    /// not just small.
    #[test]
    fn a_wave_without_an_edge_does_not_jump() {
        for model in [CircuitModel::Moog, CircuitModel::Arp, CircuitModel::Digital] {
            for wave in [Waveform::Sawtooth, Waveform::Square, Waveform::Triangle, Waveform::Sine] {
                for mix in [[0.0; 4], [0.7, 0.0, 0.4, 0.9], [0.0, 0.6, 0.0, 0.3], [0.0, 0.0, 0.8, 0.5]] {
                    for hz in [55.0, 1318.5, 9000.0] {
                        let mut osc = Oscillator::new(48000.0, hz, 9);
                        osc.set_model(model);
                        osc.set_waveform(wave);
                        osc.set_mix(mix);
                        let wrap = osc.jump((1.0, false), (0.0, true));
                        let fall = osc.jump((0.37, true), (0.37, false));
                        let [saw, pulse, ..] = osc.settled.sounds;
                        assert_eq!(wrap != 0.0, saw || pulse, "{model:?} {wave:?} {mix:?} {hz} Hz, wrap: {wrap} V");
                        assert_eq!(fall != 0.0, pulse, "{model:?} {wave:?} {mix:?} {hz} Hz, fall: {fall} V");
                    }
                }
            }
        }
    }

    /// Under hard sync every edge is rounded on both its sides and at its
    /// own height, and an edge that a reset prevented isn't rounded at all.
    /// Next to a whole ratio the two meet: there the ramp is reset just
    /// before or just after it wraps.
    #[test]
    fn hard_sync_rounds_every_edge_on_both_sides() {
        for (wave, ratio, limits) in [
            (Waveform::Sawtooth, 1.0005, [37.0, 34.5, 30.5, 25.5]),
            (Waveform::Sawtooth, 1.498, [35.5, 32.5, 28.0, 22.0]),
            (Waveform::Sawtooth, 2.002, [33.0, 30.5, 25.5, 19.0]),
            (Waveform::Square, 1.0005, [39.0, 37.5, 35.0, 32.5]),
            (Waveform::Square, 1.498, [37.5, 37.0, 34.5, 33.0]),
            (Waveform::Square, 2.747, [32.5, 30.0, 29.0, 26.0]),
            (Waveform::Triangle, 1.498, [37.0, 34.5, 31.0, 25.5]),
            (Waveform::Sine, 1.498, [38.5, 36.0, 32.0, 25.5]),
        ] {
            for (cycles, limit) in FOLD_CYCLES.into_iter().zip(limits) {
                let hz = 48000.0 * cycles as f32 / FOLD_N as f32;
                let mut master = digital(Waveform::Sawtooth, hz);
                let mut slave = digital(wave, hz * ratio);
                slave.hold(0.5);
                let db = folded_db(
                    || {
                        master.next_sample(0.0, 1.0, 0.5);
                        slave.step_synced(0.0, 1.0, 0.5, master.wrap_frac(), true)
                    },
                    cycles,
                );
                assert!(db < -limit, "{wave:?} x{ratio}, {cycles} cycles: folded {db:.1} dB, limit -{limit}");
            }
        }
    }

    /// Whether a reset, a wrap or the pulse's fall comes just before a sample
    /// or just after it, the wave is the same, even while the width sweeps.
    #[test]
    fn a_synced_edge_does_not_care_which_side_of_a_sample_it_is_on() {
        let (step, on) = (523.25 / 48000.0, 40.0);
        for wave in [Waveform::Sawtooth, Waveform::Square, Waveform::Triangle, Waveform::Sine] {
            // where the two stand on sample 40: each time one edge is right there
            for (edge, master_at, slave_at) in [("reset", 1.0, 0.7), ("wrap", 0.5, 1.0), ("fall", 0.5, 0.5)] {
                let run = |tip: f64| -> Vec<f32> {
                    let width = |n: i32| 0.5 + 0.01 * (n - 40) as f32;
                    let mut master = digital(Waveform::Sawtooth, 523.25);
                    let mut slave = digital(wave, 523.25 * 1.5);
                    slave.duty_error = 0.0;
                    master.reset_phase(master_at - on * step + tip);
                    slave.reset_phase(slave_at - on * 1.5 * step + tip);
                    slave.hold(width(0));
                    (1..60)
                        .map(|n| {
                            master.next_sample(0.0, 1.0, 0.5);
                            slave.step_synced(0.0, 1.0, width(n), master.wrap_frac(), true)
                        })
                        .collect()
                };
                let most = run(-1e-6).iter().zip(run(1e-6)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                assert!(most < 0.02, "{wave:?}, {edge}: from one side of a sample to the other it jumps by {most} V");
            }
        }
    }

    /// Whatever has blown up elsewhere, the walk between two samples ends,
    /// and the core comes back.
    #[test]
    fn a_synced_step_always_ends() {
        let mut slave = digital(Waveform::Sawtooth, 700.0);
        slave.hold(0.5);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            slave.step_synced(0.0, 1.0, 0.5, Some(bad), true);
            slave.step_synced(0.0, bad, 0.5, Some(0.5), true);
        }
        slave.phase = f64::NAN;
        slave.step_synced(0.0, 1.0, 0.5, None, true);
        slave.step_synced(0.0, 1.0, 0.5, Some(0.5), true);
        slave.step_synced(0.0, 1.0, 0.5, None, true);
        slave.step_synced(0.0, 1.0, 0.5, None, true);
        assert!(slave.step_synced(0.0, 1.0, 0.5, None, true).is_finite());
    }

    /// The derived sine is a rounded triangle, not sin(): it must carry a
    /// few percent of harmonic residue.
    #[test]
    fn sine_is_imperfect() {
        let sr = 44100.0;
        let freq = 441.0; // exactly 100 samples per period
        let mut osc = Oscillator::new(sr, freq, 7);
        osc.set_waveform(Waveform::Sine);
        // Collect one steady period and correlate against a pure sinusoid
        let mut samples = Vec::new();
        for _ in 0..4410 {
            samples.push(osc.next_sample(0.0, 1.0, 0.5));
        }
        let period = &samples[4310..4410];
        // Fundamental amplitude via DFT bin
        let n = period.len() as f32;
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (k, &s) in period.iter().enumerate() {
            let a = std::f32::consts::TAU * k as f32 / n;
            re += s * a.cos();
            im += s * a.sin();
        }
        let fundamental = 2.0 * (re * re + im * im).sqrt() / n;
        let total_rms = (period.iter().map(|s| s * s).sum::<f32>() / n).sqrt();
        let fund_rms = fundamental / std::f32::consts::SQRT_2;
        let residue = (total_rms * total_rms - fund_rms * fund_rms)
            .max(0.0)
            .sqrt();
        let thd = residue / fund_rms;
        assert!(
            thd > 0.005 && thd < 0.12,
            "transistor sine should have a few percent THD, got {thd}"
        );
    }

    /// The sub square runs at exactly half the core frequency and never
    /// drifts against it (shared phase increment).
    #[test]
    fn sub_is_locked_one_octave_down() {
        let sr = 44100.0;
        let mut osc = Oscillator::new(sr, 441.0, 5);
        osc.set_waveform(Waveform::Sawtooth);
        let mut core_wraps = 0;
        let mut sub_rises = 0;
        let mut prev_sub = 0.0f32;
        for _ in 0..44100 {
            osc.next_sample(0.0, 1.0, 0.5);
            // Core wrap: reported exactly by the core itself
            if osc.wrap_frac().is_some() {
                core_wraps += 1;
            }
            let sub = osc.sub();
            if prev_sub < 0.0 && sub > 0.0 {
                sub_rises += 1;
            }
            prev_sub = sub;
        }
        // 441 Hz core; the sub must sit at 220.5 Hz -> ~220 rising edges
        // in one second
        assert!((430..=452).contains(&core_wraps), "core wraps {core_wraps}");
        assert!(
            (210..=231).contains(&sub_rises),
            "sub should run at ~220 Hz: got {sub_rises} rises"
        );
    }

    /// 4027-1 converter boards normalize every waveform to ~10 V p-p
    /// (2600 service manual 2.3.1-2.3.2); the pulse is positive-going
    /// only, 0..+10 V. The Moog levels stay on the unequal 901B alignment
    /// ratios, so the two circuits load the filter differently.
    #[test]
    fn arp_waveforms_all_sit_at_ten_volts_pp() {
        let sr = 96000.0;
        for wf in [
            Waveform::Sawtooth,
            Waveform::Square,
            Waveform::Triangle,
            Waveform::Sine,
        ] {
            let mut osc = Oscillator::new(sr, 220.0, 5);
            osc.set_model(CircuitModel::Arp);
            osc.set_waveform(wf);
            let mut samples: Vec<f32> = (0..(sr as usize))
                .map(|_| osc.next_sample(0.0, 1.0, 0.5))
                .collect();
            samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
            // Rails read like a scope: percentiles ignore the bandlimited
            // edge ripple (which a real edge has too, above the trace)
            let lo = samples[(samples.len() as f32 * 0.05) as usize];
            let hi = samples[(samples.len() as f32 * 0.95) as usize];
            let pp = hi - lo;
            assert!(
                (8.4..=11.5).contains(&pp),
                "{wf:?} should be ~10 V p-p on the ARP converters, got {pp:.2}"
            );
            if wf == Waveform::Square {
                assert!(
                    lo > -0.6,
                    "ARP pulse is positive-going only (CR14), low rail {lo:.2}"
                );
            }
        }
    }

    /// The 901B's residual tuning error is additive in HERTZ (tracking
    /// resistors shift cycles regardless of control voltage), so a Moog
    /// bank's beat rate is roughly constant across the keyboard — and the
    /// trimmed 4027-1 shows far less of it.
    #[test]
    fn moog_tracking_error_is_additive_hertz() {
        let sr = 44100.0;
        let measure_offset = |model: CircuitModel, f0: f32, seed: u32| -> f32 {
            let mut osc = Oscillator::new(sr, f0, seed);
            osc.set_model(model);
            osc.set_waveform(Waveform::Sawtooth);
            // Time the first and last wraps to the sub-sample (wrap_frac
            // is the time since the wrap): a bare wrap count over 8 s
            // resolves only 0.125 Hz, coarser than the residue itself.
            let n = (8.0 * sr) as usize;
            let mut first: Option<f64> = None;
            let mut last = 0.0f64;
            let mut wraps = 0u32;
            for i in 0..n {
                osc.next_sample(0.0, 1.0, 0.5);
                if let Some(frac) = osc.wrap_frac() {
                    let t = (i as f64 - frac as f64) / sr as f64;
                    first.get_or_insert(t);
                    last = t;
                    wraps += 1;
                }
            }
            ((wraps - 1) as f64 / (last - first.unwrap())) as f32 - f0
        };
        let mut moog_low = 0.0f32;
        let mut moog_high = 0.0f32;
        let mut arp_low = 0.0f32;
        let seeds = [3u32, 17, 29, 41, 53, 67];
        for &s in &seeds {
            moog_low += measure_offset(CircuitModel::Moog, 55.0, s).abs();
            moog_high += measure_offset(CircuitModel::Moog, 880.0, s).abs();
            arp_low += measure_offset(CircuitModel::Arp, 55.0, s).abs();
        }
        let k = seeds.len() as f32;
        let (moog_low, moog_high, arp_low) = (moog_low / k, moog_high / k, arp_low / k);
        // Same Hz-scale error at both ends of the keyboard (not cents). A
        // serviced bank's residue is within +/-0.06 Hz, a mean magnitude
        // near 0.03 Hz; a cents-scale error would grow 16x from A1 to A5.
        assert!(
            moog_low > 0.01 && moog_high > 0.01 && moog_high < 4.0 * moog_low,
            "Moog offset should be Hz-additive: low {moog_low:.3} Hz, high {moog_high:.3} Hz"
        );
        assert!(
            arp_low < 0.5 * moog_low,
            "trimmed 4027-1 should sit much closer to true: arp {arp_low:.3} Hz vs moog {moog_low:.3} Hz"
        );
    }

    /// The source mixer draws every waveform from the ONE ramp core, so a
    /// mix equals the sum of the solo waveforms from identically seeded
    /// cores — phase-locked by construction, no beating second voice.
    #[test]
    fn source_mixer_is_phase_locked() {
        let sr = 48000.0;
        let run = |mix: [f32; 4]| -> Vec<f32> {
            let mut o = Oscillator::new(sr, 220.0, 5);
            o.set_mix(mix);
            (0..9600)
                .map(|_| o.next_sample(0.0, 1.0, 0.5))
                .collect()
        };
        // Low levels keep the output stage in its linear region
        let mixed = run([0.3, 0.2, 0.0, 0.0]);
        let saw = run([0.3, 0.0, 0.0, 0.0]);
        let pulse = run([0.0, 0.2, 0.0, 0.0]);
        let mut worst = 0.0f32;
        for i in 0..mixed.len() {
            worst = worst.max((mixed[i] - (saw[i] + pulse[i])).abs());
        }
        assert!(
            worst < 0.05,
            "mix must equal the sum of phase-locked components, worst diff {worst}"
        );
        // all-zero mix = classic selector behavior
        let sel = {
            let mut o = Oscillator::new(sr, 220.0, 5);
            o.set_waveform(Waveform::Sawtooth);
            (0..960)
                .map(|_| o.next_sample(0.0, 1.0, 0.5))
                .collect::<Vec<_>>()
        };
        let mix_off = {
            let mut o = Oscillator::new(sr, 220.0, 5);
            o.set_waveform(Waveform::Sawtooth);
            o.set_mix([0.0; 4]);
            (0..960)
                .map(|_| o.next_sample(0.0, 1.0, 0.5))
                .collect::<Vec<_>>()
        };
        assert_eq!(sel, mix_off);
    }

    /// A core that was silent for a while goes on exactly where one that was
    /// heard all along is: turning a level up must not depend on the past.
    /// Under hard sync too, which here comes on 500 samples into each
    /// thousand, once in the silence and once at its end.
    #[test]
    fn a_silent_core_keeps_up() {
        for model in [CircuitModel::Moog, CircuitModel::Arp, CircuitModel::Digital] {
            for wave in [Waveform::Sawtooth, Waveform::Square, Waveform::Triangle, Waveform::Sine] {
                // (a core that is synced has no sub)
                for (sub, synced) in [(Sub::Muted, false), (Sub::Unused, true)] {
                    let core = |hz, seed| {
                        let mut o = Oscillator::new(48000.0, hz, seed);
                        o.set_model(model);
                        o.set_waveform(wave);
                        o
                    };
                    // (the last pitch steps by more than a cycle a sample)
                    for hz in [55.0f32, 4186.0, 60000.0] {
                        let (mut master, mut heard, mut silent) = (core(0.7 * hz, 5), core(hz, 9), core(hz, 9));
                        for n in 0..6000 {
                            master.next_sample(0.0, 1.0, 0.5);
                            let (bend, width) = (1.0 + 0.1 * (n as f32 * 0.01).sin(), 0.5 + 0.3 * (n as f32 * 0.003).sin());
                            let step = |o: &mut Oscillator, wave: bool, sub: Sub| {
                                if !synced || n % 1000 < 500 {
                                    return o.step(1e-4, bend, width, wave, sub);
                                }
                                if n % 1000 == 500 {
                                    o.hold(width);
                                }
                                o.step_synced(1e-4, bend, width, master.wrap_frac(), wave)
                            };
                            let y = step(&mut heard, true, if synced { sub } else { Sub::Heard });
                            let up = n % 2000 >= 1500;
                            let s = if up && sub == Sub::Muted { Sub::Heard } else { sub };
                            let z = step(&mut silent, up, s);
                            assert_eq!(z.to_bits(), if up { y.to_bits() } else { 0 }, "{model:?} {wave:?} {hz} Hz, sample {n}");
                            assert_eq!(silent.last_hz(), heard.last_hz());
                            assert_eq!(silent.wrap_frac(), heard.wrap_frac());
                            if s == Sub::Heard {
                                assert_eq!(silent.sub().to_bits(), heard.sub().to_bits(), "the sub, {hz} Hz, sample {n}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// Hard sync locks the slave's periodicity to the master: with sync,
    /// the slave's waveform must repeat at the MASTER's period even though
    /// its own rate is a non-integer multiple.
    #[test]
    fn hard_sync_locks_to_master_period() {
        let sr = 44100.0;
        let f_master = 441.0; // exactly 100 samples per period
        let run = |use_sync: bool| -> f32 {
            let mut master = Oscillator::new(sr, f_master, 2);
            let mut slave = Oscillator::new(sr, f_master * 1.37, 9);
            master.set_waveform(Waveform::Sawtooth);
            slave.set_waveform(Waveform::Sawtooth);
            let mut out = Vec::with_capacity(8820);
            for _ in 0..8820 {
                master.next_sample(0.0, 1.0, 0.5);
                let s = if use_sync { master.wrap_frac() } else { None };
                out.push(slave.step_synced(0.0, 1.0, 0.5, s, true));
            }
            // Mismatch of the waveform against itself one master period on
            let period = 100usize;
            let mut err = 0.0f32;
            let mut norm = 1e-9f32;
            for n in 4410..(8820 - period) {
                err += (out[n] - out[n + period]).abs();
                norm += out[n].abs();
            }
            err / norm
        };
        let synced = run(true);
        let free = run(false);
        assert!(
            synced < 0.1,
            "synced slave should repeat at the master period, mismatch {synced}"
        );
        assert!(
            free > 0.3,
            "free-running slave at ratio 1.37 should not, mismatch {free}"
        );
    }

    /// PWM moves the DC operating point in both circuit models: the Moog
    /// pulse is bipolar-asymmetric (rail-limited), the ARP pulse is fully
    /// unipolar (rectified), so its mean IS the duty cycle.
    #[test]
    fn pulse_width_shifts_duty() {
        let measure = |width: f32, model: CircuitModel| -> f32 {
            let mut osc = Oscillator::new(44100.0, 441.0, 3);
            osc.set_waveform(Waveform::Square);
            osc.set_model(model);
            let mut sum = 0.0f32;
            let n = 44100;
            for _ in 0..n {
                sum += osc.next_sample(0.0, 1.0, width);
            }
            sum / n as f32
        };
        // Moog: mean crosses zero around center width
        let m_narrow = measure(0.2, CircuitModel::Moog);
        let m_wide = measure(0.8, CircuitModel::Moog);
        assert!(
            m_narrow < -0.4 && m_wide > 0.4,
            "Moog: {m_narrow}..{m_wide}"
        );
        // ARP: strictly positive, monotone in duty
        let a_narrow = measure(0.2, CircuitModel::Arp);
        let a_center = measure(0.5, CircuitModel::Arp);
        let a_wide = measure(0.8, CircuitModel::Arp);
        assert!(
            a_narrow > 0.0,
            "ARP pulse mean must be positive: {a_narrow}"
        );
        assert!(
            a_narrow < a_center && a_center < a_wide,
            "ARP mean must track duty: {a_narrow} < {a_center} < {a_wide}"
        );
    }

    /// A core pushed past the sample rate (exponential FM, a performance
    /// line CV, the top of the keyboard) advances more than a whole cycle
    /// per sample. Dropping only ONE cycle per wrap leaves a remainder
    /// that accumulates: within a second the phase has walked into the
    /// thousands, the naive ramp overflows the output stage and the core
    /// sits pinned at a rail — silent. It must keep running (aliased, but
    /// alive) instead.
    #[test]
    fn a_core_driven_above_the_sample_rate_keeps_oscillating() {
        let sr = 44100.0;
        let mut osc = Oscillator::new(sr, 60_000.0, 5); // ~1.36 cycles/sample
        osc.set_waveform(Waveform::Sawtooth);
        for _ in 0..(sr as usize) {
            assert!(osc.next_sample(0.0, 1.0, 0.5).is_finite());
            if let Some(f) = osc.wrap_frac() {
                assert!(
                    (0.0..=1.0).contains(&f),
                    "wrap fraction escaped the sample period: {f}"
                );
            }
        }
        let (mut hi, mut lo) = (f32::MIN, f32::MAX);
        for _ in 0..(sr as usize) {
            let y = osc.next_sample(0.0, 1.0, 0.5);
            hi = hi.max(y);
            lo = lo.min(y);
        }
        assert!(
            hi - lo > 2.0,
            "core went dead above the sample rate: swing {:.3} V",
            hi - lo
        );
    }

    /// In mixer mode every converter runs in parallel, so each needs its
    /// OWN hard-sync correction. Keying one shared correction off the
    /// (unused) selector meant a mixed pulse silently carried the
    /// sawtooth's rescaled blep, and the mix depended on a control that
    /// mixer mode ignores.
    #[test]
    fn source_mixer_sync_is_independent_of_the_selector() {
        let sr = 48000.0;
        let run = |sel: Waveform| -> Vec<f32> {
            let mut master = Oscillator::new(sr, 441.0, 2);
            let mut slave = Oscillator::new(sr, 441.0 * 1.37, 9);
            master.set_waveform(Waveform::Sawtooth);
            slave.set_waveform(sel);
            slave.set_mix([0.0, 1.0, 0.0, 0.0]); // the pulse converter alone
            (0..9600)
                .map(|_| {
                    master.next_sample(0.0, 1.0, 0.5);
                    slave.step_synced(0.0, 1.0, 0.5, master.wrap_frac(), true)
                })
                .collect()
        };
        assert_eq!(
            run(Waveform::Sawtooth),
            run(Waveform::Square),
            "mixer-mode sync must not depend on the waveform selector"
        );
    }
}
