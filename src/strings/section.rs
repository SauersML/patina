// src/strings/section.rs
//
// A string section: `players=N` on a violin, viola, cello or contrabass track.
//
// Why not a chorus. What makes ten violins sound like ten violins is that
// nothing about them is shared: ten strings slip at ten sets of moments, each
// player sits a few cents away from the others and drifts, starts late or
// early, vibrates at a different speed, turns the bow somewhere else, and
// plays a different box of wood. So every player here is a whole bowed
// string with its own friction, noise, hands and body; nothing is copied,
// delayed or detuned from anything else.
//
// Why it is cheap. The solo instrument (violin.rs) carries four coupled strings as
// a few hundred modes each. A section player bows one string at a time and
// nobody can hear which of its other strings ring along, so the string is a
// waveguide in the classical form (McIntyre, Schumacher & Woodhouse 1983;
// Smith's digital waveguide): two delay lines, bow to bridge and bow to nut,
// meeting at a friction junction. Eight players run in lockstep, one per SIMD
// lane (`L`), string, friction, noise, bridge and body alike.
//
//   bow --Db--> bridge (loss, -1) --> bow      incident wave at the bridge
//    ^                                         x 2Z = force on the body
//    +--Dn--> nut or finger (loss, -1) --> bow
//
// The friction is Coulomb with a limit that depends on how warm the rosin is,
// after Smith & Woodhouse (2000) and Woodhouse (2003): rosin near its glass
// transition loses its grip as slipping heats it and gets it back while
// sticking. Two things follow. The junction needs no root finding (stick if the
// needed force is under the limit, else slip at the limit), which is one
// clamp per lane; and the slip starts and ends gradually, as it does on a
// real string, instead of jumping along a friction curve. The constants are in
// units of the note's own period and are tuned to give Helmholtz motion over
// the whole range, not taken from the papers: conduction has no time scale of
// its own, and this is the simplest thing that behaves that way.
//
// Force is kept in Schelleng's units: 1.0 is the most a bow of that speed and
// position can press before the motion goes raucous, v/(beta (mu_s - mu_d)) on
// one wave impedance. A hand that stays at a fixed fraction of it plays
// every string of every instrument from a whisper to full voice without
// squeaking, which is what a trained hand does.
//
// The bodies are banks of resonances: the published signature modes of each
// instrument (A0, B1-, B1+ ...) and a statistical crowd above, moved, damped and
// signed differently for every player. How loud the crowd is at each frequency
// was fitted so that single notes match the long-term spectra of the
// University of Iowa anechoic recordings (see `envelope`).

use super::family::Family;
use super::violin::{VlnEvent, VlnParams};
use super::HumanSeed;
use crate::rng::Rng;
use crate::song::Param;
use std::f32::consts::TAU;

/// Players per block: one SIMD lane each.
pub const L: usize = 8;
/// Most players on one track.
pub const MAX_PLAYERS: usize = 32;
/// Host samples between looks at the hands.
const CTL: usize = 16;
/// How long a pizzicato finger loads the string, s.
const PULL_S: f32 = 0.030;
/// A bow lifted for less than this before the next note is not lifted, s: scores
/// are full of such gaps, from rounding, and nobody means them.
const GAP_S: f64 = 0.03;
/// After a rest this long nothing of the last note is left, s: a soft note then
/// comes up from silence.
const REST_S: f32 = 0.5;
/// How much of a soft note is there on its beat: a tone that rises slowly is heard to
/// begin 8 dB below its peak if it is quiet, 12 to 15 if loud (Vos and Rasch 1981).
const ON_BEAT: f32 = 0.4;

/// Resonances per body.
const MODES: usize = 56;

type V = [f32; L];
const Z: V = [0.0; L];

const MU_S: f32 = 1.15;
const MU_D: f32 = 0.35;
// The next three are for the usual stroke and the light one (see `SectionSpec::light_stroke`).
/// Bow force as a fraction of Schelleng's maximum at `vln_force`'s default.
const PRESS: [f32; 2] = [0.4, 0.3];
/// Torsional admittance of the string over its transverse one: how much the
/// string rolls under the bow. That rounds corners, and it is what lets a
/// string settle into Helmholtz motion: at 0.22 low ones took a second. A
/// steel cello D measures 1/2.07 (Loach & Woodhouse 1999), violin strings
/// 1/1.4 to 1/3.44 (Schumacher, quoted in Mansour's 2016 thesis).
const Y_TOR: [f32; 2] = [0.45, 0.22];
/// Rosin: about how far one nominal slip warms it.
const HOT: [f32; 2] = [3.5, 2.0];

macro_rules! each {
    ($w:ident, $l:ident => $e:expr) => {{
        let mut r = Z;
        for $l in 0..$w {
            r[$l] = $e;
        }
        r
    }};
}

/// Static description of a section track.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionSpec {
    pub family: Family,
    pub players: usize,
    pub tuning: [f32; 4],
    pub human: HumanSeed,
    pub body_size: f64,
    /// How wide the players sit: 0 all in one chair, 1 across the stage.
    pub width: f32,
    /// A cello or contrabass whose strings ring longer than real ones (`vln_ring=long`).
    pub long_ring: bool,
    /// Whether the bow takes hold lightly (`vln_stroke=light`): less weight, a string
    /// that is slower to settle, and no swell into a soft note.
    pub light_stroke: bool,
    /// A violin whose body gives little between its corpus modes and 1 kHz (`vln_body=hollow`).
    pub hollow_body: bool,
}

impl SectionSpec {
    /// How early a song sends a section its notes, s: people move before the beat,
    /// and the longer a soft note takes to come up, the earlier.
    pub fn lead_s(&self) -> f64 {
        if self.light_stroke { 0.16 } else { 0.30 }
    }
}

// ---------------------------------------------------------------------------
// Bodies
// ---------------------------------------------------------------------------

/// Frequencies (Hz) the radiation envelopes are given at.
const ENV_HZ: [f32; 15] = [
    50.0, 90.0, 160.0, 250.0, 400.0, 630.0, 1000.0, 1600.0, 2500.0, 3500.0, 4500.0, 6000.0, 8500.0,
    12000.0, 17000.0,
];

/// Radiated pressure per unit bridge force, dB, before the bridge filter. Strings
/// that ring `long` keep more of their top, so the body gives less of it.
fn envelope(f: Family, long: bool) -> [f32; 15] {
    match f {
        Family::Violin => [-35.5, -29.5, -24.0, -3.6, 0.0, -1.8, -3.2, -4.6, -0.3, 6.1, 5.1, 6.1, 9.1, 7.0, 7.0],
        Family::Viola => [-44.8, -34.8, -24.0, 0.0, -2.9, -5.8, -11.8, -11.8, -9.0, -5.7, -5.6, -1.9, 4.2, 3.3, 1.5],
        Family::Cello if !long => [-37.4, -5.4, 0.0, -1.8, -3.9, -9.2, -12.2, -8.1, 2.1, 3.9, 3.6, 6.5, 9.0, 6.8, 2.6],
        Family::Cello => [-37.4, -5.4, 0.0, -1.8, -3.9, -9.2, -12.3, -8.3, 1.7, 3.3, 2.8, 5.6, 8.2, 6.0, 1.8],
        Family::Bass if !long => [-22.7, 0.0, -4.6, -17.5, -18.5, -21.0, -17.7, -8.0, -8.1, -9.1, -5.1, -3.8, -5.7, -9.7, -14.1],
        Family::Bass => [-22.7, 0.0, -4.6, -17.7, -18.8, -21.8, -18.7, -9.3, -9.8, -11.0, -7.1, -5.2, -7.1, -11.1, -15.5],
    }
}

/// Signature modes (Hz, Q, dB over the envelope). The violin's are the
/// averages usually quoted for good instruments (Bissinger 2008; the solo
/// model's body cites them too); the larger bodies' air and corpus modes are
/// typical values from general knowledge. The crowd of overlapping modes begins
/// above the last of them. On the violin that is right above the corpus modes: with
/// two more here and the crowd from 970 Hz, 550 to 960 Hz came out 3.5 to 5 dB weaker
/// than in four sets of recordings (two of the University of Iowa's, two of VSCO 2 CE).
fn signature(f: Family, hollow: bool) -> &'static [(f32, f32, f32)] {
    match f {
        Family::Violin if !hollow => &[(275.0, 12.0, 4.0), (405.0, 20.0, -4.0), (465.0, 18.0, 5.0), (535.0, 20.0, 5.0)],
        Family::Violin => &[(275.0, 12.0, 4.0), (405.0, 20.0, -4.0), (465.0, 18.0, 5.0), (535.0, 20.0, 5.0), (700.0, 16.0, 0.0), (850.0, 18.0, 0.0)],
        Family::Viola => &[(225.0, 12.0, 4.0), (330.0, 20.0, -3.0), (385.0, 18.0, 5.0), (445.0, 20.0, 4.0), (590.0, 16.0, 0.0), (720.0, 18.0, 0.0)],
        Family::Cello => &[(98.0, 11.0, 4.0), (145.0, 20.0, -3.0), (176.0, 18.0, 5.0), (203.0, 20.0, 4.0), (285.0, 16.0, 0.0), (360.0, 18.0, 0.0)],
        Family::Bass => &[(61.0, 11.0, 4.0), (98.0, 16.0, 3.0), (115.0, 18.0, 3.0), (152.0, 18.0, 0.0), (200.0, 16.0, 0.0), (250.0, 18.0, 0.0)],
    }
}

/// In-plane bridge resonance ("bridge hill"), Hz.
fn bridge_hz(f: Family) -> f32 {
    [2600.0, 2100.0, 1350.0, 900.0][f as usize]
}

/// Volts per unit bridge force, so one mezzo-forte player sits level with the solo violin.
fn level(f: Family) -> f32 {
    [0.54, 1.29, 1.0, 2.04][f as usize]
}

fn env_db(e: &[f32; 15], hz: f32) -> f32 {
    let x = hz.ln();
    if hz <= ENV_HZ[0] {
        return e[0] - 12.0 * (ENV_HZ[0] / hz).log2();
    }
    for i in 1..15 {
        if hz <= ENV_HZ[i] {
            let (a, b) = (ENV_HZ[i - 1].ln(), ENV_HZ[i].ln());
            return e[i - 1] + (e[i] - e[i - 1]) * (x - a) / (b - a);
        }
    }
    e[14]
}

/// One resonance of eight bodies: a decaying rotation. The drive's phase puts a
/// zero at DC, so a mode radiates nothing of what lies far below it.
#[derive(Clone, Copy)]
struct Mode {
    c: V,
    s: V,
    ar: V,
    ai: V,
    x: V,
    y: V,
    gl: V,
    gr: V,
}

impl Mode {
    const SILENT: Mode = Mode { c: Z, s: Z, ar: Z, ai: Z, x: Z, y: Z, gl: Z, gr: Z };

    fn set(&mut self, l: usize, hz: f32, q: f32, gl: f32, gr: f32, sr: f32) {
        let w = std::f64::consts::TAU * hz as f64 / sr as f64;
        let r = (-0.5 * w / q as f64).exp();
        let (pr, pi) = (r * w.cos(), r * w.sin());
        self.c[l] = pr as f32;
        self.s[l] = pi as f32;
        // Re(a / (1 - p)) = 0
        let phi = std::f64::consts::FRAC_PI_2 + (-pi).atan2(1.0 - pr);
        let k = 2.0 * (1.0 - r);
        self.ar[l] = (k * phi.cos()) as f32;
        self.ai[l] = (k * phi.sin()) as f32;
        self.gl[l] = gl;
        self.gr[l] = gr;
    }
}

/// Fit player `l`'s body into a block's modes.
fn build_body(modes: &mut [Mode], l: usize, spec: &SectionSpec, rng: &mut Rng, sr: f32) {
    let (fam, size) = (spec.family, spec.body_size as f32);
    let env = envelope(fam, spec.long_ring);
    let sig = signature(fam, spec.hollow_body);
    // one instrument is a few percent bigger, another a few percent brighter
    let scale = size * (1.0 + 0.035 * gauss(rng));
    let tilt = 1.2 * gauss(rng);
    let top = 16_500.0f32.min(0.42 * sr);
    let start = sig[sig.len() - 1].0 * 1.14;
    let n = MODES - sig.len();
    let ratio = (top / start).powf(1.0 / (n - 1) as f32);
    for (m, mode) in modes.iter_mut().enumerate() {
        let (f0, q, over) = if m < sig.len() {
            let (f, q, d) = sig[m];
            (f * (1.0 + 0.02 * gauss(rng)), q * (1.0 + 0.15 * gauss(rng)), d + 1.5 * gauss(rng))
        } else {
            let k = (m - sig.len()) as f32 + 0.7 * rng.bipolar() * 0.5;
            let f = start * ratio.powf(k);
            // the crowd overlaps: Q such that neighbours meet
            (f, (1.0 / (ratio - 1.0)) * rng.range(0.7, 1.5), 3.0 * gauss(rng))
        };
        let hz = f0 / scale;
        if hz > 0.45 * sr {
            continue;
        }
        let db = env_db(&env, f0) + over + tilt * (f0 / 1000.0).log2().clamp(-1.0, 3.0);
        let sign = if rng.next_u32() & 1 == 0 { 1.0 } else { -1.0 };
        let g = 10f32.powf(db / 20.0) * sign;
        // Below ~1 kHz (violin) the body radiates the same to all sides; above,
        // each mode has lobes, and two ears or microphones hear different ones
        let bridge = bridge_hz(fam);
        let lobes = ((hz / (0.35 * bridge)).log2() / 2.0).clamp(0.0, 1.0) * 0.4;
        let (a, b) = (gauss(rng), gauss(rng));
        mode.set(l, hz, q.max(4.0), g * (1.0 + lobes * a), g * (1.0 + lobes * b), sr);
    }
}

/// Seconds a bow takes from rest to full speed. A string counts periods, not
/// milliseconds: started faster than its force can hold, it slips several times
/// a period and takes dozens of them to agree on one. Started slower it does so
/// too: the more weight, the quicker the bow has to go (Guettler 2002). So a loud
/// note takes half as many periods as a soft one.
fn run_up(hz: f32, dynamic: f32) -> f32 {
    let d = dynamic.clamp(0.0, 1.0);
    ((9.0 - 5.0 * d) / hz).max(0.020 + 0.030 * (1.0 - d))
}

/// How loud a note comes out under a `vln_dyn` lane: 0.75 plays it as written.
fn under(lane: Option<f32>, vel: f32) -> f32 {
    (vel * lane.map_or(1.0, |x| x / 0.75)).clamp(0.0, 1.0)
}

/// How a note played after `rest` seconds comes up: the share of it held back at
/// first, and the seconds in which that arrives, evenly. Fitted to the University of
/// Iowa's single notes: a soft cello takes 0.15 to 0.28 s from -20 to -6 dB, a loud
/// one up to 0.05; a contrabass 0.11 to 0.27 and 0.05 to 0.10; a soft violin 0.04 to
/// 0.11. Their violist takes up to 0.15 s into a soft note and 0.14 to 0.20 s into a
/// loud one, which no other of them does; ours lies between its neighbours. After a
/// short rest the last note still sounds, and less is held back.
fn swell(fam: Family, vel: f32, secs: f32, rest: f32) -> (f32, f32) {
    let (held, long): (f32, f32) = match fam {
        Family::Violin => (0.75, 0.26),
        Family::Viola => (0.80, 0.33),
        Family::Cello | Family::Bass => (0.90, 0.42),
    };
    let held = held * (rest / REST_S).clamp(0.0, 1.0);
    // (nobody spends a short note arriving)
    (held, (long * ((1.0 - vel) / 0.6).clamp(0.0, 1.0) * secs.clamp(0.1, 1.0)).max(1e-3))
}

/// A unit normal, limited to 2.5 sigma (nobody in a section is that far off).
fn gauss(r: &mut Rng) -> f32 {
    let mut s = 0.0;
    for _ in 0..6 {
        s += r.bipolar();
    }
    (s * 0.707).clamp(-2.5, 2.5)
}

// ---------------------------------------------------------------------------
// The eight strings
// ---------------------------------------------------------------------------

/// What the hands want of each string, ramped over a control block.
#[derive(Clone, Copy)]
struct Hands {
    /// Delay bow-bridge-bow and bow-nut-bow, samples.
    db: V,
    dn: V,
    /// Bow velocity, m/s.
    vb: V,
    /// Bow force over twice the wave impedance, m/s.
    fb: V,
}

impl Hands {
    const REST: Hands = Hands { db: [4.0; L], dn: [100.0; L], vb: Z, fb: Z };
}

/// The point junction solves the mean force. A ribbon of hair also radiates
/// during each slip: individual contacts let go at different times. Use the
/// actual friction work to excite that short, distributed component. It is
/// a second *output* of the junction, not feedback into the delay line or
/// pitch tracker. No slip or no load => no fresh energy. Each lane uses its
/// own existing rosin grain; adding the path does not advance any RNG.
struct BowContact {
    work: V,
    fine: V,
    slow: V,
    mix: V,
    work_k: f32,
    fine_k: f32,
    slow_k: f32,
    density: f32,
}

impl BowContact {
    fn new(sr: f32) -> Self {
        let pole = |hz: f32| 1.0 - (-TAU * hz / sr).exp();
        Self {
            work: Z, fine: Z, slow: Z, mix: Z,
            work_k: 1.0 - (-1.0 / (0.00045 * sr)).exp(),
            fine_k: pole(5600.0), slow_k: pole(1100.0),
            density: (sr / 96_000.0).sqrt(),
        }
    }

    #[inline(always)]
    fn step(&mut self, l: usize, dissipated: f32, white: f32) -> f32 {
        // Remember a hair crossing for a fraction of a millisecond; preserve
        // the pulses of the slip train rather than gating a stationary hiss.
        self.work[l] += self.work_k * (dissipated - self.work[l]);
        let sample = self.work[l].max(0.0).sqrt() * self.density * white;
        self.fine[l] += self.fine_k * (sample - self.fine[l]);
        self.slow[l] += self.slow_k * (self.fine[l] - self.slow[l]);
        self.mix[l] * (self.fine[l] - self.slow[l])
    }
}

/// Finite bow contact. The junction solves for force at a single point;
/// neighbouring hairs transmit that motion with a spread of arrival times.
/// Approximate that distribution by two cascaded exponential kernels. This
/// acts on the outgoing wave, never inside the string or pitch-control loop.
struct Ribbon {
    a: V,
    b: V,
    rate: V,
    goal: V,
}

impl Ribbon {
    const CLEAR: Self = Self { a: Z, b: Z, rate: [1.0; L], goal: [1.0; L] };

    /// Use the open length and pitch for transverse wave speed: stopping
    /// the same string higher doesn't make its waves travel faster. The
    /// effective contact narrows with a faster stroke and near the bridge.
    /// Width is a voicing approximation, not a literal measurement of hair.
    fn bandwidth(open_hz: f32, velocity: f32, beta: f32) -> f32 {
        let speed = (velocity.abs() / 0.40).min(1.0);
        let width = (0.014 - 0.006 * speed) * (beta / 0.115).clamp(0.68, 1.65);
        let wave_speed = 2.0 * 0.69 * open_hz;
        // Keep the two contact scales (hair spread and local compliance)
        // in series so that a very thin string still has a finite bandwidth.
        (1.0 / (width / wave_speed + 1.0 / 38000.0) / 3.8).clamp(1450.0, 9300.0)
    }

    #[inline(always)]
    fn radiate(&mut self, l: usize, wave: f32, slew: f32) -> f32 {
        self.rate[l] += slew * (self.goal[l] - self.rate[l]);
        let a = self.rate[l];
        self.a[l] = wave + (1.0 - a) * (self.a[l] - wave);
        self.b[l] = self.a[l] + (1.0 - a) * (self.b[l] - self.a[l]);
        self.b[l]
    }
}

/// One mechanical port, not four independent terminations. In normalized
/// travelling-wave units the common coordinate of four equal-impedance
/// strings is x = (a1+a2+a3+a4)/2. Differential motion does not drive this
/// port. A rigid bridge reflects -x. A moving one reflects -x+2*sum(w*BP(x)),
/// where each unit-peak bandpass represents one damped admittance mode.
/// Each -1+2*BP is allpass; positive weights summing to <=1 give a passive
/// convex combination with the rigid reflection. The bow can supply energy;
/// the bridge cannot. Unlike a send to a resonator, this changes the return
/// wave in *every* string, including the one the bow just left.
struct SharedBridge {
    modes: [MobilityMode; 4],
    returning: Vec<V>,
}

struct MobilityMode {
    g: f32,
    k: f32,
    norm: f32,
    weight: f32,
    s1: f32,
    s2: f32,
}

impl MobilityMode {
    fn new(sr: f32, hz: f32, q: f32, weight: f32) -> Self {
        let g = (std::f32::consts::PI * (hz / sr).min(0.45)).tan();
        let k = 1.0 / q;
        Self { g, k, norm: (1.0 + g * (g + k)).recip(), weight, s1: 0.0, s2: 0.0 }
    }

    #[inline(always)]
    fn step(&mut self, x: f32) -> f32 {
        let v1 = (self.s1 + self.g * (x - self.s2)) * self.norm;
        self.s1 = 2.0 * v1 - self.s1;
        self.s2 += 2.0 * self.g * v1;
        self.weight * self.k * v1
    }
}

impl SharedBridge {
    fn cello(sr: f32, body_size: f32, len: usize) -> Self {
        // Low corpus modes and the broader bridge hill. Scale with the same
        // body as the radiating modes. Couplings are conservative estimates.
        let mode = |hz, q, w| MobilityMode::new(sr, hz / body_size, q, w);
        Self {
            modes: [mode(98.0, 9.0, 0.019), mode(176.0, 11.0, 0.013),
                mode(203.0, 12.0, 0.021), mode(bridge_hz(Family::Cello), 1.5, 0.013)],
            returning: vec![Z; len],
        }
    }

    #[inline(always)]
    fn velocity(&mut self, incident: &V) -> f32 {
        let common = 0.5 * (incident[0] + incident[1] + incident[2] + incident[3]);
        self.modes.iter_mut().map(|m| m.step(common)).sum()
    }

    fn clear(&mut self) {
        self.returning.fill(Z);
        for mode in &mut self.modes {
            (mode.s1, mode.s2) = (0.0, 0.0);
        }
    }
}

struct Block {
    contact: BowContact,
    ribbon: Ribbon,
    bridge: Option<Box<SharedBridge>>,
    cello: bool,
    os: usize,
    mask: usize,
    w: usize,
    to_bridge: Vec<V>,
    to_nut: Vec<V>,
    lp_b: V,
    lp_n: V,
    // reflection filters: pole and gain at each end
    pole_b: V,
    pole_n: V,
    loss_b: V,
    loss_n: V,
    dc_b: V,
    dc_n: V,
    slow: V,
    /// Torsion: how easily the string rolls, and the part of the friction it has
    /// already rolled under.
    y_tor: f32,
    roll: V,
    roll_k: V,
    rc: V,
    rs: V,
    tc: V,
    ts: V,
    ear_k: V,
    z1: [V; 2],
    z2: [V; 2],
    z0: [V; 2],
    now: Hands,
    warm: V,
    heat: V,
    cool: V,
    noise: V,
    noise_amt: V,
    rng: [u32; L],
    /// A pizzicato finger's pull, in the units of the bow's force: where it is
    /// going and where it is (`flesh` is how fast skin lets a string go).
    pluck: V,
    pull: V,
    flesh: f32,
    // decimator
    hist: Vec<V>,
    hpos: usize,
    taps: [f32; 4],
    // bridge resonance (SVF), body
    bg: V,
    leak: V,
    shear: V,
    shear_goal: V,
    ba: V,
    s1: V,
    s2: V,
    hp: f32,
    hx: V,
    hy: V,
    modes: Vec<Mode>,
    force_gain: V,
    gain: V,
}

impl Block {
    fn new(sr: f32, os: usize, lowest_hz: f32, y_tor: f32) -> Self {
        let len = ((sr * os as f32 / lowest_hz) as usize + 16).next_power_of_two();
        // half-band decimator, Hann-windowed sinc: odd taps 1, 3, 5, 7
        let mut taps = [0.0f32; 4];
        for (i, t) in taps.iter_mut().enumerate() {
            let n = (2 * i + 1) as f32;
            let x = 0.5 * std::f32::consts::PI * n;
            *t = 0.5 * x.sin() / x * (0.5 + 0.5 * (std::f32::consts::PI * n / 8.5).cos());
        }
        let sum: f32 = 0.5 + 2.0 * taps.iter().sum::<f32>();
        for t in &mut taps {
            *t += (1.0 - sum) / 8.0;
        }
        Block {
            contact: BowContact::new(sr * os as f32),
            os,
            mask: len - 1,
            w: 0,
            to_bridge: vec![Z; len],
            to_nut: vec![Z; len],
            lp_b: Z,
            lp_n: Z,
            pole_b: Z,
            pole_n: Z,
            loss_b: Z,
            loss_n: Z,
            dc_b: Z,
            dc_n: Z,
            slow: Z,
            y_tor,
            roll: Z,
            roll_k: Z,
            rc: [1.0; L],
            rs: Z,
            tc: [1.0; L],
            ts: Z,
            ear_k: Z,
            z1: [Z; 2],
            z2: [Z; 2],
            z0: [Z; 2],
            now: Hands::REST,
            warm: Z,
            heat: Z,
            cool: Z,
            noise: Z,
            noise_amt: Z,
            rng: [1; L],
            pluck: Z,
            pull: Z,
            flesh: 1.0 - (-1.0 / (0.00016 * sr * os as f32)).exp(),
            hist: vec![Z; 16],
            hpos: 0,
            taps,
            bg: Z,
            leak: Z,
            shear: Z,
            shear_goal: Z,
            ribbon: Ribbon::CLEAR,
            bridge: None,
            cello: false,
            ba: Z,
            s1: Z,
            s2: Z,
            // (`lowest` leaves room for a fourth below the lowest string)
            hp: 1.0 - (-TAU * 0.62 * lowest_hz / sr).exp(),
            hx: Z,
            hy: Z,
            modes: vec![Mode::SILENT; MODES],
            force_gain: Z,
            gain: Z,
        }
    }

    /// Four-point Lagrange read, each lane at its own delay.
    #[inline(always)]
    fn read<const W: usize>(buf: &[V], mask: usize, w: usize, d: &V) -> V {
        let mut a = [Z; 4];
        let mut fr = Z;
        for l in 0..W {
            let i = d[l] as usize;
            fr[l] = d[l] - i as f32;
            let p = w.wrapping_sub(i);
            a[0][l] = buf[p.wrapping_add(1) & mask][l];
            a[1][l] = buf[p & mask][l];
            a[2][l] = buf[p.wrapping_sub(1) & mask][l];
            a[3][l] = buf[p.wrapping_sub(2) & mask][l];
        }
        each!(W, l => {
            let f = fr[l];
            let (m, n, o) = (f + 1.0, f - 1.0, f - 2.0);
            -a[0][l] * f * n * o * (1.0 / 6.0) + a[1][l] * m * n * o * 0.5
                - a[2][l] * m * f * o * 0.5 + a[3][l] * m * f * n * (1.0 / 6.0)
        })
    }

    /// A leg can be as short as one sample for high stops near the
    /// bridge. Use linear interpolation there; no read of the current slot.
    #[inline(always)]
    fn read_leg(buf: &[V], mask: usize, w: usize, d: &V) -> V {
        let mut v = Self::read::<4>(buf, mask, w, d);
        for l in 0..4 {
            if d[l] < 2.0 {
                let a = buf[w.wrapping_sub(1) & mask][l];
                v[l] = a + (d[l] - 1.0) * (buf[w.wrapping_sub(2) & mask][l] - a);
            }
        }
        v
    }

    /// One internal step of the strings: returns the wave arriving at the bridge.
    #[inline(always)]
    fn string<const W: usize>(&mut self, h: &Hands) -> V {
        let w = self.w;
        let (xb, mut radiated) = if let Some(port) = &mut self.bridge {
            // The old delay represented a complete round trip. For a moving
            // termination the outgoing and returning legs must meet there at
            // the same instant, even when the four contact points differ.
            let half = each!(W, l => 0.5 * h.db[l].max(2.0));
            let incident = Self::read_leg(&self.to_bridge, self.mask, w, &half);
            let velocity = port.velocity(&incident);
            // The bridge-end reflection below supplies the minus sign. In
            // units of twice the string impedance, force = a - velocity/2.
            port.returning[w & self.mask] = each!(W, l => incident[l] - velocity);
            let ret = Self::read_leg(&port.returning, self.mask, w, &half);
            (ret, each!(W, l => incident[l] - 0.5 * velocity))
        } else {
            let wave = Self::read::<W>(&self.to_bridge, self.mask, w, &h.db);
            (wave, wave)
        };
        let xn = Self::read::<W>(&self.to_nut, self.mask, w, &h.dn);
        let mut out_b = Z;
        let mut out_n = Z;
        for l in 0..W {
            // the two ends: a one-pole loss and a sign
            self.lp_b[l] = xb[l] + self.pole_b[l] * (self.lp_b[l] - xb[l]);
            self.lp_n[l] = xn[l] + self.pole_n[l] * (self.lp_n[l] - xn[l]);
            // (what is lost is lost from the vibration, not from a steady pull:
            // the ends hold a dragged string, so it must slip in the end)
            self.dc_b[l] += self.slow[l] * (self.lp_b[l] - self.dc_b[l]);
            self.dc_n[l] += self.slow[l] * (self.lp_n[l] - self.dc_n[l]);
            let vb = self.loss_b[l] * (self.lp_b[l] - self.dc_b[l]) - self.lp_b[l];
            let vn = self.loss_n[l] * (self.lp_n[l] - self.dc_n[l]) - self.lp_n[l];
            let vh = vb + vn;
            // rosin grain: the limit flickers while the hair slides
            let mut r = self.rng[l];
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            self.rng[l] = r;
            let white = (r as i32) as f32 * (1.0 / 2147483648.0);
            self.noise[l] += 0.45 * (white - self.noise[l]);
            let mu = MU_D + (MU_S - MU_D) / (1.0 + self.warm[l]);
            let lim = mu * h.fb[l] * (1.0 + self.noise_amt[l] * self.noise[l]);
            // stick if the limit allows, else slip at the limit
            let yt = self.y_tor * self.roll_k[l];
            let free = h.vb[l] - vh + yt * self.roll[l];
            let f = (free / (1.0 + yt)).max(-lim).min(lim);
            let slip = free - f * (1.0 + yt);
            self.roll[l] = f + self.roll_k[l] * (self.roll[l] - f);
            let work = (f * slip).abs();
            self.warm[l] = (self.warm[l] + self.heat[l] * work) * self.cool[l];
            if self.cello {
                radiated[l] += self.contact.step(l, work, white);
            }
            self.pull[l] += self.flesh * (self.pluck[l] - self.pull[l]);
            let f = f + self.pull[l];
            out_b[l] = vn + f;
            out_n[l] = vb + f;
        }
        // The player's ear: the string's fundamental against a rotor that turns
        // at the pitch meant. If the product turns, the note is out of tune
        for l in 0..W {
            let (c, s) = (self.rc[l], self.rs[l]);
            self.rc[l] = c * self.tc[l] - s * self.ts[l];
            self.rs[l] = s * self.tc[l] + c * self.ts[l];
            let x = self.lp_b[l] - self.dc_b[l];
            self.z1[0][l] += self.ear_k[l] * (x * c - self.z1[0][l]);
            self.z1[1][l] += self.ear_k[l] * (-x * s - self.z1[1][l]);
            self.z2[0][l] += self.ear_k[l] * (self.z1[0][l] - self.z2[0][l]);
            self.z2[1][l] += self.ear_k[l] * (self.z1[1][l] - self.z2[1][l]);
        }
        self.to_bridge[w & self.mask] = out_b;
        self.to_nut[w & self.mask] = out_n;
        self.w = w.wrapping_add(1);
        radiated
    }

    /// Render `n` host samples toward `goal`, calling `out` with each player's left and right.
    /// Only the first `W` lanes play.
    fn run<const W: usize>(&mut self, goal: &Hands, n: usize, mut out: impl FnMut(usize, &V, &V)) {
        let steps = (n * self.os) as f32;
        let inc = Hands {
            db: each!(W, l => (goal.db[l] - self.now.db[l]) / steps),
            dn: each!(W, l => (goal.dn[l] - self.now.dn[l]) / steps),
            vb: each!(W, l => (goal.vb[l] - self.now.vb[l]) / steps),
            fb: each!(W, l => (goal.fb[l] - self.now.fb[l]) / steps),
        };
        let mut h = self.now;
        for i in 0..n {
            let mut x = Z;
            for _ in 0..self.os {
                for l in 0..W {
                    h.db[l] += inc.db[l];
                    h.dn[l] += inc.dn[l];
                    h.vb[l] += inc.vb[l];
                    h.fb[l] += inc.fb[l];
                }
                x = self.string::<W>(&h);
                if self.os == 2 {
                    self.hist[self.hpos & 15] = x;
                    self.hpos = self.hpos.wrapping_add(1);
                }
            }
            if self.os == 2 {
                let c = self.hpos.wrapping_sub(8);
                let t = |k: usize| (&self.hist[c.wrapping_sub(k) & 15], &self.hist[c.wrapping_add(k) & 15]);
                let (m, a, b, d, e) = (&self.hist[c & 15], t(1), t(3), t(5), t(7));
                x = each!(W, l => 0.5 * m[l]
                    + self.taps[0] * (a.0[l] + a.1[l])
                    + self.taps[1] * (b.0[l] + b.1[l])
                    + self.taps[2] * (d.0[l] + d.1[l])
                    + self.taps[3] * (e.0[l] + e.1[l]));
            }
            // The bow's steady pull is not sound, and when the bow turns the pull
            // changes sides: a thump that a box this small does not radiate
            let mut u = Z;
            for l in 0..W {
                self.gain[l] += 0.004 * (self.force_gain[l] - self.gain[l]);
                let mut x = x[l] * self.gain[l];
                if self.cello {
                    x = self.ribbon.radiate(l, x, self.hp);
                }
                self.hx[l] += self.hp * (x - self.hx[l]);
                let x = x - self.hx[l];
                self.hy[l] += self.hp * (x - self.hy[l]);
                let x = x - self.hy[l];
                // bridge resonance: a mass on a spring passes low, rings, then blocks
                let v3 = x - self.s2[l];
                let v1 = self.ba[l] * (self.s1[l] + self.bg[l] * v3);
                let v2 = self.s2[l] + self.bg[l] * v1;
                self.s1[l] = 2.0 * v1 - self.s1[l];
                self.s2[l] = 2.0 * v2 - self.s2[l];
                // The rocking mode passes more of a hard, near-bridge
                // stroke. Smooth its contribution across control boundaries.
                self.shear[l] += self.hp * (self.shear_goal[l] - self.shear[l]);
                u[l] = v2 + self.leak[l] * (1.0 + self.shear[l]) * v1;
            }
            let (mut ol, mut or) = (Z, Z);
            for m in self.modes.iter_mut() {
                for l in 0..W {
                    let (x, y) = (m.x[l], m.y[l]);
                    let nx = m.c[l] * x - m.s[l] * y + m.ar[l] * u[l];
                    m.y[l] = m.s[l] * x + m.c[l] * y + m.ai[l] * u[l];
                    m.x[l] = nx;
                    ol[l] += m.gl[l] * nx;
                    or[l] += m.gr[l] * nx;
                }
            }
            out(i, &ol, &or);
        }
        self.now = *goal;
    }

    /// How loud lane `l`'s body makes a bowed note at `hz`, dB (a sawtooth's
    /// first twelve partials, the lowest octave counted less, as ears do).
    fn answer(&self, l: usize, hz: f32, sr: f32) -> f32 {
        let mut sum = 1e-12f32;
        for h in 1..=12 {
            let f = hz * h as f32;
            if f > 0.4 * sr {
                break;
            }
            let (s, c) = (TAU * f / sr).sin_cos();
            // a / (1 - p e^-jw) for z' = p z + a u, and its mirror: x = Re z
            let part = |pr: f32, pi: f32, ar: f32, ai: f32| {
                let (dr, di) = (1.0 - (pr * c + pi * s), pr * s - pi * c);
                let m = dr * dr + di * di;
                ((ar * dr + ai * di) / m, (ai * dr - ar * di) / m)
            };
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for m in &self.modes {
                let (a, b) = (part(m.c[l], m.s[l], m.ar[l], m.ai[l]), part(m.c[l], -m.s[l], m.ar[l], -m.ai[l]));
                let g = 0.25 * (m.gl[l] + m.gr[l]);
                re += g * (a.0 + b.0);
                im += g * (a.1 + b.1);
            }
            let ear = f * f / (f * f + 90.0 * 90.0);
            sum += (re * re + im * im) * ear / (h * h) as f32;
        }
        10.0 * sum.log10()
    }

    /// Everything that sounds, back to rest.
    fn hush(&mut self) {
        self.contact.work = Z;
        self.contact.fine = Z;
        self.contact.slow = Z;
        self.to_bridge.fill(Z);
        self.to_nut.fill(Z);
        self.hist.fill(Z);
        self.ribbon = Ribbon::CLEAR;
        if let Some(port) = &mut self.bridge {
            port.clear();
        }
        for v in [
            &mut self.lp_b, &mut self.lp_n, &mut self.dc_b, &mut self.dc_n, &mut self.roll, &mut self.warm,
            &mut self.s1, &mut self.s2, &mut self.hx, &mut self.hy, &mut self.pull, &mut self.shear,
        ] {
            *v = Z;
        }
        self.z1 = [Z; 2];
        self.z2 = [Z; 2];
        self.z0 = [Z; 2];
        for m in &mut self.modes {
            (m.x, m.y) = (Z, Z);
        }
    }

    fn set_bridge(&mut self, l: usize, hz: f32, q: f32, leak: f32, sr: f32) {
        let g = (std::f32::consts::PI * (hz / sr).min(0.45)).tan();
        let k = 1.0 / q;
        self.bg[l] = g;
        self.leak[l] = leak * k;
        self.ba[l] = 1.0 / (1.0 + g * (g + k));
    }
}

// ---------------------------------------------------------------------------
// The players
// ---------------------------------------------------------------------------

/// What one player has been told to do.
#[derive(Clone, Debug)]
enum Act {
    Note {
        midi: f32,
        to: Option<f32>,
        secs: f32,
        string: usize,
        vel: f32,
        vel_to: Option<f32>,
        dir: i8,
        slur: bool,
        spiccato: bool,
        pizz: bool,
        pos: Option<f32>,
        vib: Option<f32>,
        /// Seconds from the player's attack to starting the vibrato fade-in.
        vib_delay: Option<f32>,
        harmonic: Option<usize>,
        trem: Option<f32>,
        swell: (f32, f32),
    },
    Vib(f32),
    Lift,
    /// The bow goes to another string; this one rings.
    Off,
    Damp,
}

/// One chair: a temperament that stays put and a pair of hands that move.
struct Player {
    rng: Rng,
    // temperament
    cents: f32,
    late: f32,
    vib_rate: f32,
    vib_depth: f32,
    speed: f32,
    press: f32,
    place: f32,
    trem_rate: f32,
    // the queue of what is still to come (sample, act)
    todo: Vec<(u64, Act)>,
    // left hand
    pitch: f32,
    from: f32,
    to: f32,
    slide_t: f32,
    slide_dur: f32,
    drift: f32,
    drift2: f32,
    vib_phase: f32,
    vib_on: f32,
    vib_age: f32,
    vib_amt: f32,
    note_vib: Option<f32>,
    string: usize,
    harmonic: bool,
    // right hand
    bowing: bool,
    dir: f32,
    vel: f32,
    turn: Option<(f32, f32, f32)>,
    grip: f32,
    hair: f32,
    hair_len: f32,
    dynamic: f32,
    dyn_from: f32,
    dyn_to: f32,
    dyn_t: f32,
    dyn_dur: f32,
    pos: Option<f32>,
    beta: f32,
    trem: Option<f32>,
    trem_phase: f32,
    bounce: Option<(f32, f32)>,
    /// Seconds into a pizzicato finger's pull.
    finger: Option<f32>,
    save: f32,
    /// The body's usual answer, dB, and what this note is evened out by.
    usual: f32,
    even: f32,
    /// Since this stroke began from rest, s.
    age: f32,
    /// Since the last note that began from rest, s, and how that one swells in.
    since: f32,
    swell: (f32, f32),
    off: bool,
    damp: bool,
    /// How much shorter than its nominal length the ear asks the string to be.
    trim: f32,
    ear: [f32; 2],
    ear_t: f32,
    wob: [f32; 2],
    wob_phase: [f32; 2],
    // stage
    gain: [f32; 2],
    delay: [usize; 2],
}

/// The section.
pub struct Section {
    sr: f32,
    spec: SectionSpec,
    p: VlnParams,
    dynamic: Option<f32>,
    blocks: Vec<Block>,
    players: Vec<Player>,
    clock: u64,
    ring: Vec<[f32; 2]>,
    buf: [(f32, f32); CTL],
    at: usize,
    quiet: f32,
    asleep: bool,
    norm: f32,
    mute_now: f32,
    /// `vln_bow` is driven by a lane.
    bow_lane: bool,
    /// When the score last lifted the bow, in samples of `clock`.
    lift: f64,
    /// Distance from bridge in units of open vibrating length. Unlike beta
    /// this stays continuous as fingers shorten the strings under the hair.
    contact_distance: f32,
    /// Time since any hair was assigned. A short lift is not a new hand.
    contact_idle: f32,
    /// Inclination about the string axis, radians, relative to the bridge centre.
    inclination: f32,
    /// The soloist's bow, whichever string it is on.
    hand: Hand,
}

/// What a bow carries with it from string to string.
#[derive(Clone, Copy, Default)]
struct Hand {
    on: bool,
    dir: f32,
    vel: f32,
    hair: f32,
    dynamic: f32,
}

impl Section {
    pub fn new(spec: &SectionSpec, sr: f32) -> Self {
        let n = spec.players.clamp(1, MAX_PLAYERS);
        let fam = spec.family;
        // Slip and stick begin and end on a sample, so high strings need finer
        // ones; a contrabass has nothing up there to alias
        let os = if fam == Family::Bass || sr > 80_000.0 { 1 } else { 2 };
        let lowest = 440.0 * ((spec.tuning.iter().cloned().fold(127.0, f32::min) - 69.0 - 5.0) / 12.0).exp2();
        let mut blocks: Vec<Block> = (0..n.div_ceil(L)).map(|_| Block::new(sr, os, lowest, Y_TOR[spec.light_stroke as usize])).collect();
        // One player has four strings, a lane each, on one body and one pair of
        // hands; in a section nobody hears a player's idle strings, so a
        // player is one lane
        let lanes = if n == 1 { 4 } else { n };
        for block in &mut blocks {
            block.cello = fam == Family::Cello;
        }
        if n == 1 && fam == Family::Cello {
            let len = blocks[0].mask + 1;
            blocks[0].bridge = Some(Box::new(SharedBridge::cello(sr * os as f32, spec.body_size as f32, len)));
        }
        let mut players = Vec::with_capacity(lanes);
        for i in 0..lanes {
            let who = if n == 1 { 0 } else { i as u64 };
            let h = HumanSeed::mix(HumanSeed::mix(spec.human.track, 0x5EC7_1035), who);
            let mut rng = Rng::new(crate::rng::seed((h >> 16) as u32));
            let (b, l) = (i / L, i % L);
            build_body(&mut blocks[b].modes, l, spec, &mut rng, sr);
            blocks[b].rng[l] = rng.next_u32().wrapping_add(0x9E37_79B9u32.wrapping_mul(i as u32)) | 1;
            let place = Self::chair(who as usize, n, spec.width, &mut rng, sr);
            let mut pl = Player::new(rng, place);
            // the middle of what this box does over three octaves
            let low = spec.tuning.iter().cloned().fold(127.0, f32::min);
            let mut a: Vec<f32> =
                (0..18).map(|k| blocks[b].answer(l, 440.0 * ((low + 2.0 * k as f32 - 69.0) / 12.0).exp2(), sr)).collect();
            a.sort_by(f32::total_cmp);
            pl.usual = 0.5 * (a[8] + a[9]);
            players.push(pl);
        }
        let mut s = Section {
            sr,
            spec: SectionSpec { players: n, ..spec.clone() },
            p: VlnParams::default(),
            dynamic: None,
            blocks,
            players,
            clock: 0,
            ring: vec![[0.0; 2]; 4096],
            buf: [(0.0, 0.0); CTL],
            at: CTL,
            quiet: 0.0,
            asleep: true,
            norm: level(fam) / (n as f32).sqrt(),
            mute_now: -1.0,
            lift: f64::NEG_INFINITY,
            bow_lane: false,
            hand: Hand { dir: -1.0, ..Hand::default() },
            contact_distance: 0.115,
            contact_idle: f32::INFINITY,
            inclination: 0.0,
        };
        s.set_mute(0.0);
        if s.blocks[0].bridge.is_some() {
            // A string which has never been touched still has a pitch and
            // finite losses. It must not be a silent, lossless dummy at A4.
            let ctx = Ctx {
                p: s.p, dynamic: None, dt: CTL as f32 / sr, fam,
                tuning: spec.tuning, long_ring: spec.long_ring,
                light: spec.light_stroke, solo: true, bow_lane: false, hand: s.hand,
            };
            let block = &mut s.blocks[0];
            for (l, p) in s.players.iter_mut().enumerate() {
                p.string = l;
                p.from = spec.tuning[l];
                p.to = p.from;
                p.pitch = p.from;
                p.set_ends(&ctx, block, l);
                block.force_gain[l] = 1.0;
            }
        }
        s
    }

    /// Where chair `i` of `n` is: across the width, two to a desk, the back
    /// desks later and softer. Returns (left, right gains, delays).
    fn chair(i: usize, n: usize, width: f32, rng: &mut Rng, sr: f32) -> ([f32; 2], [usize; 2]) {
        let x = if n == 1 { 0.0 } else { 2.0 * ((i * 5) % n.max(1)) as f32 / (n - 1) as f32 - 1.0 };
        let x = if n > 1 && n % 5 == 0 { 2.0 * i as f32 / (n - 1) as f32 - 1.0 } else { x };
        let x = ((x + 0.12 * rng.bipolar()) * width).clamp(-1.0, 1.0);
        let depth = if n == 1 { 0.0 } else { (i / 2) as f32 / (n / 2).max(1) as f32 };
        let near = 1.0 - 0.25 * depth;
        let a = (x + 1.0) * 0.25 * std::f32::consts::PI;
        let side = 0.00035 * x;
        let back = 0.006 * depth + if n > 1 { 0.0015 * rng.unipolar() } else { 0.0 };
        let d = |t: f32| (t.max(0.0) * sr) as usize;
        (
            [near * a.cos() * 1.414, near * a.sin() * 1.414],
            [d(back + side + 0.00035), d(back - side + 0.00035)],
        )
    }

    pub fn is_silent(&self) -> bool {
        self.asleep
    }

    pub fn set_param(&mut self, p: Param, v: f32) -> bool {
        match p {
            Param::VlnBow => {
                self.p.bow = v;
                self.bow_lane = true;
            }
            Param::VlnDyn => self.dynamic = Some(v),
            Param::VlnPort => self.p.port = v,
            Param::VlnForce => self.p.force = v,
            Param::VlnPos => {
                self.p.pos = v;
                for pl in &mut self.players {
                    pl.pos = None;
                }
            }
            Param::VlnVib => {
                self.p.vib = v;
                for pl in &mut self.players {
                    pl.note_vib = None;
                }
            }
            Param::VlnVibRate => self.p.vib_rate = v,
            Param::VlnMute => self.p.mute = v,
            Param::VlnLoss => self.p.loss = v,
            Param::VlnHuman => self.p.human = v,
            _ => return false,
        }
        true
    }

    fn set_mute(&mut self, m: f32) {
        if (m - self.mute_now).abs() < 1e-3 {
            return;
        }
        self.mute_now = m;
        // a clamped mass on the bridge: its resonance sinks and blunts
        let hz = bridge_hz(self.spec.family) / self.spec.body_size as f32 / (1.0 + 1.3 * m);
        let q = 1.5 - 0.6 * m;
        for (i, _) in self.players.iter().enumerate() {
            let k = 1.0 + 0.06 * (((i * 7) % 11) as f32 / 5.0 - 1.0);
            self.blocks[i / L].set_bridge(i % L, hz * k, q, 0.6 * (1.0 - m), self.sr);
        }
    }

    /// Give chair `who` something to do `ahead` seconds from now, in that
    /// player's own time: `early` is how long before the beat the hands move so
    /// that the sound is there on it.
    fn tell(&mut self, who: usize, act: Act, ahead: f64, early: f32, spread: f32) {
        let solo = self.spec.players == 1;
        let h = self.p.human.clamp(0.0, 2.0) / VlnParams::default().human;
        let p = &mut self.players[who];
        let late = if solo { 0.0 } else { ((p.late + 0.009 * gauss(&mut p.rng)) * h * spread).clamp(-0.06, 0.12) };
        let now = self.clock as f64;
        let due = (now + (ahead + (late - early) as f64) * self.sr as f64).max(now) as u64;
        // hands do things in order
        let due = p.todo.last().map_or(due, |t| t.0.max(due));
        p.todo.push((due, act));
    }

    pub fn event_song(&mut self, ev: &VlnEvent, ahead: f64, _at: f64) {
        self.asleep = false;
        self.quiet = 0.0;
        let n = self.players.len();
        let solo = self.spec.players == 1;
        match ev {
            VlnEvent::Desks { notes, secs, vel, vel_to, dir, slur, spiccato, pizz, pos, vib, vib_delay, harmonic, trem } => {
                let low = notes.iter().map(|n| n.midi).fold(f32::INFINITY, f32::min);
                let hz = 440.0 * ((low - 69.0) / 12.0).exp2();
                // From rest a note is half as loud as it will be after not quite half
                // its run-up; a bow change has to stop the old stroke first
                let loud = under(self.dynamic, *vel);
                let period = ((69.0 - low) / 12.0).exp2() / 440.0;
                let (start, change) = (0.012 + 0.45 * run_up(hz, loud), 0.025 + 0.030 * (1.0 - *vel) + (5.0 * period).min(0.085));
                // (one that swells in: once ON_BEAT of it is there)
                let gap = self.clock as f64 + ahead * self.sr as f64 - self.lift;
                let rest = (gap / self.sr as f64) as f32;
                let light = self.spec.light_stroke;
                let comes = if trem.is_none() && !light { swell(self.spec.family, loud, *secs as f32, rest) } else { (0.0, 1e-3) };
                let start = if light { change } else { start + comes.1 * (1.0 - (1.0 - ON_BEAT) / comes.0.max(1.0 - ON_BEAT)) };
                if gap < GAP_S * self.sr as f64 && !*pizz && !*spiccato && !light {
                    self.players.iter_mut().for_each(Player::stay_on);
                }
                let on = self.players.iter().any(Player::will_be_bowing);
                let spread = if *pizz || *spiccato { 0.8 } else { 1.0 + 0.8 * (1.0 - *vel) };
                for i in 0..n {
                    let held = if solo { on } else { self.players[i].will_be_bowing() };
                    let early = if *pizz {
                        PULL_S
                    } else if *slur || *spiccato {
                        0.012
                    } else if held {
                        change
                    } else {
                        start
                    };
                    // divisi: the desks share the chord's notes out, lowest first;
                    // one player takes them all, each on its string
                    let nt = if solo {
                        notes.iter().find(|x| self.string_for(x) == i)
                    } else {
                        Some(&notes[i % notes.len()])
                    };
                    let act = match nt {
                        None => Act::Off,
                        Some(nt) => Act::Note {
                            midi: nt.midi,
                            to: nt.to,
                            secs: *secs as f32,
                            string: self.string_for(nt),
                            vel: *vel,
                            vel_to: *vel_to,
                            dir: *dir,
                            slur: *slur,
                            spiccato: *spiccato,
                            pizz: *pizz,
                            pos: *pos,
                            vib: *vib,
                            vib_delay: *vib_delay,
                            harmonic: *harmonic,
                            trem: *trem,
                            swell: comes,
                        },
                    };
                    self.tell(i, act, ahead, early, spread);
                }
            }
            VlnEvent::BowLift => {
                self.lift = self.clock as f64 + ahead * self.sr as f64;
                (0..n).for_each(|i| self.tell(i, Act::Lift, ahead, 0.0, 1.6));
            }
            VlnEvent::Damp { .. } => (0..n).for_each(|i| self.tell(i, Act::Damp, ahead, 0.0, 0.5)),
            VlnEvent::Vib { depth, .. } => (0..n).for_each(|i| self.tell(i, Act::Vib(*depth), ahead, 0.0, 1.0)),
            _ => {}
        }
    }

    /// The highest string that has the note below it, unless the score says.
    fn string_for(&self, n: &super::violin::DeskNote) -> usize {
        n.string.map_or_else(|| (0..4).find(|&s| n.midi >= self.spec.tuning[s] - 0.05).unwrap_or(3), |s| s as usize)
    }

    // --- keyboard -----------------------------------------------------------

    pub fn note_on(&mut self, key: u8, vel: f32) {
        self.event_song(
            &VlnEvent::Desks {
                notes: vec![super::violin::DeskNote { midi: key as f32, to: None, string: None }],
                secs: 1.0,
                vel,
                vel_to: None,
                dir: 0,
                slur: false,
                spiccato: false,
                pizz: false,
                pos: None,
                vib: None,
                vib_delay: None,
                harmonic: None,
                trem: None,
            },
            0.0,
            0.0,
        );
    }

    pub fn note_off(&mut self, _key: u8) {
        self.event_song(&VlnEvent::BowLift, 0.0, 0.0);
    }

    /// Every player stops at once, whatever they were about to do.
    pub fn stop(&mut self) {
        if self.asleep {
            return;
        }
        for player in &mut self.players {
            player.todo.clear();
            player.todo.push((self.clock, Act::Damp));
        }
    }

    // --- audio ----------------------------------------------------------------

    pub fn render(&mut self) -> (f32, f32) {
        if self.asleep {
            return (0.0, 0.0);
        }
        if self.at == CTL {
            self.fill();
            self.at = 0;
        }
        let r = self.buf[self.at];
        self.at += 1;
        r
    }

    /// One ribbon occupies one contact line. Aim for the player's usual
    /// fraction of each stopped length, but move the hand in physical space.
    /// A double stop compromises between the two targets. With an octave
    /// stop, 6 cm from the bridge occupies twice the open-string fraction.
    fn place_bow(players: &[Player], c: &Ctx, distance: &mut f32, idle: &mut f32) {
        let mut wanted = 0.0;
        let mut count = 0;
        for p in players {
            if p.bowing {
                let length = p.speaking_length(c);
                wanted += length * p.aim(c, p.dynamic);
                count += 1;
            }
        }
        Self::move_contact(distance, idle, (count > 0).then(|| wanted / count as f32), c.dt);
    }

    /// Keep position through crossings, even when the lift and the next
    /// attack land in different control blocks. Only a cold entry or a real
    /// rest allows the player to set the hair down at an arbitrary distance.
    fn move_contact(distance: &mut f32, idle: &mut f32, target: Option<f32>, dt: f32) {
        let Some(target) = target else {
            *idle += dt;
            return;
        };
        if *idle >= 0.4 {
            *distance = target;
        } else {
            // Retain the 62 ms response to small motions. Bound larger
            // shifts in open lengths/s (~310 mm/s for a full-size cello).
            let step = (target - *distance) * (1.0 - (-dt / 0.062).exp());
            let limit = 0.45 * dt;
            *distance += step.clamp(-limit, limit);
        }
        *idle = 0.0;
    }

    // Nominal cello bridge: 16 mm between strings on a 90 mm arc.
    // Increasing inclination moves weight from the A toward the C string.
    const STRING_ANGLE: f32 = 0.016 / 0.090;

    fn lower_share(angle: f32, first: usize, force_scale: f32) -> f32 {
        let parallel = (first as f32 - 1.0) * Self::STRING_ANGLE;
        let gap = 0.016 * (angle - parallel).sin();
        // Effective hair + string deflection, a compliance approximation.
        let compression = 0.00105 * force_scale.clamp(0.35, 1.8);
        (0.5 + 0.5 * gap / compression).clamp(0.0, 1.0)
    }

    fn roll(players: &[Player], previous: f32, from_rest: bool, dt: f32) -> f32 {
        let mut sum = 0.0;
        let mut n = 0;
        for (i, player) in players.iter().enumerate() {
            if player.bowing {
                sum += (i as f32 - 1.5) * Self::STRING_ANGLE;
                n += 1;
            }
        }
        if n == 0 { return previous; }
        let target = sum / n as f32;
        if from_rest { return target; }
        // 7 ms to pass through the midpoint of a one-string crossing.
        previous + (target - previous) * (1.0 - (-dt / 0.010).exp())
    }

    /// A single stick can't move in two directions at once. Its contacts
    /// share a speed through a roll. The grip ramps give load fractions on
    /// the old and new strings; normalize simultaneous grips instead of
    /// manufacturing another full bow's force on each stopped string.
    fn share_bow(players: &[Player], goal: &mut Hands, angle: f32, force_scale: f32) {
        let mut load = 0.0;
        let mut speed = 0.0;
        let mut n = 0;
        let force = goal.fb;
        let touching = |i: usize, p: &Player| p.grip > 0.001 && (p.bowing || p.off)
            && p.finger.is_none() && p.bounce.is_none() && force[i] > 0.0;
        for (i, p) in players.iter().enumerate() {
            if touching(i, p) {
                speed += goal.vb[i] * p.grip;
                load += p.grip;
                n += 1;
            }
        }
        if n < 2 { return; }
        // When only two adjacent strings touch, the angle of the hair
        // relative to the chord between their tops gives the difference
        // in deflection. For two equally compliant contacts at fixed total
        // load the shares are (1 +/- gap / total compression) / 2. Clip at
        // zero: the hair cannot pull the departing string back up.
        let first = players.iter().enumerate().position(|(i, p)| touching(i, p)).unwrap();
        let adjacent = n == 2 && first + 1 < players.len() && touching(first + 1, &players[first + 1]);
        let lower = Self::lower_share(angle, first, force_scale);
        let speed = speed / load;
        for (i, p) in players.iter().enumerate() {
            if touching(i, p) {
                goal.vb[i] = speed;
                if adjacent {
                    let share = if i == first { 1.0 - lower } else { lower };
                    // The normal force in Hands already contains this
                    // string's grip. Exchange that factor for the geometric
                    // share, retaining the common lift envelope and bite.
                    goal.fb[i] *= share * load.min(1.0) / p.grip;
                } else {
                    goal.fb[i] /= load.max(1.0);
                }
            }
        }
    }

    fn fill(&mut self) {
        let n = self.players.len();
        let solo = self.spec.players == 1;
        let dt = CTL as f32 / self.sr;
        self.set_mute(self.p.mute);
        let mask = self.ring.len() - 1;
        let base = self.clock as usize;
        let ctx = Ctx {
            p: self.p,
            dynamic: self.dynamic,
            dt,
            fam: self.spec.family,
            tuning: self.spec.tuning,
            long_ring: self.spec.long_ring,
            light: self.spec.light_stroke,
            solo,
            bow_lane: self.bow_lane,
            hand: self.hand,
        };
        let mut busy = false;
        let mut turned = None;
        let mut hand = Hand { on: false, ..self.hand };
        for (b, block) in self.blocks.iter_mut().enumerate() {
            let lanes = (n - b * L).min(L);
            let mut goal = block.now;
            for l in 0..lanes {
                let pl = &mut self.players[b * L + l];
                while pl.todo.first().is_some_and(|t| t.0 < self.clock + CTL as u64) {
                    let (_, act) = pl.todo.remove(0);
                    pl.start(&act, &ctx, block, l);
                }
            }
            let shared = block.bridge.is_some();
            if shared {
                Self::place_bow(&self.players[..lanes], &ctx, &mut self.contact_distance, &mut self.contact_idle);
            }
            for l in 0..lanes {
                let pl = &mut self.players[b * L + l];
                pl.hands(&ctx, block, l, &mut goal, self.sr, shared.then_some(self.contact_distance));
                busy |= pl.bowing || pl.grip > 1e-3 || !pl.todo.is_empty();
                if solo && pl.bowing {
                    if turned.is_none() && pl.dir != self.hand.dir && self.hand.on {
                        turned = Some(pl.dir);
                    }
                    hand = Hand { on: true, dir: pl.dir, vel: pl.vel, hair: pl.hair, dynamic: pl.dynamic };
                }
            }
            if shared {
                self.inclination = Self::roll(&self.players[..lanes], self.inclination, !self.hand.on, dt);
                Self::share_bow(&self.players[..lanes], &mut goal, self.inclination, self.p.force / 0.68);
            }
            if let Some(d) = turned {
                // one bow: a double stop turns on both strings at once
                for pl in self.players[..lanes].iter_mut().filter(|p| p.bowing && p.dir != d) {
                    pl.turn_bow(d);
                }
                hand.dir = d;
            }
            if solo {
                self.hand = hand;
            }
            let players = &self.players[b * L..b * L + lanes];
            let ring = &mut self.ring;
            let norm = self.norm;
            let out = |i: usize, ol: &V, or: &V| {
                for (l, p) in players.iter().enumerate() {
                    ring[(base + i + p.delay[0]) & mask][0] += ol[l] * p.gain[0] * norm;
                    ring[(base + i + p.delay[1]) & mask][1] += or[l] * p.gain[1] * norm;
                }
            };
            // (a soloist's four strings, or the last few players of a section,
            // fill half a block, and half a block is all they cost)
            if lanes <= L / 2 {
                block.run::<{ L / 2 }>(&goal, CTL, out);
            } else {
                block.run::<L>(&goal, CTL, out);
            }
        }
        let mut peak = 0.0f32;
        for i in 0..CTL {
            let s = std::mem::replace(&mut self.ring[(base + i) & mask], [0.0; 2]);
            peak = peak.max(s[0].abs()).max(s[1].abs());
            self.buf[i] = (s[0], s[1]);
        }
        self.clock += CTL as u64;
        if !peak.is_finite() {
            // never pass a blown filter on to the mix
            self.buf = [(0.0, 0.0); CTL];
            self.ring.fill([0.0; 2]);
            self.blocks.iter_mut().for_each(Block::hush);
        }
        if busy || peak > 1e-6 {
            self.quiet = 0.0;
        } else {
            self.quiet += dt;
            self.asleep = self.quiet > 0.2;
        }
    }
}

struct Ctx {
    p: VlnParams,
    dynamic: Option<f32>,
    dt: f32,
    fam: Family,
    tuning: [f32; 4],
    long_ring: bool,
    light: bool,
    solo: bool,
    bow_lane: bool,
    hand: Hand,
}

impl Player {
    fn new(mut rng: Rng, place: ([f32; 2], [usize; 2])) -> Self {
        let r = &mut rng;
        Player {
            cents: 6.0 * gauss(r),
            late: 0.013 * gauss(r),
            vib_rate: 1.0 + 0.085 * gauss(r),
            vib_depth: 1.0 + 0.25 * gauss(r),
            speed: 1.0 + 0.10 * gauss(r),
            press: 1.0 + 0.12 * gauss(r),
            place: 1.0 + 0.12 * gauss(r),
            trem_rate: 1.0 + 0.09 * gauss(r),
            todo: Vec::with_capacity(8),
            pitch: 69.0,
            from: 69.0,
            to: 69.0,
            slide_t: 1.0,
            slide_dur: 0.0,
            drift: 0.0,
            drift2: 0.0,
            vib_phase: r.unipolar(),
            vib_on: 0.0,
            vib_age: 0.0,
            vib_amt: 0.0,
            note_vib: None,
            string: 0,
            harmonic: false,
            bowing: false,
            dir: -1.0,
            vel: 0.0,
            turn: None,
            grip: 0.0,
            hair: 0.0,
            hair_len: 0.6 * (1.0 + 0.12 * gauss(r)),
            dynamic: 0.0,
            dyn_from: 0.0,
            dyn_to: 0.0,
            dyn_t: 1.0,
            dyn_dur: 0.0,
            pos: None,
            beta: 0.115,
            trem: None,
            trem_phase: 0.0,
            bounce: None,
            finger: None,
            save: 1.0,
            usual: 0.0,
            even: 1.0,
            age: 1.0,
            since: 1.0,
            swell: (0.0, 1e-3),
            off: false,
            damp: false,
            trim: 0.012,
            ear: [0.0; 2],
            ear_t: 0.0,
            wob: [0.0; 2],
            wob_phase: [r.unipolar(), r.unipolar()],
            gain: place.0,
            delay: place.1,
            rng,
        }
    }

    /// Whether the bow is on the string once all that is asked for has begun.
    fn will_be_bowing(&self) -> bool {
        let last = self.todo.iter().rev().find(|t| !matches!(t.1, Act::Vib(_)));
        last.map_or(self.bowing, |t| matches!(t.1, Act::Note { pizz: false, spiccato: false, .. }))
    }

    /// Forget a lift that has not happened yet.
    fn stay_on(&mut self) {
        let last = self.todo.iter().rposition(|t| !matches!(t.1, Act::Vib(_)));
        if let Some(i) = last.filter(|&i| matches!(self.todo[i].1, Act::Lift)) {
            self.todo.remove(i);
        }
    }

    fn start(&mut self, act: &Act, c: &Ctx, b: &mut Block, l: usize) {
        match act {
            Act::Lift | Act::Off => {
                self.bowing = false;
                self.turn = None;
                self.trem = None;
                self.off = matches!(act, Act::Off);
            }
            Act::Damp => {
                self.bowing = false;
                self.turn = None;
                self.trem = None;
                self.damp = true;
                self.set_ends(c, b, l);
            }
            Act::Vib(d) => self.note_vib = Some(*d),
            Act::Note { midi, to, secs, string, vel, vel_to, dir, slur, spiccato, pizz, pos, vib, vib_delay, harmonic, trem, swell } => {
                let mut sounding = self.bowing && self.grip > 0.2;
                let mut crossing = false;
                if c.solo && !self.bowing && c.hand.on && !*pizz {
                    // the bow arrives from another string at the speed it had
                    crossing = true;
                    sounding = true;
                    (self.dir, self.vel, self.hair, self.dynamic) = (c.hand.dir, c.hand.vel, c.hand.hair, c.hand.dynamic);
                } else if c.solo && !self.bowing {
                    self.dir = c.hand.dir;
                }
                self.off = false;
                self.damp = false;
                self.pos = *pos;
                self.harmonic = harmonic.is_some();
                let up = harmonic.map_or(0.0, |h| 12.0 * (h as f32).log2());
                let midi = &(*midi + up);
                let to = &to.map(|t| t + up);
                self.string = *string;
                if let Some(v) = vib {
                    self.note_vib = Some(*v);
                } else if !*slur {
                    self.note_vib = None;
                }
                // left hand
                self.from = self.pitch;
                self.to = *midi;
                self.slide_t = 0.0;
                let leap = (self.to - self.from).abs();
                self.slide_dur = if sounding && *slur && !crossing {
                    let port = c.p.port.clamp(0.0, 1.0);
                    (0.010 + port * (0.030 + 0.018 * leap).min(0.30)) * (1.0 + 0.3 * gauss(&mut self.rng))
                } else {
                    0.0
                };
                if let Some(to) = to {
                    self.from = *midi;
                    self.pitch = *midi;
                    self.to = *to;
                    self.slide_dur = *secs;
                }
                if !*slur || !sounding {
                    // Keep the normal draw even for an override. Editing the left
                    // hand must not re-seed the finger landing or the next note.
                    let wait = 0.10 + 0.12 * self.rng.unipolar();
                    self.vib_age = -vib_delay.unwrap_or(wait);
                    self.vib_on = 0.0;
                    // a finger never lands on quite the same spot twice
                    self.drift = 3.0 * gauss(&mut self.rng);
                } else if let Some(delay) = vib_delay {
                    // A marked slur starts a new finger envelope, not a new bow.
                    self.vib_age = -*delay;
                    self.vib_on = 0.0;
                }
                self.set_ends(c, b, l);
                // Every box has loud and quiet notes; every player knows theirs
                // and leans against them. Two thirds of it, so some wood is left
                let sr = CTL as f32 / c.dt;
                let got = b.answer(l, 440.0 * ((self.to - 69.0) / 12.0).exp2(), sr);
                self.even = 10f32.powf((0.67 * (self.usual - got)).clamp(-9.0, 9.0) / 20.0);
                // dynamics
                self.dyn_from = *vel;
                self.dyn_to = vel_to.unwrap_or(*vel);
                self.dyn_t = 0.0;
                self.dyn_dur = *secs;
                if *pizz {
                    self.bowing = false;
                    self.pitch = *midi;
                    self.slide_dur = 0.0;
                    self.trem = None;
                    self.dynamic = *vel;
                    self.dyn_dur = 0.0;
                    self.bounce = None;
                    self.finger = Some(0.0);
                    return;
                }
                self.trem = *trem;
                if *spiccato {
                    self.dir = if *dir != 0 { *dir as f32 } else { -self.dir };
                    self.bowing = false;
                    self.dynamic = *vel;
                    self.bounce = Some((0.0, 0.055 + 0.035 * (1.0 - *vel)));
                    // (whatever the note before had come to)
                    b.force_gain[l] = self.even;
                    return;
                }
                self.bounce = None;
                if !(*slur && sounding) {
                    let d = if *dir != 0 { *dir as f32 } else { -self.dir };
                    if sounding {
                        self.turn_bow(d);
                    } else {
                        self.dir = d;
                        self.vel = 0.0;
                        self.turn = None;
                        self.age = 0.0;
                        self.since = 0.0;
                        let loud = if c.light { *vel } else { under(c.dynamic, *vel) };
                        self.swell = *swell;
                        self.dynamic = loud;
                    }
                    self.hair = 0.12 * self.rng.unipolar() * self.hair_len;
                }
                // a soloist sees the end of a long note coming and saves bow;
                // a section does not have to
                let pace = [0.46, 0.44, 0.40, 0.36][c.fam as usize] * (0.10 + 0.90 * *vel);
                self.save = if c.solo && !*slur && trem.is_none() { (0.9 * self.hair_len / (*secs * pace)).clamp(0.55, 1.0) } else { 1.0 };
                self.bowing = true;
            }
        }
    }

    /// Reverse the bow: brake, cross zero, take hold again.
    fn turn_bow(&mut self, d: f32) {
        let dur = (0.042 - 0.012 * self.dynamic) * (1.0 + 0.12 * self.rng.bipolar());
        self.turn = Some((0.0, dur, self.vel));
        self.dir = d;
        self.hair = 0.0;
    }

    /// Set the reflections for the string being played.
    fn set_ends(&mut self, c: &Ctx, b: &mut Block, l: usize) {
        let fam = c.fam;
        let hz = 440.0 * ((self.to - 69.0) / 12.0).exp2();
        // (a section stops its strings, open ones included: with the hand)
        let open = c.solo && (self.to - c.tuning[self.string]).abs() < 0.05 || self.harmonic;
        // Plucked cellos and basses (the University of Iowa's, 103 notes) fade as if
        // both ends stopped at 40 times the note's pitch, open or stopped, and even
        // their fundamentals ring no longer than this many seconds
        let (top, secs): (f32, f32) = match (fam, open) {
            _ if c.long_ring => (f32::INFINITY, f32::INFINITY),
            (Family::Cello, true) => (40.0 * hz, 5.0),
            (Family::Bass, true) => (40.0 * hz, 10.0),
            (Family::Cello | Family::Bass, false) => (40.0 * hz, 3.0),
            _ => (f32::INFINITY, f32::INFINITY),
        };
        // How dull each end is: the finger's flesh takes the top off at the nut
        // end, wood and winding at the bridge
        let hz_b = [13_000.0_f32, 12_000.0, 11_000.0, 9_000.0][fam as usize].min(top);
        let hz_n = ([11_000.0_f32, 10_000.0, 9_000.0, 7_000.0][fam as usize] * if open { 1.7 } else { 1.0 }).min(top);
        let q = if open { 420.0 } else { [90.0_f32, 100.0, 140.0, 170.0][fam as usize] };
        let q = if self.damp { 6.0 } else { q.min(secs * hz / 2.2) };
        let loss = 1.0 - 0.85 * c.p.loss.clamp(0.0, 1.0);
        let sr = b.os as f32 / (c.dt / CTL as f32);
        b.pole_b[l] = (-TAU * hz_b * loss / sr).exp();
        b.pole_n[l] = (-TAU * hz_n * loss / sr).exp();
        b.loss_b[l] = 0.35 * std::f32::consts::PI / q;
        b.loss_n[l] = 0.65 * std::f32::consts::PI / q;
    }

    /// Phase delay of a one-pole at `w` rad/sample, samples.
    fn lag(p: f32, w: f32) -> f32 {
        (p * w.sin() / (1.0 - p * w.cos())).atan() / w
    }

    fn speaking_length(&self, c: &Ctx) -> f32 {
        let pitch = if self.slide_dur == 0.0 { self.to } else { self.pitch };
        if self.harmonic { 1.0 } else { ((c.tuning[self.string] - pitch) / 12.0).exp2() }
    }

    fn aim(&self, c: &Ctx, d: f32) -> f32 {
        let natural = if c.bow_lane { c.p.pos } else { c.p.pos / 0.115 * (0.170 - 0.085 * d) * (0.4 + 0.6 * self.save) };
        let beta = self.pos.unwrap_or(natural) * if c.solo { 1.0 } else { self.place };
        beta.clamp(0.03, 0.30)
    }

    fn hands(&mut self, c: &Ctx, b: &mut Block, l: usize, goal: &mut Hands, sr: f32, distance: Option<f32>) {
        let dt = c.dt;
        let human = c.p.human.clamp(0.0, 2.0) / VlnParams::default().human;
        // how loud, 0..1
        if self.dyn_t < 1.0 {
            self.dyn_t = if self.dyn_dur > 0.0 { (self.dyn_t + dt / self.dyn_dur).min(1.0) } else { 1.0 };
        }
        let d = under(c.dynamic, self.dyn_from + (self.dyn_to - self.dyn_from) * self.dyn_t);
        self.dynamic += (1.0 - (-dt / 0.05).exp()) * (d - self.dynamic);
        let d = self.dynamic;

        // --- left hand ---
        if self.slide_t < 1.0 {
            self.slide_t = if self.slide_dur > 0.0 { (self.slide_t + dt / self.slide_dur).min(1.0) } else { 1.0 };
        }
        let u = self.slide_t;
        self.pitch = self.from + (self.to - self.from) * u * u * (3.0 - 2.0 * u);
        // slow wander of the finger and the ear correcting it
        let k = (dt / 0.9).min(1.0);
        self.drift += -k * self.drift + (2.0 * k).sqrt() * 2.6 * gauss(&mut self.rng);
        self.drift2 += (1.0 - (-dt / 0.12).exp()) * (self.drift - self.drift2);
        self.vib_age += dt;
        let want = self.note_vib.unwrap_or(c.p.vib);
        self.vib_amt += (1.0 - (-dt / 0.15).exp()) * (want - self.vib_amt);
        self.vib_on += (1.0 - (-dt / 0.16).exp()) * ((self.vib_age > 0.0) as u8 as f32 - self.vib_on);
        let (rate, depth) = if c.solo { (1.0, 1.0) } else { (1.0 + (self.vib_rate - 1.0) * human, (1.0 + (self.vib_depth - 1.0) * human).max(0.3)) };
        self.vib_phase += dt * c.p.vib_rate * rate * (1.0 + 0.02 * self.drift2);
        self.vib_phase -= self.vib_phase.floor();
        let cents = if c.solo { 0.4 * self.drift2 } else { (self.cents + self.drift2) * human };
        let vib = self.vib_amt * depth * self.vib_on * (1.0 + 0.05 * self.drift2).clamp(0.6, 1.4) * (TAU * self.vib_phase).sin();
        let midi = self.pitch + cents / 100.0 + vib;
        let hz = 440.0 * ((midi - 69.0) / 12.0).exp2();
        let srx = sr * b.os as f32;
        let period = srx / hz;

        // --- right hand ---
        for i in 0..2 {
            self.wob_phase[i] += dt * [0.7, 1.9][i];
            if self.wob_phase[i] >= 1.0 {
                self.wob_phase[i] -= 1.0;
            }
            self.wob[i] = (TAU * self.wob_phase[i]).sin();
        }
        let breath = 1.0 + human * (0.03 * self.wob[0] + 0.015 * self.wob[1]);
        // speed, place and weight move together: a whisper is slow, light and
        // over the fingerboard; full voice is fast, heavy and near the bridge
        let vmax = [0.46, 0.44, 0.40, 0.36][c.fam as usize];
        let speed = vmax * (0.10 + 0.90 * d) * self.speed * breath * self.save;
        if let Some(x) = distance {
            if self.bowing || self.grip > 0.001 {
                // beta moves immediately with the stopping finger, not a
                // separate slow controller per string. Don't move idle taps.
                self.beta = (x / self.speaking_length(c)).clamp(0.03, 0.30);
            }
        } else {
            self.beta += (1.0 - (-dt / 0.03).exp()) * (self.aim(c, d) - self.beta);
        }

        let mut lighten = 1.0;
        if let Some((t, dur, from)) = &mut self.turn {
            *t += dt;
            let u = (*t / *dur).min(1.0);
            let to = self.dir * speed;
            self.vel = *from + (to - *from) * (0.5 - 0.5 * (std::f32::consts::PI * u).cos());
            // (the weight comes off at the turn: a bow that stops with its
            // full weight on would choke the string it has just set going)
            lighten = 1.0 - 0.8 * (std::f32::consts::PI * u).sin();
            if u > 0.5 && self.age > *t {
                self.age = 0.0;
            }
            if u >= 1.0 {
                self.turn = None;
            }
        } else if self.bowing && c.bow_lane {
            self.vel += (1.0 - (-dt / 0.008).exp()) * (c.p.bow * breath - self.vel);
        } else if self.bowing && c.light {
            let tau = 0.055 - 0.035 * d;
            self.vel += (1.0 - (-dt / tau).exp()) * (self.dir * speed - self.vel);
        } else if self.bowing {
            let step = speed * dt / run_up(hz, d);
            self.vel += (self.dir * speed - self.vel).clamp(-step, step);
        } else if self.bounce.is_none() {
            self.vel *= (-dt / 0.045).exp();
        }
        // A bow is about 65 cm of hair. When a player runs out they turn, and
        // no two run out together: that is why a section never breathes
        if self.bowing && self.turn.is_none() && self.trem.is_none() && !c.bow_lane {
            self.hair += self.vel.abs() * dt;
            if self.hair > self.hair_len {
                self.turn_bow(-self.dir);
            }
        }
        self.age += dt;
        self.since += dt;
        // More weight until the bow is up to speed, then let down over a few periods
        // (the light stroke: until the string has caught)
        let bite = if c.light {
            1.0 + 2.4 * (1.0 - 0.7 * d) * (-self.age * hz / 8.0).exp()
        } else {
            1.0 + 0.5 * (-(self.age - run_up(hz, d)).max(0.0) * hz / 6.0).exp()
        };
        let on = self.bowing as u8 as f32;
        let tau = if self.bowing && c.light {
            0.012 + 0.03 * (1.0 - d)
        } else if self.bowing || self.off {
            0.008
        } else {
            0.030
        };
        self.grip += (1.0 - (-dt / tau).exp()) * (on - self.grip);
        let mut vb = self.vel;
        if let (Some(r), true) = (self.trem, self.bowing) {
            let r = r * self.trem_rate * (1.0 + 0.03 * self.drift2);
            self.trem_phase += dt * 0.5 * r;
            self.trem_phase -= self.trem_phase.floor();
            let s = (TAU * self.trem_phase).sin();
            vb = self.vel.abs() * 1.25 * (2.2 * s).tanh();
        }
        let mut grip = self.grip;
        b.pluck[l] = 0.0;
        if let Some((t, dur)) = &mut self.bounce {
            *t += dt;
            let u = *t / *dur;
            vb = self.dir * vmax * (0.35 + 0.75 * d);
            grip = (std::f32::consts::PI * u.min(1.0)).sin();
            if u >= 1.0 {
                self.bounce = None;
            }
        }
        if let Some(t) = &mut self.finger {
            // load the string sideways, then let it go
            *t += dt;
            let u = *t / PULL_S;
            grip = 0.0;
            self.grip = 0.0;
            self.beta = 0.22;
            b.pluck[l] = if u < 1.0 { 4.5 * (0.06 + 0.94 * d * d) * u * u * (3.0 - 2.0 * u) } else { 0.0 };
            if u >= 1.0 {
                self.finger = None;
            }
        }
        // Schelleng fraction (see the header). A start has its full weight from
        // rest; through a bow change the floor keeps hair on the string.
        // Schelleng's floor rises faster toward the bridge than his ceiling, so
        // the comfortable middle is a bigger share of the maximum there
        let near = (0.12 / self.beta).max(1.0).powf(0.8);
        let press = PRESS[c.light as usize];
        let weight = if c.light { 0.75 + 0.5 * d } else { 1.0 };
        let frac = press * near * (c.p.force / 0.68) * weight * if c.solo { 1.0 } else { self.press };
        let drawn = self.bowing && !c.light && !c.bow_lane && self.turn.is_none() && self.trem.is_none();
        let vf = if drawn { speed } else { vb.abs().max(0.25 * speed) };
        // (a drawn lane holds its force whatever the speed: that is what it is for. Only
        // a crawling bow presses less, or it rasps)
        let least = if c.light { 0.4 } else { 0.25 };
        let vf = if c.bow_lane { 0.25 * (vf / 0.25).clamp(least, 1.0 / press) } else { vf };
        let fb = frac * vf / (self.beta * (MU_S - MU_D)) * grip * lighten * bite;

        let w = TAU / period;
        let (tb, tn) = (Self::lag(b.pole_b[l], w), Self::lag(b.pole_n[l], w));
        // (two samples is as short as the interpolator reaches without reading
        // what is not yet written)
        let db = (self.beta * period - tb).max(2.0);
        // Friction flattens a bowed note, more the harder it is pressed
        // (McIntyre & Woodhouse's hysteresis): 10-40 cents here. A player hears it
        // and stops the string shorter, for as long as the bow holds it: a string
        // that rings, or was plucked, is as long as it is written
        // The first periods of a stroke are flat until the slip has settled. An ear
        // that acted on them would leave the note 10 to 20 cents sharp just after,
        // so it waits, and the hand keeps to what the last note needed
        let (zr, zi, or, oi) = (b.z2[0][l], b.z2[1][l], b.z0[0][l], b.z0[1][l]);
        self.ear[0] += zr * or + zi * oi;
        self.ear[1] += zi * or - zr * oi;
        (b.z0[0][l], b.z0[1][l]) = (zr, zi);
        self.ear_t += dt;
        if self.ear_t > (3.0 * period / srx).max(0.012) {
            let off = self.ear[1].atan2(self.ear[0]) / (dt * TAU * hz);
            let caught = c.light || self.age > 2.0 * run_up(hz, d);
            if caught && self.ear[0] > 0.0 && off.abs() < 0.06 && self.slide_t >= 1.0 && self.bowing && self.turn.is_none() {
                self.trim = (self.trim - 0.3 * off).clamp(-0.01, 0.05);
            }
            self.ear = [0.0; 2];
            self.ear_t = 0.0;
        }
        let norm = 1.5 - 0.5 * (b.rc[l] * b.rc[l] + b.rs[l] * b.rs[l]);
        b.rc[l] *= norm;
        b.rs[l] *= norm;
        b.tc[l] = (TAU / period).cos();
        b.ts[l] = (TAU / period).sin();
        b.ear_k[l] = 0.17 * TAU / period;
        let dn = (period * (1.0 - self.trim * grip) - db - tb - tn).max(2.0);
        goal.db[l] = db;
        goal.dn[l] = dn;
        goal.vb[l] = vb;
        goal.fb[l] = fb;
        b.slow[l] = 0.12 * w;
        b.roll_k[l] = (-1.0 / (0.05 * period)).exp();
        let v0 = 0.45 * vmax;
        let f0 = 0.42 * v0 / (0.115 * (MU_S - MU_D));
        b.heat[l] = HOT[c.light as usize] / (0.5 * (fb * vf.max(0.02) * f0 * v0).max(1e-8).sqrt() * period);
        b.cool[l] = (-1.0 / (0.1 * period)).exp();
        b.noise_amt[l] = 0.06;
        // The winding of a bowed cello carries substantial upper partials.
        // A softer contact and a bow farther from the bridge excite less of
        // the rocking mode. Keep plucked response and the mute's isolation.
        if b.cello {
            let bite = (0.115 / self.beta).clamp(0.55, 1.6);
            if b.pluck[l] != 0.0 || self.finger.is_some() {
                b.ribbon.goal[l] = 1.0;
            } else if grip > 0.01 {
                let open = 440.0 * ((c.tuning[self.string] - 69.0) / 12.0).exp2();
                let bandwidth = Ribbon::bandwidth(open, vb, self.beta);
                b.ribbon.goal[l] = 1.0 - (-TAU * bandwidth / sr).exp();
            }
            b.contact.mix[l] = 0.23 * bite;
            b.shear_goal[l] = (0.74 + 2.25 * d) * bite * grip;
        }
        // Below the softest bow that still speaks, the sound is faded: from nothing
        let n = (d / 0.05).min(1.0);
        let come = 1.0 - self.swell.0 * (1.0 - self.since / self.swell.1).max(0.0);
        b.force_gain[l] = if self.bowing && self.finger.is_none() && !c.bow_lane { n * n * (3.0 - 2.0 * n) * self.even * come } else { b.force_gain[l].max(1e-3) };
        if self.finger.is_some() || c.bow_lane {
            b.force_gain[l] = self.even;
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::violin::DeskNote;

    const SR: f32 = 48_000.0;

    #[test]
    fn rosin_work_belongs_to_the_slipping_lane_and_decays_after_lift() {
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut hair = BowContact::new(rate);
            hair.mix = [1.0; L];
            let mut energy = 0.0;
            for i in 0..512 {
                let grain = if i & 1 == 0 { -0.6 } else { 0.6 };
                let a = hair.step(1, 0.01, grain);
                let b = hair.step(2, 0.04, grain);
                assert_eq!(hair.step(0, 0.0, grain), 0.0);
                assert!((2.0 * a - b).abs() < 1e-6);
                energy += a * a;
            }
            assert!(energy > 1e-6);
            for _ in 0..(0.04 * rate) as usize {
                hair.step(1, 0.0, 0.6);
            }
            assert!(hair.step(1, 0.0, -0.6).abs() < 1e-7);
        }
    }

    #[test]
    fn bow_contact_resets_on_hush_and_plucks_do_not_drive_it() {
        let mut cello = section(Family::Cello, 1);
        let _ = hold(&mut cello, 54.0, 0.72, 0.2, 0.05);
        let work = |s: &Section| s.blocks[0].contact.work.iter().sum::<f32>();
        assert!(work(&cello) > 0.0);
        cello.blocks[0].hush();
        assert_eq!(work(&cello), 0.0);
        let mut fresh = section(Family::Cello, 1);
        let mut ev = note(&[50.0], 0.76);
        if let VlnEvent::Desks { pizz, .. } = &mut ev {
            *pizz = true;
        }
        fresh.event_song(&ev, 0.0, 0.0);
        for _ in 0..12_000 {
            fresh.render();
        }
        assert_eq!(work(&fresh), 0.0);
    }

    #[test]
    fn distributed_contact_preserves_dc_and_rejects_short_waves() {
        let fast = Ribbon::bandwidth(220.0, 0.35, 0.085);
        let slow = Ribbon::bandwidth(220.0, -0.1, 0.15);
        assert!(fast > slow && slow > Ribbon::bandwidth(98.0, 0.1, 0.15));
        assert_eq!(fast, Ribbon::bandwidth(220.0, -0.35, 0.085));
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut r = Ribbon::CLEAR;
            r.goal[0] = 1.0 - (-TAU * slow / rate).exp();
            let mut sum = 0.0;
            let mut nyquist = 0.0;
            for i in 0..512 {
                let x = if i == 0 { 1.0 } else { 0.0 };
                let v = r.radiate(0, x, 1.0);
                sum += v;
                nyquist += if i % 2 == 0 { v } else { -v };
                assert_eq!(r.radiate(1, x, 1.0), x);
            }
            assert!((sum - 1.0).abs() < 1e-5 && nyquist.abs() < 0.1);
        }
    }

    #[test]
    fn inclination_transfers_weight_across_adjacent_strings() {
        for first in 0..3 {
            let a = (first as f32 - 1.0) * Section::STRING_ANGLE;
            let weight = |offset, force| Section::lower_share(a + offset, first, force);
            assert_eq!(weight(0.0, 1.0), 0.5);
            assert_eq!(weight(-0.08, 1.0), 0.0);
            assert_eq!(weight(0.08, 1.0), 1.0);
            assert!((weight(0.03, 1.0) + weight(-0.03, 1.0) - 1.0).abs() < 1e-5);
            assert!(weight(0.03, 0.9) > weight(0.03, 1.2));
        }
    }

    #[test]
    fn a_brief_bow_lift_cannot_teleport_the_contact_point() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let dt = CTL as f32 / sr;
            let (mut x, mut idle) = (0.115, f32::INFINITY);
            Section::move_contact(&mut x, &mut idle, Some(0.096), dt);
            assert_eq!(x, 0.096);
            for _ in 0..(0.2 / dt) as usize {
                Section::move_contact(&mut x, &mut idle, None, dt);
            }
            assert_eq!(x, 0.096);
            for i in 0..(0.6 / dt) as usize {
                let before = x;
                if i == 1 { Section::move_contact(&mut x, &mut idle, None, dt); }
                Section::move_contact(&mut x, &mut idle, Some(0.196), dt);
                assert!((x - before).abs() <= 0.45 * dt + 1e-7);
                assert!((before..=0.196).contains(&x));
            }
            assert!((x - 0.196).abs() < 0.0001);
            for _ in 0..(0.5 / dt) as usize {
                Section::move_contact(&mut x, &mut idle, None, dt);
            }
            Section::move_contact(&mut x, &mut idle, Some(0.05), dt);
            assert_eq!(x, 0.05);
        }
    }

    #[test]
    fn double_stop_shares_one_speed_and_contact_line() {
        let mut s = section(Family::Cello, 1);
        s.event_song(&note(&[50.0, 69.0], 0.65), 0.0, 0.0);
        for _ in 0..12_000 { s.render(); }
        let a = &s.players[0];
        let d = &s.players[1];
        assert!(a.bowing && d.bowing);
        assert!((a.beta * 0.5 - d.beta).abs() < 0.0001);
        assert_eq!(s.blocks[0].now.vb[0], s.blocks[0].now.vb[1]);
        let mut h = Hands::REST;
        h.vb[0] = 0.2;
        h.vb[1] = 0.4;
        h.fb[0] = 0.5;
        h.fb[1] = 0.5;
        Section::share_bow(&s.players, &mut h, s.inclination, 1.0);
        assert!((h.vb[0] - 0.3).abs() < 1e-4);
        assert!((h.fb[0] + h.fb[1] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn common_port_transfers_energy_without_creating_it() {
        for sr in [44_100.0, 96_000.0, 192_000.0] {
            let mut port = SharedBridge::cello(sr, 1.0, 64);
            let (mut input, mut reflected, mut other) = (0.0f64, 0.0f64, 0.0f64);
            for i in 0..sr as usize {
                let mut a = Z;
                if i < sr as usize / 3 {
                    a[2] = (TAU * 203.0 * i as f32 / sr).sin();
                }
                let v = port.velocity(&a);
                input += (a[2] as f64).powi(2);
                reflected += a[..4].iter().map(|&x| ((v - x) as f64).powi(2)).sum::<f64>();
                other += (v as f64).powi(2);
            }
            assert!(other > input * 1e-5 && reflected < input);
            port.clear();
            let mut opposite = Z;
            opposite[0] = 1.0;
            opposite[1] = -1.0;
            assert_eq!(port.velocity(&opposite), 0.0);
        }
    }

    #[test]
    fn unplayed_strings_can_answer_a_soloist_but_not_another_player() {
        let mut s = section(Family::Cello, 1);
        let _ = hold(&mut s, 57.0, 0.71, 0.1, 0.2);
        let b = &mut s.blocks[0];
        let peak = |b: &Block| b.to_nut.iter().map(|a| a[1].abs()).fold(0.0f32, f32::max);
        assert!(peak(b) > 1e-6);
        b.hush();
        assert_eq!(peak(b), 0.0);
        assert_eq!(b.bridge.as_mut().unwrap().velocity(&Z), 0.0);
        assert!(section(Family::Cello, 4).blocks[0].bridge.is_none());
    }

    /// Independent players never read one another: four players sound the same whether four
    /// others play beside them or are left out.
    #[test]
    fn half_a_block_is_the_first_half_of_a_whole_one() {
        let play = |whole: bool| -> Vec<u32> {
            let mut b = section(Family::Violin, L).blocks.remove(0);
            let mut goal = b.now;
            for l in 0..L {
                (goal.db[l], goal.dn[l]) = (20.3 + l as f32, 170.7 - 9.0 * l as f32);
                (goal.vb[l], goal.fb[l]) = (0.2, 0.3);
                (b.pole_b[l], b.pole_n[l], b.loss_b[l], b.loss_n[l]) = (0.3, 0.2, 0.01, 0.01);
                (b.heat[l], b.cool[l], b.noise_amt[l], b.roll_k[l]) = (0.5, 0.99, 0.1, 0.4);
                (b.ear_k[l], b.slow[l], b.force_gain[l]) = (0.01, 0.001, 1.0);
                (b.bg[l], b.ba[l], b.leak[l]) = (0.2, 0.8, 0.3);
            }
            let mut heard = Vec::new();
            for _ in 0..200 {
                let out = |_: usize, ol: &V, or: &V| {
                    heard.extend(ol[..L / 2].iter().chain(&or[..L / 2]).map(|x| x.to_bits()));
                };
                if whole {
                    b.run::<L>(&goal, CTL, out);
                } else {
                    b.run::<{ L / 2 }>(&goal, CTL, out);
                }
            }
            heard
        };
        let half = play(false);
        assert!(half.iter().any(|&x| f32::from_bits(x).abs() > 1e-3), "nobody plays");
        assert!(half == play(true));
    }

    fn section(family: Family, players: usize) -> Section {
        Section::new(
            &SectionSpec {
                family,
                players,
                tuning: family.tuning(),
                human: HumanSeed::for_track("test"),
                body_size: 1.0,
                width: 0.5,
                long_ring: false,
                light_stroke: false,
                hollow_body: false,
            },
            SR,
        )
    }

    fn note(midi: &[f32], vel: f32) -> VlnEvent {
        VlnEvent::Desks {
            notes: midi.iter().map(|&m| DeskNote { midi: m, to: None, string: None }).collect(),
            secs: 2.0,
            vel,
            vel_to: None,
            dir: 0,
            slur: false,
            spiccato: false,
            pizz: false,
            pos: None,
            vib: None,
            vib_delay: None,
            harmonic: None,
            trem: None,
        }
    }

    #[test]
    fn vibrato_delay_preserves_random_draws_and_unmarked_slurs() {
        let play = |delay: Option<f32>, slur: bool| {
            let mut ev = note(&[54.0], 0.64);
            if let VlnEvent::Desks { vib, vib_delay, slur: legato, .. } = &mut ev {
                *vib = Some(0.15);
                *vib_delay = delay;
                *legato = slur;
            }
            ev
        };
        let mut natural = section(Family::Cello, 1);
        let mut early = section(Family::Cello, 1);
        for (s, wait) in [(&mut natural, None), (&mut early, Some(0.0))] {
            s.event_song(&play(wait, false), 0.0, 0.0);
            for _ in 0..3840 { s.render(); }
        }
        let i = early.players.iter().position(|p| p.bowing).unwrap();
        assert_eq!(natural.players[i].vib_on, 0.0);
        assert!((0.2..0.6).contains(&early.players[i].vib_on));
        assert_eq!(natural.players[i].drift, early.players[i].drift);
        assert_eq!(natural.players[i].vib_phase, early.players[i].vib_phase);
        for _ in 0..12000 { early.render(); }
        early.event_song(&play(None, true), 0.0, 0.0);
        for _ in 0..960 { early.render(); }
        assert!(early.players[i].vib_on > 0.7);
        early.event_song(&play(Some(0.06), true), 0.0, 0.0);
        for _ in 0..960 { early.render(); }
        assert_eq!(early.players[i].vib_on, 0.0);
        for _ in 0..3840 { early.render(); }
        assert!(early.players[i].vib_on > 0.1);
    }

    fn hold(s: &mut Section, midi: f32, vel: f32, from: f32, secs: f32) -> Vec<f64> {
        s.event_song(&note(&[midi], vel), 0.0, 0.0);
        let n = (from * SR) as usize;
        (0..n + (secs * SR) as usize)
            .map(|_| s.render())
            .skip(n)
            .map(|(l, r)| {
                assert!(l.is_finite() && r.is_finite());
                0.5 * (l as f64 + r as f64)
            })
            .collect()
    }

    /// Power of a Hann-windowed frame at `hz`.
    fn power(x: &[f64], hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / SR as f64;
        let n = x.len() as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let h = v * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos());
            re += h * (w * i as f64).cos();
            im += h * (w * i as f64).sin();
        }
        re * re + im * im
    }

    #[test]
    fn one_player_holds_pitch_from_whisper_to_full_voice_on_all_four_instruments() {
        for (fam, notes) in [
            (Family::Violin, [55.0, 69.0, 88.0]),
            (Family::Viola, [48.0, 62.0, 79.0]),
            (Family::Cello, [38.0, 50.0, 67.0]),
            (Family::Bass, [33.0, 43.0, 55.0]),
        ] {
            for midi in notes {
                for vel in [0.1, 0.5, 1.0] {
                    let mut s = section(fam, 1);
                    let x = hold(&mut s, midi, vel, 1.3, 0.4);
                    let hz = 440.0 * ((midi as f64 - 69.0) / 12.0).exp2();
                    let at = |c: f64, h: f64| power(&x, h * hz * (c / 1200.0).exp2());
                    // Helmholtz motion at the written pitch: the first three
                    // partials outweigh everything halfway between them
                    let on: f64 = (1..=3).map(|h| at(0.0, h as f64)).sum();
                    let off: f64 = (1..=3).map(|h| at(0.0, h as f64 + 0.5)).sum();
                    assert!(on > 300.0 * off, "{fam:?} {midi} vel {vel}: on/off {:.0}", on / off);
                    // and the strongest of them is in tune (its peak within 8 cents)
                    let h = (1..=3).map(|h| h as f64).max_by(|a, b| at(0.0, *a).total_cmp(&at(0.0, *b))).unwrap();
                    let best = (-10..=10).map(|c| 4.0 * c as f64).max_by(|a, b| at(*a, h).total_cmp(&at(*b, h))).unwrap();
                    assert!(best.abs() <= 8.0, "{fam:?} {midi} vel {vel}: {best} cents");
                }
            }
        }
    }

    /// Periods until ten in a row repeat, each like the one before.
    fn speaks_after(fam: Family, midi: f32, vel: f32) -> usize {
        let mut s = section(fam, 1);
        let period = SR / (440.0 * ((midi - 69.0) / 12.0).exp2());
        let x = hold(&mut s, midi, vel, 0.0, 60.0 * period / SR);
        let at = |k: usize| (k as f32 * period) as usize;
        // (the ear is still pulling the note in tune: let the periods differ in length a little)
        let play = (period / 60.0) as usize + 1;
        let alike = |k: usize| {
            let a = &x[at(k)..at(k + 1)];
            let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
            (0..=2 * play).any(|i| {
                let b = &x[at(k - 1) + i - play..][..a.len()];
                dot(a, b) > 0.9 * (dot(a, a) * dot(b, b)).sqrt()
            })
        };
        (2..48).find(|&k| (k..k + 10).all(alike)).unwrap_or(99)
    }

    #[test]
    fn low_strings_speak_within_eighteen_periods() {
        // the longest start listeners accept (Guettler & Askenfelt 1997)
        let cello = [36.0, 43.0, 50.0].map(|m| (Family::Cello, m));
        let bass = [28.0, 31.0, 35.0, 38.0].map(|m| (Family::Bass, m));
        for (fam, midi) in cello.into_iter().chain(bass) {
            for vel in [0.3, 0.6, 0.9] {
                let n = speaks_after(fam, midi, vel);
                assert!(n <= 18, "{fam:?} {midi} vel {vel}: {n} periods");
            }
        }
    }

    #[test]
    fn an_open_string_stops_at_x_and_at_a_panic() {
        for (fam, midi) in [(Family::Bass, 28.0), (Family::Cello, 57.0)] {
            for panic in [false, true] {
                let mut s = section(fam, 1);
                let rms = |x: &[f64]| (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt();
                let bowed = rms(&hold(&mut s, midi, 0.7, 1.0, 0.3));
                if panic {
                    s.stop();
                } else {
                    s.event_song(&VlnEvent::Damp { s: 255 }, 0.0, 0.0);
                }
                let x: Vec<f64> = (0..(0.9 * SR) as usize).map(|_| s.render().0 as f64).collect();
                let left = rms(&x[(0.8 * SR) as usize..]) / bowed;
                assert!(left < 0.01, "{fam:?} {midi}, panic {panic}: {left:.4} of it is left");
            }
        }
    }

    #[test]
    fn a_line_may_open_with_a_bounced_note() {
        for (fam, midi) in [(Family::Violin, 70.0), (Family::Cello, 52.0), (Family::Bass, 40.0)] {
            let loudest = |bounced: bool| {
                let mut s = section(fam, 1);
                let mut e = note(&[midi], 0.7);
                if let VlnEvent::Desks { spiccato, .. } = &mut e {
                    *spiccato = bounced;
                }
                s.event_song(&e, 0.0, 0.0);
                (0..SR as usize).map(|_| s.render().0.abs()).fold(0.0f32, f32::max)
            };
            let (bounced, drawn) = (loudest(true), loudest(false));
            assert!(bounced > 0.1 * drawn, "{fam:?}: {bounced:.5} beside {drawn:.5}");
        }
    }

    #[test]
    fn a_soft_note_swells_in_and_a_loud_one_or_a_new_bow_does_not() {
        let rms = |x: &[f64], a: f32, b: f32| {
            let x = &x[(a * SR) as usize..(b * SR) as usize];
            (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
        };
        for (fam, midi) in [(Family::Violin, 69.0), (Family::Cello, 50.0), (Family::Bass, 38.0)] {
            let mut s = section(fam, 1);
            let soft = hold(&mut s, midi, 0.3, 0.0, 1.9);
            let again = hold(&mut s, midi, 0.3, 0.0, 1.9);
            let loud = hold(&mut section(fam, 1), midi, 0.9, 0.0, 1.9);
            let early = |x: &[f64]| rms(x, 0.06, 0.10) / rms(x, 1.4, 1.8);
            let later = |x: &[f64]| rms(x, 0.13, 0.17) / rms(x, 1.4, 1.8);
            let mut s = section(fam, 1);
            s.set_param(Param::VlnDyn, 0.24);
            let lane = hold(&mut s, midi, 0.8, 0.0, 1.9);
            assert!((0.12..0.65).contains(&early(&soft)), "{fam:?} soft: {:.2}", early(&soft));
            for (what, x) in [("soft", &soft), ("softened by the lane", &lane)] {
                assert!(later(x) < 0.85, "{fam:?} {what}, still on its way after 0.15 s: {:.2}", later(x));
            }
            assert!(early(&loud) > 0.55, "{fam:?} loud: {:.2}", early(&loud));
            let turned = rms(&again, 0.12, 0.20) / rms(&again, 1.4, 1.8);
            assert!(turned > 0.7, "{fam:?} new bow: {turned:.2}");
        }
    }

    #[test]
    fn the_light_stroke_begins_as_written_and_does_not_swell() {
        // (the film Bird is played with it: it stays as it is)
        // the loudest a softened note is meant, and how much of it is held back
        let begins = |fam: Family, light_stroke: bool| {
            let mut s = Section::new(&SectionSpec { light_stroke, ..section(fam, 2).spec }, SR);
            s.set_param(Param::VlnDyn, 0.3);
            s.event_song(&note(&[50.0], 0.6), 0.0, 0.0);
            let mut most = 0.0f32;
            for _ in 0..(0.2 * SR) as usize {
                s.render();
                most = s.players.iter().map(|p| p.dynamic).fold(most, f32::max);
            }
            (most, s.players[0].swell.0, s.blocks[0].y_tor, s.spec.lead_s())
        };
        for fam in [Family::Violin, Family::Viola, Family::Cello, Family::Bass] {
            let (most, held, roll, lead) = begins(fam, true);
            assert!(most > 0.5, "{fam:?}: {most}");
            assert_eq!((held, roll, lead), (0.0, 0.22, 0.16), "{fam:?}");
        }
        for fam in [Family::Violin, Family::Viola, Family::Cello, Family::Bass] {
            let (most, held, roll, lead) = begins(fam, false);
            assert!(most < 0.4 && held > 0.5, "{fam:?}: {most}, {held}");
            assert_eq!((roll, lead), (0.45, 0.30), "{fam:?}");
        }
    }

    #[test]
    fn a_soft_note_is_there_on_its_beat_out_of_silence_and_after_a_short_rest() {
        // how much of a note is there 0.17 s before its beat, on it and just after it
        // (one group's strokes vary by 2 dB: five groups together)
        let comes = |fam: Family, midi: f32, rest: f64| {
            let mut sum = [0.0f64; 4];
            for who in ["a", "b", "c", "d", "e"] {
                let mut s = Section::new(&SectionSpec { human: HumanSeed::for_track(who), ..section(fam, 8).spec }, SR);
                hold(&mut s, midi, 0.3, 0.0, 1.0);
                s.event_song(&VlnEvent::BowLift, 0.0, 0.0);
                // (told as early as a song tells it, or as soon as the bow is up)
                let ahead = s.spec.lead_s().min(rest);
                (0..((rest - ahead) * SR as f64) as usize).for_each(|_| _ = s.render());
                s.event_song(&note(&[midi], 0.3), ahead, 0.0);
                let x: Vec<f64> = (0..((ahead + 0.9) * SR as f64) as usize).map(|_| s.render().0 as f64).collect();
                for (sum, (a, b)) in sum.iter_mut().zip([(-0.19, -0.15), (0.0, 0.05), (0.05, 0.10), (0.5, 0.9)]) {
                    let x = &x[((ahead + a) * SR as f64) as usize..((ahead + b) * SR as f64) as usize];
                    *sum += x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64;
                }
            }
            [0, 1, 2].map(|k| (sum[k] / sum[3]).sqrt())
        };
        // On the beat after 1 s, violin to contrabass: 0.57, 0.52, 0.35 and 0.48; if the bow
        // left late (ON_BEAT 0.05), 0.36, 0.30, 0.15 and 0.14. Each limit lies midway.
        // (After 0.1 s a contrabass has less: its bow alone needs that long for full speed)
        for (fam, midi, least, rested) in [
            (Family::Violin, 69.0, 0.46, 0.6),
            (Family::Viola, 62.0, 0.41, 0.6),
            (Family::Cello, 50.0, 0.25, 0.6),
            (Family::Bass, 38.0, 0.31, 0.4),
        ] {
            let [early, there, soon] = comes(fam, midi, 1.0);
            let what = format!("{fam:?} after 1 s: {early:.2} of it long before the beat, {there:.2} on it, {soon:.2} just after");
            assert!(early < 0.25 && there > least && soon < 1.0, "{what}");
            let [_, there, _] = comes(fam, midi, 0.1);
            assert!(there > rested, "{fam:?} after 0.1 s: only {there:.2} of it on the beat");
        }
    }

    #[test]
    fn a_gap_too_short_to_be_meant_leaves_no_hole_and_a_rest_does() {
        // the quietest 30 ms around the second note's beat, beside the first note
        let left = |rest: Option<f64>| {
            let mut s = section(Family::Cello, 8);
            let first = hold(&mut s, 50.0, 0.3, 0.8, 0.6);
            let at = 0.15;
            if let Some(rest) = rest {
                s.event_song(&VlnEvent::BowLift, at - rest, 0.0);
            }
            s.event_song(&note(&[50.0], 0.3), at, 0.0);
            let next: Vec<f64> = (0..(0.6 * SR) as usize).map(|_| s.render().0 as f64).collect();
            let rms = |x: &[f64]| (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt();
            next.chunks_exact((0.03 * SR) as usize).map(rms).fold(f64::INFINITY, f64::min) / rms(&first)
        };
        let (turned, gap, rest) = (left(None), left(Some(0.0001)), left(Some(0.12)));
        assert!(gap > turned, "after a gap {gap:.2} of the sound is left, at a bow change {turned:.2}");
        assert!(rest < 0.7 * turned, "after a rest {rest:.2} of the sound is left, at a bow change {turned:.2}");
    }

    /// Cents the fundamental of `x` lies from `midi`.
    fn cents(x: &[f64], midi: f32) -> f64 {
        let hz = 440.0 * ((midi as f64 - 69.0) / 12.0).exp2();
        let at = |c: &i32| power(x, hz * (*c as f64 / 1200.0).exp2());
        (-60..=60).max_by(|a, b| at(a).total_cmp(&at(b))).unwrap() as f64
    }

    #[test]
    fn a_note_starts_in_tune() {
        let mut sum = 0.0;
        for midi in [57.0, 62.0, 69.0, 76.0] {
            for vel in [0.3, 0.6] {
                let mut s = section(Family::Violin, 1);
                // (one note to learn what the bow does to the pitch, then a rest)
                hold(&mut s, midi, vel, 1.0, 0.0);
                s.event_song(&VlnEvent::BowLift, 0.0, 0.0);
                (0..(0.6 * SR) as usize).for_each(|_| _ = s.render());
                sum += cents(&hold(&mut s, midi, vel, 0.07, 0.06), midi).abs();
            }
        }
        assert!(sum / 8.0 <= 6.0, "{:.1} cents off on average", sum / 8.0);
    }

    #[test]
    fn a_string_rings_on_at_the_pitch_it_was_bowed_at_and_is_plucked_in_tune() {
        for (fam, midi) in [(Family::Violin, 69.0), (Family::Viola, 62.0), (Family::Cello, 57.0)] {
            for vel in [0.3, 0.9] {
                let mut s = section(fam, 1);
                hold(&mut s, midi, vel, 1.0, 0.0);
                s.event_song(&VlnEvent::BowLift, 0.0, 0.0);
                let x: Vec<f64> = (0..(0.4 * SR) as usize).map(|_| s.render().0 as f64).collect();
                let off = cents(&x[(0.1 * SR) as usize..], midi);
                assert!(off.abs() <= 4.0, "{fam:?} {midi} vel {vel} rings {off} cents off");
            }
            let mut s = section(fam, 1);
            let mut ev = note(&[midi], 0.7);
            if let VlnEvent::Desks { pizz, .. } = &mut ev {
                *pizz = true;
            }
            s.event_song(&ev, 0.0, 0.0);
            let x: Vec<f64> = (0..(0.5 * SR) as usize).map(|_| s.render().0 as f64).collect();
            let off = cents(&x[(0.1 * SR) as usize..], midi);
            assert!(off.abs() <= 4.0, "{fam:?} {midi} plucked {off} cents off");
        }
    }

    #[test]
    fn cello_and_bass_strings_ring_as_long_as_recorded_ones_or_as_they_used_to() {
        // seconds to fall 60 dB, first and eighth partial: open C, open E, stopped F
        // (the film Bird is mixed with the long ones: they stay as they are)
        for (fam, midi, long_ring, low, high) in [
            (Family::Cello, 36.0, false, 4.8, 1.8),
            (Family::Bass, 28.0, false, 9.6, 3.0),
            (Family::Bass, 29.0, false, 3.0, 1.7),
            (Family::Cello, 36.0, true, 14.2, 11.5),
            (Family::Bass, 28.0, true, 22.4, 19.6),
            (Family::Bass, 29.0, true, 8.6, 7.7),
        ] {
            let mut s = Section::new(&SectionSpec { long_ring, ..section(fam, 1).spec }, SR);
            hold(&mut s, midi, 0.6, 1.5, 0.0);
            s.event_song(&VlnEvent::BowLift, 0.0, 0.0);
            let x: Vec<f64> = (0..(1.8 * SR) as usize).map(|_| s.render().0 as f64).collect();
            for (partial, want) in [(1.0, low), (8.0, high)] {
                let hz = partial * 440.0 * ((midi as f64 - 69.0) / 12.0).exp2();
                let at = |t: f64| {
                    let n = |t: f64| (t * SR as f64) as usize;
                    10.0 * power(&x[n(t)..n(t + 0.6)], hz).log10()
                };
                let secs = 60.0 / (at(0.2) - at(1.2));
                assert!((secs / want).ln().abs() < 0.2, "{fam:?} {midi}, long {long_ring}, partial {partial}: {secs:.1} s, not {want}");
            }
        }
    }

    #[test]
    fn louder_is_brighter_and_a_section_beats_where_one_player_does_not() {
        let tilt = |vel: f32| {
            let x = hold(&mut section(Family::Violin, 1), 67.0, vel, 0.8, 0.3);
            let p = |h: std::ops::RangeInclusive<i32>| h.map(|h| power(&x, 391.995 * h as f64)).sum::<f64>();
            10.0 * (p(8..=16) / p(1..=3)).log10()
        };
        assert!(tilt(1.0) > tilt(0.1) + 3.0, "ff {:.1} dB, pp {:.1} dB", tilt(1.0), tilt(0.1));

        // envelope of the third partial over 2 s: a crowd's is near Rayleigh
        // (0.52); one player's is steady
        let wobble = |players: usize| {
            let x = hold(&mut section(Family::Violin, players), 69.0, 0.7, 0.8, 2.4);
            let e: Vec<f64> = x.chunks(4800).map(|c| power(c, 1320.0).sqrt()).collect();
            let m = e.iter().sum::<f64>() / e.len() as f64;
            (e.iter().map(|v| (v - m).powi(2)).sum::<f64>() / e.len() as f64).sqrt() / m
        };
        let (one, ten) = (wobble(1), wobble(10));
        assert!(one < 0.2 && ten > 0.25, "one player {one:.2}, ten {ten:.2}");
    }

    #[test]
    fn a_held_section_note_has_no_gap_and_falls_asleep_after_it() {
        let mut s = section(Family::Cello, 8);
        // longer than one bow at this dynamic: everyone turns somewhere
        let x = hold(&mut s, 50.0, 0.9, 1.0, 5.0);
        let e: Vec<f64> = x.chunks(4800).map(|c| c.iter().map(|v| v * v).sum::<f64>().sqrt()).collect();
        let (lo, hi) = e.iter().fold((f64::MAX, 0.0f64), |a, &v| (a.0.min(v), a.1.max(v)));
        assert!(lo > 0.15 * hi, "gap: {lo:.3} against {hi:.3}");
        s.event_song(&VlnEvent::BowLift, 0.0, 0.0);
        for _ in 0..(6.0 * SR) as usize {
            s.render();
        }
        assert!(s.is_silent());
    }
}
