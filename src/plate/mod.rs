// src/plate/mod.rs
//
//! `track NAME plate`: a square of metal, struck and bowed.
//!
//! The instrument is one free plate (ritz.rs solves it), kept as the
//! displacement of each of its modes. Everything that touches it does so at a
//! point: a force there drives a mode by the mode's shape there, so a strike
//! on a nodal line leaves that mode silent, a finger on one lets it sing, and
//! a pickup hears each mode by its shape under it. The plate is a thing, not
//! a note: strikes and bows land on metal that is already moving. That is
//! also what the film needs, whose sand runs on the same modes (export.rs
//! writes the shapes and how much each one rings).
//!
//! Per sample, for mode m of displacement q (in plate thicknesses):
//!
//!   q'' + 2 sigma q' + omega^2 q = phi_m(point) force - dV/dq
//!
//! The linear part is exact (the pole is placed, so no frequency warps). V is
//! the stretching energy of a plate bent by more than its thickness (von
//! Karman, ritz.rs `Coupling`): it raises the pitch while the plate is loud
//! and it couples every mode to every other, so a hard soft-beater blow, all
//! low modes at first, boils up into the treble over a tenth of a second or
//! more. That is a tam-tam's bloom, and nothing here is told to bloom. It is
//! stepped with a scalar auxiliary variable, psi = sqrt(2 V), after S.
//! Bilbao, M. Ducceschi and F. Zama ("Explicit exactly energy-conserving
//! methods for Hamiltonian systems"): psi moves with the plate, one rank-one
//! solve a sample, and the energy cannot grow by itself however hard it is
//! hit.
//!
//! The bow rubs with a falling friction curve, which feeds a vibration until
//! the plate moves about as fast as the hair. Real Chladni figures are bowed
//! by choosing: the bow goes where the wanted mode moves, a finger where it
//! does not. The player here does the same, for the mode nearest the note (or
//! the one `plt_mode` names).
//!
//! Fitted, not derived: the damping constants of each metal (shaped like
//! thermoelastic, internal and radiation losses, set to ring as long as such
//! plates are heard to), the mallets' contact times, and how the pickups
//! weigh high modes against low.

pub mod export;
mod kernel;
pub mod ritz;

use crate::oscillator::PROGRAM_V;
use crate::physical::Gate;
use crate::rng::Rng;
use crate::song::Param;
use kernel::{dot, listen, push, swing};
use ritz::{Kind, Lane, PlateModes, NU};
use std::f64::consts::PI;
use std::sync::Arc;

/// Plates a track can keep ringing at once: one with `root=`, one a pitch
/// without.
const PLATES: usize = 8;
/// The plate a bowed track plays when nothing says how big it is (C2).
const DEFAULT_ROOT_HZ: f64 = 65.406;
/// How far (semitones) a mode is filed to sit on a bowed note before the
/// note is given a plate of its own size instead.
const FILE_MAX: f64 = 2.6;

/// Volts on the bus per unit of output (see `Metal::radiation`).
const PLATE_V: f64 = 0.45 * PROGRAM_V as f64;
/// A full-velocity blow's momentum, in thicknesses times the fundamental's
/// angular frequency.
const BLOW: f64 = 1.1;
/// A full-velocity bow's speed, in the same units.
const BOW_SPEED: f64 = 1.8;
/// How much a plate at plt_bloom=1 stretches: a full blow bends it several
/// thicknesses, as a big thin tam-tam is bent.
const THIN: f64 = 6.0;
/// By what share of its energy leading psi back to sqrt(2 V) may make a plate
/// gain (see `Plate::given`). A plate that rings as it should needs
/// under a hundredth: the leading takes more than it gives.
const LENT: f64 = 0.02;
/// (lab only) PLATE_LAB=lent,back,late,keep: the leading's limit; how much of what it took it may give back on top; 1 for
/// the stretching that starts late; 1 if what it took isn't forgotten. `free`: no leading. `slow`: the housekeeping comes that many times later.
#[derive(Clone, Copy)]
pub struct Lab {
    pub lent: f64,
    pub back: f64,
    pub keep: bool,
    pub late: bool,
    pub free: bool,
    pub slow: usize,
    pub refused: u64,
}
impl Default for Lab {
    fn default() -> Self {
        static ENV: std::sync::OnceLock<(f64, f64, bool, bool)> = std::sync::OnceLock::new();
        let (lent, back, late, keep) = *ENV.get_or_init(|| {
            let v: Vec<f64> = std::env::var("PLATE_LAB").map_or(vec![LENT, 0.0, 0.0, 0.0], |v| v.split(',').map(|x| x.parse().unwrap()).collect());
            (v[0], v[1], v[2] > 0.0, v[3] > 0.0)
        });
        Lab { lent, back, keep, late, free: false, slow: 1, refused: 0 }
    }
}
/// Below this output (relative to a full blow's order of 1) a plate is still.
const STILL: f64 = 1e-6;

/// The metal: what each frequency loses, 1/s of amplitude.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Metal {
    Bronze,
    Steel,
    Brass,
    Glass,
}

impl Metal {
    pub const NAMES: &'static str = "bronze steel brass glass";

    pub fn from_name(s: &str) -> Option<Metal> {
        Some(match s {
            "bronze" => Metal::Bronze,
            "steel" => Metal::Steel,
            "brass" => Metal::Brass,
            "glass" => Metal::Glass,
            _ => return None,
        })
    }

    /// Losses at f Hz: (what is always there, what grows with frequency).
    ///  - a floor: the cord, the air's drag;
    ///  - thermoelastic: heat crossing the plate from its squeezed face to
    ///    its stretched one, flat above a relaxation frequency of a few Hz to
    ///    tens of Hz at these thicknesses;
    ///  - internal friction, in proportion to f;
    ///  - sound: weak while the plate's waves are slower than the air's (the
    ///    two faces cancel), full above the coincidence frequency.
    fn loss(self, f: f64) -> (f64, f64) {
        let (floor, thermo, relax, friction, sound, coincidence) = match self {
            Metal::Bronze => (0.07, 0.10, 20.0, 0.9e-4, 5.0, 9000.0),
            Metal::Steel => (0.06, 0.12, 6.0, 0.7e-4, 8.0, 12000.0),
            Metal::Brass => (0.09, 0.25, 50.0, 1.2e-4, 8.0, 11000.0),
            Metal::Glass => (0.60, 0.05, 2.0, 1.0e-3, 14.0, 6000.0),
        };
        let x2 = (f / coincidence).powi(2);
        let heat = thermo * f * f / (f * f + relax * relax);
        (floor + heat, PI * friction * f + sound * x2 / (1.0 + x2))
    }
}

/// What a song's track line asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct PlateSpec {
    pub metal: Metal,
    /// x side over y side
    pub aspect: f64,
    /// the plate's fundamental, Hz: one plate, whatever the notes say.
    /// Without it each struck note is a plate of that pitch.
    pub root: Option<f64>,
    /// how many modes, from the lowest
    pub modes: usize,
}

/// `automate`-able knobs, in song units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlateParams {
    /// 0 strike, 1 bow, 2 neither (only the excite input)
    pub excite: u8,
    /// where: across the plate, 0..1
    pub x: f64,
    pub y: f64,
    /// 0 a big soft beater .. 1 brass
    pub hard: f64,
    /// how hard the bow is pressed: how fast the mode takes hold
    pub force: f64,
    /// the bow's speed, times the note's velocity (automate it to swell)
    pub speed: f64,
    /// the mode a bowed note plays, 1 the lowest; 0 the one nearest the note
    pub mode: usize,
    /// 1 tunes that mode onto the note, 0 leaves the plate as it is
    pub tune: f64,
    /// 1: the bow finds the mode's antinode along the edge and the fingers
    /// its nodes; 0: they stay where they are put
    pub aim: bool,
    /// the fingers' damping, and where (below 0: where `aim` puts them)
    pub touch: f64,
    pub touch_x: f64,
    pub touch_y: f64,
    /// the stand's grip at the centre
    pub hold: f64,
    pub decay: f64,
    pub damp: f64,
    /// how thin the plate is: 0 never stretches, 1 a tam-tam
    pub bloom: f64,
    pub bright: f64,
    pub spread: f64,
    /// cents between the halves of a square's mode pairs
    pub split: f64,
    pub mute: f64,
}

impl Default for PlateParams {
    fn default() -> Self {
        PlateParams {
            excite: 0,
            x: 0.31,
            y: 0.22,
            hard: 0.35,
            force: 0.4,
            speed: 1.0,
            mode: 0,
            tune: 1.0,
            aim: true,
            touch: 0.2,
            touch_x: -1.0,
            touch_y: -1.0,
            hold: 0.1,
            decay: 1.0,
            damp: 1.0,
            bloom: 1.0,
            bright: 0.0,
            spread: 0.7,
            split: 2.0,
            mute: 0.0,
        }
    }
}

pub fn is_plate_param(p: Param) -> bool {
    matches!(
        p,
        Param::PltExcite
            | Param::PltX
            | Param::PltY
            | Param::PltHard
            | Param::PltForce
            | Param::PltSpeed
            | Param::PltMode
            | Param::PltTune
            | Param::PltAim
            | Param::PltTouch
            | Param::PltTouchX
            | Param::PltTouchY
            | Param::PltHold
            | Param::PltDecay
            | Param::PltDamp
            | Param::PltBloom
            | Param::PltBright
            | Param::PltSpread
            | Param::PltSplit
            | Param::PltMute
    )
}

/// Friction against slip, both relative to the bow's speed: grips at rest,
/// lets go as it slips.
fn friction(slip: f64) -> f64 {
    slip / (slip * slip + 9e-4).sqrt() * (0.22 + 0.78 / (1.0 + slip.abs() / 0.25))
}

/// How steeply it falls at the bow's own speed, where a still plate sits:
/// what feeds the vibration.
const FRICTION_FALL: f64 = 0.1248;

/// How much of the other modes' motion the bow follows. All of it, and on
/// some notes a neighbour takes the bow, as it does from a beginner's; a
/// player listens and corrects.
const DISTRACTION: f64 = 0.1;

/// How much of what is out of tune the player puts right at each hearing, 40
/// ms apart: more, and the plate and the player chase each other.
const EAR: f64 = 0.12;

/// A mallet on the plate.
struct Blow {
    shape: Vec<f64>,
    n: usize,
    len: usize,
    amp: f64,
}

/// A bow on the plate.
struct Bow {
    key: u8,
    held: bool,
    target: usize,
    /// the modes' shapes under the hair
    shape: Vec<f64>,
    /// ...and as the hair follows them
    feel: Vec<f64>,
    vel: f64,
    gate: f64,
    /// the pressure (per unit of bow speed) for the asked growth
    press: f64,
    /// the solve's compliance
    give: f64,
    grain: f64,
    /// its steady drag, which the stand takes: it moves nothing
    pull: f64,
    /// the sung pitch as heard: when the count began (samples), how many
    /// swings since; and as it should be
    heard: (f64, u32),
    want: f64,
    fingers: Vec<Arc<Vec<f64>>>,
}

/// One plate's state.
struct Plate {
    active: bool,
    age: u64,
    /// the fundamental, Hz, and where a bend takes it
    hz: f64,
    bend: Option<(f64, f64, f64, f64, f64)>, // from, octaves, x, step, power
    /// a mode filed onto a note: its frequency times this, on its way to that
    file: Vec<f64>,
    file_to: Vec<f64>,
    filing: bool,
    /// modes tuned onto a note: (mode, its file, how much it stiffens, what
    /// the player's ear adds)
    tuned: Vec<(usize, f64, f64, f64)>,
    /// notes holding it (the excite input's gate, the damper)
    keys: Vec<u8>,
    gate: f64,
    damper: f64,
    q: Vec<f64>,
    q1: Vec<f64>,
    b: Vec<f64>,
    a: Vec<f64>,
    d: Vec<f64>,
    /// output weights
    gl: Vec<f64>,
    gr: Vec<f64>,
    blows: Vec<Blow>,
    bows: Vec<Bow>,
    /// the shapes under the excite input, the pickups and a placed finger
    port: Arc<Vec<f64>>,
    ears: [Arc<Vec<f64>>; 2],
    finger: Option<Arc<Vec<f64>>>,
    // the stretching
    stretching: bool,
    psi: f64,
    last: f64,
    most: f64,
    /// the share of the energy that leading psi back has added, less what it
    /// took, and the energy (`kept`) that is a share of
    given: f64,
    whole: f64,
    /// for how many samples more a blow may bend the plate further
    watch: usize,
    p: Vec<Lane>,
    y: Vec<Lane>,
    grad: Vec<Lane>,
    /// how many modes are worth running: those below Nyquist
    live: usize,
    g: Vec<f64>,
    next: Vec<f64>,
    n: u64,
    dirty: bool,
    rng: Rng,
    /// what it gave last
    out: (f64, f64),
}

pub struct PlateInstrument {
    sr: f64,
    pub spec: PlateSpec,
    pub modes: Arc<PlateModes>,
    ratios: Vec<f64>,
    centre: Vec<f64>,
    pub p: PlateParams,
    /// the shapes last asked for, by place (`shape`)
    shapes: Vec<((f64, f64), Arc<Vec<f64>>)>,
    speed: f64,
    steps: (f64, f64),
    plates: Vec<Plate>,
    counter: u64,
    /// what plates taken for another pitch were ringing, dying away, and how
    /// fast
    cut: (f64, f64),
    fade: f64,
    pub lab: Lab,
}

impl Plate {
    fn new(m: usize, nl: usize, index: usize) -> Plate {
        let z = || vec![0.0f64; m];
        Plate {
            active: false,
            age: 0,
            hz: 1.0,
            bend: None,
            file: vec![1.0; m],
            file_to: vec![1.0; m],
            filing: false,
            tuned: Vec::new(),
            keys: Vec::new(),
            gate: 0.0,
            damper: 0.0,
            q: z(),
            q1: z(),
            b: z(),
            a: z(),
            d: z(),
            gl: z(),
            gr: z(),
            blows: Vec::new(),
            bows: Vec::new(),
            port: Default::default(),
            ears: Default::default(),
            finger: None,
            stretching: false,
            psi: 0.0,
            last: 0.0,
            most: 0.0,
            given: 0.0,
            whole: 0.0,
            watch: 0,
            p: vec![Lane([0.0; 16]); nl / 16],
            y: vec![Lane([0.0; 16]); nl / 16],
            grad: vec![Lane([0.0; 16]); nl / 16],
            live: m,
            g: z(),
            next: z(),
            n: 0,
            dirty: true,
            rng: Rng::new(crate::rng::seed(0x91a7e + index as u32)),
            out: (0.0, 0.0),
        }
    }

    /// The stretching energy of where the plate is, and its slope (left in
    /// `grad`, in the coupling's own coordinates). `c` is omega_0^2 6 (1 -
    /// nu^2) bloom^2.
    fn stretch(&mut self, modes: &PlateModes, c: f64) -> f64 {
        let k = &modes.coupling;
        for (p, mix) in self.p.iter_mut().zip(k.gather.chunks_exact(16)) {
            for (p, x) in p.0.iter_mut().zip(mix) {
                *p = x.w[0] * self.q[x.i[0] as usize] as f32 + x.w[1] * self.q[x.i[1] as usize] as f32;
            }
        }
        self.grad.iter_mut().for_each(|g| g.0 = [0.0; 16]);
        let st = k.class_start.map(|s| s / 16);
        let mut v = 0.0;
        for h in &k.stresses {
            self.y.iter_mut().for_each(|y| y.0 = [0.0; 16]);
            for b in &h.blocks {
                let (ra, rb) = (st[b.row]..st[b.row + 1], st[b.col]..st[b.col + 1]);
                let (pa, pb) = (&self.p[ra.clone()], &self.p[rb.clone()]);
                if b.row == b.col {
                    kernel::couple(b, pb, pa, &mut self.y[ra], None);
                } else {
                    // a block off the diagonal stands for its transpose too
                    let (lo, hi) = self.y.split_at_mut(rb.start);
                    kernel::couple(b, pb, pa, &mut lo[ra], Some(&mut hi[..rb.len()]));
                }
            }
            let t = kernel::weigh(&self.y, &self.p, (c / h.z) as f32, &mut self.grad) as f64;
            v += c * t * t / (4.0 * h.z);
        }
        v
    }

    /// `grad` over sqrt(2 V), in the modes' own order.
    fn slope(&mut self, modes: &PlateModes, root: f64) {
        let r = (1.0 / root) as f32;
        let grad = |i: u32| self.grad[i as usize / 16].0[i as usize % 16];
        for (g, x) in self.g.iter_mut().zip(&modes.coupling.scatter) {
            *g = (r * (x.w[0] * grad(x.i[0]) + x.w[1] * grad(x.i[1]))) as f64;
        }
    }

    /// Mode amplitudes: the size of each swing, from two samples of it.
    fn amplitude2(&self, m: usize) -> f64 {
        let c = self.b[m] / (2.0 * self.a[m].sqrt());
        let s2 = 1.0 - c * c;
        if self.a[m] == 0.0 || s2 <= 0.0 {
            return 0.0;
        }
        let (x, y) = (self.q[m], self.q1[m]);
        ((x * x + y * y - 2.0 * x * y * c) / s2).max(0.0)
    }

    /// What the stepping keeps, but for the losses: the swings as the samples
    /// show them, and psi. (Times the step squared; `energy` weighs a swing
    /// by its true speed instead.)
    fn kept(&self, k2: f64) -> f64 {
        let swings = (0..self.live).filter(|&m| self.a[m] > 0.0).map(|m| {
            let (x, y) = (self.q[m], self.q1[m]);
            x * x + y * y - x * y * self.b[m] / self.a[m].sqrt()
        });
        0.5 * (swings.sum::<f64>() + k2 * self.psi * self.psi)
    }
}

impl PlateInstrument {
    pub fn new(spec: &PlateSpec, sr: f32) -> Self {
        let modes = PlateModes::get(spec.aspect, spec.modes);
        modes.edge();
        let first = modes.modes[0].lambda;
        PlateInstrument {
            sr: sr as f64,
            spec: spec.clone(),
            ratios: modes.modes.iter().map(|m| m.lambda / first).collect(),
            centre: modes.at(0.5, 0.5),
            modes,
            p: PlateParams::default(),
            shapes: Vec::new(),
            speed: 1.0,
            steps: Gate::default().steps(sr as f64),
            plates: Vec::new(),
            counter: 0,
            cut: (0.0, 0.0),
            fade: (-1.0 / (0.004 * sr as f64)).exp(),
            lab: Lab::default(),
        }
    }

    pub fn set_gate(&mut self, gate: Gate) {
        self.steps = gate.steps(self.sr);
    }

    /// Set a knob; false when it is not a plate's.
    pub fn set_param(&mut self, param: Param, v: f32) -> bool {
        let v = v as f64;
        let p = &mut self.p;
        match param {
            Param::PltExcite => p.excite = v.round() as u8,
            Param::PltX => p.x = v,
            Param::PltY => p.y = v,
            Param::PltHard => p.hard = v,
            Param::PltForce => p.force = v,
            Param::PltSpeed => p.speed = v,
            Param::PltMode => p.mode = v.round() as usize,
            Param::PltTune => p.tune = v,
            Param::PltAim => p.aim = v >= 0.5,
            Param::PltTouch => p.touch = v,
            Param::PltTouchX => p.touch_x = v,
            Param::PltTouchY => p.touch_y = v,
            Param::PltHold => p.hold = v,
            Param::PltDecay => p.decay = v,
            Param::PltDamp => p.damp = v,
            Param::PltBloom => p.bloom = v,
            Param::PltBright => p.bright = v,
            Param::PltSpread => p.spread = v,
            Param::PltSplit => p.split = v,
            Param::PltMute => p.mute = v,
            _ => return false,
        }
        // (the rest is read when a note starts, or as it goes)
        if matches!(
            param,
            Param::PltX
                | Param::PltY
                | Param::PltTouch
                | Param::PltTouchX
                | Param::PltTouchY
                | Param::PltHold
                | Param::PltDecay
                | Param::PltDamp
                | Param::PltBright
                | Param::PltSpread
                | Param::PltSplit
        ) {
            for q in &mut self.plates {
                q.dirty = true;
            }
        }
        true
    }

    /// Every mode's shape at a point. Working it out takes as long as a few
    /// milliseconds of sound, and the same few points are asked for again and
    /// again: the pickups, the mallet's, the fingers'.
    fn shape(&mut self, x: f64, y: f64) -> Arc<Vec<f64>> {
        if let Some(i) = self.shapes.iter().position(|s| s.0 == (x, y)) {
            let s = self.shapes.remove(i);
            self.shapes.push(s);
        } else {
            if self.shapes.len() == 24 {
                self.shapes.remove(0);
            }
            self.shapes.push(((x, y), Arc::new(self.modes.at(x, y))));
        }
        self.shapes.last().unwrap().1.clone()
    }

    /// Mode m's frequency on a plate of fundamental hz.
    fn ratio(&self, m: usize) -> f64 {
        // a pair's halves sit either side of where the perfect square has
        // them, by an amount of its own (a plate is cut once, unevenly)
        let own = 0.6 + 0.8 * ((m / 2) as f64 * 0.618_034).fract();
        let half = self.p.split * own / 2400.0;
        let bend = match self.modes.modes[m].kind {
            Kind::Single(_) => 0.0,
            Kind::Sum => -half,
            Kind::Difference => half,
        };
        self.ratios[m] * bend.exp2()
    }

    /// What mode m loses at f Hz with nobody touching the plate, 1/s: the
    /// metal's losses and the stand's grip where the plate rests on it.
    fn loss(&self, m: usize, f: f64) -> f64 {
        let (still, grows) = self.spec.metal.loss(f);
        (still + self.p.damp * grows + 0.05 * self.p.hold * self.centre[m].powi(2)) / self.p.decay
    }

    /// Place every pole and weigh every output, for the knobs as they are.
    fn configure(&mut self, i: usize) {
        let p = self.p;
        // the pickups: one point with no spread, two parted by it
        let l = self.shape(0.37 - 0.22 * p.spread, 0.31);
        let r = self.shape(0.37 + 0.38 * p.spread, 0.31 + 0.1 * p.spread);
        let finger = (p.touch > 0.0 && p.touch_x >= 0.0 && p.touch_y >= 0.0)
            .then(|| self.shape(p.touch_x.min(1.0), p.touch_y.min(1.0)));
        self.plates[i].port = self.shape(p.x, p.y);
        self.plates[i].ears = [l, r];
        self.plates[i].finger = finger;
        self.plates[i].live = 0;
        for m in 0..self.modes.len() {
            if self.place(i, m) {
                self.plates[i].live = m + 1;
            }
        }
        let q = &mut self.plates[i];
        q.live = q.live.next_multiple_of(8).min(self.modes.len());
        for bow in &mut q.bows {
            bow.give = 0.5 / self.sr
                * bow.feel.iter().zip(bow.shape.iter()).zip(&q.d).map(|((f, s), d)| f * s * d).sum::<f64>();
        }
        q.dirty = false;
    }

    /// The same for one mode; false when it is too high to sound.
    fn place(&mut self, i: usize, m: usize) -> bool {
        let p = &self.p;
        let k = 1.0 / self.sr;
        let hz = self.plates[i].hz;
        let f = hz * self.ratio(m) * self.plates[i].file[m];
        let mut sigma = self.loss(m, f);
        let q = &mut self.plates[i];
        if !(f > 0.0 && f < 0.44 * self.sr) {
            for v in [&mut q.next, &mut q.q, &mut q.q1, &mut q.a, &mut q.b, &mut q.d, &mut q.gl, &mut q.gr] {
                v[m] = 0.0;
            }
            return false;
        }
        if let Some(s) = &q.finger {
            sigma += 15.0 * p.touch * s[m] * s[m];
        }
        for bow in &q.bows {
            for s in &bow.fingers {
                sigma += 15.0 * p.touch * s[m] * s[m];
            }
        }
        sigma += q.damper;
        let e = (-sigma * k).exp();
        q.a[m] = e * e;
        q.b[m] = 2.0 * e * (2.0 * PI * f * k).cos();
        q.d[m] = 0.5 * (1.0 + e * e);
        // What the air is given: a mode by its shape under the pickup (and a
        // little of the whole plate: a pickup is in the air, not on a point),
        // high ones a little more, as they shed sound better. Up to 1.5 kHz a
        // mode reaches both ears in step.
        let radiation = (f.max(60.0) / 400.0).powf(0.35 + p.bright) * PLATE_V / (2.0 * PI * hz) / (2.0 * k);
        let air = |s: f64| ((s * s + 0.6) / 1.6).sqrt().copysign(s) * radiation;
        q.gl[m] = air(q.ears[0][m]);
        q.gr[m] = air(q.ears[1][m]);
        if f < 1500.0 {
            q.gr[m] = q.gr[m].abs().copysign(q.gl[m]);
        }
        true
    }

    /// The plate of fundamental hz: the one ringing at that pitch, a free
    /// one, or the quietest (one just taken or just struck is still to be
    /// heard).
    fn plate(&mut self, hz: f64) -> usize {
        self.counter += 1;
        let same = |p: &Plate| p.active && (p.hz / hz).log2().abs() < 1e-4;
        let i = if let Some(i) = self.plates.iter().position(same) {
            i
        } else if let Some(i) = self.plates.iter().position(|p| !p.active) {
            i
        } else if self.plates.len() < PLATES {
            let c = &self.modes.coupling;
            self.plates.push(Plate::new(self.modes.len(), c.slots.len(), self.plates.len()));
            self.plates.len() - 1
        } else {
            let level = |p: &Plate| (0..self.modes.len().min(64)).map(|m| p.amplitude2(m) * self.ratios[m].powi(2)).sum::<f64>();
            (0..self.plates.len())
                .min_by(|&a, &b| {
                    let rank = |p: &Plate| (!p.keys.is_empty(), p.n == 0 || !p.blows.is_empty(), level(p));
                    rank(&self.plates[a]).partial_cmp(&rank(&self.plates[b])).unwrap()
                })
                .unwrap()
        };
        let p = &mut self.plates[i];
        if !same(p) {
            if p.active {
                let out = std::mem::take(&mut p.out);
                self.cut = (self.cut.0 + out.0, self.cut.1 + out.1);
            }
            p.active = true;
            p.hz = hz;
            for v in [&mut p.q, &mut p.q1] {
                v.iter_mut().for_each(|x| *x = 0.0);
            }
            for v in [&mut p.file, &mut p.file_to] {
                v.iter_mut().for_each(|x| *x = 1.0);
            }
            p.keys.clear();
            p.blows.clear();
            p.bows.clear();
            p.bend = None;
            p.filing = false;
            p.tuned.clear();
            p.stretching = false;
            p.gate = 0.0;
            p.n = 0;
        }
        p.damper = 0.0;
        p.age = self.counter;
        p.dirty = true;
        i
    }

    pub fn note_on(&mut self, key: u8, hz: f64, vel: f32) {
        let vel = vel.clamp(0.0, 1.0) as f64;
        if self.p.excite == 1 {
            return self.bow(key, hz, vel);
        }
        let i = self.plate(self.spec.root.unwrap_or(hz));
        self.plates[i].keys.retain(|k| *k != key);
        self.plates[i].keys.push(key);
        if self.p.excite != 0 || vel == 0.0 {
            return;
        }
        // A harder blow squashes the felt sooner: shorter, so brighter,
        // before the plate has had any say
        let hard = self.p.hard;
        let contact = 9e-3 * (0.12e-3 / 9e-3f64).powf(hard) * vel.max(0.05).powf(-0.2);
        let len = ((contact * self.sr).round() as usize).max(3);
        // the beater's head spans the finer modes and cannot drive them
        let head = 0.055 * (1.0 - 0.85 * hard);
        let shape = self
            .shape(self.p.x, self.p.y)
            .iter()
            .zip(&self.modes.modes)
            .map(|(s, m)| s * (-m.lambda * head * head / 4.0).exp())
            .collect();
        // a big soft beater is a heavy one
        let momentum = BLOW * (1.0 - 0.65 * hard) * vel.powf(1.5) * 2.0 * PI * self.plates[i].hz;
        // (it is bent the furthest a quarter of a swing after a short blow)
        let bends = len + (self.sr / (4.0 * self.plates[i].hz)) as usize;
        self.plates[i].watch = self.plates[i].watch.max(bends);
        self.plates[i].blows.push(Blow {
            shape,
            n: 0,
            len,
            // sin^2 over len samples has the area len / 2
            amp: momentum * self.sr / (0.5 * len as f64),
        });
    }

    /// Put the bow to the plate for a note.
    fn bow(&mut self, key: u8, hz: f64, vel: f64) {
        let p = self.p;
        let root = self.spec.root;
        let base = root.unwrap_or(DEFAULT_ROOT_HZ);
        let off = |m: usize| 12.0 * (hz / (base * self.ratios[m])).log2();
        let m = match p.mode {
            0 => (0..self.modes.len()).min_by(|&a, &b| off(a).abs().total_cmp(&off(b).abs())).unwrap(),
            n => (n - 1).min(self.modes.len() - 1),
        };
        // on the plate as it is, or with that mode filed onto the note, or
        // (too far to file) on a plate cut to the size that sings it
        let split = self.ratio(m) / self.ratios[m];
        let (i, file) = if p.mode != 0 && p.tune > 0.0 && (root.is_none() || off(m).abs() > FILE_MAX) {
            let note = hz / (self.ratios[m] * split);
            let i = self.plate(match root {
                Some(r) => r * (note / r).powf(p.tune),
                None => note,
            });
            (i, 1.0)
        } else {
            (self.plate(base), (hz / (base * self.ratios[m] * split)).powf(p.tune))
        };
        let (at, nodes) = if p.aim {
            self.modes.bowing(m, p.x, p.y)
        } else {
            ((p.x, p.y), Vec::new())
        };
        let shape = self.shape(at.0, at.1);
        // a mode with a node under the hair cannot be bowed there: the
        // pressure stops at what a real move would need
        let grip = shape[m].powi(2).max(0.3);
        let growth = 1.5 * 20f64.powf(p.force);
        let sigma = self.loss(m, self.plates[i].hz * self.ratios[m]);
        let press = 2.0 * (growth + sigma) / (grip * FRICTION_FALL);
        // The hair is a ribbon, the player's hand gives and the fingers sit on
        // the plate: the scratch of the friction, its harmonics, reaches the
        // other modes the more the harder the bow is pressed
        let rasp = 0.06 * 10f64.powf(p.force);
        let feel = (0..shape.len()).map(|j| shape[j] * if j == m { 1.0 } else { DISTRACTION }).collect();
        let shape = (0..shape.len()).map(|j| shape[j] * if j == m { 1.0 } else { rasp }).collect();
        let fingers = if p.touch > 0.0 && p.touch_x < 0.0 {
            nodes.iter().map(|&(x, y)| self.shape(x, y)).collect()
        } else {
            Vec::new()
        };
        let modes = self.modes.clone();
        let want = self.plates[i].hz * self.ratio(m) * file;
        let q = &mut self.plates[i];
        // How much this mode alone stiffens: V = c kappa q^4 / 4
        let kappa = {
            let kept = std::mem::replace(&mut q.q, vec![0.0; modes.len()]);
            q.q[m] = 1.0;
            let v = q.stretch(&modes, 1.0);
            q.q = kept;
            4.0 * v * p.tune
        };
        q.tuned.retain(|t| t.0 != m);
        q.tuned.push((m, file, kappa, 0.0));
        q.file_to[m] = file;
        if q.amplitude2(m) == 0.0 {
            q.file[m] = file;
        }
        q.filing = true;
        q.keys.retain(|k| *k != key);
        q.keys.push(key);
        // (a bow drawn again on its own mode keeps the hair's grip)
        let gate = q.bows.iter().find(|b| b.key == key && b.target == m).map_or(0.0, |b| b.gate);
        q.bows.retain(|b| b.key != key);
        q.bows.push(Bow {
            key,
            held: true,
            target: m,
            shape,
            feel,
            vel,
            gate,
            press,
            give: 0.0,
            grain: 0.0,
            pull: 0.0,
            heard: (0.0, 0),
            want,
            fingers,
        });
    }

    pub fn note_off(&mut self, key: u8) {
        for q in &mut self.plates {
            if !q.keys.contains(&key) {
                continue;
            }
            q.keys.retain(|k| *k != key);
            for b in q.bows.iter_mut().filter(|b| b.key == key) {
                b.held = false;
            }
            if q.keys.is_empty() && self.p.mute > 0.0 {
                q.damper = 40.0 * self.p.mute * self.p.mute;
                q.dirty = true;
            }
        }
    }

    pub fn bend(&mut self, key: u8, semitones: f32, seconds: f32, power: f32) {
        for q in self.plates.iter_mut().filter(|q| q.keys.contains(&key)) {
            let step = 1.0 / (seconds.max(1e-3) as f64 * self.sr);
            q.bend = Some((q.hz, semitones as f64 / 12.0, 0.0, step, power as f64));
        }
    }

    pub fn is_silent(&self) -> bool {
        self.plates.iter().all(|p| !p.active)
    }

    /// One stereo sample in volts. `input` is the excite track's audio over
    /// a note's level.
    pub fn render(&mut self, input: f64) -> (f32, f32) {
        self.speed += (self.p.speed - self.speed) * (1.0 - (-1.0 / (0.01 * self.sr)).exp());
        let (mut l, mut r) = self.cut;
        let gone = l.abs().max(r.abs()) < 1e-9;
        self.cut = if gone { (0.0, 0.0) } else { (l * self.fade, r * self.fade) };
        for i in 0..self.plates.len() {
            if self.plates[i].active {
                self.housekeeping(i);
                let (a, b) = self.step(i, input);
                if !(a.is_finite() && b.is_finite()) {
                    // (broken: free for the next note, and nothing of it gets out)
                    self.plates[i].active = false;
                    continue;
                }
                self.plates[i].out = (a, b);
                l += a;
                r += b;
            }
        }
        (l as f32, r as f32)
    }

    /// What does not need doing every sample.
    fn housekeeping(&mut self, i: usize) {
        let (sr, bloom, first) = (self.sr, self.p.bloom, self.modes.modes[0].lambda);
        let q = &mut self.plates[i];
        let n = q.n;
        q.n += 1;
        if n % 32 == 0 {
            // A loud mode stretches the plate and goes sharp: swinging by A it
            // moves at the root of omega^2 + 3 c kappa A^2 / 4. A tuned one is
            // bowed in tune: the player gives way by as much, and less as it
            // dies away. What that leaves out (a loud mode shakes its
            // neighbours, and they stiffen it too) the ear puts right (`step`)
            if q.stretching || q.filing {
                let c = 6.0 * (1.0 - NU * NU) * (THIN * bloom).powi(2);
                for t in 0..self.plates[i].tuned.len() {
                    let (m, file, kappa, ear) = self.plates[i].tuned[t];
                    let lambda = self.modes.modes[m].lambda;
                    let hz = self.plates[i].hz * self.ratio(m) * file;
                    let q = &mut self.plates[i];
                    // (its swing at the pitch it sings, not at its pole's)
                    let cos = (2.0 * PI * hz / sr).cos();
                    let (x, y) = (q.q[m], q.q1[m]);
                    let a2 = (x * x + y * y - 2.0 * x * y * cos) / (1.0 - cos * cos);
                    let stiff = 0.75 * c * kappa * a2 / (lambda * lambda);
                    q.file_to[m] = file * (1.0 - stiff.clamp(0.0, 0.6)).sqrt() * (1.0 + ear);
                    if !q.bows.iter().any(|b| b.target == m) {
                        // (let go, it settles back as the plate does)
                        q.tuned[t].3 *= 0.9995;
                    }
                }
                let q = &mut self.plates[i];
                q.filing |= !q.tuned.is_empty();
            }
            let q = &mut self.plates[i];
            if q.filing {
                let k = 1.0 - (-32.0 / (0.015 * sr)).exp();
                q.filing = false;
                for m in 0..self.ratios.len() {
                    let q = &mut self.plates[i];
                    let (f, to) = (q.file[m], q.file_to[m]);
                    if f != to {
                        let next = f * (to / f).powf(k);
                        let there = (next / to - 1.0).abs() < 1e-7;
                        q.file[m] = if there { to } else { next };
                        q.filing |= !there;
                        self.place(i, m);
                    }
                }
            }
            let q = &mut self.plates[i];
            if let Some((from, oct, x, step, power)) = q.bend {
                let x = (x + 32.0 * step).min(1.0);
                let hz = from * (oct * x.powf(power)).exp2();
                // (the player hears the bend coming, and does not undo it)
                q.bows.iter_mut().for_each(|b| b.want *= hz / q.hz);
                q.hz = hz;
                q.bend = (x < 1.0).then_some((from, oct, x, step, power));
                q.dirty = true;
            }
            if q.bows.iter().any(|b| !b.held && b.gate <= 0.0) {
                q.bows.retain(|b| b.held || b.gate > 0.0);
                q.dirty = true;
            }
            if q.dirty {
                self.configure(i);
            }
        }
        // (a blow may stretch the plate within a few samples: noticed later, the
        // stretching would start with a jump, whose energy nobody struck)
        let q = &mut self.plates[i];
        let watched = q.watch > 0 && !q.stretching && bloom > 0.0 && !self.lab.late;
        q.watch = q.watch.saturating_sub(1);
        if n as usize % (64 * self.lab.slow) != 0 && !watched {
            return;
        }
        let modes = self.modes.clone();
        let q = &mut self.plates[i];
        let w1 = 2.0 * PI * q.hz;
        // the bending energy, over the fundamental's omega^2
        let bending: f64 = 0.5 * self.ratios.iter().zip(&q.q).map(|(r, q)| (r * q).powi(2)).sum::<f64>();
        if !q.stretching && bloom > 0.0 && bending > 1e-9 {
            // (stretching at a thousandth of the bending is worth some two
            // cents of pitch)
            let c = 6.0 * (1.0 - NU * NU) * (w1 * THIN * bloom / first).powi(2);
            let v = q.stretch(&modes, c);
            if v > 2e-3 * bending * w1 * w1 {
                q.stretching = true;
                q.psi = (2.0 * v).sqrt();
                q.last = 0.0; // (none yet)
                q.most = 2.0 * v;
                q.given = 0.0;
                q.whole = q.kept(1.0 / (sr * sr));
            }
        } else if q.stretching {
            // the most it has stretched lately: it passes through nothing
            // twice a swing
            q.stretching = bloom > 0.0 && 0.5 * q.most > 1e-3 * bending * w1 * w1;
            q.most *= 0.98;
            // (forgotten far slower than the plate rings out, or the gifts
            // would hold it up)
            if q.given > 0.0 || !self.lab.keep {
                q.given *= 0.9995;
            }
            q.whole = q.kept(1.0 / (sr * sr));
        }
        if n % 1024 == 0 && q.blows.is_empty() && q.bows.is_empty() {
            let moving = (0..self.ratios.len()).any(|m| q.amplitude2(m).sqrt() * self.ratios[m] > STILL);
            // (a plate held open for the excite input stays)
            if !moving && (q.keys.is_empty() || self.p.excite != 2) {
                q.active = false;
                q.q.iter_mut().for_each(|x| *x = 0.0);
                q.q1.iter_mut().for_each(|x| *x = 0.0);
            }
        }
    }

    #[inline]
    fn step(&mut self, i: usize, input: f64) -> (f64, f64) {
        let k = 1.0 / self.sr;
        let first = self.modes.modes[0].lambda;
        let (up, down) = self.steps;
        let modes = &self.modes;
        let q = &mut self.plates[i];
        let m = q.live;
        let w1 = 2.0 * PI * q.hz;
        // free motion
        swing(&mut q.next[..m], &q.b[..m], &q.q[..m], &q.a[..m], &q.q1[..m]);
        let k2 = k * k;
        if q.stretching && !q.blows.is_empty() && !self.lab.late {
            // (the energy is just coming in: see `given`)
            q.whole = q.kept(k2);
        }
        for blow in &mut q.blows {
            let s = (PI * (blow.n as f64 + 0.5) / blow.len as f64).sin();
            let f = k2 * blow.amp * s * s;
            push(&mut q.next[..m], f, &q.d, &blow.shape);
            blow.n += 1;
        }
        q.blows.retain(|b| b.n < b.len);
        if input != 0.0 || q.gate > 0.0 {
            q.gate = if q.keys.is_empty() { (q.gate - down).max(0.0) } else { (q.gate + up).min(1.0) };
            let f = k2 * input * q.gate * 25.0 * w1;
            push(&mut q.next[..m], f, &q.d, &q.port);
        }
        for bow in &mut q.bows {
            bow.gate = if bow.held { (bow.gate + up).min(1.0) } else { (bow.gate - down).max(0.0) };
            let hair = BOW_SPEED * w1 * bow.vel * bow.gate * self.speed;
            if hair <= 0.0 {
                bow.pull = 0.0;
                continue;
            }
            // (the player gives a spot that moves far a faster bow)
            let hair = hair * 0.4 * bow.shape[bow.target].abs().max(0.5);
            // rosin is granular
            bow.grain += 0.2 * (q.rng.bipolar() as f64 - bow.grain);
            let press = bow.press * hair * (1.0 + 0.25 * bow.grain);
            let free = (dot(&bow.feel[..m], &q.next[..m]) - dot(&bow.feel[..m], &q.q1[..m])) / (2.0 * k);
            // force = press mu((hair - v) / hair) with v = free + give force:
            // the two curves meet once between no friction and all of it
            let (mut lo, mut hi) = (-press, press);
            for _ in 0..24 {
                let f = 0.5 * (lo + hi);
                if press * friction(1.0 - (free + bow.give * f) / hair) > f {
                    lo = f;
                } else {
                    hi = f;
                }
            }
            let f = 0.5 * (lo + hi);
            // the pitch, by its swings through the middle, every 40 ms or so
            let (was, is) = (q.q1[bow.target], q.q[bow.target]);
            if q.stretching && was < 0.0 && is >= 0.0 {
                let at = q.n as f64 - is / (is - was);
                let (since, swings) = bow.heard;
                if swings > 0 && at - since < 0.04 * self.sr {
                    bow.heard.1 += 1;
                } else {
                    let flat = 1.0 - swings as f64 * self.sr / (at - since) / bow.want;
                    // (the first count, or one from before a gap, is no pitch)
                    if swings > 0 && flat.abs() < 0.1 {
                        if let Some(t) = q.tuned.iter_mut().find(|t| t.0 == bow.target) {
                            t.3 = (t.3 + EAR * flat).clamp(-0.1, 0.1);
                        }
                    }
                    bow.heard = (at, 1);
                }
            }
            bow.pull += (f - bow.pull) * 30.0 * k;
            push(&mut q.next[..m], k2 * (f - bow.pull), &q.d, &bow.shape);
        }
        if q.stretching {
            // (Every sample: a slope held for two, even carried on in a
            // straight line, lags the top modes and feeds them.)
            let c = 6.0 * (1.0 - NU * NU) * (w1 * THIN * self.p.bloom / first).powi(2);
            let v = q.stretch(modes, c);
            let root = (2.0 * v).sqrt() + 1e-9 * w1;
            q.slope(modes, root);
            // psi lives between samples; rounding and curvature let it creep
            // from sqrt(2 V), so it is led back gently. But a small plate hit
            // hard swings too fast for psi to follow: sqrt(2 V) stays above
            // it, and led after it without end psi fed the plate until it
            // burst. So the leading may take energy, and give only a little.
            if q.last > 0.0 && !self.lab.free {
                let led = q.psi + 0.02 * (0.5 * (root + q.last) - q.psi);
                let gift = 0.5 * k2 * (led * led - q.psi * q.psi) / q.whole;
                if gift <= 0.0 || q.given + gift < self.lab.lent {
                    q.psi = led;
                    q.given = (q.given + gift).max(-self.lab.back);
                } else {
                    self.lab.refused += 1;
                }
            }
            q.last = root;
            q.most = q.most.max(root * root);
            let g = &q.g[..m];
            let g_old = dot(g, &q.q1[..m]);
            push(&mut q.next[..m], -k2 * (q.psi - 0.25 * g_old), &q.d, g);
            let gg: f64 = g.chunks(8).zip(q.d.chunks(8)).map(|(g, d)| g.iter().zip(d).map(|(g, d)| g * g * d).sum::<f64>()).sum();
            let after = dot(g, &q.next[..m]) / (1.0 + 0.25 * k2 * gg);
            push(&mut q.next[..m], -0.25 * k2 * after, &q.d, g);
            q.psi += 0.5 * (after - g_old);
        }
        let out = listen(&q.next[..m], &q.q1[..m], &q.gl[..m], &q.gr[..m]);
        // q1 <- q <- next
        std::mem::swap(&mut q.q1, &mut q.q);
        std::mem::swap(&mut q.q, &mut q.next);
        out
    }

    /// The energy of all that moves, over a plate's mass, thickness squared
    /// and fundamental omega squared: motion, bending, stretching.
    #[cfg(test)]
    pub fn energy(&self) -> f64 {
        self.energy_parts().iter().sum()
    }

    pub fn energy_parts(&self) -> [f64; 2] {
        let mut e = [0.0; 2];
        for p in self.plates.iter().filter(|p| p.active) {
            let w1 = 2.0 * PI * p.hz;
            for m in 0..p.live {
                let w = 2.0 * PI * p.hz * self.ratio(m) * p.file[m] / w1;
                e[0] += 0.5 * p.amplitude2(m) * w * w;
            }
            if p.stretching {
                e[1] += 0.5 * (p.psi / w1).powi(2);
            }
        }
        e
    }

    /// How far each mode is swinging now, in plate thicknesses at its
    /// antinodes' scale (the shapes have a mean square of one), all the
    /// track's plates together.
    pub fn amplitudes(&self) -> Vec<f32> {
        (0..self.modes.len())
            .map(|m| {
                let sum = self.plates.iter().filter(|p| p.active).fold(0.0, |sum, p| sum + p.amplitude2(m));
                sum.sqrt() as f32
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate(root: f64) -> PlateInstrument {
        let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: Some(root), modes: ritz::PLATE_MODES };
        PlateInstrument::new(&spec, 48000.0)
    }

    fn run(p: &mut PlateInstrument, seconds: f64) {
        for _ in 0..(seconds * 48000.0) as usize {
            p.render(0.0);
        }
    }

    /// Struck on its nodal line, a mode stays silent; off it, it rings.
    #[test]
    fn a_blow_on_a_node_leaves_the_mode_silent() {
        let mut p = plate(110.0);
        p.p.bloom = 0.0; // (nothing but the blow may move it)
        (p.p.x, p.p.y) = (0.5, 0.2); // the first mode is x y: still on both axes
        p.note_on(45, 110.0, 0.8);
        run(&mut p, 0.1);
        let a = p.amplitudes();
        assert!(a[0] < 1e-9 * a[1], "{} against {}", a[0], a[1]);
        (p.p.x, p.p.y) = (0.2, 0.2);
        p.note_on(45, 110.0, 0.8);
        run(&mut p, 0.1);
        assert!(p.amplitudes()[0] > 0.05 * p.amplitudes()[2]);
    }

    /// A hard blow on a thin plate: the energy climbs into the treble and
    /// never grows.
    #[test]
    fn a_hard_blow_blooms_and_never_gains_energy() {
        let mut p = plate(55.0);
        p.p.hard = 0.2;
        p.note_on(33, 55.0, 1.0);
        run(&mut p, 0.02);
        let share = |p: &PlateInstrument| {
            let e: Vec<f64> = p.amplitudes().iter().zip(&p.ratios).map(|(a, r)| (*a as f64 * r).powi(2)).collect();
            e[60..].iter().sum::<f64>() / e.iter().sum::<f64>()
        };
        let (mut last, early) = (p.energy(), share(&p));
        for _ in 0..12 {
            run(&mut p, 0.025);
            let e = p.energy();
            assert!(e < 1.02 * last, "energy {} after {}", e, last);
            last = e;
        }
        let late = share(&p);
        assert!(late > 4.0 * early, "treble share {} then {}", early, late);
    }

    /// A small plate struck hard, whose stretching is faster than the
    /// samples: it rings on and dies away, and never gains by itself.
    #[test]
    fn a_hard_blow_on_a_small_plate_does_not_feed_itself() {
        let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: None, modes: ritz::PLATE_MODES };
        let blow = |sr: f32, key: u8, hard: f64, vel: f32, decay: f64| {
            let mut p = PlateInstrument::new(&spec, sr);
            p.p.hard = hard;
            p.p.decay = decay;
            p.note_on(key, semitones_up(key), vel);
            p
        };
        let kept = |p: &PlateInstrument| p.plates[0].kept(1.0 / (p.sr * p.sr));
        for (sr, key, hard, vel) in
            [(48000.0, 60, 0.5, 0.8), (48000.0, 66, 0.35, 0.8), (48000.0, 86, 0.65, 0.8), (48000.0, 60, 0.5, 1.0), (44100.0, 67, 0.35, 0.8)]
        {
            let mut p = blow(sr, key, hard, vel, 1.0);
            // (the blow is over, the stretching has begun)
            run(&mut p, 0.005);
            let mut least = kept(&p);
            for ms in 6..150 {
                run(&mut p, 0.001);
                let now = kept(&p);
                assert!(now > 0.0 && now < 1.05 * least, "{sr} Hz, key {key}, hard {hard}, {vel}, {ms} ms: {now:e} after {least:e}");
                least = least.min(now);
            }
        }
        // nor is one that rings for long held up by what it is given
        let mut p = blow(48000.0, 64, 0.5, 0.8, 10.0);
        run(&mut p, 0.2);
        let early = kept(&p);
        run(&mut p, 1.3);
        assert!(kept(&p) < 0.8 * early, "{:e} after {early:e}", kept(&p));
    }

    /// The mallet gives a plate its energy and the stretching adds none: soon
    /// after the blow the plate holds the work the mallet did, whether it
    /// stretches or not. Noticed up to 64 samples late, the stretching came on
    /// top, and a plate held up to 2.7 times what it was given.
    #[test]
    fn a_plate_holds_what_the_mallet_gave_it() {
        let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: None, modes: ritz::PLATE_MODES };
        let mut wrong = vec![];
        for (key, hard, bloom) in [(45, 0.35, 0.0), (45, 0.35, 1.0), (60, 0.5, 0.0), (60, 0.5, 1.0), (81, 0.8, 0.0), (81, 0.8, 1.0)] {
            let mut p = PlateInstrument::new(&spec, 48000.0);
            p.p.hard = hard;
            p.p.bloom = bloom;
            p.note_on(key, semitones_up(key), 0.8);
            let k2 = 1.0 / (p.sr * p.sr);
            let mut work = 0.0;
            while !p.plates[0].blows.is_empty() {
                let q = &p.plates[0];
                let blow = &q.blows[0];
                let s = (PI * (blow.n as f64 + 0.5) / blow.len as f64).sin();
                let (push, shape, old) = (k2 * blow.amp * s * s, blow.shape.clone(), q.q1.clone());
                p.render(0.0);
                let q = &p.plates[0];
                work += 0.5 * push * (0..q.live).map(|m| shape[m] * (q.q[m] - old[m])).sum::<f64>();
            }
            // (after a short blow the late start came only now)
            run(&mut p, 0.002);
            assert_eq!(p.plates[0].stretching, bloom > 0.0);
            let held = p.plates[0].kept(k2) / work;
            if !(0.93..1.03).contains(&held) {
                wrong.push(format!("key {key}, hard {hard}, bloom {bloom}: x{held:.3}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// (lab only) What the leading may give back of what it took: each blow at 48 and 44.1 kHz against the same blow at four
    /// times the rate, where psi can follow; and whether any note then grows by itself.
    #[test]
    fn the_look_at_what_is_owed() {
        // name, limit, back, no leading, what it took is not forgotten
        const WAYS: [(&str, f64, f64, bool, bool); 7] = [
            ("no leading", LENT, 0.0, true, false), ("0.02, as in 6829f952", LENT, 0.0, false, false), ("0.05", 0.05, 0.0, false, false),
            ("back 0.02", LENT, 0.02, false, true), ("back 0.05", LENT, 0.05, false, true), ("back 0.1", LENT, 0.1, false, true), ("back 0.05, forgotten", LENT, 0.05, false, false),
        ];
        let pitch = |key: u8| 440.0 * ((key as f64 - 69.0) / 12.0).exp2();
        let strike = |key: u8, hard: f64, decay: f64, vel: f32, modes: usize, sr: f32, lab: Lab| {
            let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: None, modes };
            let mut p = PlateInstrument::new(&spec, sr);
            p.lab = lab;
            p.p.hard = hard;
            p.p.decay = decay;
            p.note_on(key, pitch(key), vel);
            p
        };
        // (in units that don't depend on the rate)
        let kept = |p: &PlateInstrument| if p.plates[0].active { p.plates[0].kept(1.0 / (p.sr * p.sr)) * p.sr * p.sr } else { f64::NAN };
        // energy at 0.2 and 1.5 s, and what was refused
        let ring = |key, hard, decay, vel, modes, sr: usize, lab| {
            let mut p = strike(key, hard, decay, vel, modes, sr as f32, lab);
            (0..sr / 5).for_each(|_| { p.render(0.0); });
            let early = kept(&p);
            (0..sr / 10 * 13).for_each(|_| { p.render(0.0); });
            (early, kept(&p), p.lab.refused)
        };
        let threads = std::env::var("JOBS").ok().and_then(|v| v.parse().ok()).unwrap_or(4usize);
        let db = |x: f64| 10.0 * x.log10();
        let vels: Vec<f32> = (0..9).map(|i| 0.76 + 0.01 * i as f32).collect();
        for (late, rate) in [(true, 48000usize), (true, 44100), (false, 48000), (false, 44100)] {
            println!("OWED === {rate} Hz, {}", if late { "6829f952: the stretching starts late" } else { "99c2648e: with the mallet's repair" });
            for (key, hard, decay) in [(60u8, 0.5, 4.0), (64, 0.5, 10.0), (70, 0.5, 10.0), (76, 0.65, 10.0), (81, 0.65, 10.0), (88, 0.65, 10.0)] {
                let mut p = strike(key, hard, decay, 0.8, ritz::PLATE_MODES, rate as f32, Lab { late, ..Lab::default() });
                p.render(0.0);
                let modes = (0..p.plates[0].live).rev().find(|&m| p.plates[0].a[m] > 0.0).unwrap() + 1;
                // way 0 is the reference
                let jobs: Vec<(usize, f32)> = (0..=WAYS.len()).flat_map(|way| vels.iter().map(move |&v| (way, v))).collect();
                let next = std::sync::atomic::AtomicUsize::new(0);
                let got = std::sync::Mutex::new(vec![(0.0, 0.0, 0u64); jobs.len()]);
                std::thread::scope(|s| {
                    for _ in 0..threads {
                        s.spawn(|| loop {
                            let j = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(&(way, vel)) = jobs.get(j) else { break };
                            let r = if way == 0 {
                                ring(key, hard, decay, vel, modes, 4 * rate, Lab { late, slow: 4, lent: f64::INFINITY, ..Lab::default() })
                            } else {
                                let (_, lent, back, free, keep) = WAYS[way - 1];
                                ring(key, hard, decay, vel, modes, rate, Lab { late, lent, back, free, keep, ..Lab::default() })
                            };
                            got.lock().unwrap()[j] = r;
                        });
                    }
                });
                let got = got.into_inner().unwrap();
                let (truth, rest) = got.split_at(vels.len());
                let own: Vec<f64> = truth.iter().map(|r| db(r.1 / r.0)).collect();
                println!("OWED key {key} hard {hard} decay {decay}, {modes} modes: at four times the rate {:.1} dB from 0.2 to 1.5 s", own.iter().sum::<f64>() / own.len() as f64);
                let mut alone = 0.0;
                for (w, part) in rest.chunks(vels.len()).enumerate() {
                    let off: Vec<f64> = part.iter().zip(truth).map(|(r, t)| db(r.1 / t.1)).collect();
                    let early: f64 = part.iter().zip(truth).map(|(r, t)| db(r.0 / t.0)).sum::<f64>() / vels.len() as f64;
                    let mean = off.iter().sum::<f64>() / off.len() as f64;
                    if w == 0 {
                        alone = mean;
                    }
                    let (lo, hi) = off.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
                    let refused = part.iter().map(|r| r.2).sum::<u64>() / vels.len() as u64;
                    println!("OWED   {:22} at 0.2 s {early:+5.1} dB, at 1.5 s {mean:+5.1} dB ({lo:+.1} to {hi:+.1}) against four times the rate, {:+.1} dB of it through the leading; refused {refused}", WAYS[w].0, mean - alone);
                }
            }
            // does any note grow by itself?
            // (every way for 0.2 s; the ways to choose from for 1.5 s as well, since a debt builds up slowly)
            let short = WAYS.map(|w| (w, false)).into_iter();
            let long = WAYS.map(|w| (w, true)).into_iter().filter(|((_, _, back, free, keep), _)| !free && (*keep || *back == 0.0));
            for ((name, lent, back, free, keep), long) in short.chain(long) {
                let blows: Vec<(f64, f32)> = if long {
                    [0.35, 0.5, 0.65, 1.0].into_iter().flat_map(|h| [0.8f32, 1.0].map(|v| (h, v))).collect()
                } else {
                    [0.2, 0.35, 0.5, 0.65, 0.8, 1.0].into_iter().flat_map(|h| [0.5f32, 0.8, 1.0].map(|v| (h, v))).collect()
                };
                let notes: Vec<(u8, f64, f32)> = blows.into_iter().flat_map(|(h, v)| [33u8, 45, 54].into_iter().chain((60..=108).step_by(2)).map(move |k| (k, h, v))).collect();
                let blocks = if long { 1125 } else { 150 };
                let next = std::sync::atomic::AtomicUsize::new(0);
                let grew = std::sync::Mutex::new(vec![]);
                std::thread::scope(|s| {
                    for _ in 0..threads {
                        s.spawn(|| loop {
                            let j = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(&(key, hard, vel)) = notes.get(j) else { break };
                            let mut p = strike(key, hard, if long { 10.0 } else { 1.0 }, vel, ritz::PLATE_MODES, rate as f32, Lab { late, lent, back, free, keep, ..Lab::default() });
                            while p.plates[0].active && !p.plates[0].blows.is_empty() {
                                p.render(0.0);
                            }
                            (0..240).for_each(|_| { p.render(0.0); });
                            let (mut least, mut most) = (kept(&p), 1.0f64);
                            for _ in 0..blocks {
                                (0..64).for_each(|_| { p.render(0.0); });
                                let now = kept(&p);
                                most = if now.is_nan() { f64::INFINITY } else { most.max(now / least) };
                                least = least.min(now);
                            }
                            grew.lock().unwrap().push((most, key, hard, vel));
                        });
                    }
                });
                let mut grew = grew.into_inner().unwrap();
                grew.sort_by(|a, b| b.0.total_cmp(&a.0));
                println!(
                    "OWED GROW over {} s, {name}: of {} notes {} broke, {} grew by over 5 %; the most: {}", if long { 1.5 } else { 0.2 }, grew.len(), grew.iter().filter(|g| g.0.is_infinite()).count(),
                    grew.iter().filter(|g| g.0 > 1.05).count(), grew.iter().take(3).map(|g| format!("key {} at {}, velocity {}, x{:.3}", g.1, g.2, g.3, g.0)).collect::<Vec<_>>().join(", ")
                );
            }
        }
    }

    /// Eight plates, a semitone apart, struck softly and all still ringing.
    fn eight_plates() -> PlateInstrument {
        let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: None, modes: 32 };
        let mut p = PlateInstrument::new(&spec, 48000.0);
        (p.p.hard, p.p.bloom) = (0.0, 0.0);
        for key in 45..53 {
            p.note_on(key, semitones_up(key), 0.8);
            p.note_off(key);
        }
        run(&mut p, 0.1);
        p
    }

    fn semitones_up(key: u8) -> f64 {
        110.0 * ((key - 45) as f64 / 12.0).exp2()
    }

    /// A ninth pitch takes one of a track's eight plates, however few modes
    /// `modes=` leaves them.
    #[test]
    fn a_ninth_pitch_takes_a_plate_of_few_modes() {
        let mut p = eight_plates();
        p.note_on(53, semitones_up(53), 0.8);
        assert!(p.plates.len() == PLATES && p.plates.iter().any(|q| q.hz == semitones_up(53)));
    }

    /// Eight keys held, and two more pressed at once: the second takes another
    /// plate, not the one the first has just been given.
    #[test]
    fn two_new_pitches_at_once_are_both_heard() {
        for excite in [0, 1] {
            let mut p = eight_plates();
            for key in 45..53 {
                p.note_on(key, semitones_up(key), 0.0); // (held, not struck again)
            }
            (p.p.excite, p.p.mode) = (excite, 1);
            for key in [53, 54] {
                p.note_on(key, semitones_up(key), 0.8);
            }
            for key in [53, 54] {
                assert!(p.plates.iter().any(|q| q.keys == [key]), "key {key}, excite {excite}");
            }
        }
    }

    /// Eight keys held, one of them struck again and a new one pressed in the
    /// same moment: the new pitch does not take the plate of the blow.
    #[test]
    fn a_new_pitch_leaves_the_blow_beside_it_alone() {
        for again in 45..53 {
            let mut p = eight_plates();
            for key in 45..53 {
                p.note_on(key, semitones_up(key), 0.0); // (held, not struck again)
            }
            p.note_on(again, semitones_up(again), 0.8);
            p.note_on(53, semitones_up(53), 0.8);
            let struck = |key: u8| p.plates.iter().any(|q| q.keys == [key] && !q.blows.is_empty());
            assert!(struck(again) && struck(53), "{again} was struck again");
        }
    }

    /// A plate whose sound is no longer a number stops there: nothing of it
    /// gets out, and the next note has a whole one.
    #[test]
    fn a_broken_plate_falls_silent() {
        let mut p = eight_plates();
        p.plates[3].q.fill(f64::NAN);
        let (l, r) = p.render(0.0);
        assert!(l.is_finite() && r.is_finite());
        p.note_on(53, semitones_up(53), 0.8);
        assert_eq!((p.plates.len(), p.plates[3].hz), (PLATES, semitones_up(53)));
        run(&mut p, 0.1);
        assert!(p.energy().is_finite() && p.plates[3].amplitude2(0) > 0.0);
    }

    /// The plate it takes was ringing. That dies away in a few milliseconds:
    /// stopped dead, it clicks.
    #[test]
    fn a_plate_taken_while_it_rings_does_not_click() {
        // the largest step from one sample to the next
        let step = |p: &mut PlateInstrument, was: &mut f32, frames: usize| {
            (0..frames).fold(0.0f32, |most, _| {
                let l = p.render(0.0).0;
                let step = (l - *was).abs();
                *was = l;
                most.max(step)
            })
        };
        // (taken at eight moments of its swing: some are near its middle)
        for later in 0..8 {
            let mut p = eight_plates();
            let mut was = 0.0;
            step(&mut p, &mut was, 1 + 30 * later);
            let before = step(&mut p, &mut was, 960);
            // (takes two plates at once, strikes nothing)
            for key in [53, 54] {
                p.note_on(key, semitones_up(key), 0.0);
                p.note_off(key);
            }
            let after = step(&mut p, &mut was, 480);
            assert!(after < 1.5 * before, "a step of {after} after {before}");
        }
    }

    /// The bow makes its mode sing, that one, from nothing, on the note.
    #[test]
    fn the_bow_locks_onto_the_mode_it_is_given() {
        let mut p = plate(17.0);
        p.p.excite = 1;
        p.p.mode = 49;
        p.set_gate(Gate { attack: 0.3, release: 0.1 });
        p.note_on(74, 587.33, 0.5);
        run(&mut p, 0.1);
        let start = p.amplitudes()[48];
        run(&mut p, 2.4);
        let a = p.amplitudes();
        let e = |m: usize| (a[m] as f64 * p.ratios[m]).powi(2);
        let all: f64 = (0..a.len()).map(e).sum();
        assert!(e(48) / all > 0.8, "share {}", e(48) / all);
        assert!(a[48] > 30.0 * start, "from {} to {}", start, a[48]);
        let hz = p.plates[0].hz * p.ratio(48) * p.plates[0].file[48];
        assert!((1200.0 * (hz / 587.33).log2()).abs() < 3.0, "{} Hz", hz);
    }
    /// A loud low note bends the plate enough to stretch it, a good half
    /// tone sharp if nobody minded. The player does.
    #[test]
    fn a_loud_low_note_is_bowed_in_tune() {
        let mut p = plate(17.0);
        p.p.excite = 1;
        p.note_on(50, 146.83, 0.7);
        run(&mut p, 2.2);
        assert!(p.plates[0].stretching && p.plates[0].file[12] < 0.95);
        let off = cents_from(&mut p, 1.0, 146.83);
        assert!(off.abs() < 10.0, "{off} cents");
    }

    /// How far from `hz` the next `seconds` sound.
    fn cents_from(p: &mut PlateInstrument, seconds: f64, hz: f64) -> f64 {
        let (mut was, mut times) = (0.0, Vec::new());
        for n in 0..(seconds * 48000.0) as usize {
            let (l, _) = p.render(0.0);
            if was < 0.0 && l >= 0.0 {
                times.push(n as f64 - (l / (l - was)) as f64);
            }
            was = l;
        }
        let heard = (times.len() - 1) as f64 * 48000.0 / (times[times.len() - 1] - times[0]);
        1200.0 * (heard / hz).log2()
    }

    /// `D3>D#3`, loud: the ear that keeps the note in tune follows the bend.
    #[test]
    fn a_loud_bowed_note_keeps_its_bend() {
        let mut p = plate(17.0);
        p.p.excite = 1;
        p.note_on(50, 146.83, 0.7);
        run(&mut p, 1.0);
        p.bend(50, 1.0, 0.5, 1.0);
        run(&mut p, 2.5);
        assert!(p.plates[0].stretching);
        let off = cents_from(&mut p, 1.0, 155.56);
        assert!(off.abs() < 10.0, "{off} cents");
    }
}
